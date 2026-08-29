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
        let mut settings = self.settings.lock().unwrap();

        settings.enabled = enabled;
        settings.interval_ms = interval_ms.max(100) as u64;
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        if self.thread_handle.lock().unwrap().is_some() {
            return Ok(());
        }

        let (stop_tx, stop_rx) = mpsc::channel();

        let dispatcher = self.dispatcher.clone();
        let settings = self.settings.clone();

        *self.stop_tx.lock().unwrap() = Some(stop_tx);

        let handle = thread::spawn(move || {
            run_windows_location(dispatcher, settings, stop_rx);
        });

        *self.thread_handle.lock().unwrap() = Some(handle);

        Ok(())
    }

    pub fn stop_location_updates(&self) -> Result<(), String> {
        if let Some(tx) = self.stop_tx.lock().unwrap().take() {
            let _ = tx.send(());
        }

        if let Some(handle) = self.thread_handle.lock().unwrap().take() {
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

    let dispatcher_cb = dispatcher.clone();
    let settings_cb = settings.clone();
    let last_sent_cb = last_sent.clone();

    let handler = match api.on_location_changed(move |windows_coord| {
        let (enabled, interval_ms) = {
            let settings = settings_cb.lock().unwrap();

            (settings.enabled, settings.interval_ms)
        };

        if !enabled {
            return;
        }

        let elapsed = last_sent_cb.lock().unwrap().elapsed().as_millis() as u64;

        if elapsed < interval_ms {
            return;
        }

        if let Some(location) = windows_coord_to_location(&windows_coord) {
            log::trace!("Got Windows location: {:?}", location);
            dispatcher_cb.dispatch(DispatcherEvent::Gps(location));
            dispatcher_cb.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                LocationProviderKind::WindowsLocation,
                LocationFixState::Fix,
                true,
            )));
            *last_sent_cb.lock().unwrap() = Instant::now();
        }
    }) {
        Ok(handler) => handler,

        Err(error) => {
            log::error!("Failed to register location handler: {}", error);
            return;
        }
    };

    if settings.lock().unwrap().enabled {
        match api.get_location() {
            Ok(coord) => {
                if let Some(location) = windows_coord_to_location(&coord) {
                    dispatcher.dispatch(DispatcherEvent::Gps(location));
                    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                        LocationProviderKind::WindowsLocation,
                        LocationFixState::Fix,
                        true,
                    )));
                }
            }

            Err(error) => {
                log::error!("Failed to get initial location: {}", error);
            }
        }
    }

    loop {
        if stop_rx.try_recv().is_ok() {
            log::info!("Stopping Windows GPS");
            break;
        }

        thread::sleep(Duration::from_millis(250));
    }

    drop(handler);
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::WindowsLocation,
        LocationFixState::Disabled,
        false,
    )));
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
