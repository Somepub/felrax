use galileo::render::text::{RustybuzzRasterizer, text_service::TextService};
use resvg::usvg::fontdb::Database;
use std::sync::{Arc, OnceLock};

static FONTDB: OnceLock<Arc<Database>> = OnceLock::new();
const NOTO_SANS: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
#[cfg(not(target_os = "android"))]
const NOTO_SANS_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-Bold.ttf");

pub fn init_fonts() {
    let rasterizer = RustybuzzRasterizer::default();
    let service = TextService::initialize(rasterizer);
    service.load_font(Arc::new(NOTO_SANS.to_vec()));
    #[cfg(not(target_os = "android"))]
    service.load_font(Arc::new(NOTO_SANS_BOLD.to_vec()));

    let _ = usvg_fontdb();
}

pub fn usvg_fontdb() -> Arc<Database> {
    FONTDB
        .get_or_init(|| {
            let mut fontdb = Database::new();
            fontdb.load_font_data(NOTO_SANS.to_vec());
            #[cfg(not(target_os = "android"))]
            fontdb.load_font_data(NOTO_SANS_BOLD.to_vec());
            fontdb.load_system_fonts();
            Arc::new(fontdb)
        })
        .clone()
}
