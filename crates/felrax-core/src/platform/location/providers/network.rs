//! Network event handling for GPS providers.

use super::{GpsLocation, GpsOrigin, LocationFixState, LocationProviderKind, LocationStatus};
use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::location::{
        LocationEndpoints, LocationProvider, LocationProviderWorker, LocationSettings,
    },
};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

pub(crate) struct NetworkLocationProvider {
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<LocationSettings>>,
    url: Arc<Mutex<String>>,
    worker: LocationProviderWorker,
}

impl NetworkLocationProvider {
    pub(crate) fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            dispatcher,
            settings: Arc::new(Mutex::new(LocationSettings::default())),
            url: Arc::new(Mutex::new(String::new())),
            worker: LocationProviderWorker::new(),
        }
    }

    fn restart_if_running(&self) {
        if self.worker.is_running() {
            let _ = self.worker.stop();
            let _ = self.start_updates();
        }
    }
}

impl LocationProvider for NetworkLocationProvider {
    fn configure_endpoints(&self, endpoints: &LocationEndpoints) {
        let url = endpoints.location_api_url.trim().to_owned();
        let changed = {
            let mut configured = self
                .url
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *configured == url {
                false
            } else {
                *configured = url;
                true
            }
        };
        if changed {
            self.restart_if_running();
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
        if changed {
            self.restart_if_running();
        }
    }

    fn start_updates(&self) -> Result<(), String> {
        let dispatcher = self.dispatcher.clone();
        let settings = self.settings.clone();
        let url = self
            .url
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        self.worker
            .start("felrax-network-location", move |stop_rx| {
                run_network_location(dispatcher, settings, url, stop_rx);
            })
    }

    fn stop_updates(&self) -> Result<(), String> {
        self.worker.stop()
    }
}

fn run_network_location(
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<LocationSettings>>,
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
        if matches!(
            stop_rx.try_recv(),
            Ok(()) | Err(mpsc::TryRecvError::Disconnected)
        ) {
            break;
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
        match stop_rx.recv_timeout(Duration::from_millis(interval_ms)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::NetworkLocation,
        LocationFixState::Disabled,
        false,
    )));
}

pub fn fetch_location_api(url: &str) -> Result<GpsLocation, String> {
    let request_url = url.replace("{query}", "");
    let parsed = reqwest::Url::parse(&request_url)
        .map_err(|error| format!("invalid location API URL: {error}"))?;
    let http_ip_api = parsed.scheme() == "http" && parsed.host_str() == Some("ip-api.com");
    if parsed.scheme() != "https" && !http_ip_api {
        return Err("location API must use https://, except for http://ip-api.com".to_owned());
    }

    let response = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let url = attempt.url();
            if url.scheme() == "https"
                || (url.scheme() == "http" && url.host_str() == Some("ip-api.com"))
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .user_agent("Felrax location client")
        .build()
        .map_err(|error| error.to_string())?
        .get(request_url)
        .send()
        .map_err(|error| error.to_string())?
        .error_for_status()
        .map_err(|error| error.to_string())?;
    let value: serde_json::Value = response.json().map_err(|error| error.to_string())?;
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
        provider: LocationProviderKind::NetworkLocation,
        elapsed_realtime_ns: None,
    })
}
