use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

pub fn format_msg_time(ts: Instant) -> String {
    let elapsed = ts.elapsed().as_secs();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let msg_secs = now.saturating_sub(elapsed);
    let h = (msg_secs % 86400) / 3600;
    let m = (msg_secs % 3600) / 60;
    format!("{:02}:{:02}", h, m)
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
