use crate::ui::components::tokens::*;
mod areas;
mod lines;
mod points;

use crate::{
    UiStateHandle,
    ui::components::{
        ComponentButtons, ComponentIcons, ComponentLayout, ComponentMedia, ComponentNavigation,
        DEFAULT_HEADER_H, NavRailItem, ResponsivePanel, UiIcon, UiTheme, paint_portrait_handle,
    },
    ui::widgets::{AddMapAction, AddMapDrawing},
};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea,
    Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2,
};
use felrax_core::{
    map::{
        DrawMode, DrawingStateHandle, GraphicMetaHandle, GraphicMode, MarkerMode, MarkerStateHandle,
    },
    milgraphics::GraphicSidc,
    milsymbol::{Affiliation, MilSymbol},
};

const NAV_W: f32 = 54.0;
const TOOL_CHIP_H: f32 = 48.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FeatureType {
    Points,
    Lines,
    Areas,
}

const NAV_ITEMS: [NavRailItem<FeatureType>; 3] = [
    NavRailItem {
        value: FeatureType::Points,
        icon: UiIcon::Circle,
        label: "Points",
    },
    NavRailItem {
        value: FeatureType::Lines,
        icon: UiIcon::Line,
        label: "Lines",
    },
    NavRailItem {
        value: FeatureType::Areas,
        icon: UiIcon::Rect,
        label: "Areas",
    },
];

pub struct FeatureToolsPanel {
    menu_state: UiStateHandle,
    drawing: DrawingStateHandle,
    graphic_meta: GraphicMetaHandle,
    marker_meta: MarkerStateHandle,
    options_scroll_requested: bool,
    mode: FeatureToolsMode,
    picker_result: Option<FeatureToolsPickerResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeatureToolsMode {
    Placement,
    AddMapPicker,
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
    ) -> Self {
        Self {
            menu_state,
            drawing,
            graphic_meta,
            marker_meta,
            options_scroll_requested: false,
            mode: FeatureToolsMode::Placement,
            picker_result: None,
        }
    }

    pub fn start_add_map_picker(&mut self) {
        self.cancel_active_placement();
        self.mode = FeatureToolsMode::AddMapPicker;
        self.picker_result = None;
    }

    pub fn take_picker_result(&mut self) -> Option<FeatureToolsPickerResult> {
        self.picker_result.take()
    }

    pub fn picker_preview_action(&self) -> Option<AddMapAction> {
        (self.mode == FeatureToolsMode::AddMapPicker)
            .then(|| self.current_add_map_action())
            .flatten()
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.wants_show() {
            let drawing_active = self.drawing.read().mode != DrawMode::None;
            let marker_active = self.marker_meta.read().mode != MarkerMode::None;
            let graphic_active = self.graphic_meta.read().mode != GraphicMode::None;

            if drawing_active || marker_active || graphic_active {
                self.cancel_drawing();
                self.marker_meta.write().cancel();
                self.cancel_graphic();
            }
            return;
        }

        let tab_id = Id::new("feature_tools_selected_tab");
        let default_tab = self.default_tab();

        let mut tab = ui
            .ctx()
            .data(|data| data.get_temp(tab_id).unwrap_or(default_tab));

        if self.mode == FeatureToolsMode::AddMapPicker {
            let screen = ui.ctx().content_rect();
            egui::Area::new(Id::new("feature_tools_picker_backdrop"))
                .order(egui::Order::Middle)
                .fixed_pos(screen.min)
                .show(ui.ctx(), |ui| {
                    ui.set_min_size(screen.size());
                    let rect = Rect::from_min_size(ui.min_rect().min, screen.size());
                    ui.interact(
                        rect,
                        Id::new("feature_tools_picker_block_map"),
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

            let rail_rect = Rect::from_min_max(full.min, pos2(full.left() + NAV_W, full.bottom()));
            let main_rect = Rect::from_min_max(pos2(rail_rect.right(), full.top()), full.max);

            self.show_nav_rail(ui, rail_rect, theme, &mut tab);
            self.show_main(ui, main_rect, theme, tab);
        });

        ui.ctx().data_mut(|data| data.insert_temp(tab_id, tab));
    }

    fn wants_show(&self) -> bool {
        let menu = self.menu_state.read();

        menu.show_marker_selection || menu.show_draw_selection
    }

    fn default_tab(&self) -> FeatureType {
        let menu = self.menu_state.read();

        if menu.show_marker_selection {
            FeatureType::Points
        } else if menu.show_draw_selection {
            FeatureType::Lines
        } else if self.graphic_meta.read().mode != GraphicMode::None {
            FeatureType::Areas
        } else {
            FeatureType::Points
        }
    }

    fn set_tab_flags(&self, tab: FeatureType) {
        let mut menu = self.menu_state.write();

        match tab {
            FeatureType::Points => {
                menu.show_marker_selection = true;
                menu.show_draw_selection = false;
            }
            FeatureType::Lines | FeatureType::Areas => {
                menu.show_marker_selection = false;
                menu.show_draw_selection = true;
            }
        }
    }

    fn show_nav_rail(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, tab: &mut FeatureType) {
        if ComponentNavigation::icon_rail(ui, rect, theme, tab, &NAV_ITEMS) {
            self.cancel_drawing();
            self.marker_meta.write().cancel();
            self.cancel_graphic();
            self.set_tab_flags(*tab);
        }
    }

    fn show_main(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, tab: FeatureType) {
        let add_map_picker = self.mode == FeatureToolsMode::AddMapPicker;
        let header_rect =
            Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + DEFAULT_HEADER_H));

        let active_status = (!add_map_picker)
            .then(|| self.active_placement_status())
            .flatten();
        let status_height = if active_status.is_some() { 30.0 } else { 0.0 };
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

        self.show_header(ui, header_rect, theme, tab, add_map_picker);
        if let Some(status) = active_status {
            self.show_active_status(ui, status_rect, theme, &status);
        }
        self.show_body(ui, body_rect, theme, tab);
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
            cancel_rect,
            theme,
            "Cancel",
            Id::new("feature_tools_picker_cancel"),
            crate::ui::components::ButtonVariant::Secondary,
            crate::ui::components::ButtonContent::Text,
            true,
        ) {
            self.finish_picker(FeatureToolsPickerResult::Cancelled);
            return;
        }

        let selected = self.current_add_map_action();
        if ComponentButtons::button(
            ui,
            save_rect,
            theme,
            "Save",
            Id::new("feature_tools_picker_save"),
            crate::ui::components::ButtonVariant::Primary,
            crate::ui::components::ButtonContent::Text,
            selected.is_some(),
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
                FontId::proportional(9.0),
                alert,
            );
        if ComponentButtons::button(
            ui,
            cancel_rect,
            theme,
            "Cancel",
            Id::new("feature_tools_cancel_placement"),
            crate::ui::components::ButtonVariant::Secondary,
            crate::ui::components::ButtonContent::Text,
            true,
        ) {
            self.cancel_active_placement();
        }
    }

    fn show_header(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        tab: FeatureType,
        add_map_picker: bool,
    ) {
        let mut header_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Min)),
        );

        header_ui.painter().rect_filled(rect, 0.0, theme.header);

        header_ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(SW, theme.border_soft),
        );

        let icon_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 21.0),
            vec2(34.0, 34.0),
        );

        header_ui
            .painter()
            .rect_filled(icon_rect, 8.0, theme.primary_soft);

        header_ui.painter().rect_stroke(
            icon_rect,
            8.0,
            Stroke::new(SW, theme.border),
            egui::StrokeKind::Inside,
        );

        ComponentIcons::paint(
            &mut header_ui,
            icon_rect.center(),
            UiIcon::Shield,
            theme.text,
            15.0,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 10.0, rect.top() + 30.0),
            Align2::LEFT_CENTER,
            if add_map_picker {
                "Choose Item"
            } else {
                "Add to Map"
            },
            FontId::proportional(FHEADER),
            theme.text,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 10.0, rect.top() + 49.0),
            Align2::LEFT_CENTER,
            if add_map_picker {
                "Configure it, then Save".to_owned()
            } else {
                self.subtitle(tab)
            },
            FontId::proportional(FS),
            theme.text_muted,
        );

        let close_rect = Rect::from_min_size(
            pos2(rect.right() - 52.0, rect.top() + 22.0),
            vec2(36.0, 36.0),
        );

        if ComponentButtons::icon_button(
            &mut header_ui,
            close_rect,
            theme,
            UiIcon::Close,
            Id::new("feature_tools_close"),
        ) {
            if add_map_picker {
                self.finish_picker(FeatureToolsPickerResult::Cancelled);
            } else {
                self.close_all();
            }
        }
    }

    fn show_body(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, tab: FeatureType) {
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
                right: 34,
                top: 14,
                bottom: 18,
            })
            .show(&mut body_ui, |ui| {
                let body_width = (rect.width() - 50.0).max(0.0);

                ui.set_min_width(body_width);
                ui.set_max_width(body_width);

                ScrollArea::vertical()
                    .id_salt("feature_tools_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        match tab {
                            FeatureType::Points => self.points_body(ui, theme),
                            FeatureType::Lines => self.lines_body(ui, theme),
                            FeatureType::Areas => self.areas_body(ui, theme),
                        }

                        if self.marker_meta.read().mode != MarkerMode::MilSymbol
                            && let Some(action) = self.current_add_map_action()
                        {
                            ui.add_space(22.0);
                            self.show_action_preview(ui, theme, action);
                        }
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
                        ui.allocate_exact_size(vec2(86.0, 86.0), Sense::hover());
                    ui.painter()
                        .rect_filled(preview_rect, 8.0, theme.primary_soft);
                    paint_feature_preview(
                        ui,
                        preview_rect.shrink(8.0),
                        &action,
                        action_icon_fallback(&action),
                        theme.text,
                    );

                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new(action_display_label(&action))
                                .size(13.0)
                                .strong()
                                .color(theme.text),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Drag grip to Smart Sidebar")
                                .size(10.0)
                                .color(theme.text_muted),
                        );
                    });

                    ui.add_space(6.0);
                    let drag_id =
                        Id::new(("feature_tools_lower_preview", action_display_label(&action)));
                    let drag_action = action.clone();
                    ui.dnd_drag_source(drag_id, action, |ui| {
                        if ui.ctx().is_being_dragged(drag_id) {
                            let (preview_rect, _) =
                                ui.allocate_exact_size(vec2(86.0, 86.0), Sense::hover());
                            paint_drag_preview(ui, preview_rect, &drag_action, theme);
                        } else {
                            let (grip_rect, _) =
                                ui.allocate_exact_size(vec2(22.0, 86.0), Sense::hover());
                            paint_sidebar_drag_grip(ui, grip_rect, theme.text);
                        }
                    });
                });
            });
    }

    fn subtitle(&self, tab: FeatureType) -> String {
        match tab {
            FeatureType::Points => {
                let marker = match self.marker_meta.read().mode {
                    MarkerMode::Dot => "Dot",
                    MarkerMode::Text => "Text",
                    MarkerMode::MilSymbol => "MilSymbol",
                    MarkerMode::None => "Markers",
                };

                format!("Marker · {marker}")
            }
            FeatureType::Lines => "Draw · Lines".to_owned(),
            FeatureType::Areas => "Draw · Areas".to_owned(),
        }
    }

    fn active_placement_status(&self) -> Option<String> {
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
            let needed = match drawing.mode {
                DrawMode::Rectangle | DrawMode::Circle => 2,
                DrawMode::None => 0,
            };

            let placed = usize::from(drawing.first_point.is_some());

            return Some(format!(
                "ADDING {} — {placed}/{needed} POINTS",
                drawing.mode.as_str().to_uppercase()
            ));
        }

        let marker_mode = self.marker_meta.read().mode;

        if marker_mode != MarkerMode::None {
            let label = match marker_mode {
                MarkerMode::Dot => "Dot",
                MarkerMode::Text => "Text",
                MarkerMode::MilSymbol => "MilSymbol",
                MarkerMode::None => "",
            };

            return Some(format!(
                "ADDING {} — MAP PLACEMENT ACTIVE",
                label.to_uppercase()
            ));
        }

        None
    }

    fn active_graphic(&self) -> Option<GraphicSidc> {
        let graphic = self.graphic_meta.read();

        if graphic.mode == GraphicMode::None {
            None
        } else {
            Some(graphic.state.graphic)
        }
    }

    fn graphic_grid(
        &mut self,
        ui: &mut Ui,
        graphics: &[GraphicSidc],
        active_graphic: Option<GraphicSidc>,
        theme: UiTheme,
    ) {
        let chip_width = self.two_col_width(ui);
        let mut index = 0;

        while index < graphics.len() {
            ui.horizontal(|ui| {
                for column in 0..2 {
                    if let Some(graphic) = graphics.get(index + column).copied() {
                        if self.choice_chip(
                            ui,
                            chip_width,
                            graphic.label(),
                            graphic_icon(graphic),
                            active_graphic == Some(graphic),
                            theme,
                            AddMapAction::MilGraphicPreset {
                                sidc: graphic.sidc().to_owned(),
                                label: graphic.label().to_owned(),
                                min_points: graphic.min_points(),
                            },
                        ) {
                            self.start_graphic(graphic);
                        }
                    } else {
                        ui.allocate_exact_size(vec2(chip_width, TOOL_CHIP_H), Sense::hover());
                    }
                }
            });

            index += 2;

            if index < graphics.len() {
                ui.add_space(S10);
            }
        }
    }

    fn section(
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

    fn choice_chip(
        &self,
        ui: &mut Ui,
        width: f32,
        label: &str,
        icon: UiIcon,
        active: bool,
        theme: UiTheme,
        drag_action: AddMapAction,
    ) -> bool {
        let drag_action = if matches!(drag_action, AddMapAction::QuickMilSymbol) {
            let marker = self.marker_meta.read();
            let builder = marker.milsymbol_builder.clone().unwrap_or_default();
            AddMapAction::MilSymbolPreset {
                sidc: marker.sidc.clone().unwrap_or_else(|| builder.to_sidc()),
                label: label.to_owned(),
                text_fields: builder.text.to_map(),
                standard: builder.standard.wire_value(),
            }
        } else {
            drag_action
        };

        feature_preview_chip(ui, theme, label, icon, active, width, &drag_action)
    }

    fn two_col_width(&self, ui: &Ui) -> f32 {
        let gap = ui.spacing().item_spacing.x;

        ((ui.available_width() - gap) / 2.0).floor().max(1.0)
    }

    fn select_dot(&mut self) {
        if self.marker_meta.read().mode == MarkerMode::Dot {
            self.marker_meta.write().cancel();
            return;
        }
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_dot();
        self.options_scroll_requested = true;
    }

    fn select_text(&mut self) {
        if self.marker_meta.read().mode == MarkerMode::Text {
            self.marker_meta.write().cancel();
            return;
        }
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_text();
        self.options_scroll_requested = true;
    }

    fn select_mil_symbol(&mut self) {
        if self.marker_meta.read().mode == MarkerMode::MilSymbol {
            self.marker_meta.write().cancel();
            return;
        }
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_mil_symbol();
        self.options_scroll_requested = true;
    }

    fn start_drawing(&mut self, mode: DrawMode) {
        if self.drawing.read().mode == mode {
            self.cancel_drawing();
            return;
        }
        self.marker_meta.write().cancel();
        self.cancel_graphic();
        self.drawing.write().start(mode);
        self.options_scroll_requested = true;
    }

    fn start_graphic(&mut self, graphic: GraphicSidc) {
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

    fn scroll_to_options_if_requested(&mut self, ui: &mut Ui, options_start: eframe::egui::Pos2) {
        if std::mem::take(&mut self.options_scroll_requested) {
            ui.scroll_to_rect(
                Rect::from_min_size(options_start, vec2(ui.available_width(), 1.0)),
                Some(Align::Min),
            );
        }
    }

    fn cancel_drawing(&self) {
        self.drawing.write().cancel();
    }

    fn cancel_graphic(&self) {
        let mut meta = self.graphic_meta.write();

        meta.mode = GraphicMode::None;
        meta.reset();
    }

    fn cancel_active_placement(&mut self) {
        self.cancel_drawing();
        self.marker_meta.write().cancel();
        self.cancel_graphic();
        self.options_scroll_requested = false;
    }

    fn current_add_map_action(&self) -> Option<AddMapAction> {
        let graphic = self.graphic_meta.read();
        if graphic.mode != GraphicMode::None {
            return Some(AddMapAction::MilGraphicPreset {
                sidc: graphic.state.graphic.sidc().to_owned(),
                label: graphic.state.graphic.label().to_owned(),
                min_points: graphic.state.graphic.min_points(),
            });
        }
        drop(graphic);

        let drawing = self.drawing.read();
        if drawing.mode != DrawMode::None {
            let drawing_kind = match drawing.mode {
                DrawMode::Rectangle => AddMapDrawing::Rectangle,
                DrawMode::Circle => AddMapDrawing::Circle,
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
            MarkerMode::Text => Some(AddMapAction::QuickText {
                rgba: marker.style.color.to_array(),
            }),
            MarkerMode::MilSymbol => {
                let builder = marker.milsymbol_builder.clone().unwrap_or_default();
                Some(AddMapAction::MilSymbolPreset {
                    sidc: marker.sidc.clone().unwrap_or_else(|| builder.to_sidc()),
                    label: "MilSymbol".to_owned(),
                    text_fields: builder.text.to_map(),
                    standard: builder.standard.wire_value(),
                })
            }
            MarkerMode::None => None,
        }
    }

    fn dismiss(&self) {
        let mut menu = self.menu_state.write();

        menu.show_draw_selection = false;
        menu.show_marker_selection = false;
        self.cancel_drawing();
        self.marker_meta.write().cancel();
        self.cancel_graphic();
    }

    fn close_all(&self) {
        self.dismiss();
        self.cancel_drawing();
        self.marker_meta.write().cancel();
        self.cancel_graphic();
    }
}

fn style_row(ui: &mut Ui, theme: UiTheme, label: &str, add_contents: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);

        ui.add_sized(
            [76.0, 22.0],
            egui::Label::new(RichText::new(label).size(13.0).color(theme.text_muted)),
        );

        add_contents(ui);
    });
}

fn graphic_icon(graphic: GraphicSidc) -> UiIcon {
    match graphic {
        GraphicSidc::Target => UiIcon::Target,
        GraphicSidc::PointOfInterest => UiIcon::Pin,
        GraphicSidc::CbrnPoint => UiIcon::Cbrn,
        _ if graphic.is_area() => UiIcon::Rect,
        _ => UiIcon::Line,
    }
}

fn action_display_label(action: &AddMapAction) -> &str {
    match action {
        AddMapAction::AddObject => "Add object",
        AddMapAction::QuickMarker { .. } => "Dot",
        AddMapAction::QuickText { .. } => "Text",
        AddMapAction::QuickMilSymbol | AddMapAction::MilSymbolPreset { .. } => "MilSymbol",
        AddMapAction::DrawingPreset { drawing, .. } => match drawing {
            AddMapDrawing::Rectangle => "Rectangle",
            AddMapDrawing::Circle => "Circle",
        },
        AddMapAction::MilGraphicPreset { label, .. } => label,
    }
}

fn action_icon_fallback(action: &AddMapAction) -> UiIcon {
    match action {
        AddMapAction::AddObject => UiIcon::Plus,
        AddMapAction::QuickMarker { .. } => UiIcon::Circle,
        AddMapAction::QuickText { .. } => UiIcon::Text,
        AddMapAction::QuickMilSymbol | AddMapAction::MilSymbolPreset { .. } => {
            UiIcon::MilSymbolInfantry
        }
        AddMapAction::DrawingPreset {
            drawing: AddMapDrawing::Rectangle,
            ..
        } => UiIcon::Rect,
        AddMapAction::DrawingPreset {
            drawing: AddMapDrawing::Circle,
            ..
        } => UiIcon::Circle,
        AddMapAction::MilGraphicPreset { min_points: 1, .. } => UiIcon::Target,
        AddMapAction::MilGraphicPreset { min_points, .. } if *min_points >= 3 => UiIcon::Rect,
        AddMapAction::MilGraphicPreset { .. } => UiIcon::Line,
    }
}

fn feature_preview_chip(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    fallback_icon: UiIcon,
    active: bool,
    width: f32,
    action: &AddMapAction,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(width, TOOL_CHIP_H), Sense::hover());
    let response = ui.interact(
        rect,
        Id::new(("feature_tools_chip", label, active)),
        Sense::click(),
    );
    let fill = if active {
        theme.primary
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        theme.secondary
    };
    let text_color = if active {
        theme.primary_text
    } else {
        theme.text
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, if active { theme.primary } else { theme.border }),
        egui::StrokeKind::Inside,
    );

    let preview_rect =
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(25.0, 25.0));
    paint_feature_preview(ui, preview_rect, action, fallback_icon, text_color);

    let grip_rect =
        Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(22.0, 34.0));
    let mut grip_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(grip_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let drag_id = Id::new(("feature_tools_sidebar_grip", label));
    let drag = grip_ui.dnd_drag_source(drag_id, action.clone(), |ui| {
        if ui.ctx().is_being_dragged(drag_id) {
            let (preview_rect, _) = ui.allocate_exact_size(vec2(76.0, 76.0), Sense::hover());
            paint_drag_preview(ui, preview_rect, action, theme);
        } else {
            let (drag_rect, _) = ui.allocate_exact_size(grip_rect.size(), Sense::hover());
            paint_sidebar_drag_grip(ui, drag_rect, text_color);
        }
    });
    let grip_clicked = drag.response.clicked();

    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 40.0, rect.top()),
        pos2(rect.right() - 28.0, rect.bottom()),
    );
    let galley = ui.painter().layout(
        label.to_owned(),
        FontId::proportional(13.0),
        text_color,
        text_rect.width(),
    );
    ui.painter().with_clip_rect(text_rect).galley(
        pos2(
            text_rect.left(),
            text_rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        text_color,
    );
    response.clicked() || grip_clicked
}

fn paint_sidebar_drag_grip(ui: &Ui, rect: Rect, color: Color32) {
    for row in 0..3 {
        for column in 0..2 {
            let center = pos2(
                rect.center().x + (column as f32 - 0.5) * 5.5,
                rect.center().y + (row as f32 - 1.0) * 5.5,
            );
            ui.painter().circle_filled(center, 1.35, color);
        }
    }
}

pub(crate) fn paint_add_map_action_preview(
    ui: &mut Ui,
    rect: Rect,
    action: &AddMapAction,
    color: Color32,
) {
    paint_feature_preview(ui, rect, action, action_icon_fallback(action), color);
}

pub(crate) fn add_map_action_color(action: &AddMapAction, fallback: Color32) -> Color32 {
    let rgba = match action {
        AddMapAction::QuickMarker { rgba }
        | AddMapAction::QuickText { rgba }
        | AddMapAction::DrawingPreset { rgba, .. } => Some(*rgba),
        _ => None,
    };
    if let Some(rgba) = rgba {
        return Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
    }

    let sidc = match action {
        AddMapAction::MilSymbolPreset { sidc, .. }
        | AddMapAction::MilGraphicPreset { sidc, .. } => Some(sidc.as_str()),
        AddMapAction::QuickMilSymbol => return Color32::from_rgb(0, 168, 220),
        _ => None,
    };
    sidc.map_or(fallback, |sidc| {
        match MilSymbol::new(sidc).metadata().affiliation {
            Affiliation::Friend => Color32::from_rgb(0, 168, 220),
            Affiliation::Hostile => Color32::from_rgb(255, 48, 49),
            Affiliation::Neutral => Color32::from_rgb(0, 226, 110),
            Affiliation::Unknown => Color32::from_rgb(235, 205, 45),
        }
    })
}

fn paint_drag_preview(ui: &mut Ui, rect: Rect, action: &AddMapAction, theme: UiTheme) {
    ui.painter()
        .rect_filled(rect, 10.0, theme.secondary.gamma_multiply(0.94));
    ui.painter().rect_stroke(
        rect,
        10.0,
        Stroke::new(1.5, theme.primary),
        egui::StrokeKind::Inside,
    );
    let color = add_map_action_color(action, theme.text);
    paint_add_map_action_preview(ui, rect.shrink(10.0), action, color);
}

fn paint_feature_preview(
    ui: &mut Ui,
    rect: Rect,
    action: &AddMapAction,
    fallback_icon: UiIcon,
    color: Color32,
) {
    let painter = ui.painter();
    let extent = rect.width().min(rect.height());
    let stroke = Stroke::new((extent * 0.055).clamp(1.4, 2.8), color);
    match action {
        AddMapAction::QuickMarker { .. } => {
            let radius = (extent * 0.17).clamp(4.2, 15.0);
            painter.circle_filled(rect.center(), radius, color);
            painter.circle_stroke(
                rect.center(),
                radius + (extent * 0.08).clamp(2.0, 6.0),
                Stroke::new(1.0, color.gamma_multiply(0.5)),
            );
        }
        AddMapAction::QuickText { .. } => {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "T",
                FontId::proportional((extent * 0.68).clamp(17.0, 48.0)),
                color,
            );
        }
        AddMapAction::MilSymbolPreset {
            sidc,
            text_fields,
            standard,
            ..
        } => {
            let symbol = felrax_core::felrax_message::MilSymbol {
                sidc: sidc.clone(),
                text_fields: text_fields.clone(),
                standard: *standard,
            };
            if let Some(texture) = super::map_objects::milsymbol_texture(ui, &symbol) {
                ComponentMedia::paint_texture_contained(
                    ui,
                    texture.id(),
                    texture.size_vec2(),
                    rect,
                    rect.size(),
                );
            } else {
                ComponentIcons::paint(
                    ui,
                    rect.center(),
                    UiIcon::MilSymbolInfantry,
                    color,
                    (extent * 0.76).clamp(20.0, 52.0),
                );
            }
        }
        AddMapAction::QuickMilSymbol => {
            ComponentIcons::paint(
                ui,
                rect.center(),
                UiIcon::MilSymbolInfantry,
                color,
                (extent * 0.76).clamp(20.0, 52.0),
            );
        }
        AddMapAction::DrawingPreset { drawing, fill, .. } => match drawing {
            crate::ui::widgets::AddMapDrawing::Rectangle => {
                if *fill {
                    painter.rect_filled(rect.shrink(3.0), 1.0, color.gamma_multiply(0.2));
                }
                painter.rect_stroke(rect.shrink(3.0), 1.0, stroke, egui::StrokeKind::Inside);
            }
            crate::ui::widgets::AddMapDrawing::Circle => {
                let radius = extent * 0.36;
                if *fill {
                    painter.circle_filled(rect.center(), radius, color.gamma_multiply(0.2));
                }
                painter.circle_stroke(rect.center(), radius, stroke);
            }
        },
        AddMapAction::MilGraphicPreset {
            sidc,
            label,
            min_points,
        } => paint_milgraphic_tool_preview(ui, rect, sidc, label, *min_points, color),
        AddMapAction::AddObject => {
            ComponentIcons::paint(ui, rect.center(), fallback_icon, color, 17.0);
        }
    }
}

fn paint_milgraphic_tool_preview(
    ui: &Ui,
    rect: Rect,
    sidc: &str,
    label: &str,
    min_points: usize,
    color: Color32,
) {
    let painter = ui.painter();
    let stroke = Stroke::new(1.6, color);
    if min_points == 1 {
        if sidc.contains("PT") {
            painter.circle_stroke(rect.center(), 7.0, stroke);
            painter.hline(rect.x_range(), rect.center().y, stroke);
            painter.vline(rect.center().x, rect.y_range(), stroke);
        } else if sidc.contains("POI") {
            painter.circle_stroke(rect.center_top() + vec2(0.0, 7.0), 4.0, stroke);
            painter.line_segment(
                [rect.center() - vec2(0.0, 2.0), rect.center_bottom()],
                stroke,
            );
        } else {
            let c = rect.center();
            painter.circle_stroke(c, 8.0, stroke);
            painter.line_segment([c - vec2(7.0, 4.0), c + vec2(7.0, 4.0)], stroke);
            painter.line_segment([c + vec2(7.0, -4.0), c - vec2(7.0, 4.0)], stroke);
        }
        return;
    }

    if min_points >= 3 {
        let area = vec![
            pos2(rect.left() + 2.0, rect.bottom() - 4.0),
            pos2(rect.left() + 6.0, rect.top() + 3.0),
            pos2(rect.right() - 3.0, rect.top() + 6.0),
            pos2(rect.right() - 1.0, rect.bottom() - 3.0),
        ];
        painter.add(Shape::convex_polygon(
            area,
            color.gamma_multiply(0.12),
            stroke,
        ));
        let abbreviation = label
            .split_whitespace()
            .filter_map(|part| part.chars().next())
            .take(2)
            .collect::<String>();
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            abbreviation,
            FontId::proportional(7.0),
            color,
        );
        return;
    }

    let points = vec![
        pos2(rect.left() + 1.0, rect.bottom() - 4.0),
        pos2(rect.center().x - 2.0, rect.top() + 5.0),
        pos2(rect.right() - 1.0, rect.center().y - 2.0),
    ];
    painter.add(Shape::line(points.clone(), stroke));
    if sidc.contains("AAA") || sidc.contains("DAT") {
        let tip = *points.last().unwrap_or(&rect.right_center());
        painter.line_segment([tip, tip - vec2(6.0, 4.0)], stroke);
        painter.line_segment([tip, tip - vec2(5.0, -5.0)], stroke);
    } else if sidc.contains("GLF") {
        for point in points {
            painter.circle_stroke(point, 2.0, Stroke::new(1.0, color));
        }
    }
}
