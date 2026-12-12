//! Feature drawing and placement tools.

mod actions;
mod lines;
mod points;
mod preview;

use crate::ui::components::ButtonSpec;
use crate::ui::components::tokens::*;
use crate::ui::platform::images::{FeatureImagePreview, feature_image_preview};
use crate::{
    UiStateHandle,
    ui::components::{
        ButtonContent, ButtonVariant, ComponentButtons, ComponentIcons, ComponentLayout,
        ComponentMedia, PanelHeaderSpec, ResponsivePanel, UiIcon, UiTheme, default_header_h,
        paint_named_phosphor_icon, paint_portrait_handle, show_panel_header,
    },
    ui::widgets::{AddMapAction, AddMapDrawing},
};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea,
    Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use felrax_core::map::VehicleModelIdentity;
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::{Feature, ImageFeature, feature::Geom},
    map::{
        DrawMode, DrawingStateHandle, GraphicMetaHandle, GraphicMode, InteractionInput,
        MarkerLabelSize, MarkerMode, MarkerStateHandle,
    },
    milsymbol::{Affiliation, MilSymbol, MilSymbolBuilderState, MilSymbolTextState},
};
use preview::{
    action_display_label, action_icon_fallback, feature_preview_chip, paint_feature_preview,
    style_row,
};
pub(crate) use preview::{add_map_action_color, paint_add_map_action_preview};

#[cfg(target_os = "android")]
use crate::ui::platform::images::{import_selected_image, poll_image_selection};

#[cfg(target_os = "android")]
use crate::ui as ui_module;

#[cfg(feature = "milgraphics")]
use eframe::egui::Shape;

#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::GraphicSidc;

#[cfg(feature = "milgraphics")]
use preview::graphic_icon;

const TOOL_CHIP_H: f32 = 48.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum FeatureType {
    Symbols,
    Drawing,
}

pub struct FeatureToolsPanel {
    menu_state: UiStateHandle,
    drawing: DrawingStateHandle,
    graphic_meta: GraphicMetaHandle,
    marker_meta: MarkerStateHandle,
    dispatcher: DispatcherHandle,
    options_scroll_requested: bool,
    favorites_enabled: bool,
    mode: FeatureToolsMode,
    picker_result: Option<FeatureToolsPickerResult>,
    phosphor_search: String,
    vehicle_search: String,
    image_picker_pending: bool,
    image_picker_from_camera: bool,
    image_picker_result: Option<crossbeam_channel::Receiver<Result<Option<ImageFeature>, String>>>,
    image_picker_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeatureToolsMode {
    Placement,
    AddMapPicker,
    EditFeature,
}

#[derive(Debug, Clone)]
pub enum FeatureToolsPickerResult {
    Saved(AddMapAction),
    Cancelled,
}

impl FeatureToolsPanel {
    pub fn new(
        menu_state: UiStateHandle,
        drawing: DrawingStateHandle,
        graphic_meta: GraphicMetaHandle,
        marker_meta: MarkerStateHandle,
        dispatcher: DispatcherHandle,
    ) -> Self {
        Self {
            menu_state,
            drawing,
            graphic_meta,
            marker_meta,
            dispatcher,
            options_scroll_requested: false,
            favorites_enabled: true,
            mode: FeatureToolsMode::Placement,
            picker_result: None,
            phosphor_search: String::new(),
            vehicle_search: String::new(),
            image_picker_pending: false,
            image_picker_from_camera: false,
            image_picker_result: None,
            image_picker_error: None,
        }
    }

    pub fn start_add_map_picker(&mut self) {
        self.cancel_active_placement();
        self.mode = FeatureToolsMode::AddMapPicker;
        self.picker_result = None;
    }

    pub fn start_icon_editor(&mut self, feature: &Feature) -> bool {
        let Some(geom) = feature.geom.as_ref() else {
            return false;
        };
        if !matches!(
            geom,
            Geom::Dot(_) | Geom::Text(_) | Geom::PhosphorIcon(_) | Geom::Milsymbol(_)
        ) {
            return false;
        }
        self.start_add_map_picker();
        self.mode = FeatureToolsMode::EditFeature;
        let mut marker = self.marker_meta.write();
        if let Some(rgba) = feature.style.as_ref().and_then(|style| style.rgba.as_ref()) {
            marker.style.color = Color32::from_rgba_unmultiplied(
                rgba.r as u8,
                rgba.g as u8,
                rgba.b as u8,
                rgba.a as u8,
            );
        }
        match geom {
            Geom::Dot(_) => marker.select_dot(),
            Geom::Text(text) => {
                marker.select_text();
                marker.text_value = text.value.clone();
                marker.text_size = MarkerLabelSize::from_wire_value(text.size);
            }
            Geom::PhosphorIcon(icon) => {
                let is_vehicle_model = VehicleModelIdentity::is_icon_identifier(&icon.name);
                if is_vehicle_model {
                    marker.phosphor_icon = Some(icon.name.clone());
                    marker.select_vehicle_model();
                } else {
                    marker.select_phosphor_icon(icon.name.clone());
                }
                marker.phosphor_label = icon.label.clone();
                marker.phosphor_label_size = MarkerLabelSize::from_wire_value(icon.label_size);
                if let Some(rgba) = icon.label_rgba.as_ref() {
                    marker.phosphor_label_color = Color32::from_rgba_unmultiplied(
                        rgba.r as u8,
                        rgba.g as u8,
                        rgba.b as u8,
                        rgba.a as u8,
                    );
                }
            }
            Geom::Milsymbol(symbol) => {
                let clean = symbol.sidc.replace('-', "");
                let bytes = clean.as_bytes();
                let mut builder = MilSymbolBuilderState::default();
                if bytes.len() >= 16 && bytes.iter().all(u8::is_ascii_digit) {
                    builder.context = bytes[2] as char;
                    builder.sid = bytes[3] as char;
                    builder.symbol_set = clean[4..6].to_owned();
                    builder.status = bytes[6] as char;
                    builder.hq_tf_dummy = bytes[7] as char;
                    builder.echelon_mobility = clean[8..10].to_owned();
                    builder.main_icon_code6 = clean[10..16].to_owned();
                }
                builder.text = MilSymbolTextState::from_map(&symbol.text_fields);
                marker.milsymbol_builder = Some(builder);
                marker.set_sidc(symbol.sidc.clone());
            }
            _ => return false,
        }
        drop(marker);
        self.options_scroll_requested = true;
        true
    }

    pub fn set_favorites_enabled(&mut self, enabled: bool) {
        self.favorites_enabled = enabled;
    }

    pub fn take_picker_result(&mut self) -> Option<FeatureToolsPickerResult> {
        self.picker_result.take()
    }

    pub fn picker_preview_action(&self) -> Option<AddMapAction> {
        self.is_picker()
            .then(|| self.current_add_map_action())
            .flatten()
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.poll_image_picker(ui);
        if !self.wants_show() {
            let drawing_active = self.drawing.read().mode != DrawMode::None;
            let marker_active = self.marker_meta.read().mode != MarkerMode::None;
            #[cfg(feature = "milgraphics")]
            let graphic_active = self.graphic_meta.read().mode != GraphicMode::None;
            #[cfg(not(feature = "milgraphics"))]
            let graphic_active = false;

            if drawing_active || marker_active || graphic_active {
                self.cancel_drawing();
                self.marker_meta.write().cancel();
                self.cancel_graphic();
            }
            return;
        }

        let tab_id = Id::unique("feature_tools_selected_tab");
        let default_tab = self.default_tab();

        let mut tab = ui
            .ctx()
            .data(|data| data.get_temp(tab_id).unwrap_or(default_tab));

        if self.is_picker() {
            let screen = ui.ctx().content_rect();
            egui::Area::new(Id::unique("feature_tools_picker_backdrop"))
                .order(egui::Order::Middle)
                .fixed_pos(screen.min)
                .show(ui.ctx(), |ui| {
                    ui.set_min_size(screen.size());
                    let rect = Rect::from_min_size(ui.min_rect().min, screen.size());
                    ui.interact(
                        rect,
                        ui.scope_id().with("feature_tools_picker_block_map"),
                        Sense::click(),
                    );
                });
        }

        ResponsivePanel::new("feature_tools_overlay").show(ui, |ui, panel| {
            let full = panel.rect;
            let theme = panel.theme;

            if panel.portrait {
                paint_portrait_handle(ui, full, theme);
            }

            self.show_main(ui, full, theme, &mut tab);
        });

        ui.ctx().data_mut(|data| data.insert_temp(tab_id, tab));
    }

    fn poll_image_picker(&mut self, ui: &mut Ui) {
        if !self.image_picker_pending {
            return;
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));

        let worker_result = self
            .image_picker_result
            .as_ref()
            .map(|receiver| receiver.try_recv());
        match worker_result {
            Some(Ok(result)) => {
                self.image_picker_result = None;
                self.complete_image_picker(result);
            }
            Some(Err(crossbeam_channel::TryRecvError::Disconnected)) => {
                self.image_picker_result = None;
                self.complete_image_picker(Err("Could not prepare the selected image.".to_owned()));
            }
            Some(Err(crossbeam_channel::TryRecvError::Empty)) | None => {}
        }

        #[cfg(target_os = "android")]
        if self.image_picker_pending
            && self.image_picker_result.is_none()
            && let Some(result) = poll_image_selection()
        {
            match result {
                Ok(Some(path)) => {
                    self.start_image_load(move || import_selected_image(path).map(Some))
                }
                Ok(None) => self.complete_image_picker(Ok(None)),
                Err(error) => self.complete_image_picker(Err(error)),
            }
        }
    }

    pub(super) fn complete_image_picker(&mut self, result: Result<Option<ImageFeature>, String>) {
        self.image_picker_pending = false;
        let image_from_camera = self.image_picker_from_camera;
        self.image_picker_from_camera = false;
        let image_mode_selected = self.marker_meta.read().mode == MarkerMode::Image;
        match result {
            Ok(Some(mut image)) if image_mode_selected => {
                image.captured_with_camera = image_from_camera;
                let mut marker = self.marker_meta.write();
                marker.select_image(Some(image));
                marker.image_capture_active = false;
                self.image_picker_error = None;
            }
            Ok(Some(_)) | Ok(None) => {
                self.marker_meta.write().image_capture_active = false;
            }
            Err(error) => {
                self.marker_meta.write().image_capture_active = false;
                self.image_picker_error = Some(error);
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn start_image_load(
        &mut self,
        load: impl FnOnce() -> Result<Option<ImageFeature>, String> + Send + 'static,
    ) {
        let (sender, receiver) = crossbeam_channel::bounded(1);
        self.image_picker_result = Some(receiver);
        self.image_picker_pending = true;
        self.image_picker_error = None;
        let worker = std::thread::Builder::new()
            .name("felrax-image-import".to_owned())
            .spawn(move || {
                let _ = sender.send(load());
            });
        if let Err(error) = worker {
            self.image_picker_result = None;
            self.complete_image_picker(Err(format!("Could not load the selected image: {error}")));
        }
    }

    fn wants_show(&self) -> bool {
        let menu = self.menu_state.read();

        menu.show_marker_selection || menu.show_draw_selection
    }

    fn is_picker(&self) -> bool {
        matches!(
            self.mode,
            FeatureToolsMode::AddMapPicker | FeatureToolsMode::EditFeature
        )
    }

    fn default_tab(&self) -> FeatureType {
        let menu = self.menu_state.read();

        if menu.show_marker_selection {
            FeatureType::Symbols
        } else if menu.show_draw_selection {
            FeatureType::Drawing
        } else {
            FeatureType::Symbols
        }
    }

    fn set_tab_flags(&self, tab: FeatureType) {
        let mut menu = self.menu_state.write();

        match tab {
            FeatureType::Symbols => {
                menu.show_marker_selection = true;
                menu.show_draw_selection = false;
            }
            FeatureType::Drawing => {
                menu.show_marker_selection = false;
                menu.show_draw_selection = true;
            }
        }
    }

    fn show_main(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, tab: &mut FeatureType) {
        let add_map_picker = self.is_picker();
        #[cfg(target_os = "android")]
        let keyboard_compact = rect.width() > rect.height()
            && ui_module::platform::keyboard::keyboard_inset_bottom_px() > 0;
        #[cfg(not(target_os = "android"))]
        let keyboard_compact = false;

        let header_height = if keyboard_compact {
            42.0
        } else {
            default_header_h()
        };
        let header_rect =
            Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + header_height));

        let active_status = (!add_map_picker)
            .then(|| self.active_placement_status())
            .flatten();
        let status_height = if active_status.is_some() {
            if keyboard_compact { 24.0 } else { 30.0 }
        } else {
            0.0
        };
        let status_rect = Rect::from_min_max(
            pos2(rect.left(), header_rect.bottom()),
            pos2(rect.right(), header_rect.bottom() + status_height),
        );
        let footer_height = if add_map_picker { 58.0 } else { 0.0 };
        let body_rect = Rect::from_min_max(
            pos2(rect.left(), status_rect.bottom()),
            pos2(rect.right(), rect.bottom() - footer_height),
        );
        let footer_rect = Rect::from_min_max(pos2(rect.left(), body_rect.bottom()), rect.max);

        self.show_header(
            ui,
            header_rect,
            theme,
            tab,
            add_map_picker,
            keyboard_compact,
        );
        if let Some(status) = active_status {
            self.show_active_status(ui, status_rect, theme, &status);
        }
        self.show_body(ui, body_rect, theme, tab, keyboard_compact);
        if add_map_picker {
            self.show_picker_footer(ui, footer_rect, theme);
        }
    }

    fn show_picker_footer(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme) {
        ui.painter().rect_filled(rect, 0.0, theme.header);
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(SW, theme.border));

        let button_width = ((rect.width() - 44.0) * 0.5).max(72.0);
        let cancel_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 12.0),
            vec2(button_width, 34.0),
        );
        let save_rect = Rect::from_min_size(
            pos2(cancel_rect.right() + 12.0, cancel_rect.top()),
            vec2(button_width, 34.0),
        );

        if ComponentButtons::button(
            ui,
            ButtonSpec {
                rect: cancel_rect,
                theme,
                label: "Cancel",
                id: Id::unique("feature_tools_picker_cancel"),
                variant: ButtonVariant::Secondary,
                content: ButtonContent::Text,
                enabled: true,
            },
        ) {
            self.finish_picker(FeatureToolsPickerResult::Cancelled);
            return;
        }

        let selected = self.current_add_map_action();
        let commit_label = if self.mode == FeatureToolsMode::EditFeature {
            "Apply changes"
        } else {
            "Add to map"
        };
        if ComponentButtons::button(
            ui,
            ButtonSpec {
                rect: save_rect,
                theme,
                label: commit_label,
                id: Id::unique("feature_tools_picker_save"),
                variant: ButtonVariant::Primary,
                content: ButtonContent::Text,
                enabled: selected.is_some(),
            },
        ) && let Some(action) = selected
        {
            self.finish_picker(FeatureToolsPickerResult::Saved(action));
        }
    }

    fn finish_picker(&mut self, result: FeatureToolsPickerResult) {
        self.picker_result = Some(result);
        self.mode = FeatureToolsMode::Placement;
        self.dismiss();
    }

    fn show_active_status(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, status: &str) {
        let alert = egui::Color32::from_rgb(245, 72, 82);
        ui.painter().rect_filled(
            rect,
            0.0,
            egui::Color32::from_rgba_unmultiplied(78, 16, 22, 238),
        );
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(SW, alert));
        let cancel_rect =
            Rect::from_center_size(pos2(rect.right() - 35.0, rect.center().y), vec2(58.0, 21.0));
        ui.painter()
            .with_clip_rect(Rect::from_min_max(
                rect.min,
                pos2(cancel_rect.left() - 4.0, rect.bottom()),
            ))
            .text(
                pos2(rect.left() + 14.0, rect.center().y),
                Align2::LEFT_CENTER,
                status,
                FontId::proportional(F9),
                alert,
            );
        if ComponentButtons::button(
            ui,
            ButtonSpec {
                rect: cancel_rect,
                theme,
                label: "Cancel",
                id: Id::unique("feature_tools_cancel_placement"),
                variant: ButtonVariant::Secondary,
                content: ButtonContent::Text,
                enabled: true,
            },
        ) {
            self.cancel_active_placement();
        }
    }

    fn show_header(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        tab: &mut FeatureType,
        add_map_picker: bool,
        compact: bool,
    ) {
        let title = if add_map_picker {
            "Choose Item"
        } else {
            "Feature Tools"
        };
        let subtitle = if compact {
            String::new()
        } else if add_map_picker {
            "Configure it, then Save".to_owned()
        } else {
            self.subtitle(*tab)
        };
        let spec = PanelHeaderSpec {
            id: Id::unique("feature_tools"),
            title,
            title_badge: "",
            subtitle: &subtitle,
            icon: UiIcon::MapPin,
            close_button: true,
            labeled_close_button: false,
            actions_width: 0.0,
        };

        let close_clicked = show_panel_header::<fn(&mut Ui, UiTheme)>(ui, rect, theme, spec, None);

        if close_clicked {
            if add_map_picker {
                self.finish_picker(FeatureToolsPickerResult::Cancelled);
            } else {
                self.close_all();
            }
        }
    }

    fn show_body(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        tab: &mut FeatureType,
        compact: bool,
    ) {
        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );

        body_ui.painter().rect_filled(rect, 0.0, theme.bg);

        Frame::new()
            .fill(theme.bg)
            .inner_margin(Margin {
                left: 16,
                right: 0,
                top: 0,
                bottom: 0,
            })
            .show(&mut body_ui, |ui| {
                let body_width = (rect.width() - 16.0).max(0.0);

                ui.set_min_width(body_width);
                ui.set_max_width(body_width);

                ui.add_space(5.0);
                let tabs_width = (ui.available_width() - 34.0).max(1.0);
                ui.allocate_ui(vec2(tabs_width, 40.0), |ui| {
                    if feature_tabs(ui, theme, tab) {
                        self.cancel_drawing();
                        self.marker_meta.write().cancel();
                        self.cancel_graphic();
                        self.set_tab_flags(*tab);
                    }
                });
                ui.add_space(S10);

                ScrollArea::vertical()
                    .id_salt("feature_tools_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        Frame::new()
                            .inner_margin(Margin {
                                left: 0,
                                right: 34,
                                top: if compact { 4 } else { 14 },
                                bottom: if compact { 4 } else { 18 },
                            })
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());

                                match *tab {
                                    FeatureType::Symbols => self.points_body(ui, theme),
                                    FeatureType::Drawing => self.lines_body(ui, theme),
                                }

                                if self.marker_meta.read().mode != MarkerMode::MilSymbol
                                    && let Some(action) = self.current_add_map_action()
                                {
                                    ui.add_space(22.0);
                                    self.show_action_preview(ui, theme, action);
                                }

                                #[cfg(target_os = "android")]
                                {
                                    if ui_module::platform::keyboard::keyboard_inset_bottom_px() > 0
                                        && let Some(focused_id) =
                                            ui.memory(|memory| memory.focused())
                                        && let Some(focused) = ui.ctx().read_response(focused_id)
                                        && (focused.rect.top() < ui.clip_rect().top() + 12.0
                                            || focused.rect.bottom()
                                                > ui.clip_rect().bottom() - 12.0)
                                    {
                                        ui.scroll_to_rect(
                                            focused.rect.expand2(vec2(0.0, 12.0)),
                                            Some(Align::Max),
                                        );
                                    }
                                }
                            });
                    });
            });
    }

    fn show_action_preview(&self, ui: &mut Ui, theme: UiTheme, action: AddMapAction) {
        ComponentLayout::section_title(ui, theme, "PREVIEW");
        ui.add_space(10.0);

        Frame::new()
            .fill(theme.secondary)
            .stroke(Stroke::new(SW, theme.border))
            .corner_radius(10.0)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (preview_rect, _) =
                        ui.allocate_exact_size(vec2(112.0, 96.0), Sense::hover());
                    ui.painter()
                        .rect_filled(preview_rect, 8.0, theme.primary_soft);
                    let is_image = matches!(&action, AddMapAction::ImagePreset);
                    let image = is_image
                        .then(|| self.marker_meta.read().image.clone())
                        .flatten();
                    if is_image && self.image_picker_pending {
                        paint_image_loading(
                            ui,
                            preview_rect,
                            if self.image_picker_from_camera {
                                "Preparing photo…"
                            } else {
                                "Loading image…"
                            },
                            theme,
                        );
                    } else if let Some(image) = image {
                        match feature_image_preview(ui, &image) {
                            FeatureImagePreview::Ready(texture) => {
                                ComponentMedia::paint_texture_contained(
                                    ui,
                                    texture.id(),
                                    texture.size_vec2(),
                                    preview_rect.shrink(6.0),
                                    preview_rect.size() - vec2(12.0, 12.0),
                                );
                            }
                            FeatureImagePreview::Loading => {
                                paint_image_loading(ui, preview_rect, "Loading photo…", theme);
                            }
                            FeatureImagePreview::Failed => {
                                ui.painter().text(
                                    preview_rect.center(),
                                    Align2::CENTER_CENTER,
                                    "Preview unavailable",
                                    FontId::proportional(12.0),
                                    theme.text_muted,
                                );
                            }
                        }
                    } else {
                        paint_feature_preview(
                            ui,
                            preview_rect.shrink(8.0),
                            &action,
                            action_icon_fallback(&action),
                            theme.text,
                        );
                    }

                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new(action_display_label(&action))
                                .size(13.0)
                                .strong()
                                .color(theme.text),
                        );
                    });
                });
            });
    }
}

fn paint_image_loading(ui: &mut Ui, rect: Rect, label: &str, theme: UiTheme) {
    ui.put(
        Rect::from_center_size(
            pos2(rect.center().x, rect.center().y - 12.0),
            vec2(22.0, 22.0),
        ),
        eframe::egui::Spinner::new(),
    );
    ui.painter().text(
        pos2(rect.center().x, rect.center().y + 20.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        theme.text_muted,
    );
}

fn feature_tabs(ui: &mut Ui, theme: UiTheme, selected: &mut FeatureType) -> bool {
    let previous = *selected;

    Frame::new()
        .fill(theme.secondary.gamma_multiply(0.55))
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R8)
        .inner_margin(Margin::same(4))
        .show(ui, |ui| {
            let width = ((ui.available_width() - S4) * 0.5).max(1.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = S4;
                let (_, points_rect) = ui.allocate_space(vec2(width, 32.0));
                if ComponentButtons::button(
                    ui,
                    ButtonSpec {
                        rect: points_rect,
                        theme,
                        label: "Points",
                        id: Id::unique("feature_tools_tab_points"),
                        variant: if *selected == FeatureType::Symbols {
                            ButtonVariant::Accent
                        } else {
                            ButtonVariant::Ghost
                        },
                        content: ButtonContent::IconLeading(UiIcon::Crosshair),
                        enabled: true,
                    },
                ) {
                    *selected = FeatureType::Symbols;
                }

                let (_, drawing_rect) = ui.allocate_space(vec2(width, 32.0));
                if ComponentButtons::button(
                    ui,
                    ButtonSpec {
                        rect: drawing_rect,
                        theme,
                        label: "Drawing",
                        id: Id::unique("feature_tools_tab_drawing"),
                        variant: if *selected == FeatureType::Drawing {
                            ButtonVariant::Accent
                        } else {
                            ButtonVariant::Ghost
                        },
                        content: ButtonContent::IconLeading(UiIcon::Line),
                        enabled: true,
                    },
                ) {
                    *selected = FeatureType::Drawing;
                }
            });
        });

    previous != *selected
}
