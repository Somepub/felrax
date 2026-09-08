use crate::platform::ui_profile::compact_ui;
use galileo::Map;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapSymbolSize {
    GpsMarker,
    PliMarker,
    PliLabel,
    PliLabelOutline,
    FeatureDot,
    FeatureMilSymbol,
    FeaturePhosphorIcon,
    FeatureStroke,
    DraftPointRadius,
    DraftPointOutline,
}

impl MapSymbolSize {
    pub fn points(self) -> f32 {
        if compact_ui() {
            match self {
                Self::GpsMarker => 24.0,
                Self::PliMarker => 24.0,
                Self::PliLabel => 24.0,
                Self::PliLabelOutline => 4.8,
                Self::FeatureDot => 0.5,
                Self::FeatureMilSymbol => 20.0,
                Self::FeaturePhosphorIcon => 36.0,
                Self::FeatureStroke => 2.0,
                Self::DraftPointRadius => 5.0,
                Self::DraftPointOutline => 2.0,
            }
        } else {
            match self {
                Self::GpsMarker => 10.0,
                Self::PliMarker => 10.0,
                Self::PliLabel => 12.0,
                Self::PliLabelOutline => 1.5,
                Self::FeatureDot => 8.0,
                Self::FeatureMilSymbol => 24.0,
                Self::FeaturePhosphorIcon => 36.0,
                Self::FeatureStroke => 2.0,
                Self::DraftPointRadius => 5.0,
                Self::DraftPointOutline => 2.0,
            }
        }
    }

    pub fn physical_pixels(self, map: &Map) -> f32 {
        self.points() * map.view().dpi_scale_factor().max(1.0)
    }

    pub fn raster_scale(self, map: &Map) -> f32 {
        match self {
            Self::FeatureMilSymbol => map.view().dpi_scale_factor().max(2.0),
            _ => map.view().dpi_scale_factor().max(1.0),
        }
    }
}
