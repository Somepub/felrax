//! Protobuf timestamps and local time formatting.

use chrono::{DateTime, Local};
use prost_types::Timestamp;
use web_time::Duration;
use web_time::{SystemTime, UNIX_EPOCH};

pub fn format_device_last_report(unix_secs: u64) -> (String, Duration) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let elapsed = now.saturating_sub(unix_secs);
    format_elapsed_age(elapsed)
}

fn format_elapsed_age(elapsed: u64) -> (String, Duration) {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    const YEAR: u64 = 365 * DAY;

    if elapsed < MINUTE {
        let quantized = (elapsed / 5) * 5;
        let until_next = Duration::from_secs(5 - (elapsed % 5));
        (format!("{}s ago", quantized), until_next)
    } else if elapsed < HOUR {
        compact_age(elapsed, MINUTE, "m")
    } else if elapsed < DAY {
        compact_age(elapsed, HOUR, "h")
    } else if elapsed < YEAR {
        compact_age(elapsed, DAY, "d")
    } else {
        compact_age(elapsed, YEAR, "y")
    }
}

fn compact_age(elapsed: u64, unit_secs: u64, suffix: &str) -> (String, Duration) {
    let until_next = Duration::from_secs(unit_secs - (elapsed % unit_secs));
    (format!("{}{suffix} ago", elapsed / unit_secs), until_next)
}

pub fn format_msg_time(ts: u64) -> String {
    let h = (ts % 86400) / 3600;
    let m = (ts % 3600) / 60;
    format!("{:02}:{:02}", h, m)
}

pub fn format_timestamp_local(ts: u64) -> String {
    DateTime::from_timestamp(ts as i64, 0)
        .map(|value| {
            value
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| format!("Unix {ts}"))
}

pub fn format_timestamp_local_millis(ts_ms: u64) -> String {
    DateTime::from_timestamp_millis(ts_ms as i64)
        .map(|value| {
            value
                .with_timezone(&Local)
                .format("%H:%M:%S%.3f")
                .to_string()
        })
        .unwrap_or_else(|| format!("Unix {ts_ms}"))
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

#[cfg(test)]
mod age_tests {
    use super::format_elapsed_age;

    #[test]
    fn formats_elapsed_age_in_compact_human_units() {
        assert_eq!(format_elapsed_age(59).0, "55s ago");
        assert_eq!(format_elapsed_age(60).0, "1m ago");
        assert_eq!(format_elapsed_age(3_600).0, "1h ago");
        assert_eq!(format_elapsed_age(86_400).0, "1d ago");
        assert_eq!(format_elapsed_age(31_536_000).0, "1y ago");
    }
}
