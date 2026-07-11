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
            self.set_tab_flags(*tab);
        }
    }

    fn show_main(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, tab: FeatureType) {
        let header_rect =
            Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + DEFAULT_HEADER_H));

        let body_rect = Rect::from_min_max(pos2(rect.left(), header_rect.bottom()), rect.max);

        self.show_header(ui, header_rect, theme, tab);
        self.show_body(ui, body_rect, theme, tab);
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

                        self.placement_hint(ui, theme, tab);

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
                    MarkerMode::None => "MilSymbol",
                };

                format!("Marker · {marker}")
            }
            FeatureType::Lines => "Draw · Lines".to_owned(),
            FeatureType::Areas => "Draw · Areas".to_owned(),
        }
    }

    fn placement_hint(&self, ui: &mut Ui, theme: UiTheme, tab: FeatureType) {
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
            if min_points <= 1 {
                hint_line(ui, theme, &format!("{label}: click map to place"));
            } else {
                hint_line(
                    ui,
                    theme,
                    &format!("{label}: {pending}/{min_points} points placed"),
                );
            }

            ui.add_space(S16);
            ui.ctx().request_repaint();
            return;
        }

        let drawing = self.drawing.read();

        if drawing.mode != DrawMode::None {
            let needed = match drawing.mode {
                DrawMode::Rectangle | DrawMode::Circle => 2,
                DrawMode::None => 0,
            };

            let placed = usize::from(drawing.first_point.is_some());

            hint_line(
                ui,
                theme,
                &format!("{}: {placed}/{needed} points placed", drawing.mode.as_str()),
            );

            ui.add_space(S16);
            ui.ctx().request_repaint();
            return;
        }

        let marker_mode = self.marker_meta.read().mode;

        if marker_mode != MarkerMode::None && tab == FeatureType::Points {
            let label = match marker_mode {
                MarkerMode::Dot => "Dot",
                MarkerMode::Text => "Text",
                MarkerMode::MilSymbol => "MilSymbol",
                MarkerMode::None => "",
            };

            hint_line(ui, theme, &format!("{label}: click map to place"));
            ui.add_space(S16);
        }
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
        &self,
        ui: &mut Ui,
        graphics: &[GraphicSidc],
        active_graphic: Option<GraphicSidc>,
        theme: UiTheme,
    ) {
        let chip_width = self.three_col_width(ui);
        let mut index = 0;

        while index < graphics.len() {
            ui.horizontal(|ui| {
                for column in 0..3 {
                    if let Some(graphic) = graphics.get(index + column).copied() {
                        if self.choice_chip(
                            ui,
                            chip_width,
                            short_graphic_label(graphic.label()),
                            graphic_icon(graphic),
                            active_graphic == Some(graphic),
                            theme,
                        ) {
                            self.start_graphic(graphic);
                        }
                    } else {
                        ui.allocate_exact_size(vec2(chip_width, 38.0), Sense::hover());
                    }
                }
            });

            index += 3;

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
                height: 38.0,
            },
            label,
            icon,
            active,
        )
    }

    fn three_col_width(&self, ui: &Ui) -> f32 {
        let gap = ui.spacing().item_spacing.x;

        ((ui.available_width() - gap * 2.0) / 3.0).floor().max(1.0)
    }

    fn select_dot(&self) {
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_dot();
    }

    fn select_text(&self) {
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_text();
    }

    fn select_mil_symbol(&self) {
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_mil_symbol();
    }

    fn start_drawing(&self, mode: DrawMode) {
        self.marker_meta.write().cancel();
        self.cancel_graphic();
        self.drawing.write().start(mode);
    }

    fn start_graphic(&self, graphic: GraphicSidc) {
        self.marker_meta.write().cancel();
        self.cancel_drawing();

        let mut meta = self.graphic_meta.write();

        meta.reset();
        meta.state.graphic = graphic;
        meta.mode = GraphicMode::Placing;
    }

    fn cancel_drawing(&self) {
        self.drawing.write().cancel();
    }

    fn cancel_graphic(&self) {
        let mut meta = self.graphic_meta.write();

        meta.mode = GraphicMode::None;
        meta.reset();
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

fn hint_line(ui: &mut Ui, theme: UiTheme, text: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).size(FS).color(theme.text_muted));
    });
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

fn short_graphic_label(label: &str) -> &str {
    match label {
        "Point of Interest" => "Point of ...",
        "CBRN Point" => "CBRN P...",
        "Phase Line" => "Phase...",
        "Line of Contact" => "Line...",
        "Final Coord Line" => "Final...",
        "Limit of Advance" => "Limit...",
        "Line of Departure" => "Depart...",
        "Axis of Advance" => "Axis...",
        "Direction of Attack" => "Attack...",
        "Assembly Area" => "Assembly",
        "Engagement Area" => "Engage...",
        "Fortified Area" => "Fortified",
        "Extraction Zone" => "Extract...",
        "Landing Zone" => "Landing",
        "Pickup Zone" => "Pickup",
        "Obstacle Zone" => "Obstacle",
        other => other,
    }
}
