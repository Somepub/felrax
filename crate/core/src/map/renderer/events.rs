use crate::{felrax_message::Feature, gps::GpsLocation, map::pli::PliLocationUpdate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureSource {
    Local,
    Remote,
}

#[derive(Debug, Clone)]
pub enum RenderEvent {
    InitLayers,

    SelfLocation(GpsLocation),

    AddFeature {
        feature: Feature,
        source: FeatureSource,
    },

    RemoveFeature {
        uid: String,
    },

    PliLocation(PliLocationUpdate),

    SetPliUnread {
        uid: String,
        unread: bool,
    },

    TickPli,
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

    pub fn merge(&mut self, other: Self) {
        self.map_changed |= other.map_changed;
    }
}
