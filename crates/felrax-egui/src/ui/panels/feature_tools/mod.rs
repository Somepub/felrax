use crate::ui::components::tokens::*;
mod actions;
mod areas;
mod lines;
mod points;
mod preview;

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
use preview::{
    action_display_label, action_icon_fallback, feature_preview_chip, graphic_icon,
    paint_drag_preview, paint_feature_preview, paint_sidebar_drag_grip, style_row,
};
pub(crate) use preview::{add_map_action_color, paint_add_map_action_preview};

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
}
