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

/// Standalone map text must contain more than whitespace or formatting controls.
pub fn has_map_text(value: &str) -> bool {
    value.chars().take(FEATURE_TEXT_MAX_CHARS).any(|ch| {
        !ch.is_whitespace()
            && !ch.is_control()
            && !matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    })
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
            fontdb.set_sans_serif_family("Noto Sans");
            Arc::new(fontdb)
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::{FEATURE_TEXT_MAX_CHARS, ellipsize, normalize_feature_text};
    use crate::felrax_message::{Feature, Text, feature::Geom};

    #[test]
    fn sans_serif_uses_the_bundled_font() {
        let draw = |family: &str| {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"><text x="4" y="24" font-family="{family}" font-weight="700" font-size="20">IN</text></svg>"#
            );
            crate::map::rasterize_symbol_svg(&svg, 64, 32, 1.0).unwrap()
        };
        let bundled = draw("Noto Sans");
        assert!(draw("Phosphor") != bundled);
        assert!(draw("sans-serif") == bundled);
    }

    #[test]
    fn map_text_requires_content_within_the_saved_length() {
        for blank in ["", " \t\n", "\u{a0}\u{200b}\u{feff}", "\u{200d}"] {
            assert!(!super::has_map_text(blank));
        }
        assert!(!super::has_map_text(&format!(
            "{}x",
            " ".repeat(FEATURE_TEXT_MAX_CHARS)
        )));
        assert!(super::has_map_text("  Õ  "));
        assert!(super::has_map_text("📍"));
    }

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
