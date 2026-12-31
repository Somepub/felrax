//! Map symbol sizing for the map model.

use crate::ui_profile::map_render_target_scale;
use galileo::Map;

const MAP_SYMBOL_DISPLAY_SCALE: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MarkerSizes {
    pub global: i32,
    pub military: i32,
    pub tactical: i32,
    pub tasks: i32,
    pub dots: i32,
    pub icons: i32,
    pub vehicles: i32,
    pub photos: i32,
    pub team: i32,
    pub own: i32,
}

impl Default for MarkerSizes {
    fn default() -> Self {
        Self {
            global: Self::BASE,
            military: Self::BASE,
            tactical: Self::BASE,
            tasks: Self::BASE,
            dots: Self::BASE,
            icons: Self::BASE,
            vehicles: Self::BASE,
            photos: Self::BASE,
            team: Self::BASE,
            own: Self::BASE,
        }
    }
}

impl MarkerSizes {
    pub const BASE: i32 = 150;
    pub const RANGE: std::ops::RangeInclusive<i32> = 100..=250;

    pub fn scale(&self, category: i32) -> f32 {
        let factor = |percent: i32| {
            percent.clamp(*Self::RANGE.start(), *Self::RANGE.end()) as f32 / Self::BASE as f32
        };
        factor(self.global) * factor(category)
    }

    pub fn symbol_scale(&self, sidc: &str) -> f32 {
        self.scale(if sidc.get(4..6) == Some("25") {
            self.tactical
        } else {
            self.military
        })
    }

    pub fn icon_scale(&self, name: &str) -> f32 {
        self.scale(if super::VehicleModelIdentity::is_icon_identifier(name) {
            self.vehicles
        } else {
            self.icons
        })
    }
}

#[cfg(target_os = "android")]
const MAP_SYMBOL_PLATFORM_SCALE: f32 = 0.8;

#[cfg(not(target_os = "android"))]
const MAP_SYMBOL_PLATFORM_SCALE: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapSymbolSize {
    GpsMarker,
    PliHexagon,
    PliDot,
    PliMilSymbol,
    PliPhosphorIcon,
    PliVehicleModel,
    PliChatBadge,
    PliLabel,
    PliLabelOutline,
    PliSymbolOutline,
    PliSymbolHalfSize,
    PliMilSymbolArrowStartScale,
    PliHitTolerance,
    PliHexagonOutline,
    PliCourseArrowLength,
    PliCourseArrowShaftHalfWidth,
    PliCourseArrowHeadHalfWidth,
    PliCourseArrowHeadLength,
    PliCourseArrowOutline,
    PliCourseArrowOverlap,
    PliLabelGap,
    PliLabelGapMax,
    PliLabelGapScale,
    PliLabelRasterScale,
    PliLabelRasterPadding,
    PliLabelRasterHeight,
    PliLabelWidthPadding,
    PliLabelHeightScale,
    PliLabelHitPadding,
    PliChatBadgeMin,
    PliChatBadgeMax,
    PliChatBadgeScale,
    PliChatBadgeVisibleScale,
    FeatureDot,
    FeatureTextAnchor,
    FeatureMilSymbol,
    FeaturePhosphorIcon,
    FeatureVehicleModel,
    FeatureImageIcon,
    FeatureMarkerOutline,
    FeatureStroke,
    FeatureMilGraphicStroke,
    FeatureTacticalGraphicStroke,
    FeatureMilGraphicLabel,
    FeatureMilGraphicLabelOutline,
    FeatureMilSymbolCursorScale,
    FeatureTextPreviewScale,
    FeatureLabelTiny,
    FeatureLabelSmall,
    FeatureLabelMedium,
    FeatureLabelLarge,
    FeatureLabelExtraLarge,
    FeatureLabelHuge,
    FeatureIconSelectionScale,
    FeatureIconHitPadding,
    FeatureLabelOffsetScale,
    SelfMarkerOutline,
    SelfMarkerHaloScale,
    SelfMarkerHaloMin,
    SelfMarkerHaloMax,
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
            Self::PliMilSymbol => 20.0,
            Self::PliPhosphorIcon => 36.0,
            Self::PliVehicleModel => 54.0,
            Self::PliChatBadge => 25.0,
            Self::PliLabel => 12.0,
            Self::PliLabelOutline => 1.5,
            Self::PliSymbolOutline => 2.5,
            Self::PliSymbolHalfSize => 0.5,
            Self::PliMilSymbolArrowStartScale => 0.58,
            Self::PliHitTolerance => 3.0,
            Self::PliHexagonOutline => 3.0,
            Self::PliCourseArrowLength => 10.0,
            Self::PliCourseArrowShaftHalfWidth => 0.8,
            Self::PliCourseArrowHeadHalfWidth => 2.6,
            Self::PliCourseArrowHeadLength => 3.5,
            Self::PliCourseArrowOutline => 1.25,
            Self::PliCourseArrowOverlap => 0.5,
            Self::PliLabelGap => 3.0,
            Self::PliLabelGapMax => 8.0,
            Self::PliLabelGapScale => 0.22,
            Self::PliLabelRasterScale => 3.0,
            Self::PliLabelRasterPadding => 3.0,
            Self::PliLabelRasterHeight => 1.8,
            Self::PliLabelWidthPadding => 12.0,
            Self::PliLabelHeightScale => 1.5,
            Self::PliLabelHitPadding => 1.0,
            Self::PliChatBadgeMin => 18.0,
            Self::PliChatBadgeMax => 32.0,
            Self::PliChatBadgeScale => 1.16,
            #[cfg(target_os = "android")]
            Self::PliChatBadgeVisibleScale => 1.5,
            #[cfg(not(target_os = "android"))]
            Self::PliChatBadgeVisibleScale => 1.0,
            Self::FeatureDot => 12.0,
            Self::FeatureTextAnchor => 22.0,
            #[cfg(target_os = "android")]
            Self::FeatureMilSymbol => 26.0,
            #[cfg(not(target_os = "android"))]
            Self::FeatureMilSymbol => 24.0,
            Self::FeaturePhosphorIcon => 36.0,
            Self::FeatureVehicleModel => 48.0,
            Self::FeatureImageIcon => 36.0,
            Self::FeatureMarkerOutline => 1.5,
            Self::FeatureStroke => 2.0,
            Self::FeatureMilGraphicStroke => 4.0,
            Self::FeatureTacticalGraphicStroke => 2.0,
            Self::FeatureMilGraphicLabel => 16.0,
            Self::FeatureMilGraphicLabelOutline => 4.0,
            Self::FeatureMilSymbolCursorScale => 1.5,
            Self::FeatureTextPreviewScale => 0.75,
            Self::FeatureLabelTiny => 12.0,
            Self::FeatureLabelSmall => 14.0,
            Self::FeatureLabelMedium => 18.0,
            Self::FeatureLabelLarge => 24.0,
            Self::FeatureLabelExtraLarge => 26.0,
            Self::FeatureLabelHuge => 32.0,
            Self::FeatureIconSelectionScale => 1.15,
            Self::FeatureIconHitPadding => 6.0,
            Self::FeatureLabelOffsetScale => 0.52,
            Self::SelfMarkerOutline => 0.25,
            Self::SelfMarkerHaloScale => 0.5,
            Self::SelfMarkerHaloMin => 0.6,
            Self::SelfMarkerHaloMax => 2.0,
            Self::DraftPointRadius => 5.0,
            Self::DraftPointOutline => 2.0,
        }
    }

    pub fn physical_pixels(self, map: &Map) -> f32 {
        self.display_points() * map.view().dpi_scale_factor()
    }

    pub fn display_points(self) -> f32 {
        self.points() * self.display_scale() * MAP_SYMBOL_PLATFORM_SCALE
    }

    pub fn render_points(self) -> f32 {
        self.display_points() * map_render_target_scale()
    }

    pub fn render_points_at_points(points: f32) -> f32 {
        Self::display_points_at_points(points) * map_render_target_scale()
    }

    pub fn display_points_at_points(points: f32) -> f32 {
        points * MAP_SYMBOL_DISPLAY_SCALE * MAP_SYMBOL_PLATFORM_SCALE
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

    fn display_scale(self) -> f32 {
        match self {
            Self::PliHexagon
            | Self::PliDot
            | Self::PliMilSymbol
            | Self::PliPhosphorIcon
            | Self::PliVehicleModel
            | Self::PliChatBadge
            | Self::PliLabel
            | Self::PliLabelOutline
            | Self::FeatureMilSymbol
            | Self::FeaturePhosphorIcon
            | Self::FeatureVehicleModel
            | Self::FeatureImageIcon => MAP_SYMBOL_DISPLAY_SCALE,
            _ => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAP_SYMBOL_PLATFORM_SCALE, MapSymbolSize};
    use crate::felrax_message::PhosphorIcon;
    use crate::ui_profile::map_render_target_scale;

    #[test]
    fn marker_sizes_preserve_defaults_and_compose_per_type() {
        use super::MarkerSizes;
        let mut sizes: MarkerSizes = serde_json::from_str("{}").unwrap();
        let infantry = "140310000012110000000000000000";
        let point = "140325000025010000000000000000";
        assert_eq!(sizes.symbol_scale(infantry), 1.0);
        assert_eq!(sizes.symbol_scale(point), 1.0);
        sizes.global = 225;
        sizes.tactical = 200;
        assert_eq!(sizes.symbol_scale(infantry), 1.5);
        assert_eq!(sizes.symbol_scale(point), 2.0);
        assert_eq!(sizes.icon_scale("map-pin"), 1.5);
        assert_eq!(sizes.scale(-1), 1.0);
        assert_eq!(sizes.scale(999), 2.5);
    }

    #[test]
    fn feature_dot_diameter_matches_pli_dot_diameter() {
        assert_eq!(
            MapSymbolSize::FeatureDot.points(),
            MapSymbolSize::PliDot.points() * 2.0
        );
    }

    #[test]
    fn phosphor_icon_size_defaults_for_older_features() {
        assert_eq!(
            MapSymbolSize::phosphor_icon_points(0),
            MapSymbolSize::FeaturePhosphorIcon.points()
        );
    }

    #[test]
    fn phosphor_icon_size_uses_saved_points() {
        assert_eq!(MapSymbolSize::phosphor_icon_points(64), 64.0);
    }

    #[test]
    fn phosphor_icon_size_round_trips_in_feature_data() {
        use prost::Message;

        let icon = PhosphorIcon {
            name: "map-pin".to_owned(),
            label: String::new(),
            label_rgba: None,
            label_size: 0,
            size_points: 64,
        };
        let decoded = PhosphorIcon::decode(icon.encode_to_vec().as_slice()).unwrap();

        assert_eq!(decoded.size_points, 64);
    }

    #[test]
    fn older_phosphor_icon_data_uses_default_size() {
        use prost::Message;

        let icon = PhosphorIcon::decode(&[][..]).unwrap();

        assert_eq!(
            MapSymbolSize::phosphor_icon_points(icon.size_points),
            MapSymbolSize::FeaturePhosphorIcon.points()
        );
    }

    #[test]
    fn map_symbols_match_across_render_target_scales() {
        let target_scale = map_render_target_scale();
        let expected_scale = MAP_SYMBOL_PLATFORM_SCALE;
        let logical_render_size = |size: f32| size / target_scale;

        assert!(
            (logical_render_size(MapSymbolSize::FeatureMilSymbol.render_points())
                - MapSymbolSize::FeatureMilSymbol.points() * expected_scale)
                .abs()
                < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::PliHexagon.render_points())
                - 10.0 * expected_scale)
                .abs()
                < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::render_points_at_points(48.0))
                - 48.0 * expected_scale)
                .abs()
                < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::PliDot.render_points()) - 6.0 * expected_scale)
                .abs()
                < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::PliChatBadge.render_points())
                - 25.0 * expected_scale)
                .abs()
                < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::PliLabel.render_points()) - 12.0 * expected_scale)
                .abs()
                < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::PliMilSymbol.render_points())
                - 20.0 * expected_scale)
                .abs()
                < 0.001
        );
        assert!(
            (logical_render_size(MapSymbolSize::FeaturePhosphorIcon.render_points())
                - 36.0 * expected_scale)
                < 0.001
        );
    }
}
