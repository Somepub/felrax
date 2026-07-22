use crate::ui::components::tokens::*;
mod areas;
mod lines;
mod points;

use crate::{
    UiStateHandle,
    ui::components::{
        ChoiceChip, ComponentButtons, ComponentIcons, ComponentLayout, ComponentNavigation,
        ComponentSelection, DEFAULT_HEADER_H, NavRailItem, ResponsivePanel, UiIcon, UiTheme,
        paint_portrait_handle,
    },
};
use eframe::egui::{
    self, Align, Align2, FontId, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, Ui, UiBuilder, pos2, vec2,
};
use felrax_core::{
    map::{
        DrawMode, DrawingStateHandle, GraphicMetaHandle, GraphicMode, MarkerMode, MarkerStateHandle,
    },
    milgraphics::GraphicSidc,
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
        }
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
        let header_rect =
            Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + DEFAULT_HEADER_H));

        let active_status = self.active_placement_status();
        let status_height = if active_status.is_some() { 30.0 } else { 0.0 };
        let status_rect = Rect::from_min_max(
            pos2(rect.left(), header_rect.bottom()),
            pos2(rect.right(), header_rect.bottom() + status_height),
        );
        let body_rect = Rect::from_min_max(pos2(rect.left(), status_rect.bottom()), rect.max);

        self.show_header(ui, header_rect, theme, tab);
        if let Some(status) = active_status {
            self.show_active_status(ui, status_rect, theme, &status);
        }
        self.show_body(ui, body_rect, theme, tab);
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

    fn show_header(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, tab: FeatureType) {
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
            "Add to Map",
            FontId::proportional(FHEADER),
            theme.text,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 10.0, rect.top() + 49.0),
            Align2::LEFT_CENTER,
            self.subtitle(tab),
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
            self.close_all();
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
    ) -> bool {
        ComponentSelection::choice_chip(
            ui,
            theme,
            ("feature_tools_chip", label, active),
            ChoiceChip {
                width,
                height: TOOL_CHIP_H,
            },
            label,
            icon,
            active,
        )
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
