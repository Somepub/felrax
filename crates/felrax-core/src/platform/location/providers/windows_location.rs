//! Windows GPS location provider.

use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::location::{
        GpsLocation, GpsOrigin, LocationEndpoints, LocationFixState, LocationProvider,
        LocationProviderKind, LocationProviderWorker, LocationSettings, LocationStatus,
    },
};
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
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
                if let Some(args) = args
                    && let Ok(position) = args.Position()
                    && let Ok(coordinate) = position.Coordinate()
                    && let Ok(coordinate) = WindowsCoordinate::from_geocoordinate(&coordinate)
                {
                    callback(coordinate);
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

pub struct WindowsLocationProvider {
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<LocationSettings>>,
    worker: LocationProviderWorker,
}

impl WindowsLocationProvider {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            dispatcher,
            settings: Arc::new(Mutex::new(LocationSettings::default())),
            worker: LocationProviderWorker::new(),
        }
    }

    pub fn apply_settings(&self, new_settings: LocationSettings) {
        let restart = {
            let mut settings = self
                .settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let restart = *settings != new_settings;
            *settings = new_settings;
            restart
        };
        if restart && self.worker.is_running() {
            let _ = self.worker.stop();
            let _ = self.start_location_updates();
        }
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        let dispatcher = self.dispatcher.clone();
        let settings = self.settings.clone();
        self.worker
            .start("felrax-windows-location", move |stop_rx| {
                run_windows_location(dispatcher, settings, stop_rx);
            })
    }

    pub fn stop_location_updates(&self) -> Result<(), String> {
        self.worker.stop()
    }
}

impl LocationProvider for WindowsLocationProvider {
    fn configure_endpoints(&self, _: &LocationEndpoints) {}

    fn apply_settings(&self, settings: LocationSettings) {
        WindowsLocationProvider::apply_settings(self, settings);
    }

    fn start_updates(&self) -> Result<(), String> {
        self.start_location_updates()
    }

    fn stop_updates(&self) -> Result<(), String> {
        self.stop_location_updates()
    }
}

fn run_windows_location(
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<LocationSettings>>,
    stop_rx: mpsc::Receiver<()>,
) {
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
