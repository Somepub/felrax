//! Linux handling for GPS providers.

use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::location::{
        GpsLocation, GpsOrigin, LocationEndpoints, LocationFixState, LocationProvider,
        LocationProviderKind, LocationProviderWorker, LocationSettings, LocationStatus,
        ProviderPreference,
    },
};
use chrono::{DateTime, Utc};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

const LIVE_LOCATION_POLL_INTERVAL_MS: u64 = 1_000;

pub struct LinuxLocationManager {
    gpsd: GpsdLocationProvider,
    network: super::providers::NetworkLocationProvider,
    serial: super::providers::SerialLocationProvider,
    radio: super::providers::NmeaUdpLocationProvider,
    settings: Mutex<LocationSettings>,
    active: Mutex<Option<LinuxProvider>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinuxProvider {
    Gpsd,
    Network,
    Serial,
    Radio,
}

impl LinuxLocationManager {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            gpsd: GpsdLocationProvider::new(dispatcher.clone()),
            network: super::providers::NetworkLocationProvider::new(dispatcher.clone()),
            serial: super::providers::SerialLocationProvider::new(dispatcher.clone()),
            radio: super::providers::NmeaUdpLocationProvider::new(dispatcher),
            settings: Mutex::new(LocationSettings::default()),
            active: Mutex::new(None),
        }
    }

    fn provider_for(&self, provider: LinuxProvider) -> &dyn LocationProvider {
        match provider {
            LinuxProvider::Gpsd => &self.gpsd,
            LinuxProvider::Network => &self.network,
            LinuxProvider::Serial => &self.serial,
            LinuxProvider::Radio => &self.radio,
        }
    }

    fn selected_provider(settings: LocationSettings) -> LinuxProvider {
        match settings.preference {
            ProviderPreference::NetworkOnly => LinuxProvider::Network,
            ProviderPreference::Serial => LinuxProvider::Serial,
            ProviderPreference::Radio => LinuxProvider::Radio,
            ProviderPreference::Auto | ProviderPreference::SatelliteOnly => LinuxProvider::Gpsd,
        }
    }
}

impl LocationProvider for LinuxLocationManager {
    fn configure_endpoints(&self, endpoints: &LocationEndpoints) {
        self.gpsd.configure_endpoints(endpoints);
        self.network.configure_endpoints(endpoints);
        self.serial.configure_endpoints(endpoints);
        self.radio.configure_endpoints(endpoints);
    }

    fn apply_settings(&self, settings: LocationSettings) {
        let selected = Self::selected_provider(settings);
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(previous) = *active
            && previous != selected
        {
            let _ = self.provider_for(previous).stop_updates();
            *active = None;
        }
        *self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
        self.provider_for(selected).apply_settings(settings);
    }

    fn start_updates(&self) -> Result<(), String> {
        let settings = *self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let selected = Self::selected_provider(settings);
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(previous) = *active
            && previous != selected
        {
            self.provider_for(previous).stop_updates()?;
            *active = None;
        }
        let provider = self.provider_for(selected);
        provider.apply_settings(settings);
        provider.start_updates()?;
        *active = Some(selected);
        Ok(())
    }

    fn stop_updates(&self) -> Result<(), String> {
        let active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(active) = active {
            self.provider_for(active).stop_updates()?;
        }
        Ok(())
    }
}

struct GpsdLocationProvider {
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<LocationSettings>>,
    endpoint: Arc<Mutex<String>>,
    worker: LocationProviderWorker,
}

impl GpsdLocationProvider {
    fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            dispatcher,
            settings: Arc::new(Mutex::new(LocationSettings::default())),
            endpoint: Arc::new(Mutex::new("127.0.0.1:2947".to_owned())),
            worker: LocationProviderWorker::new(),
        }
    }
}

impl LocationProvider for GpsdLocationProvider {
    fn configure_endpoints(&self, endpoints: &LocationEndpoints) {
        let address = endpoints.gpsd_address.trim();
        if address.is_empty() {
            return;
        }
        let changed = {
            let mut configured = self
                .endpoint
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *configured == address {
                false
            } else {
                *configured = address.to_owned();
                true
            }
        };
        if changed && self.worker.is_running() {
            let _ = self.worker.stop();
            let _ = self.start_updates();
        }
    }

    fn apply_settings(&self, settings: LocationSettings) {
        let changed = {
            let mut current = self
                .settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *current == settings {
                false
            } else {
                *current = settings;
                true
            }
        };
        if changed && self.worker.is_running() {
            let _ = self.worker.stop();
            let _ = self.start_updates();
        }
    }

    fn start_updates(&self) -> Result<(), String> {
        let dispatcher = self.dispatcher.clone();
        let settings = self.settings.clone();
        let endpoint = self.endpoint.clone();
        self.worker.start("felrax-gpsd-location", move |stop_rx| {
            run_gpsd(dispatcher, settings, endpoint, stop_rx);
        })
    }

    fn stop_updates(&self) -> Result<(), String> {
        self.worker.stop()
    }
}

fn run_gpsd(
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<LocationSettings>>,
    endpoint: Arc<Mutex<String>>,
    stop_rx: mpsc::Receiver<()>,
) {
    let address = endpoint
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::LinuxGpsd,
        LocationFixState::Searching,
        true,
    )));
    let mut gps = match GpsdConnection::connect(&address) {
        Ok(gps) => {
            log::info!("Connected to gpsd");
            gps
        }

        Err(error) => {
            log::warn!("Failed to connect to gpsd at {address}: {error}");
            dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                LocationProviderKind::LinuxGpsd,
                LocationFixState::Unavailable,
                false,
            )));
            return;
        }
    };

    loop {
        if stop_rx.try_recv().is_ok() {
            break;
        }

        let enabled = {
            let settings = settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            settings.enabled
        };

        if !enabled {
            thread::sleep(Duration::from_millis(500));

            continue;
        }

        let data = match gps.current_data() {
            Ok(data) => data,
            Err(error) => {
                log::warn!("gpsd read error: {error}");
                break;
            }
        };

        if data.latitude == 0.0 && data.longitude == 0.0 {
            thread::sleep(Duration::from_millis(LIVE_LOCATION_POLL_INTERVAL_MS));
            continue;
        }

        let location = GpsLocation {
            latitude: data.latitude,
            longitude: data.longitude,
            altitude: data.altitude,
            speed: data.speed,
            heading_deg: data.track,
            accuracy: data.accuracy,
            timestamp: data.timestamp,
            origin: GpsOrigin::Device,
            provider: LocationProviderKind::LinuxGpsd,
            elapsed_realtime_ns: None,
        };

        dispatcher.dispatch(DispatcherEvent::Gps(location));
        let mut status =
            LocationStatus::now(LocationProviderKind::LinuxGpsd, LocationFixState::Fix, true);
        status.satellites_visible = data.satellites_visible;
        status.satellites_used = data.satellites_used;
        dispatcher.dispatch(DispatcherEvent::LocationStatus(status));

        thread::sleep(Duration::from_millis(LIVE_LOCATION_POLL_INTERVAL_MS));
    }
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::LinuxGpsd,
        LocationFixState::Disabled,
        false,
    )));
}

struct GpsdConnection {
    stream: TcpStream,
    reader: BufReader<TcpStream>,
}

struct GpsdFix {
    latitude: f64,
    longitude: f64,
    altitude: Option<f64>,
    speed: Option<f64>,
    track: Option<f64>,
    accuracy: f64,
    timestamp: u64,
    satellites_visible: u16,
    satellites_used: u16,
}

impl GpsdConnection {
    fn connect(address: &str) -> Result<Self, String> {
        let mut stream = TcpStream::connect(address).map_err(|error| error.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|error| error.to_string())?;
        stream
            .write_all(b"?WATCH={\"enable\":true,\"json\":true};\n")
            .map_err(|error| error.to_string())?;
        let reader = BufReader::new(stream.try_clone().map_err(|error| error.to_string())?);
        Ok(Self { stream, reader })
    }

    fn current_data(&mut self) -> Result<GpsdFix, String> {
        self.stream
            .write_all(b"?POLL;\n")
            .map_err(|error| error.to_string())?;
        self.stream.flush().map_err(|error| error.to_string())?;

        let mut line = String::new();
        loop {
            line.clear();
            let read = self
                .reader
                .read_line(&mut line)
                .map_err(|error| error.to_string())?;
            if read == 0 {
                return Err("gpsd closed the connection".to_owned());
            }
            let value: serde_json::Value = match serde_json::from_str(&line) {
                Ok(value) => value,
                Err(_) => continue,
            };
            if value.get("class").and_then(serde_json::Value::as_str) != Some("POLL") {
                continue;
            }
            let fix = value
                .get("tpv")
                .and_then(serde_json::Value::as_array)
                .and_then(|reports| {
                    reports
                        .iter()
                        .find(|fix| fix.get("lat").is_some() && fix.get("lon").is_some())
                })
                .cloned()
                .unwrap_or_default();
            let latitude = fix
                .get("lat")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or_default();
            let longitude = fix
                .get("lon")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or_default();
            let timestamp = fix
                .get("time")
                .and_then(serde_json::Value::as_str)
                .and_then(gps_time_to_epoch)
                .unwrap_or_else(|| {
                    web_time::SystemTime::now()
                        .duration_since(web_time::UNIX_EPOCH)
                        .map(|value| value.as_secs())
                        .unwrap_or_default()
                });
            let satellites = value
                .get("sky")
                .and_then(serde_json::Value::as_array)
                .and_then(|reports| reports.first())
                .and_then(|report| report.get("satellites"))
                .and_then(serde_json::Value::as_array);
            let satellites_visible = satellites
                .map(|satellites| satellites.len().min(u16::MAX as usize) as u16)
                .unwrap_or_default();
            let satellites_used = satellites
                .map(|satellites| {
                    satellites
                        .iter()
                        .filter(|satellite| {
                            satellite
                                .get("used")
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(false)
                        })
                        .count()
                        .min(u16::MAX as usize) as u16
                })
                .unwrap_or_default();
            return Ok(GpsdFix {
                latitude,
                longitude,
                altitude: fix.get("alt").and_then(serde_json::Value::as_f64),
                speed: fix.get("speed").and_then(serde_json::Value::as_f64),
                track: fix.get("track").and_then(serde_json::Value::as_f64),
                accuracy: fix
                    .get("epx")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(100.0)
                    .max(
                        fix.get("epy")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(100.0),
                    ),
                timestamp,
                satellites_visible,
                satellites_used,
            });
        }
    }
}

fn gps_time_to_epoch(time: &str) -> Option<u64> {
    DateTime::parse_from_rfc3339(time)
        .ok()
        .and_then(|dt| u64::try_from(dt.with_timezone(&Utc).timestamp()).ok())
}
