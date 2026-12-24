//! Selected map object details and actions.

mod content;
mod details;

use crate::ui::components::ActionButtonSpec;
use crate::ui::platform::images::{FeatureImagePreview, feature_image_preview};
use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentDisplay,
        ComponentIcons, ComponentLayout, ComponentMedia, PanelShell, SectionHeader, TextureFit,
        UiIcon, UiTheme,
        tokens::{F10, F11, F13, FS},
    },
    format::{format_sidc, short_object_id},
    state::{Panel, UiStateHandle},
};
use crate::ui_runtime::UiRuntime;
use content::show_object_info;
use details::{
    badge, color_row, coordinate_actions, copy_row, copy_row_display, detail_row, format_bytes,
    group_chips, object_type, resolve_sender_callsign, value_row, yes_no,
};
use eframe::egui::{
    Align, Align2, Button, Color32, FontFamily, FontId, Frame, Id, Key, Label, Layout, Margin,
    Modal, Modifiers, Rect, RichText, Sense, Stroke, TextureHandle, Ui, UiBuilder, Vec2, pos2,
    vec2,
};
use felrax_core::felrax_message::ImageFeature;
use felrax_core::group::GroupId;
use felrax_core::tak::{TAK_BROADCAST_GROUP, is_tak_broadcast_chatroom};
use felrax_core::{
    felrax_message::{Rgba, Style, feature::Geom},
    group::UNSET,
    map::{MapObjectInfo, MapObjectInfoStore, MapObjectPayload},
    profile::CoordinateFormat,
    time::{format_device_last_report, format_timestamp_local},
};
use std::sync::Arc;

#[derive(Clone, Default)]
struct ObjectInfoProfileSnapshot {
    group_names: Vec<(GroupId, String)>,
    group_members: Vec<(GroupId, Vec<(String, String)>)>,
    own_uid: String,
    own_callsign: String,
    coordinate_format: CoordinateFormat,
    tak_servers: Vec<ObjectInfoTakServer>,
}

#[derive(Clone)]
struct ObjectInfoTakServer {
    id: String,
    name: String,
    enabled: bool,
    send_to_tak: bool,
    send_location_to_tak: bool,
}

impl ObjectInfoProfileSnapshot {
    fn member_callsign(&self, info: &MapObjectInfo) -> Option<String> {
        info.groups.iter().find_map(|group_id| {
            self.group_members
                .iter()
                .find(|(id, _)| id == group_id)
                .and_then(|(_, members)| {
                    members
                        .iter()
                        .find(|(uid, _)| uid == &info.sender_uid)
                        .map(|(_, callsign)| callsign.clone())
                })
        })
    }
}

pub struct ObjectInfoPanel {
    menu_state: UiStateHandle,
    active_uid: Option<String>,
    fullscreen_image_uid: Option<String>,
    profile_snapshot: Option<ObjectInfoProfileSnapshot>,
    cached_info_uid: Option<String>,
    cached_info: Option<Arc<MapObjectInfo>>,
    cached_info_revision: Option<u64>,
    cached_info_known: bool,
    cached_sender_callsign: Option<String>,
    sender_resolution_current: bool,
}

impl ObjectInfoPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            menu_state,
            active_uid: None,
            fullscreen_image_uid: None,
            profile_snapshot: None,
            cached_info_uid: None,
            cached_info: None,
            cached_info_revision: None,
            cached_info_known: false,
            cached_sender_callsign: None,
            sender_resolution_current: false,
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
        let is_open = self
            .menu_state
            .try_read()
            .map(|state| state.is_open(Panel::ObjectInfo))
            .unwrap_or_else(|| self.active_uid.is_some());
        is_open.then_some(self.active_uid.as_deref()).flatten()
    }

    pub fn is_fullscreen_image_open(&self) -> bool {
        self.fullscreen_image_uid.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui, runtime: &UiRuntime) {
        let is_open = self
            .menu_state
            .try_read()
            .map(|state| state.is_open(Panel::ObjectInfo));
        let Some(is_open) = is_open else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
            return;
        };
        if !is_open {
            self.fullscreen_image_uid = None;
            return;
        }

        let Some(uid) = self.active_uid.clone() else {
            self.menu_state.write().close_panel(Panel::ObjectInfo);
            return;
        };

        let profile_changed = self.refresh_profile_snapshot(ui, runtime);
        self.refresh_object_snapshot(ui, runtime, &uid, profile_changed);
        let profile_default = ObjectInfoProfileSnapshot::default();
        let profile = self.profile_snapshot.as_ref().unwrap_or(&profile_default);
        let info = self
            .cached_info
            .as_ref()
            .filter(|_| self.cached_info_uid.as_deref() == Some(uid.as_str()))
            .cloned();
        let info_ref = info.as_deref();
        let info_known = self.cached_info_known;
        let sender_callsign = self
            .cached_sender_callsign
            .clone()
            .unwrap_or_else(|| "Unknown sender".to_owned());
        let tak_delivery = info_ref
            .map(|info| match &info.payload {
                MapObjectPayload::SelfMarker(_) => profile
                    .tak_servers
                    .iter()
                    .filter(|server| {
                        server.enabled && server.send_to_tak && server.send_location_to_tak
                    })
                    .flat_map(|server| {
                        let groups = runtime
                            .tak_server_group_status(&server.id)
                            .into_iter()
                            .flat_map(|status| status.groups.into_iter())
                            .filter(|group| {
                                group.outbound
                                    && group.active_outbound
                                    && !is_tak_broadcast_chatroom(&group.name)
                                    && !group.name.eq_ignore_ascii_case(TAK_BROADCAST_GROUP)
                            })
                            .map(|group| format!("{} · {}", server.name, group.name))
                            .collect::<Vec<_>>();
                        if groups.is_empty() {
                            vec![format!("{} · Broadcast", server.name)]
                        } else {
                            groups
                        }
                    })
                    .collect::<Vec<_>>(),
                MapObjectPayload::Feature(_) => {
                    let mut destinations = info
                        .tak_destinations
                        .iter()
                        .map(|destination| {
                            let server_name = profile
                                .tak_servers
                                .iter()
                                .find(|server| server.id == destination.server_id)
                                .map(|server| server.name.as_str())
                                .unwrap_or(&destination.server_id);
                            format!(
                                "{server_name} · {}",
                                destination.group_name.as_deref().unwrap_or("Broadcast")
                            )
                        })
                        .collect::<Vec<_>>();
                    if destinations.is_empty() {
                        destinations.extend(info.tak_server_ids.iter().map(|server_id| {
                            profile
                                .tak_servers
                                .iter()
                                .find(|server| &server.id == server_id)
                                .map(|server| server.name.clone())
                                .unwrap_or_else(|| server_id.clone())
                        }));
                    }
                    for room_id in &info.geochat_room_ids {
                        if let Some((id, room)) =
                            felrax_core::tak::parse_tak_server_group_chat_id(room_id)
                        {
                            let server = profile
                                .tak_servers
                                .iter()
                                .find(|s| s.id == id)
                                .map(|s| s.name.as_str())
                                .unwrap_or(id);
                            destinations.push(format!("{server} · GeoChat · {room} (one-time)"));
                        }
                    }
                    destinations
                }
                MapObjectPayload::Pli(_) => Vec::new(),
            })
            .unwrap_or_default();

        let subtitle = info_ref.map_or(
            if info_known {
                "Metadata unavailable"
            } else {
                "Loading object details"
            },
            |info| match &info.payload {
                MapObjectPayload::Feature(_) => "Feature details",
                MapObjectPayload::Pli(_) => "PLI details",
                MapObjectPayload::SelfMarker(_) => "Self-marker details",
            },
        );

        let image = info_ref.and_then(|info| match &info.payload {
            MapObjectPayload::Feature(feature) => match feature.geom.as_ref() {
                Some(Geom::Image(image)) => Some(image),
                _ => None,
            },
            _ => None,
        });
        if image.is_none() {
            self.fullscreen_image_uid = None;
        }
        let image_preview = image.map(|image| feature_image_preview(ui, image));
        let mut open_fullscreen = false;

        let response = PanelShell::new("object_info_panel")
            .title("Object information")
            .subtitle(subtitle)
            .icon(UiIcon::Info)
            .show(ui, |ui, theme| match info_ref {
                Some(info) => {
                    if let (Some(image), Some(preview)) = (image, image_preview.as_ref()) {
                        open_fullscreen |= show_image_card(ui, image, preview, theme);
                    }
                    show_object_info(
                        ui,
                        info,
                        &sender_callsign,
                        &profile.group_names,
                        &tak_delivery,
                        theme,
                        profile.coordinate_format,
                    );
                }
                None => {
                    if info_known {
                        ui.label(format!("No metadata is available for object {uid}."));
                    } else {
                        ui.label("Loading object details…");
                    }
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
                Some(FeatureImagePreview::Ready(texture)) => {
                    self.show_fullscreen_image(ui, texture);
                }
                Some(FeatureImagePreview::Loading) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(33));
                }
                Some(FeatureImagePreview::Failed) | None => {
                    self.fullscreen_image_uid = None;
                }
            }
        }
    }

    fn refresh_profile_snapshot(&mut self, ui: &Ui, runtime: &UiRuntime) -> bool {
        let profile_handle = runtime.profile();
        let Some(profile) = profile_handle.try_read() else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
            return false;
        };
        let snapshot = ObjectInfoProfileSnapshot {
            group_names: profile
                .groups
                .entries
                .values()
                .map(|group| (group.id, group.name.clone()))
                .collect(),
            group_members: profile
                .groups
                .entries
                .values()
                .map(|group| {
                    (
                        group.id,
                        group
                            .members
                            .iter()
                            .map(|(uid, member)| {
                                (uid.clone(), member.display_name.trim().to_owned())
                            })
                            .collect(),
                    )
                })
                .collect(),
            own_uid: profile.identity.uid.clone(),
            own_callsign: profile.identity.callsign.clone(),
            coordinate_format: profile.settings.coordinate_format,
            tak_servers: profile
                .settings
                .tak_servers
                .iter()
                .map(|server| ObjectInfoTakServer {
                    id: server.id.clone(),
                    name: server.name.clone(),
                    enabled: server.enabled,
                    send_to_tak: server.send_to_tak,
                    send_location_to_tak: server.send_location_to_tak,
                })
                .collect(),
        };
        let sender_context_changed = self.profile_snapshot.as_ref().is_none_or(|current| {
            current.own_uid != snapshot.own_uid
                || current.own_callsign != snapshot.own_callsign
                || current.group_members != snapshot.group_members
        });
        self.profile_snapshot = Some(snapshot);
        sender_context_changed
    }

    fn refresh_object_snapshot(
        &mut self,
        ui: &Ui,
        runtime: &UiRuntime,
        uid: &str,
        profile_changed: bool,
    ) {
        if profile_changed {
            self.sender_resolution_current = false;
        }
        if self.cached_info_uid.as_deref() != Some(uid) {
            self.cached_info_uid = Some(uid.to_owned());
            self.cached_info = None;
            self.cached_info_revision = None;
            self.cached_info_known = false;
            self.cached_sender_callsign = None;
            self.sender_resolution_current = false;
        }
        let selection_ui = runtime.map_selection_ui();
        let Some(objects) = selection_ui.object_info.try_read() else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
            return;
        };
        let Some((info, revision)) = objects.get_with_revision(uid) else {
            self.cached_info = None;
            self.cached_info_revision = None;
            self.cached_info_known = true;
            self.cached_sender_callsign = None;
            self.sender_resolution_current = false;
            return;
        };
        self.cached_info_known = true;
        let info_changed = self.cached_info_revision != Some(revision);
        if info_changed {
            self.cached_info = Some(Arc::new(info.clone()));
            self.cached_info_revision = Some(revision);
        }
        if info_changed || profile_changed {
            self.sender_resolution_current = false;
        }
        if !self.sender_resolution_current {
            self.cached_sender_callsign = self
                .profile_snapshot
                .as_ref()
                .and_then(|profile| {
                    resolve_sender_callsign(info, &objects, &profile.own_uid, &profile.own_callsign)
                        .or_else(|| profile.member_callsign(info))
                })
                .or_else(|| {
                    info.sender_callsign
                        .as_deref()
                        .filter(|callsign| !callsign.trim().is_empty())
                        .map(str::to_owned)
                });
            self.sender_resolution_current = true;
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
                            Button::new(UiIcon::Close.rich_text().size(24.0).color(Color32::WHITE))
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
    preview: &FeatureImagePreview,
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
                    ActionButtonSpec {
                        theme,
                        label: "Fullscreen",
                        id: Id::unique("object_info_image_fullscreen"),
                        variant: ButtonVariant::Secondary,
                        content: ButtonContent::IconLeading(UiIcon::Image),
                        size: ButtonSize::Compact,
                        enabled: matches!(preview, FeatureImagePreview::Ready(_)),
                    },
                );
            });
        });
        match preview {
            FeatureImagePreview::Ready(texture) => {
                ui.add_space(8.0);
                let width = ui.available_width();
                ComponentMedia::texture(ui, texture, TextureFit::contain(vec2(width, 280.0)));
            }
            FeatureImagePreview::Loading => {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add(eframe::egui::Spinner::new());
                    ui.label(RichText::new("Loading image…").color(theme.text_muted));
                });
            }
            FeatureImagePreview::Failed => {
                ui.label(RichText::new("Image preview is unavailable.").color(theme.danger));
            }
        }
    });
    open_fullscreen
}
