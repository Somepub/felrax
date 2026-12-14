//! Text input and formatting for Felrax core.

use crate::felrax_message::{Feature, feature::Geom};
use galileo::render::text::{RustybuzzRasterizer, text_service::TextService};
use resvg::usvg::fontdb::Database;
use std::sync::{Arc, OnceLock};

static FONTDB: OnceLock<Arc<Database>> = OnceLock::new();
static TEXT_SERVICE: OnceLock<()> = OnceLock::new();
const NOTO_SANS: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
const NOTO_SANS_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-Bold.ttf");
const PHOSPHOR: &[u8] = include_bytes!("../assets/fonts/Phosphor.ttf");
pub const FEATURE_TEXT_MAX_CHARS: usize = 64;
pub const MAP_TEXT_DISPLAY_MAX_CHARS: usize = 32;

pub fn truncate_chars(value: &mut String, max_chars: usize) -> bool {
    let Some(byte_index) = value
        .char_indices()
        .nth(max_chars)
        .map(|(byte_index, _)| byte_index)
    else {
        return false;
    };
    value.truncate(byte_index);
    true
}

pub fn ellipsize(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }

    let mut display = value
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect::<String>();
    display.push('…');
    display
}

pub fn normalize_feature_text(feature: &mut Feature) -> bool {
    match feature.geom.as_mut() {
        Some(Geom::Text(text)) => truncate_chars(&mut text.value, FEATURE_TEXT_MAX_CHARS),
        Some(Geom::PhosphorIcon(icon)) => truncate_chars(&mut icon.label, FEATURE_TEXT_MAX_CHARS),
        Some(Geom::Image(image)) => truncate_chars(&mut image.title, FEATURE_TEXT_MAX_CHARS),
        _ => false,
    }
}

pub fn init_fonts() {
    TEXT_SERVICE.get_or_init(|| {
        let rasterizer = RustybuzzRasterizer::default();
        let service = TextService::initialize(rasterizer);
        service.load_font(Arc::new(NOTO_SANS.to_vec()));
        service.load_font(Arc::new(NOTO_SANS_BOLD.to_vec()));
        service.load_font(Arc::new(PHOSPHOR.to_vec()));

        let _ = usvg_fontdb();
    });
}

pub fn usvg_fontdb() -> Arc<Database> {
    FONTDB
        .get_or_init(|| {
            let mut fontdb = Database::new();
            fontdb.load_font_data(NOTO_SANS.to_vec());
            fontdb.load_font_data(NOTO_SANS_BOLD.to_vec());
            fontdb.load_font_data(PHOSPHOR.to_vec());
            #[cfg(not(target_os = "android"))]
            fontdb.load_system_fonts();
            Arc::new(fontdb)
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::{FEATURE_TEXT_MAX_CHARS, ellipsize, normalize_feature_text};
    use crate::felrax_message::{Feature, Text, feature::Geom};

    #[test]
    fn feature_text_limit_counts_characters_not_bytes() {
        let mut feature = Feature {
            geom: Some(Geom::Text(Text {
                value: "😀".repeat(FEATURE_TEXT_MAX_CHARS + 1),
                size: 0,
            })),
            ..Default::default()
        };

        assert!(normalize_feature_text(&mut feature));
        let Some(Geom::Text(text)) = feature.geom else {
            panic!("text geometry expected");
        };
        assert_eq!(text.value.chars().count(), FEATURE_TEXT_MAX_CHARS);
    }

    #[test]
    fn map_text_is_ellipsized_without_changing_short_text() {
        assert_eq!(ellipsize("short", 8), "short");
        assert_eq!(ellipsize("abcdefgh", 5), "abcd…");
    }
}
