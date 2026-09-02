use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::gps::{
        GpsLocation, GpsOrigin, GpsSettings, LocationFixState, LocationProviderKind, LocationStatus,
    },
};
use irox_winlocation_api::{WindowsCoordinate, WindowsLocationAPI};
use std::{
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const STARTUP_WARMUP: Duration = Duration::from_secs(30);
const STARTUP_POLL_INTERVAL: Duration = Duration::from_secs(1);

pub struct WindowsGpsManager {
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
    stop_tx: Mutex<Option<mpsc::Sender<()>>>,
    thread_handle: Mutex<Option<JoinHandle<()>>>,
}

impl WindowsGpsManager {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            dispatcher,
            settings: Arc::new(Mutex::new(GpsSettings::default())),
            stop_tx: Mutex::new(None),
            thread_handle: Mutex::new(None),
        }
    }

    pub fn apply_settings(&self, enabled: bool, interval_ms: i64, _source: i32) {
        let interval_ms = interval_ms.max(100) as u64;
        let restart = {
            let mut settings = self
                .settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let restart = settings.enabled != enabled || settings.interval_ms != interval_ms;
            settings.enabled = enabled;
            settings.interval_ms = interval_ms;
            restart
        };
        if restart
            && self
                .thread_handle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_some()
        {
            let _ = self.stop_location_updates();
            let _ = self.start_location_updates();
        }
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        if self
            .thread_handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
        {
            return Ok(());
        }

        let (stop_tx, stop_rx) = mpsc::channel();

        let dispatcher = self.dispatcher.clone();
        let settings = self.settings.clone();

        *self
            .stop_tx
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(stop_tx);

        let handle = thread::spawn(move || {
            run_windows_location(dispatcher, settings, stop_rx);
        });

        *self
            .thread_handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);

        Ok(())
    }

    pub fn stop_location_updates(&self) -> Result<(), String> {
        if let Some(tx) = self
            .stop_tx
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = tx.send(());
        }

        if let Some(handle) = self
            .thread_handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = handle.join();
        }

        Ok(())
    }

    pub fn configure_endpoint(&self, _address: &str, _location_api: &str) {}
}

fn run_windows_location(
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
    stop_rx: mpsc::Receiver<()>,
) {
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::WindowsLocation,
        LocationFixState::Searching,
        true,
    )));
    let api = match WindowsLocationAPI::connect() {
        Ok(api) => {
            log::info!("Connected to Windows Location API");
            api
        }

        Err(error) => {
            log::error!("Failed to initialize Windows Location API: {}", error);
            dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                LocationProviderKind::WindowsLocation,
                LocationFixState::Unavailable,
                false,
            )));
            return;
        }
    };

    let last_sent = Arc::new(Mutex::new(
        Instant::now()
            .checked_sub(Duration::from_secs(3600))
            .unwrap_or(Instant::now()),
    ));
    let startup_deadline = Instant::now() + STARTUP_WARMUP;
    let mut startup_fix = false;

    let dispatcher_cb = dispatcher.clone();
    let settings_cb = settings.clone();
    let last_sent_cb = last_sent.clone();

    let handler = match api.on_location_changed(move |windows_coord| {
        let (enabled, interval_ms) = {
            let settings = settings_cb
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            (settings.enabled, settings.interval_ms)
        };

        if !enabled {
            return;
        }

        dispatch_windows_location(&dispatcher_cb, &windows_coord, &last_sent_cb, interval_ms);
    }) {
        Ok(handler) => handler,

        Err(error) => {
            log::error!("Failed to register location handler: {}", error);
            return;
        }
    };

    if settings
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .enabled
    {
        match api.get_location() {
            Ok(coord) => {
                startup_fix = dispatch_windows_location(&dispatcher, &coord, &last_sent, 0);
            }

            Err(error) => {
                log::error!("Failed to get initial location: {}", error);
            }
        }
    }

    let mut next_poll = Instant::now();
    loop {
        if stop_rx.try_recv().is_ok() {
            log::info!("Stopping Windows GPS");
            break;
        }

        let (enabled, interval_ms) = {
            let settings = settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (settings.enabled, settings.interval_ms.max(100))
        };
        let now = Instant::now();
        if enabled && now >= next_poll {
            let startup_active = !startup_fix && now < startup_deadline;
            next_poll = if startup_active {
                now + STARTUP_POLL_INTERVAL
            } else {
                now + Duration::from_millis(interval_ms)
            };
            match api.get_location() {
                Ok(coord) => {
                    startup_fix |=
                        dispatch_windows_location(&dispatcher, &coord, &last_sent, interval_ms);
                }
                Err(error) => {
                    log::debug!("Windows location poll unavailable: {error}");
                }
            }
        }

        thread::sleep(Duration::from_millis(100));
    }

    drop(handler);
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::WindowsLocation,
        LocationFixState::Disabled,
        false,
    )));
}

fn dispatch_windows_location(
    dispatcher: &DispatcherHandle,
    windows_coord: &WindowsCoordinate,
    last_sent: &Mutex<Instant>,
    interval_ms: u64,
) -> bool {
    let mut last_sent = last_sent
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let elapsed = last_sent.elapsed().as_millis() as u64;
    if elapsed < interval_ms {
        return false;
    }

    if let Some(location) = windows_coord_to_location(windows_coord) {
        log::trace!("Got Windows location: {:?}", location);
        dispatcher.dispatch(DispatcherEvent::Gps(location));
        dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
            LocationProviderKind::WindowsLocation,
            LocationFixState::Fix,
            true,
        )));
        *last_sent = Instant::now();
        return true;
    }
    false
}

fn windows_coord_to_location(windows_coord: &WindowsCoordinate) -> Option<GpsLocation> {
    let coord = windows_coord.coordinate()?;
    let altitude = coord.get_altitude().map(|a| a.value().value());
    let speed = windows_coord.speed().map(|s| s.value());
    let heading_deg = windows_coord.heading().map(|h| h.angle().value());

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    Some(GpsLocation {
        latitude: coord.get_latitude().value(),
        longitude: coord.get_longitude().value(),
        accuracy: 999.0,
        altitude,
        speed,
        heading_deg,
        timestamp,
        origin: GpsOrigin::Device,
    })
}
