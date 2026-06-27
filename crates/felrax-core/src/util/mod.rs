use std::sync::{Arc, OnceLock};

pub mod bbox;
#[cfg(target_os = "android")]
pub mod jni;
#[cfg(target_os = "android")]
pub mod orientation;
//pub mod polling;
pub mod time;
#[cfg(target_os = "android")]
pub mod window;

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
