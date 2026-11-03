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
    Modal, Modifiers, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions, Ui, UiBuilder,
    Vec2, pos2, vec2,
};
use felrax_core::felrax_message::ImageFeature;
use felrax_core::group::GroupId;
use felrax_core::{
    felrax_message::{Rgba, Style, feature::Geom},
    group::UNSET,
    map::{MapObjectInfo, MapObjectInfoStore, MapObjectPayload},
    time::{format_device_last_report, format_timestamp_local},
};

struct ImageTextureCache {
    uid: String,
    image_data: Vec<u8>,
    width: u32,
    height: u32,
    texture: Result<TextureHandle, String>,
}

pub struct ObjectInfoPanel {
    menu_state: UiStateHandle,
    active_uid: Option<String>,
    image_texture_cache: Option<ImageTextureCache>,
    fullscreen_image_uid: Option<String>,
}

impl ObjectInfoPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            menu_state,
            active_uid: None,
            image_texture_cache: None,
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
            .then(|| self.active_uid.as_deref())
            .flatten()
    }

    pub fn is_fullscreen_image_open(&self) -> bool {
        self.fullscreen_image_uid.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui, runtime: &UiRuntime) {
        if !self.menu_state.read().is_open(Panel::ObjectInfo) {
            self.fullscreen_image_uid = None;
            self.image_texture_cache = None;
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

        let image = info.as_ref().and_then(|info| match &info.payload {
            MapObjectPayload::Feature(feature) => match feature.geom.as_ref() {
                Some(Geom::Image(image)) => Some(image),
                _ => None,
            },
            _ => None,
        });
        if image.is_none() {
            self.image_texture_cache = None;
            self.fullscreen_image_uid = None;
        }
        let image_texture = image.map(|image| self.image_texture(ui, &uid, image));
        let mut open_fullscreen = false;

        let response = PanelShell::new("object_info_panel")
            .title("Object information")
            .subtitle(subtitle)
            .icon(UiIcon::Info)
            .show(ui, |ui, theme| match info.as_ref() {
                Some(info) => {
                    if let (Some(image), Some(texture)) = (image, image_texture.as_ref()) {
                        open_fullscreen |= show_image_card(ui, image, texture, theme);
                    }
                    show_object_info(
                        ui,
                        info,
                        sender_callsign.as_deref().unwrap_or("Unknown sender"),
                        &group_names,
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
            if let Some(Ok(texture)) = image_texture.as_ref() {
                self.show_fullscreen_image(ui, texture);
            } else {
                self.fullscreen_image_uid = None;
            }
        }
    }

    fn image_texture(
        &mut self,
        ui: &Ui,
        uid: &str,
        image: &ImageFeature,
    ) -> Result<TextureHandle, String> {
        let cache_matches = self.image_texture_cache.as_ref().is_some_and(|cache| {
            cache.uid == uid
                && cache.image_data == image.image_data
                && cache.width == image.width
                && cache.height == image.height
        });
        if !cache_matches {
            let texture = crate::ui::platform::images::decode_feature_image(image).map(|decoded| {
                ui.ctx().load_texture(
                    format!("image_feature:{uid}"),
                    decoded,
                    TextureOptions::LINEAR,
                )
            });
            self.image_texture_cache = Some(ImageTextureCache {
                uid: uid.to_owned(),
                image_data: image.image_data.clone(),
                width: image.width,
                height: image.height,
                texture,
            });
        }
        self.image_texture_cache
            .as_ref()
            .map(|cache| cache.texture.clone())
            .unwrap_or_else(|| Err("Image preview is unavailable.".to_owned()))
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
        let response = Modal::new(Id::new("object_info_fullscreen_image"))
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
    texture: &Result<TextureHandle, String>,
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
                    Id::new("object_info_image_fullscreen"),
                    ButtonVariant::Secondary,
                    ButtonContent::IconLeading(UiIcon::Image),
                    ButtonSize::Compact,
                    texture.is_ok(),
                );
            });
        });
        match texture {
            Ok(texture) => {
                ui.add_space(8.0);
                let width = ui.available_width();
                ComponentMedia::texture(ui, texture, TextureFit::contain(vec2(width, 280.0)));
            }
            Err(error) => {
                ui.label(RichText::new(error).color(theme.danger));
            }
        }
    });
    open_fullscreen
}
