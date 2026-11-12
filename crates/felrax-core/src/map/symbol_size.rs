//! Map symbol sizing for the map model.

use crate::ui_profile::{
    EMBEDDED_MAP_RENDER_SCALE, embedded_map_render_scale, map_render_target_scale,
};
use galileo::Map;

const MAP_SYMBOL_DISPLAY_SCALE: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapSymbolSize {
    GpsMarker,
    PliHexagon,
    PliDot,
    PliChatBadge,
    PliLabel,
    PliLabelOutline,
    FeatureDot,
    FeatureMilSymbol,
    FeaturePhosphorIcon,
    PliMilSymbol,
    FeatureStroke,
    DraftPointRadius,
    DraftPointOutline,
}

impl MapSymbolSize {
    pub const IMAGE_DISPLAY_SIZE_METERS: [u32; 4] = [250, 500, 1_000, 5_000];

    pub fn resolve_image_display_width_m(width_m: f64) -> f64 {
        let legacy_size = match width_m {
            10.0 => Some(Self::IMAGE_DISPLAY_SIZE_METERS[0] as f64),
            25.0 => Some(Self::IMAGE_DISPLAY_SIZE_METERS[1] as f64),
            50.0 => Some(Self::IMAGE_DISPLAY_SIZE_METERS[2] as f64),
            100.0 => Some(Self::IMAGE_DISPLAY_SIZE_METERS[3] as f64),
            _ => None,
        };
        if let Some(size) = legacy_size {
            return size;
        }
        if width_m.is_finite() && width_m > 0.0 {
            width_m.clamp(1.0, 100_000.0)
        } else {
            Self::IMAGE_DISPLAY_SIZE_METERS[1] as f64
        }
    }

    pub fn points(self) -> f32 {
        match self {
            Self::GpsMarker => 12.0,
            Self::PliHexagon => 10.0,
            Self::PliDot => 6.0,
            Self::PliChatBadge => 25.0,
            Self::PliLabel => 12.0,
            Self::PliLabelOutline => 1.5,
            Self::FeatureDot => Self::PliDot.points() * 2.0,
            Self::FeatureMilSymbol => 22.0,
            Self::FeaturePhosphorIcon => 36.0,
            Self::PliMilSymbol => 20.0,
            Self::FeatureStroke => 2.0,
            Self::DraftPointRadius => 5.0,
            Self::DraftPointOutline => 2.0,
        }
    }

    pub fn physical_pixels(self, map: &Map) -> f32 {
        self.points() * map.view().dpi_scale_factor()
    }

    pub fn display_points(self) -> f32 {
        self.points() * self.display_scale() * self.platform_scale()
    }

    pub fn render_points(self) -> f32 {
        let render_scale = match self {
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            Self::GpsMarker => EMBEDDED_MAP_RENDER_SCALE,
            #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
            Self::GpsMarker => embedded_map_render_scale(),
            Self::FeatureStroke | Self::DraftPointRadius | Self::DraftPointOutline => {
                embedded_map_render_scale()
            }
            _ => map_render_target_scale(),
        };
        self.display_points() * render_scale
    }

    pub fn render_points_at_points(points: f32) -> f32 {
        Self::display_points_at_points(points) * map_render_target_scale()
    }

    pub fn display_points_at_points(points: f32) -> f32 {
        points * MAP_SYMBOL_DISPLAY_SCALE
    }

    pub fn render_pixels(self, map: &Map) -> f32 {
        self.render_points() * map.view().dpi_scale_factor()
    }

    pub fn render_pixels_at_points(points: f32, map: &Map) -> f32 {
        Self::render_points_at_points(points) * map.view().dpi_scale_factor()
    }

    pub fn phosphor_icon_points(size_points: u32) -> f32 {
        Self::resolve_phosphor_icon_size_points(size_points) as f32
    }

    pub fn resolve_phosphor_icon_size_points(size_points: u32) -> u32 {
        if size_points == 0 {
            Self::FeaturePhosphorIcon.points() as u32
        } else {
            size_points.clamp(1, 256)
        }
    }

    pub fn raster_scale(self, map: &Map) -> f32 {
        match self {
            Self::FeatureMilSymbol => map.view().dpi_scale_factor().max(2.0),
            _ => map.view().dpi_scale_factor().max(1.0),
        }
    }

    fn platform_scale(self) -> f32 {
        #[cfg(target_os = "android")]
        if self == Self::GpsMarker {
            return EMBEDDED_MAP_RENDER_SCALE;
        }

        1.0
    }

    fn display_scale(self) -> f32 {
        match self {
            Self::PliHexagon
            | Self::PliDot
            | Self::PliChatBadge
            | Self::PliLabel
            | Self::PliLabelOutline
            | Self::FeatureMilSymbol
            | Self::FeaturePhosphorIcon
            | Self::PliMilSymbol => MAP_SYMBOL_DISPLAY_SCALE,
            _ => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MapSymbolSize;

    #[test]
    fn feature_dot_diameter_matches_pli_dot_diameter() {
        assert_eq!(
            MapSymbolSize::FeatureDot.points(),
            MapSymbolSize::PliDot.points() * 2.0
        );
    }

    #[test]
    fn phosphor_icon_size_defaults_for_older_features() {
        assert_eq!(MapSymbolSize::phosphor_icon_points(0), 36.0);
    }

    #[test]
    fn phosphor_icon_size_uses_saved_points() {
        assert_eq!(MapSymbolSize::phosphor_icon_points(64), 64.0);
    }

    #[test]
    fn phosphor_icon_size_round_trips_in_feature_data() {
        use prost::Message;

        let icon = crate::felrax_message::PhosphorIcon {
            name: "map-pin".to_owned(),
            label: String::new(),
            label_rgba: None,
            label_size: 0,
            size_points: 64,
        };
        let decoded =
            crate::felrax_message::PhosphorIcon::decode(icon.encode_to_vec().as_slice()).unwrap();

        assert_eq!(decoded.size_points, 64);
    }

    #[test]
    fn older_phosphor_icon_data_uses_default_size() {
        use prost::Message;

        let icon = crate::felrax_message::PhosphorIcon::decode(&[][..]).unwrap();

        assert_eq!(MapSymbolSize::phosphor_icon_points(icon.size_points), 36.0);
    }

    #[test]
    fn map_symbols_match_across_render_target_scales() {
        let target_scale = crate::ui_profile::map_render_target_scale();
        let logical_render_size = |size: f32| size / target_scale;

        assert!(
            (logical_render_size(MapSymbolSize::FeatureMilSymbol.render_points()) - 22.0).abs()
                < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::PliHexagon.render_points()) - 10.0).abs() < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::render_points_at_points(48.0)) - 48.0).abs()
                < 0.001
        );
        assert!((logical_render_size(MapSymbolSize::PliDot.render_points()) - 6.0).abs() < 0.001);
        assert!(
            (logical_render_size(MapSymbolSize::PliChatBadge.render_points()) - 25.0).abs() < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::PliLabel.render_points()) - 12.0).abs() < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::PliMilSymbol.render_points()) - 20.0).abs() < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::FeaturePhosphorIcon.render_points()) - 36.0).abs()
                < 0.001
        );
    }
}
