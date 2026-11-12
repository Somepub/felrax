//! Network event handling for GPS providers.

use super::{GpsLocation, GpsOrigin, LocationProviderKind};
use std::time::Duration;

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
