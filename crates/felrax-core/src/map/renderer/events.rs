use crate::{
    felrax_message::Feature, map::pli::PliLocationUpdate, platform::gps::GpsLocation,
    profile::PliSymbolSettings,
};
use galileo_types::cartesian::Point2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureSource {
    Local,
    Remote,
}

#[derive(Debug, Clone)]
pub enum RenderEvent {
    InitLayers,
    RefreshDisplayScale,
    SelfLocation(GpsLocation),
    PliLocation(PliLocationUpdate),
    AddFeature {
        feature: Feature,
        source: FeatureSource,
    },
    RemoveFeature {
        uid: String,
    },
    RemovePli {
        uid: String,
    },
    SetPliUnread {
        uid: String,
        unread: bool,
    },
    TickPli,
    SetPliSymbol(PliSymbolSettings),
    SetDraftPoints {
        points: Vec<Point2>,
        draft_graphic_sidc: Option<String>,
        draft_graphic_label: Option<String>,
        draft_graphic_stroke: Option<String>,
        draft_graphic_fill: Option<String>,
        draft_graphic_stroke_width: Option<f32>,
    },
    ClearDraftPoints,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RenderResult {
    pub map_changed: bool,
}

impl RenderResult {
    pub fn unchanged() -> Self {
        Self { map_changed: false }
    }

    pub fn map_changed() -> Self {
        Self { map_changed: true }
    }
}
