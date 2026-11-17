//! Selected map object details and actions.

mod content;
mod details;

use content::*;
use details::*;

use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentDisplay,
        ComponentIcons, ComponentLayout, ComponentMedia, PanelShell, SectionHeader, TextureFit,
        UiIcon, UiTheme, tokens::*,
    },
    format::{format_sidc, short_object_id},
    state::{Panel, UiStateHandle},
};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{
    Align, Align2, Button, Color32, FontFamily, FontId, Frame, Id, Key, Label, Layout, Margin,
    Modal, Modifiers, Rect, RichText, Sense, Stroke, TextureHandle, Ui, UiBuilder, Vec2, pos2,
    vec2,
};
use felrax_core::felrax_message::ImageFeature;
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
    fullscreen_image_uid: Option<String>,
}

impl ObjectInfoPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            menu_state,
            active_uid: None,
            fullscreen_image_uid: None,
        }
    }

    pub fn open(&mut self, uid: String) {
        self.active_uid = Some(uid);
        self.menu_state.write().open_panel(Panel::ObjectInfo);
    }

    pub fn close(&mut self) {
        self.active_uid = None;
        self.fullscreen_image_uid = None;
        self.menu_state.write().close_panel(Panel::ObjectInfo);
    }

    pub fn active_uid(&self) -> Option<&str> {
        self.menu_state
            .read()
            .is_open(Panel::ObjectInfo)
            .then_some(self.active_uid.as_deref())
            .flatten()
    }

    pub fn is_fullscreen_image_open(&self) -> bool {
        self.fullscreen_image_uid.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui, runtime: &UiRuntime) {
        if !self.menu_state.read().is_open(Panel::ObjectInfo) {
            self.fullscreen_image_uid = None;
            return;
        }

        let Some(uid) = self.active_uid.clone() else {
            self.menu_state.write().close_panel(Panel::ObjectInfo);
            return;
        };

        let (group_names, own_uid, own_callsign, coordinate_format, tak_servers) = {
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
                profile.settings.tak_servers.clone(),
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
        let tak_delivery = info
            .as_ref()
            .map(|info| match &info.payload {
                MapObjectPayload::SelfMarker(_) => tak_servers
                    .iter()
                    .filter(|server| server.enabled && server.send_to_tak)
                    .flat_map(|server| {
                        runtime
                            .tak_server_group_status(&server.id)
                            .into_iter()
                            .flat_map(|status| status.groups.into_iter())
                            .filter(|group| group.outbound && group.active_outbound)
                            .map(|group| format!("{} · {}", server.name, group.name))
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>(),
                MapObjectPayload::Feature(_) => {
                    let mut destinations = info
                        .tak_destinations
                        .iter()
                        .map(|destination| {
                            let server_name = tak_servers
                                .iter()
                                .find(|server| server.id == destination.server_id)
                                .map(|server| server.name.as_str())
                                .unwrap_or(&destination.server_id);
                            format!("{server_name} · {}", destination.group_name)
                        })
                        .collect::<Vec<_>>();
                    if destinations.is_empty() {
                        destinations.extend(info.tak_server_ids.iter().map(|server_id| {
                            tak_servers
                                .iter()
                                .find(|server| &server.id == server_id)
                                .map(|server| server.name.clone())
                                .unwrap_or_else(|| server_id.clone())
                        }));
                    }
                    destinations
                }
                MapObjectPayload::Pli(_) => Vec::new(),
            })
            .unwrap_or_default();

        let subtitle = info
            .as_ref()
            .map(|info| match &info.payload {
                MapObjectPayload::Feature(_) => "Feature details",
                MapObjectPayload::Pli(_) => "PLI details",
                MapObjectPayload::SelfMarker(_) => "Self-marker details",
            })
            .unwrap_or("Metadata unavailable");

        let image = info.as_ref().and_then(|info| match &info.payload {
            MapObjectPayload::Feature(feature) => match feature.geom.as_ref() {
                Some(Geom::Image(image)) => Some(image),
                _ => None,
            },
            _ => None,
        });
        if image.is_none() {
            self.fullscreen_image_uid = None;
        }
        let image_preview =
            image.map(|image| crate::ui::platform::images::feature_image_preview(ui, image));
        let mut open_fullscreen = false;

        let response = PanelShell::new("object_info_panel")
            .title("Object information")
            .subtitle(subtitle)
            .icon(UiIcon::Info)
            .show(ui, |ui, theme| match info.as_ref() {
                Some(info) => {
                    if let (Some(image), Some(preview)) = (image, image_preview.as_ref()) {
                        open_fullscreen |= show_image_card(ui, image, preview, theme);
                    }
                    show_object_info(
                        ui,
                        info,
                        sender_callsign.as_deref().unwrap_or("Unknown sender"),
                        &group_names,
                        &tak_delivery,
                        theme,
                        coordinate_format,
                    );
                }
                None => {
                    ui.label(format!("No metadata is available for object {uid}."));
                }
            });

        if response.close_clicked {
            self.menu_state.write().close_panel(Panel::ObjectInfo);
            self.active_uid = None;
            self.fullscreen_image_uid = None;
        }

        if open_fullscreen {
            self.fullscreen_image_uid = Some(uid.clone());
        }
        if self.fullscreen_image_uid.as_deref() == Some(uid.as_str()) {
            match image_preview.as_ref() {
                Some(crate::ui::platform::images::FeatureImagePreview::Ready(texture)) => {
                    self.show_fullscreen_image(ui, texture);
                }
                Some(crate::ui::platform::images::FeatureImagePreview::Loading) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(33));
                }
                Some(crate::ui::platform::images::FeatureImagePreview::Failed) | None => {
                    self.fullscreen_image_uid = None;
                }
            }
        }
    }

    fn show_fullscreen_image(&mut self, ui: &mut Ui, texture: &TextureHandle) {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let natural_size = texture.size_vec2().max(Vec2::ONE);
        let scale = (screen.width() / natural_size.x).min(screen.height() / natural_size.y);
        let image_rect = Rect::from_center_size(screen.center(), natural_size * scale);
        let close_rect = Rect::from_min_size(
            pos2(screen.right() - 60.0, screen.top() + 12.0),
            vec2(48.0, 48.0),
        );
        let mut close = false;
        let response = Modal::new(Id::unique("object_info_fullscreen_image"))
            .frame(Frame::NONE)
            .backdrop_color(Color32::BLACK)
            .show(&ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.painter().image(
                    texture.id(),
                    image_rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                ui.scope_builder(UiBuilder::new().max_rect(close_rect), |ui| {
                    close = ui
                        .put(
                            close_rect,
                            Button::new(RichText::new("×").size(30.0).color(Color32::WHITE))
                                .min_size(close_rect.size())
                                .fill(Color32::from_black_alpha(190))
                                .stroke(Stroke::new(1.0, Color32::WHITE)),
                        )
                        .on_hover_text("Close")
                        .clicked();
                });
            });
        let escape = response.is_top_modal
            && !response.any_popup_open
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if close || escape {
            self.fullscreen_image_uid = None;
        }
    }
}

fn show_image_card(
    ui: &mut Ui,
    image: &ImageFeature,
    preview: &crate::ui::platform::images::FeatureImagePreview,
    theme: UiTheme,
) -> bool {
    let mut open_fullscreen = false;
    ComponentLayout::card(ui, theme, |ui| {
        ComponentLayout::section_header(
            ui,
            theme,
            SectionHeader {
                icon: UiIcon::Image,
                title: "IMAGE",
            },
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&image.title).strong().color(theme.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                open_fullscreen = ComponentButtons::action_button(
                    ui,
                    theme,
                    "Fullscreen",
                    Id::unique("object_info_image_fullscreen"),
                    ButtonVariant::Secondary,
                    ButtonContent::IconLeading(UiIcon::Image),
                    ButtonSize::Compact,
                    matches!(
                        preview,
                        crate::ui::platform::images::FeatureImagePreview::Ready(_)
                    ),
                );
            });
        });
        match preview {
            crate::ui::platform::images::FeatureImagePreview::Ready(texture) => {
                ui.add_space(8.0);
                let width = ui.available_width();
                ComponentMedia::texture(ui, texture, TextureFit::contain(vec2(width, 280.0)));
            }
            crate::ui::platform::images::FeatureImagePreview::Loading => {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add(eframe::egui::Spinner::new());
                    ui.label(RichText::new("Loading image…").color(theme.text_muted));
                });
            }
            crate::ui::platform::images::FeatureImagePreview::Failed => {
                ui.label(RichText::new("Image preview is unavailable.").color(theme.danger));
            }
        }
    });
    open_fullscreen
}
