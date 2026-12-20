//! Feature tool actions for feature tool application panels.

#[cfg(feature = "milgraphics")]
use super::TOOL_CHIP_H;
use super::preview::FeaturePreviewChip;
#[cfg(feature = "milgraphics")]
use super::preview::graphic_icon;
use super::{
    AddMapAction, AddMapDrawing, Align, ComponentLayout, DrawMode, FeatureToolsPanel, FeatureType,
    GraphicMode, InteractionInput, MarkerMode, Rect, S10, Ui, UiIcon, UiTheme,
    feature_preview_chip, vec2,
};
#[cfg(feature = "milgraphics")]
use eframe::egui::Sense;
use felrax_core::map::{MapSymbolSize, VehicleModelIdentity};
use felrax_core::text::has_map_text;
use felrax_core::ui_profile;

#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::GraphicSidc;

#[cfg(target_arch = "wasm32")]
use crate::ui::platform::images::begin_browser_image_selection;

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::platform::images::choose_image;

#[cfg(target_os = "android")]
use felrax_core::platform::invite_io::capture_image_file;

pub(super) struct FeatureChoiceChip<'a> {
    pub(super) width: f32,
    pub(super) label: &'a str,
    pub(super) icon: UiIcon,
    pub(super) active: bool,
    pub(super) theme: UiTheme,
    pub(super) drag_action: AddMapAction,
}

impl FeatureToolsPanel {
    pub(super) fn subtitle(&self, tab: FeatureType) -> String {
        match tab {
            FeatureType::Symbols => match self.marker_meta.read().mode {
                MarkerMode::Dot => "Points · Dot".to_owned(),
                MarkerMode::Text => "Points · Text".to_owned(),
                MarkerMode::MilSymbol => "Points · MilSymbol".to_owned(),
                MarkerMode::PhosphorIcon => "Points · Icon".to_owned(),
                MarkerMode::VehicleModel => "Points · Vehicles".to_owned(),
                MarkerMode::Image => "Points · Image".to_owned(),
                MarkerMode::None => "Choose a symbol".to_owned(),
            },
            FeatureType::Drawing => "Choose a drawing".to_owned(),
        }
    }

    pub(super) fn active_placement_status(&self) -> Option<String> {
        #[cfg(feature = "milgraphics")]
        let graphic_status = {
            let graphic = self.graphic_meta.read();

            if graphic.mode == GraphicMode::None {
                None
            } else {
                Some((
                    graphic.state.graphic.label().to_owned(),
                    graphic.pending.len(),
                    graphic.state.graphic.min_points(),
                ))
            }
        };
        #[cfg(not(feature = "milgraphics"))]
        let graphic_status: Option<(String, usize, usize)> = None;

        if let Some((label, pending, min_points)) = graphic_status {
            return Some(if min_points <= 1 {
                format!("ADDING {} — MAP PLACEMENT ACTIVE", label.to_uppercase())
            } else {
                format!(
                    "ADDING {} — {pending}/{min_points} POINTS",
                    label.to_uppercase()
                )
            });
        }

        let drawing = self.drawing.read();

        if drawing.mode != DrawMode::None {
            return Some(match drawing.mode {
                DrawMode::Shape => format!(
                    "ADDING SHAPE — {} POINTS · DOUBLE-CLICK TO FINISH",
                    drawing.points.len()
                ),
                DrawMode::Freehand if !drawing.points.is_empty() => "RELEASE TO SAVE".to_owned(),
                DrawMode::Freehand => "FREEHAND — DRAG TO DRAW".to_owned(),
                DrawMode::Rectangle | DrawMode::Circle | DrawMode::Ellipse | DrawMode::Line => {
                    let placed = usize::from(drawing.first_point.is_some());
                    format!(
                        "ADDING {} — {placed}/2 POINTS",
                        drawing.mode.as_str().to_uppercase()
                    )
                }
                DrawMode::None => return None,
            });
        }

        let marker_mode = self.marker_meta.read().mode;

        if marker_mode != MarkerMode::None {
            if marker_mode == MarkerMode::Text && !has_map_text(&self.marker_meta.read().text_value)
            {
                return Some("ENTER TEXT BEFORE PLACING".to_owned());
            }
            if marker_mode == MarkerMode::Image && self.marker_meta.read().image.is_none() {
                return Some("CHOOSE AN IMAGE BEFORE PLACING".to_owned());
            }
            let label = match marker_mode {
                MarkerMode::Dot => "Dot",
                MarkerMode::Text => "Text",
                MarkerMode::MilSymbol => "MilSymbol",
                MarkerMode::PhosphorIcon => "Icon",
                MarkerMode::VehicleModel => "Vehicles",
                MarkerMode::Image => "Image",
                MarkerMode::None => "",
            };

            return Some(format!(
                "ADDING {} — MAP PLACEMENT ACTIVE",
                label.to_uppercase()
            ));
        }

        None
    }

    #[cfg(feature = "milgraphics")]
    pub(super) fn active_graphic(&self) -> Option<GraphicSidc> {
        let graphic = self.graphic_meta.read();

        if graphic.mode == GraphicMode::None {
            None
        } else {
            Some(graphic.state.graphic)
        }
    }

    #[cfg(feature = "milgraphics")]
    pub(super) fn graphic_grid(
        &mut self,
        ui: &mut Ui,
        graphics: &[GraphicSidc],
        active_graphic: Option<GraphicSidc>,
        theme: UiTheme,
    ) {
        let columns = self.tool_columns();
        let chip_width = self.tool_chip_width(ui);
        let mut index = 0;

        while index < graphics.len() {
            ui.horizontal(|ui| {
                for column in 0..columns {
                    if let Some(graphic) = graphics.get(index + column).copied() {
                        if self.choice_chip(
                            ui,
                            FeatureChoiceChip {
                                width: chip_width,
                                label: graphic.label(),
                                icon: graphic_icon(graphic),
                                active: active_graphic == Some(graphic),
                                theme,
                                drag_action: AddMapAction::MilGraphicPreset {
                                    sidc: graphic.sidc().to_owned(),
                                    label: graphic.label().to_owned(),
                                    min_points: graphic.min_points(),
                                },
                            },
                        ) {
                            self.start_graphic(graphic);
                        }
                    } else {
                        ui.allocate_exact_size(vec2(chip_width, TOOL_CHIP_H), Sense::hover());
                    }
                }
            });

            index += columns;

            if index < graphics.len() {
                ui.add_space(S10);
            }
        }
    }

    pub(super) fn section(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        title: &str,
        add_contents: impl FnOnce(&mut Self, &mut Ui),
    ) {
        ComponentLayout::section_title(ui, theme, title);
        ui.add_space(S10);
        add_contents(self, ui);
    }

    pub(super) fn choice_chip(&self, ui: &mut Ui, chip: FeatureChoiceChip<'_>) -> bool {
        let FeatureChoiceChip {
            width,
            label,
            icon,
            active,
            theme,
            drag_action,
        } = chip;
        let drag_action = if matches!(drag_action, AddMapAction::QuickMilSymbol) {
            let marker = self.marker_meta.read();
            let builder = marker.milsymbol_builder.clone().unwrap_or_default();
            AddMapAction::MilSymbolPreset {
                sidc: marker.sidc.clone().unwrap_or_else(|| builder.to_sidc()),
                label: label.to_owned(),
                text_fields: builder.text.to_map(),
            }
        } else {
            drag_action
        };

        feature_preview_chip(
            ui,
            FeaturePreviewChip {
                theme,
                chip_id: eframe::egui::Id::unique(("feature_tool_choice", label)),
                label,
                fallback_icon: icon,
                active,
                width,
                action: &drag_action,
                favorites_enabled: self.favorites_enabled,
            },
        )
    }

    pub(super) fn tool_columns(&self) -> usize {
        if cfg!(target_os = "android") { 2 } else { 3 }
    }

    pub(super) fn tool_chip_width(&self, ui: &Ui) -> f32 {
        let gap = ui.spacing().item_spacing.x;

        ((ui.available_width() - gap * (self.tool_columns() - 1) as f32)
            / self.tool_columns() as f32)
            .floor()
            .max(1.0)
    }

    pub(super) fn select_dot(&mut self) {
        if self.marker_meta.read().mode == MarkerMode::Dot {
            self.marker_meta.write().cancel();
            return;
        }
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_dot();
        self.options_scroll_requested = true;
    }

    pub(super) fn select_text(&mut self) {
        if self.marker_meta.read().mode == MarkerMode::Text {
            self.marker_meta.write().cancel();
            return;
        }
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_text();
        self.options_scroll_requested = true;
    }

    pub(super) fn select_mil_symbol(&mut self) {
        if self.marker_meta.read().mode == MarkerMode::MilSymbol {
            self.marker_meta.write().cancel();
            return;
        }
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_mil_symbol();
        self.options_scroll_requested = true;
    }

    pub(super) fn select_phosphor_icon(&mut self) {
        if self.marker_meta.read().mode == MarkerMode::PhosphorIcon {
            self.marker_meta.write().cancel();
            return;
        }
        self.cancel_drawing();
        self.cancel_graphic();
        let name = self
            .marker_meta
            .read()
            .phosphor_icon
            .clone()
            .filter(|name| !VehicleModelIdentity::is_icon_identifier(name))
            .unwrap_or_else(|| "map-pin".to_owned());
        self.marker_meta.write().select_phosphor_icon(name);
        self.options_scroll_requested = true;
    }

    pub(super) fn select_vehicle_model(&mut self) {
        if self.marker_meta.read().mode == MarkerMode::VehicleModel {
            self.marker_meta.write().cancel();
            return;
        }
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_vehicle_model();
        self.options_scroll_requested = true;
    }

    pub(super) fn select_image_mode(&mut self) {
        self.cancel_drawing();
        self.cancel_graphic();
        let mut marker = self.marker_meta.write();
        let keep_image = marker.mode == MarkerMode::Image;
        marker.mode = MarkerMode::Image;
        marker.image_capture_active = false;
        if !keep_image {
            marker.image = None;
        }
        drop(marker);
        self.image_picker_error = None;
        self.options_scroll_requested = true;
    }

    pub(super) fn choose_image(&mut self) {
        self.select_image_mode();
        self.image_picker_from_camera = false;

        #[cfg(target_os = "android")]
        match choose_image() {
            Ok(None) => {
                self.image_picker_pending = true;
                self.image_picker_error = None;
            }
            Ok(Some(image)) => self.complete_image_picker(Ok(Some(image))),
            Err(error) => self.complete_image_picker(Err(error)),
        }

        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        self.start_image_load(choose_image);

        #[cfg(target_arch = "wasm32")]
        match begin_browser_image_selection() {
            Ok(load) => {
                let (sender, receiver) = crossbeam_channel::bounded(1);
                self.image_picker_result = Some(receiver);
                self.image_picker_pending = true;
                self.image_picker_error = None;
                wasm_bindgen_futures::spawn_local(async move {
                    let _ = sender.send(load.await);
                });
            }
            Err(error) => self.complete_image_picker(Err(error)),
        }
    }

    pub(super) fn capture_image(&mut self) {
        self.select_image_mode();
        self.image_picker_from_camera = false;

        #[cfg(target_os = "android")]
        {
            match capture_image_file() {
                Ok(()) => {
                    self.marker_meta.write().image_capture_active = true;
                    self.image_picker_from_camera = true;
                    self.image_picker_pending = true;
                }
                Err(error) => self.image_picker_error = Some(error),
            }
        }

        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        {
            self.marker_meta.write().image_capture_active = true;
            let mut menu = self.menu_state.write();
            menu.close_all();
            menu.image_capture_requested = true;
            menu.show_camera_feed = true;
        }

        #[cfg(target_arch = "wasm32")]
        {
            self.marker_meta.write().image_capture_active = false;
            self.image_picker_error =
                Some("Camera capture is unavailable in the web build.".to_owned());
        }
    }

    pub(super) fn start_drawing(&mut self, mode: DrawMode) {
        if self.drawing.read().mode == mode {
            self.cancel_drawing();
            return;
        }
        self.marker_meta.write().cancel();
        self.cancel_graphic();
        self.drawing.write().start(mode);
        self.options_scroll_requested = true;
    }

    #[cfg(feature = "milgraphics")]
    pub(super) fn start_graphic(&mut self, graphic: GraphicSidc) {
        if self.active_graphic() == Some(graphic) {
            self.cancel_graphic();
            return;
        }
        self.marker_meta.write().cancel();
        self.cancel_drawing();

        let mut meta = self.graphic_meta.write();

        meta.reset();
        meta.state.graphic = graphic;
        meta.mode = GraphicMode::Placing;
    }

    pub(super) fn scroll_to_options_if_requested(
        &mut self,
        ui: &mut Ui,
        options_start: eframe::egui::Pos2,
    ) {
        if std::mem::take(&mut self.options_scroll_requested) {
            ui.scroll_to_rect(
                Rect::from_min_size(options_start, vec2(ui.available_width(), 1.0)),
                Some(Align::Min),
            );
        }
    }

    pub(super) fn scroll_to_milsymbol_options_if_requested(
        &mut self,
        ui: &mut Ui,
        _options_start: eframe::egui::Pos2,
    ) {
        if !std::mem::take(&mut self.options_scroll_requested) {
            return;
        }

        if ui_profile::compact_ui() {
            ui.scroll_to_rect(
                Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 1.0)),
                Some(Align::Max),
            );
        } else {
            ui.scroll_to_rect(
                Rect::from_min_size(_options_start, vec2(ui.available_width(), 1.0)),
                Some(Align::Min),
            );
        }
    }

    pub(super) fn cancel_drawing(&self) {
        self.drawing.write().cancel();
        self.dispatcher
            .dispatch_interaction(InteractionInput::ClearDraftPoints);
    }

    pub(super) fn cancel_graphic(&self) {
        let mut meta = self.graphic_meta.write();

        meta.mode = GraphicMode::None;
        meta.reset();
        drop(meta);
        self.dispatcher
            .dispatch_interaction(InteractionInput::ClearDraftPoints);
    }

    pub(crate) fn cancel_active_placement(&mut self) {
        self.cancel_drawing();
        self.marker_meta.write().cancel();
        self.cancel_graphic();
        self.options_scroll_requested = false;
    }

    pub(super) fn current_add_map_action(&self) -> Option<AddMapAction> {
        #[cfg(feature = "milgraphics")]
        {
            let graphic = self.graphic_meta.read();
            if graphic.mode != GraphicMode::None {
                return Some(AddMapAction::MilGraphicPreset {
                    sidc: graphic.state.graphic.sidc().to_owned(),
                    label: graphic.state.graphic.label().to_owned(),
                    min_points: graphic.state.graphic.min_points(),
                });
            }
            drop(graphic);
        }

        let drawing = self.drawing.read();
        if drawing.mode != DrawMode::None {
            let drawing_kind = match drawing.mode {
                DrawMode::Rectangle => AddMapDrawing::Rectangle,
                DrawMode::Circle => AddMapDrawing::Circle,
                DrawMode::Ellipse => AddMapDrawing::Ellipse,
                DrawMode::Shape => AddMapDrawing::Shape,
                DrawMode::Freehand => AddMapDrawing::Freehand,
                DrawMode::Line => AddMapDrawing::Line,
                DrawMode::None => return None,
            };
            return Some(AddMapAction::DrawingPreset {
                drawing: drawing_kind,
                rgba: drawing.style.color.to_array(),
                fill: drawing.style.fill,
                stroke_width: drawing.style.stroke_width,
            });
        }
        drop(drawing);

        let marker = self.marker_meta.read();
        match marker.mode {
            MarkerMode::Dot => Some(AddMapAction::QuickMarker {
                rgba: marker.style.color.to_array(),
            }),
            MarkerMode::Text if !has_map_text(&marker.text_value) => None,
            MarkerMode::Text => Some(AddMapAction::QuickText {
                rgba: marker.style.color.to_array(),
                value: marker.text_value.clone(),
                size: marker.text_size.wire_value(),
            }),
            MarkerMode::MilSymbol => {
                let builder = marker.milsymbol_builder.clone().unwrap_or_default();
                Some(AddMapAction::MilSymbolPreset {
                    sidc: marker.sidc.clone().unwrap_or_else(|| builder.to_sidc()),
                    label: "MilSymbol".to_owned(),
                    text_fields: builder.text.to_map(),
                })
            }
            MarkerMode::PhosphorIcon => Some(AddMapAction::PhosphorIconPreset {
                name: marker
                    .phosphor_icon
                    .clone()
                    .unwrap_or_else(|| "map-pin".to_owned()),
                label: marker.phosphor_label.clone(),
                label_rgba: Some(marker.phosphor_label_color.to_array()),
                label_size: marker.phosphor_label_size.wire_value(),
                size_points: MapSymbolSize::FeaturePhosphorIcon.points() as u32,
                rgba: marker.style.color.to_array(),
            }),
            MarkerMode::VehicleModel => Some(AddMapAction::PhosphorIconPreset {
                name: marker
                    .phosphor_icon
                    .clone()
                    .unwrap_or_else(|| "felrax-vehicle-model:v1/aircraft/0/A-10".to_owned()),
                label: marker
                    .phosphor_icon
                    .as_deref()
                    .and_then(VehicleModelIdentity::from_icon_identifier)
                    .map(|model| model.map_label().to_owned())
                    .unwrap_or_else(|| marker.phosphor_label.clone()),
                label_rgba: Some(marker.phosphor_label_color.to_array()),
                label_size: marker.phosphor_label_size.wire_value(),
                size_points: MapSymbolSize::FeatureVehicleModel.points() as u32,
                rgba: marker.style.color.to_array(),
            }),
            MarkerMode::Image => marker.image.as_ref().map(|_| AddMapAction::ImagePreset),
            MarkerMode::None => None,
        }
    }

    pub(super) fn dismiss(&self) {
        let mut menu = self.menu_state.write();

        menu.show_draw_selection = false;
        menu.show_marker_selection = false;
        self.cancel_drawing();
        self.marker_meta.write().cancel();
        self.cancel_graphic();
    }

    pub(super) fn close_all(&self) {
        self.dismiss();
        self.cancel_drawing();
        self.marker_meta.write().cancel();
        self.cancel_graphic();
    }
}
