use std::time::Duration;
use web_time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use prost_types::Timestamp;

pub fn format_device_last_report(unix_secs: u64) -> (String, Duration) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let elapsed = now.saturating_sub(unix_secs);
    if elapsed < 60 {
        let quantized = (elapsed / 5) * 5;
        let until_next = Duration::from_secs(5 - (elapsed % 5));
        (format!("{}s ago", quantized), until_next)
    } else {
        let until_next = Duration::from_secs(60 - (elapsed % 60));
        (format!("{}m ago", elapsed / 60), until_next)
    }
}

pub fn format_msg_time(ts: u64) -> String {
    let h = (ts % 86400) / 3600;
    let m = (ts % 3600) / 60;
    format!("{:02}:{:02}", h, m)
}

pub fn format_timestamp_utc(ts: u64) -> String {
    DateTime::<Utc>::from_timestamp(ts as i64, 0)
        .map(|value| value.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| format!("Unix {ts}"))
}

pub fn now_ts() -> Timestamp {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Timestamp {
        seconds: d.as_secs() as i64,
        nanos: 0,
    }
}
