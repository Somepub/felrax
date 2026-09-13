mod content;
mod details;

use content::*;
use details::*;

use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentDisplay,
        ComponentIcons, ComponentLayout, PanelShell, SectionHeader, UiIcon, UiTheme, tokens::*,
    },
    format::{format_sidc, short_object_id},
    state::{Panel, UiStateHandle},
};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{
    Align2, Color32, FontFamily, FontId, Frame, Id, Label, Margin, RichText, Sense, Stroke, Ui,
    Vec2, vec2,
};
use felrax_core::group::GroupId;
use felrax_core::{
    felrax_message::{Rgba, Style, feature::Geom},
    group::UNSET,
    map::{MapObjectInfo, MapObjectInfoStore, MapObjectPayload},
    time::{format_device_last_report, format_timestamp_local},
};

pub struct ObjectInfoPanel {
    menu_state: UiStateHandle,
    active_uid: Option<String>,
}

impl ObjectInfoPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            menu_state,
            active_uid: None,
        }
    }

    pub fn open(&mut self, uid: String) {
        self.active_uid = Some(uid);
        self.menu_state.write().open_panel(Panel::ObjectInfo);
    }

    pub fn close(&mut self) {
        self.active_uid = None;
        self.menu_state.write().close_panel(Panel::ObjectInfo);
    }

    pub fn active_uid(&self) -> Option<&str> {
        self.menu_state
            .read()
            .is_open(Panel::ObjectInfo)
            .then(|| self.active_uid.as_deref())
            .flatten()
    }

    pub fn show(&mut self, ui: &mut Ui, runtime: &UiRuntime) {
        if !self.menu_state.read().is_open(Panel::ObjectInfo) {
            return;
        }

        let Some(uid) = self.active_uid.clone() else {
            self.menu_state.write().close_panel(Panel::ObjectInfo);
            return;
        };

        let (group_names, own_uid, own_callsign, coordinate_format) = {
            let profile = runtime.profile();
            let profile = profile.read();
            (
                profile
                    .groups
                    .entries
                    .values()
                    .map(|group| (group.id, group.name.clone()))
                    .collect::<Vec<_>>(),
                profile.identity.uid.clone(),
                profile.identity.callsign.clone(),
                profile.settings.coordinate_format,
            )
        };
        let (info, sender_callsign) = {
            let state = runtime.map_state();
            let state = state.read();
            let objects = state.object_info.read();
            let info = objects.get(&uid).cloned();
            let sender_callsign = info
                .as_ref()
                .map(|info| resolve_sender_callsign(info, &objects, &own_uid, &own_callsign));
            (info, sender_callsign)
        };

        let subtitle = info
            .as_ref()
            .map(|info| match &info.payload {
                MapObjectPayload::Feature(_) => "Feature details",
                MapObjectPayload::Pli(_) => "PLI details",
                MapObjectPayload::SelfMarker(_) => "Self-marker details",
            })
            .unwrap_or("Metadata unavailable");

        let response = PanelShell::new("object_info_panel")
            .title("Object information")
            .subtitle(subtitle)
            .icon(UiIcon::Info)
            .show(ui, |ui, theme| match info.as_ref() {
                Some(info) => show_object_info(
                    ui,
                    info,
                    sender_callsign.as_deref().unwrap_or("Unknown sender"),
                    &group_names,
                    theme,
                    coordinate_format,
                ),
                None => {
                    ui.label(format!("No metadata is available for object {uid}."));
                }
            });

        if response.close_clicked {
            self.menu_state.write().close_panel(Panel::ObjectInfo);
            self.active_uid = None;
        }
    }
}
