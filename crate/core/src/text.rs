use galileo::render::text::{RustybuzzRasterizer, text_service::TextService};

pub fn init_text_service() {
    let rasterizer = RustybuzzRasterizer::default();
    let service = TextService::initialize(rasterizer);

    // Desktop
    #[cfg(not(target_os = "android"))]
    {
        service.load_fonts("assets/fonts");
    }

    // Android
    #[cfg(target_os = "android")]
    {
        use std::sync::Arc;

        let font = include_bytes!("../../ui/assets/fonts/NotoSans-Regular.ttf");
        service.load_font(Arc::new(font.to_vec()));
    }
}
