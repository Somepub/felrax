use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::gps::{
        GpsLocation, GpsOrigin, GpsSettings, LocationFixState, LocationProviderKind,
        LocationStatus, ProviderPreference,
    },
};
use irox_winlocation_api::{WindowsCoordinate, WindowsLocationAPI};
use std::{
    sync::{mpsc, Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const STARTUP_WARMUP: Duration = Duration::from_secs(30);
const STARTUP_POLL_INTERVAL: Duration = Duration::from_secs(1);
const NETWORK_FALLBACK_AFTER: Duration = Duration::from_secs(90);

pub struct WindowsGpsManager {
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
    location_api: Arc<Mutex<String>>,
    serial_port: Arc<Mutex<String>>,
    serial_baud_rate: Arc<Mutex<u32>>,
    radio_port: Arc<Mutex<u16>>,
    stop_tx: Mutex<Option<mpsc::Sender<()>>>,
    thread_handle: Mutex<Option<JoinHandle<()>>>,
}

impl WindowsGpsManager {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            dispatcher,
            settings: Arc::new(Mutex::new(GpsSettings::default())),
            location_api: Arc::new(Mutex::new(String::new())),
            serial_port: Arc::new(Mutex::new(String::new())),
            serial_baud_rate: Arc::new(Mutex::new(9600)),
            radio_port: Arc::new(Mutex::new(4349)),
            stop_tx: Mutex::new(None),
            thread_handle: Mutex::new(None),
        }
    }

    pub fn apply_settings(&self, new_settings: GpsSettings) {
        let restart = {
            let mut settings = self
                .settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let restart = *settings != new_settings;
            *settings = new_settings;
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
        let location_api = self.location_api.clone();
        let serial_port = self.serial_port.clone();
        let serial_baud_rate = self.serial_baud_rate.clone();
        let radio_port = self.radio_port.clone();

        *self
            .stop_tx
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(stop_tx);

        let handle = thread::spawn(move || {
            run_windows_location(
                dispatcher,
                settings,
                location_api,
                serial_port,
                serial_baud_rate,
                radio_port,
                stop_rx,
            );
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

    pub fn configure_endpoint(
        &self,
        _address: &str,
        serial_port: &str,
        serial_baud_rate: u32,
        radio_port: u16,
        location_api: &str,
    ) {
        let mut configured = self
            .location_api
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let location_api = location_api.trim();
        let mut changed = *configured != location_api;
        *configured = location_api.to_owned();
        drop(configured);
        let mut configured_serial_port = self
            .serial_port
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        changed |= *configured_serial_port != serial_port.trim();
        *configured_serial_port = serial_port.trim().to_owned();
        drop(configured_serial_port);
        let mut configured_baud_rate = self
            .serial_baud_rate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        changed |= *configured_baud_rate != serial_baud_rate;
        *configured_baud_rate = serial_baud_rate;
        drop(configured_baud_rate);
        let mut configured_radio_port = self
            .radio_port
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        changed |= *configured_radio_port != radio_port;
        *configured_radio_port = radio_port;
        drop(configured_radio_port);
        if changed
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
}

fn run_windows_location(
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
    location_api: Arc<Mutex<String>>,
    serial_port: Arc<Mutex<String>>,
    serial_baud_rate: Arc<Mutex<u32>>,
    radio_port: Arc<Mutex<u16>>,
    stop_rx: mpsc::Receiver<()>,
) {
    let api_url = location_api
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let serial_port = serial_port
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let serial_baud_rate = *serial_baud_rate
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let radio_port = *radio_port
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let preference = settings
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .preference;
    if preference == ProviderPreference::NetworkOnly {
        run_network_location(dispatcher, settings, api_url, stop_rx);
        return;
    }
    if preference == ProviderPreference::Serial {
        super::serial::run_serial(dispatcher, settings, serial_port, serial_baud_rate, stop_rx);
        return;
    }
    if preference == ProviderPreference::Radio {
        super::radio::run_radio(dispatcher, radio_port, stop_rx);
        return;
    }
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
            if preference == ProviderPreference::Auto && !api_url.is_empty() {
                run_network_location(dispatcher, settings, api_url, stop_rx);
            } else {
                dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                    LocationProviderKind::WindowsLocation,
                    LocationFixState::Unavailable,
                    false,
                )));
            }
            return;
        }
    };

    let last_sent = Arc::new(Mutex::new(
        Instant::now()
            .checked_sub(Duration::from_secs(3600))
            .unwrap_or(Instant::now()),
    ));
    let last_native_fix_at = Arc::new(Mutex::new(Instant::now()));
    let startup_deadline = Instant::now() + STARTUP_WARMUP;
    let mut startup_fix = false;
    let mut last_network_request_at = Instant::now()
        .checked_sub(NETWORK_FALLBACK_AFTER)
        .unwrap_or_else(Instant::now);

    let dispatcher_cb = dispatcher.clone();
    let settings_cb = settings.clone();
    let last_sent_cb = last_sent.clone();
    let last_native_fix_at_cb = last_native_fix_at.clone();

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

        if dispatch_windows_location(&dispatcher_cb, &windows_coord, &last_sent_cb, interval_ms) {
            *last_native_fix_at_cb
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Instant::now();
        }
    }) {
        Ok(handler) => handler,

        Err(error) => {
            log::error!("Failed to register location handler: {}", error);
            if preference == ProviderPreference::Auto && !api_url.is_empty() {
                run_network_location(dispatcher, settings, api_url, stop_rx);
            }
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
                if startup_fix {
                    *last_native_fix_at
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Instant::now();
                }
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
                    let fixed =
                        dispatch_windows_location(&dispatcher, &coord, &last_sent, interval_ms);
                    startup_fix |= fixed;
                    if fixed {
                        *last_native_fix_at
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Instant::now();
                    }
                }
                Err(error) => {
                    log::debug!("Windows location poll unavailable: {error}");
                }
            }
        }

        if enabled
            && preference == ProviderPreference::Auto
            && !api_url.is_empty()
            && last_native_fix_at
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .elapsed()
                >= NETWORK_FALLBACK_AFTER
            && last_network_request_at.elapsed() >= Duration::from_secs(30)
        {
            last_network_request_at = Instant::now();
            match crate::platform::gps::fetch_location_api(&api_url) {
                Ok(location) => {
                    dispatcher.dispatch(DispatcherEvent::Gps(location));
                    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                        LocationProviderKind::NetworkLocation,
                        LocationFixState::Fix,
                        true,
                    )));
                }
                Err(error) => {
                    log::warn!("Windows network location request failed: {error}");
                    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                        LocationProviderKind::NetworkLocation,
                        LocationFixState::Unavailable,
                        false,
                    )));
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

fn run_network_location(
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
    url: String,
    stop_rx: mpsc::Receiver<()>,
) {
    if url.is_empty() {
        log::warn!("Network location selected but no location API URL is configured");
        dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
            LocationProviderKind::NetworkLocation,
            LocationFixState::Unavailable,
            false,
        )));
        return;
    }

    log::info!("Using network location API: {url}");
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::NetworkLocation,
        LocationFixState::Searching,
        true,
    )));
    loop {
        if stop_rx.try_recv().is_ok() {
            break;
        }
        let (enabled, interval_ms) = {
            let settings = settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (settings.enabled, settings.interval_ms)
        };
        if enabled {
            match crate::platform::gps::fetch_location_api(&url) {
                Ok(location) => {
                    dispatcher.dispatch(DispatcherEvent::Gps(location));
                    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                        LocationProviderKind::NetworkLocation,
                        LocationFixState::Fix,
                        true,
                    )));
                }
                Err(error) => {
                    log::warn!("Network location request failed: {error}");
                    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                        LocationProviderKind::NetworkLocation,
                        LocationFixState::Unavailable,
                        false,
                    )));
                }
            }
        }
        if stop_rx
            .recv_timeout(Duration::from_millis(interval_ms))
            .is_ok()
        {
            break;
        }
    }
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::NetworkLocation,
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
