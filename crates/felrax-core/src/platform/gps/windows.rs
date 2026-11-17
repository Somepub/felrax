//! Windows GPS location provider.

use crate::platform;
use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::gps::{
        GpsLocation, GpsOrigin, GpsSettings, LocationFixState, LocationProviderKind,
        LocationStatus, ProviderPreference,
    },
};
use std::{
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Devices::Geolocation::{
        Geocoordinate, GeolocationAccessStatus, Geolocator, PositionChangedEventArgs,
    },
    Foundation::TypedEventHandler,
};

const STARTUP_WARMUP: Duration = Duration::from_secs(30);
const STARTUP_POLL_INTERVAL: Duration = Duration::from_secs(1);
const LIVE_LOCATION_POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy)]
struct WindowsCoordinate {
    latitude: f64,
    longitude: f64,
    accuracy: f64,
    altitude: Option<f64>,
    speed: Option<f64>,
    heading_deg: Option<f64>,
}

impl WindowsCoordinate {
    fn from_geocoordinate(coordinate: &Geocoordinate) -> windows::core::Result<Self> {
        Ok(Self {
            latitude: coordinate.Latitude()?,
            longitude: coordinate.Longitude()?,
            accuracy: coordinate.Accuracy().unwrap_or(999.0),
            altitude: coordinate
                .Altitude()
                .ok()
                .and_then(|value| value.Value().ok()),
            speed: coordinate.Speed().ok().and_then(|value| value.Value().ok()),
            heading_deg: coordinate
                .Heading()
                .ok()
                .and_then(|value| value.Value().ok()),
        })
    }
}

struct WindowsLocationApi {
    locator: Geolocator,
}

impl WindowsLocationApi {
    fn connect() -> windows::core::Result<Self> {
        let locator = Geolocator::new()?;
        if let Err(error) = locator.AllowFallbackToConsentlessPositions() {
            log::warn!("Could not enable fallback Windows location: {error}");
        }

        match Geolocator::RequestAccessAsync()?.get()? {
            GeolocationAccessStatus::Allowed => log::info!("Windows location access granted"),
            GeolocationAccessStatus::Denied => log::warn!("Windows location access denied"),
            _ => log::warn!("Windows location access returned an unknown status"),
        }

        Ok(Self { locator })
    }

    fn get_location(&self) -> windows::core::Result<WindowsCoordinate> {
        let position = self.locator.GetGeopositionAsync()?.get()?;
        let coordinate = position.Coordinate()?;
        WindowsCoordinate::from_geocoordinate(&coordinate)
    }

    fn on_location_changed<T: FnMut(WindowsCoordinate) + Send + 'static>(
        &self,
        mut callback: T,
    ) -> windows::core::Result<WindowsLocationHandler<'_>> {
        let handler = TypedEventHandler::new(
            move |_sender: &Option<Geolocator>, args: &Option<PositionChangedEventArgs>| {
                if let Some(args) = args {
                    if let Ok(position) = args.Position() {
                        if let Ok(coordinate) = position.Coordinate() {
                            if let Ok(coordinate) =
                                WindowsCoordinate::from_geocoordinate(&coordinate)
                            {
                                callback(coordinate);
                            }
                        }
                    }
                }
                Ok(())
            },
        );
        let token = self.locator.PositionChanged(&handler)?;
        Ok(WindowsLocationHandler {
            locator: &self.locator,
            token,
        })
    }
}

struct WindowsLocationHandler<'a> {
    locator: &'a Geolocator,
    token: i64,
}

impl Drop for WindowsLocationHandler<'_> {
    fn drop(&mut self) {
        let _ = self.locator.RemovePositionChanged(self.token);
    }
}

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
            radio_port: Arc::new(Mutex::new(4350)),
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
    let api = match WindowsLocationApi::connect() {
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
        let enabled = {
            let settings = settings_cb
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            settings.enabled
        };

        if !enabled {
            return;
        }

        dispatch_windows_location(&dispatcher_cb, &windows_coord, &last_sent_cb, 0);
    }) {
        Ok(handler) => handler,

        Err(error) => {
            log::error!("Failed to register location handler: {}", error);
            dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                LocationProviderKind::WindowsLocation,
                LocationFixState::Unavailable,
                false,
            )));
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

        let enabled = {
            let settings = settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            settings.enabled
        };
        let now = Instant::now();
        if enabled && now >= next_poll {
            let startup_active = !startup_fix && now < startup_deadline;
            next_poll = if startup_active {
                now + STARTUP_POLL_INTERVAL
            } else {
                now + LIVE_LOCATION_POLL_INTERVAL
            };
            match api.get_location() {
                Ok(coord) => {
                    let fixed = dispatch_windows_location(&dispatcher, &coord, &last_sent, 0);
                    startup_fix |= fixed;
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
            match platform::gps::fetch_location_api(&url) {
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

    let location = windows_coord_to_location(windows_coord);
    log::trace!("Got Windows location: {:?}", location);
    dispatcher.dispatch(DispatcherEvent::Gps(location));
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::WindowsLocation,
        LocationFixState::Fix,
        true,
    )));
    *last_sent = Instant::now();
    true
}

fn windows_coord_to_location(windows_coord: &WindowsCoordinate) -> GpsLocation {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    GpsLocation {
        latitude: windows_coord.latitude,
        longitude: windows_coord.longitude,
        accuracy: windows_coord.accuracy,
        altitude: windows_coord.altitude,
        speed: windows_coord.speed,
        heading_deg: windows_coord.heading_deg,
        timestamp,
        origin: GpsOrigin::Device,
        provider: LocationProviderKind::WindowsLocation,
        elapsed_realtime_ns: None,
    }
}
