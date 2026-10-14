use crate::ui_profile::{compact_ui, embedded_map_render_scale};
use galileo::Map;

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
    pub fn points(self) -> f32 {
        if compact_ui() {
            match self {
                Self::GpsMarker => 8.0,
                Self::PliHexagon => 8.0,
                Self::PliDot => 6.0,
                Self::PliChatBadge => 28.0,
                Self::PliLabel => 10.0,
                Self::PliLabelOutline => 1.5,
                Self::FeatureDot => 0.5,
                Self::FeatureMilSymbol => 18.0,
                Self::PliMilSymbol => 18.0,
                Self::FeaturePhosphorIcon => 36.0,
                Self::FeatureStroke => 2.0,
                Self::DraftPointRadius => 5.0,
                Self::DraftPointOutline => 2.0,
            }
        } else {
            match self {
                Self::GpsMarker => 10.0,
                Self::PliHexagon => 10.0,
                Self::PliDot => 6.0,
                Self::PliChatBadge => 25.0,
                Self::PliLabel => 12.0,
                Self::PliLabelOutline => 1.5,
                Self::FeatureDot => 8.0,
                Self::FeatureMilSymbol => 22.0,
                Self::PliMilSymbol => 22.0,
                Self::FeaturePhosphorIcon => 36.0,
                Self::FeatureStroke => 2.0,
                Self::DraftPointRadius => 5.0,
                Self::DraftPointOutline => 2.0,
            }
        }
    }

    pub fn physical_pixels(self, map: &Map) -> f32 {
        let badge_scale = if self == Self::PliChatBadge {
            #[cfg(target_os = "android")]
            {
                1.0
            }
            #[cfg(not(target_os = "android"))]
            {
                2.0
            }
        } else {
            1.0
        };
        self.points()
            * badge_scale
            * map.view().dpi_scale_factor().max(1.0)
            * embedded_map_render_scale()
    }

    pub fn raster_scale(self, map: &Map) -> f32 {
        match self {
            Self::FeatureMilSymbol => map.view().dpi_scale_factor().max(2.0),
            _ => map.view().dpi_scale_factor().max(1.0),
        }
    }
}
