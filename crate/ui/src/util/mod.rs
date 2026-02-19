use std::{
    sync::{Arc, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

use prost_types::Timestamp;

pub mod input;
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

pub fn usvg_fontdb() -> Arc<resvg::usvg::fontdb::Database> {
    static FONTDB: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    FONTDB
        .get_or_init(|| {
            let mut fontdb = resvg::usvg::fontdb::Database::new();

            let font = include_bytes!("../../assets/fonts/NotoSans-Regular.ttf");
            fontdb.load_font_data(font.to_vec());

            fontdb.load_system_fonts();

            Arc::new(fontdb)
        })
        .clone()
}
