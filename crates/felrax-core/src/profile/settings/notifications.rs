use crate::{
    map::{VehicleModelCategory, VehicleModelIdentity},
    milsymbol::MilSymbolBuilderState,
    notifications::NotificationKind,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PliSymbolStyle {
    #[default]
    Hexagon,
    Milsymbol,
    Dot,
    PhosphorIcon,
    VehicleModel,
}

impl PliSymbolStyle {
    pub const ALL: &'static [Self] = &[
        Self::Hexagon,
        Self::Milsymbol,
        Self::Dot,
        Self::PhosphorIcon,
        Self::VehicleModel,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hexagon => "Hexagon",
            Self::Milsymbol => "Milsymbol",
            Self::Dot => "Dot",
            Self::PhosphorIcon => "Icons",
            Self::VehicleModel => "Vehicles",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PliSymbolSettings {
    #[serde(default)]
    pub style: PliSymbolStyle,
    #[serde(default)]
    pub milsymbol_builder: MilSymbolBuilderState,
    #[serde(default = "default_pli_phosphor_icon")]
    pub phosphor_icon: String,
    #[serde(default = "default_pli_vehicle_model")]
    pub vehicle_model: String,
}

impl Default for PliSymbolSettings {
    fn default() -> Self {
        Self {
            style: PliSymbolStyle::default(),
            milsymbol_builder: MilSymbolBuilderState::default(),
            phosphor_icon: default_pli_phosphor_icon(),
            vehicle_model: default_pli_vehicle_model(),
        }
    }
}

fn default_pli_phosphor_icon() -> String {
    "map-pin".to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationSettings {
    #[serde(default = "default_notifications_enabled")]
    pub enabled: bool,
    #[serde(default = "super::default_true")]
    pub map_objects: bool,
    #[serde(default = "super::default_true")]
    pub chat: bool,
    #[serde(default = "super::default_true")]
    pub group_invites: bool,
    #[serde(default = "super::default_true")]
    pub group_changes: bool,
    #[serde(default = "super::default_true")]
    pub video_streams: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            enabled: default_notifications_enabled(),
            map_objects: true,
            chat: true,
            group_invites: true,
            group_changes: true,
            video_streams: true,
        }
    }
}

fn default_notifications_enabled() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        true
    }
}

impl NotificationSettings {
    pub fn allows(&self, kind: NotificationKind) -> bool {
        self.enabled
            && match kind {
                NotificationKind::MapObject => self.map_objects,
                NotificationKind::Chat => self.chat,
                NotificationKind::GroupInvite => self.group_invites,
                NotificationKind::GroupChange => self.group_changes,
                NotificationKind::VideoStream => self.video_streams,
            }
    }
}

fn default_pli_vehicle_model() -> String {
    VehicleModelIdentity {
        category: VehicleModelCategory::Aircraft,
        name: "A-10".to_owned(),
        course_degrees: None,
    }
    .icon_identifier()
}
