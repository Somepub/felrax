use std::time::{SystemTime, UNIX_EPOCH};

use prost_types::Timestamp;

pub mod plugin;
pub mod polling;
pub mod tile_layer;

pub fn now_ts() -> Timestamp {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Timestamp {
        seconds: d.as_secs() as i64,
        nanos: 0,
    }
}
