use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::gps::{
        GpsLocation, GpsOrigin, GpsSettings, LocationFixState, LocationProviderKind, LocationStatus,
    },
};
use chrono::{DateTime, Utc};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

pub struct LinuxGpsManager {
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
    endpoint: Arc<Mutex<String>>,
    location_api: Arc<Mutex<String>>,
    stop_tx: Mutex<Option<mpsc::Sender<()>>>,
    thread_handle: Mutex<Option<JoinHandle<()>>>,
}

impl LinuxGpsManager {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            dispatcher,
            settings: Arc::new(Mutex::new(GpsSettings::default())),
            endpoint: Arc::new(Mutex::new("127.0.0.1:2947".to_owned())),
            location_api: Arc::new(Mutex::new(String::new())),
            stop_tx: Mutex::new(None),
            thread_handle: Mutex::new(None),
        }
    }

    pub fn apply_settings(&self, enabled: bool, interval_ms: i64, source: i32) {
        let mut settings = self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let restart =
            settings.source != source || settings.interval_ms != interval_ms.max(100) as u64;
        settings.enabled = enabled;
        settings.interval_ms = interval_ms.max(100) as u64;
        settings.source = source;
        drop(settings);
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

    pub fn configure_endpoint(&self, address: &str, location_api: &str) {
        let address = address.trim();
        let mut changed = false;
        if !address.is_empty() {
            let mut endpoint = self
                .endpoint
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            changed = *endpoint != address;
            *endpoint = address.to_owned();
        }
        let mut api = self
            .location_api
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        changed |= *api != location_api.trim();
        *api = location_api.trim().to_owned();
        drop(api);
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
        let endpoint = self.endpoint.clone();
        let location_api = self.location_api.clone();

        *self
            .stop_tx
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(stop_tx);

        let handle = thread::spawn(move || {
            run_gpsd(dispatcher, settings, endpoint, location_api, stop_rx);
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
}

fn run_gpsd(
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
    endpoint: Arc<Mutex<String>>,
    location_api: Arc<Mutex<String>>,
    stop_rx: mpsc::Receiver<()>,
) {
    let address = endpoint
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let api_url = location_api
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let source = settings
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .source;
    if source == 2 {
        run_location_api(dispatcher, settings, api_url, stop_rx);
        return;
    }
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
            if !api_url.is_empty() {
                run_location_api(dispatcher.clone(), settings, api_url, stop_rx);
            } else {
                dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                    LocationProviderKind::LinuxGpsd,
                    LocationFixState::Unavailable,
                    false,
                )));
            }
            return;
        }
    };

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

        if !enabled {
            thread::sleep(Duration::from_millis(500));

            continue;
        }

        let data = match gps.current_data() {
            Ok(data) => data,
            Err(error) => {
                log::warn!("gpsd read error: {error}");
                if !api_url.is_empty() {
                    run_location_api(dispatcher.clone(), settings, api_url, stop_rx);
                }
                break;
            }
        };

        if data.latitude == 0.0 && data.longitude == 0.0 {
            thread::sleep(Duration::from_millis(interval_ms));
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
        };

        dispatcher.dispatch(DispatcherEvent::Gps(location));
        let mut status =
            LocationStatus::now(LocationProviderKind::LinuxGpsd, LocationFixState::Fix, true);
        status.satellites_visible = data.satellites_visible;
        status.satellites_used = data.satellites_used;
        dispatcher.dispatch(DispatcherEvent::LocationStatus(status));

        thread::sleep(Duration::from_millis(interval_ms));
    }
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::LinuxGpsd,
        LocationFixState::Disabled,
        false,
    )));
}

fn run_location_api(
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
    url: String,
    stop_rx: mpsc::Receiver<()>,
) {
    if url.is_empty() {
        log::warn!("Linux network location selected but no location API URL is configured");
        dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
            LocationProviderKind::LinuxLocationApi,
            LocationFixState::Unavailable,
            false,
        )));
        return;
    }
    log::info!("Using Linux location API fallback: {url}");
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::LinuxLocationApi,
        LocationFixState::Searching,
        true,
    )));
    loop {
        if stop_rx.try_recv().is_ok() {
            return;
        }
        let (enabled, interval_ms) = {
            let settings = settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (settings.enabled, settings.interval_ms)
        };
        if enabled {
            match fetch_location_api(&url) {
                Ok(location) => {
                    dispatcher.dispatch(DispatcherEvent::Gps(location));
                    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                        LocationProviderKind::LinuxLocationApi,
                        LocationFixState::Fix,
                        true,
                    )));
                }
                Err(error) => {
                    log::warn!("Linux location API request failed: {error}");
                    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                        LocationProviderKind::LinuxLocationApi,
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
        LocationProviderKind::LinuxLocationApi,
        LocationFixState::Disabled,
        false,
    )));
}

fn fetch_location_api(url: &str) -> Result<GpsLocation, String> {
    let url = url
        .strip_prefix("http://")
        .ok_or_else(|| "location API must use http://".to_owned())?;
    let (authority, path) = url.split_once('/').unwrap_or((url, ""));
    let mut stream = TcpStream::connect(authority).map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| error.to_string())?;
    write!(
        stream,
        "GET /{path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n"
    )
    .map_err(|error| error.to_string())?;
    let mut response = String::new();
    BufReader::new(stream)
        .read_to_string(&mut response)
        .map_err(|error| error.to_string())?;
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .unwrap_or(&response);
    let value: serde_json::Value = serde_json::from_str(body).map_err(|error| error.to_string())?;
    let latitude = value
        .get("latitude")
        .or_else(|| value.get("lat"))
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| "location API response has no latitude".to_owned())?;
    let longitude = value
        .get("longitude")
        .or_else(|| value.get("lon"))
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| "location API response has no longitude".to_owned())?;
    Ok(GpsLocation {
        latitude,
        longitude,
        accuracy: value
            .get("accuracy")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(10_000.0),
        altitude: value.get("altitude").and_then(serde_json::Value::as_f64),
        speed: value.get("speed").and_then(serde_json::Value::as_f64),
        heading_deg: value.get("heading").and_then(serde_json::Value::as_f64),
        timestamp: web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map(|value| value.as_secs())
            .unwrap_or_default(),
        origin: GpsOrigin::Device,
    })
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
