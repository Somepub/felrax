use galileo::render::text::{RustybuzzRasterizer, text_service::TextService};
use std::sync::Arc;

pub fn init_text_service() {
    let rasterizer = RustybuzzRasterizer::default();
    let service = TextService::initialize(rasterizer);

    #[cfg(not(target_os = "android"))]
    {
        let font = include_bytes!("../../ui/assets/fonts/NotoSans-Regular.ttf");
        service.load_font(Arc::new(font.to_vec()));
    }

    #[cfg(target_os = "android")]
    {
        let font = include_bytes!("../../ui/assets/fonts/NotoSans-Regular.ttf");
        service.load_font(Arc::new(font.to_vec()));
    }
}
