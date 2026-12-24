//! Runtime diagnostics for Felrax core.

use crate::felrax_message::{Feature, feature::Geom};

pub fn short_id(value: &str) -> String {
    const PREFIX: usize = 8;
    const SUFFIX: usize = 4;

    let length = value.chars().count();
    if length <= PREFIX + SUFFIX + 1 {
        return value.to_owned();
    }

    let prefix = value.chars().take(PREFIX).collect::<String>();
    let suffix = value
        .chars()
        .rev()
        .take(SUFFIX)
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    format!("{prefix}…{suffix}")
}

pub fn short_binary_id(value: &[u8]) -> String {
    const EDGE_BYTES: usize = 4;

    if value.is_empty() {
        return "none".to_owned();
    }

    if value.len() <= EDGE_BYTES * 2 {
        return value.iter().map(|byte| format!("{byte:02x}")).collect();
    }

    let prefix = value[..EDGE_BYTES]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let suffix = value[value.len() - EDGE_BYTES..]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{prefix}…{suffix}")
}

pub fn feature_kind(feature: &Feature) -> &'static str {
    match feature.geom.as_ref() {
        Some(Geom::Dot(_)) => "marker",
        Some(Geom::Milsymbol(_)) => "milsymbol",
        Some(Geom::PhosphorIcon(_)) => "phosphor_icon",
        Some(Geom::Image(_)) => "image",
        Some(Geom::Milgraphic(_)) => "milgraphic",
        Some(Geom::Rectangle(_)) => "rectangle",
        Some(Geom::Circle(_)) => "circle",
        Some(Geom::Drawing(_)) => "drawing",
        Some(Geom::Text(_)) => "text",
        None => "feature",
    }
}

#[cfg(test)]
mod tests {
    use super::{short_binary_id, short_id};
    #[test]
    fn ids_are_compact_and_not_debug_byte_arrays() {
        assert_eq!(short_id("short"), "short");
        assert_eq!(short_id("1234567890abcdef"), "12345678…cdef");
        assert_eq!(
            short_binary_id(&[0x12, 0x34, 0x56, 0x78, 0xaa, 0xbb, 0xcc, 0xdd, 0xee]),
            "12345678…bbccddee"
        );
    }
}
