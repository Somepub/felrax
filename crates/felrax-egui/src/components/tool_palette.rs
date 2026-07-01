use crate::components::{UiStateHandle, milsymbol::MilSymbolBuilder};
use eframe::egui::{
    self, Align, Align2, Area, Color32, FontId, Frame, Id, Layout, Margin, Order, Rect, RichText,
    ScrollArea, Sense, Shape, Slider, Stroke, Ui, UiBuilder, color_picker, pos2, vec2,
};
use felrax_core::{
    map::handler::{
        drawing::{DrawMode, DrawingStateHandle},
        marker::{MarkerMode, MarkerStateHandle},
        milgraphic::{GraphicMetaHandle, GraphicMode},
    },
    milgraphics::GraphicSidc,
};

pub const TOOL_PALETTE_W: f32 = 468.0;

const NAV_W: f32 = 54.0;
const HEADER_H: f32 = 76.0;
const PORTRAIT_HEIGHT_FRACTION: f32 = 0.45;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PaletteTab {
    Points,
    Lines,
    Areas,
}

#[derive(Clone, Copy)]
enum PaletteIcon {
    Circle,
    Line,
    Rect,
    Text,
    Shield,
    Target,
    Pin,
    Cbrn,
}

#[derive(Clone, Copy)]
struct PaletteColors {
    bg: Color32,
    rail: Color32,
    header: Color32,
    chip: Color32,
    chip_hover: Color32,
    border: Color32,
    border_soft: Color32,
    text: Color32,
    text_muted: Color32,
    section: Color32,
    danger: Color32,
    danger_bg: Color32,
    danger_border: Color32,
    active_chip: Color32,
    active_chip_text: Color32,
    hint: Color32,
}

impl PaletteColors {
    fn v0() -> Self {
        Self {
            bg: Color32::from_rgb(18, 18, 18),
            rail: Color32::from_rgb(8, 9, 12),
            header: Color32::from_rgb(18, 18, 18),
            chip: Color32::from_rgb(34, 34, 34),
            chip_hover: Color32::from_rgb(43, 43, 43),
            border: Color32::from_rgb(54, 54, 54),
            border_soft: Color32::from_rgba_premultiplied(255, 255, 255, 18),
            text: Color32::from_rgb(245, 245, 245),
            text_muted: Color32::from_rgb(161, 161, 170),
            section: Color32::from_rgb(176, 190, 204),
            danger: Color32::from_rgb(255, 132, 140),
            danger_bg: Color32::from_rgb(58, 21, 27),
            danger_border: Color32::from_rgb(140, 56, 64),
            active_chip: Color32::from_rgb(235, 236, 238),
            active_chip_text: Color32::from_rgb(18, 18, 18),
            hint: Color32::from_rgb(190, 198, 208),
        }
    }
}

pub struct ToolPalette {
    menu_state: UiStateHandle,
    drawing: DrawingStateHandle,
    graphic_meta: GraphicMetaHandle,
    marker_meta: MarkerStateHandle,
}

impl ToolPalette {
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
            return;
        }

        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let colors = PaletteColors::v0();
        let portrait = screen.height() > screen.width();

        let panel_rect = if portrait {
            let height = (screen.height() * PORTRAIT_HEIGHT_FRACTION).clamp(300.0, screen.height());

            Rect::from_min_max(
                pos2(screen.left(), screen.bottom() - height),
                pos2(screen.right(), screen.bottom()),
            )
        } else {
            let width = TOOL_PALETTE_W.min(screen.width());

            Rect::from_min_max(
                pos2(screen.right() - width, screen.top()),
                pos2(screen.right(), screen.bottom()),
            )
        };

        let tab_id = Id::new("tool_palette_selected_tab");
        let default_tab = self.default_tab();
        let mut tab = ctx.data(|data| data.get_temp(tab_id).unwrap_or(default_tab));

        Area::new(Id::new("tool_palette_overlay"))
            .order(Order::Foreground)
            .fixed_pos(panel_rect.min)
            .show(&ctx, |ui| {
                ui.set_min_size(panel_rect.size());
                ui.set_max_size(panel_rect.size());

                Frame::new()
                    .fill(colors.bg)
                    .inner_margin(Margin::same(0))
                    .show(ui, |ui| {
                        ui.set_min_size(panel_rect.size());
                        ui.set_max_size(panel_rect.size());

                        let full = ui.max_rect();

                        if portrait {
                            let handle = Rect::from_center_size(
                                pos2(full.center().x, full.top() + 10.0),
                                vec2(42.0, 4.0),
                            );

                            ui.painter().rect_filled(
                                handle,
                                2.0,
                                Color32::from_rgba_premultiplied(255, 255, 255, 44),
                            );
                        }

                        let rail_rect =
                            Rect::from_min_max(full.min, pos2(full.left() + NAV_W, full.bottom()));

                        let main_rect =
                            Rect::from_min_max(pos2(rail_rect.right(), full.top()), full.max);

                        self.show_nav_rail(ui, rail_rect, colors, &mut tab);
                        self.show_main(ui, main_rect, colors, tab);
                    });
            });

        ctx.data_mut(|data| data.insert_temp(tab_id, tab));
    }

    fn wants_show(&self) -> bool {
        let menu = self.menu_state.read();

        menu.show_marker_selection
            || menu.show_draw_selection
            || self.marker_meta.read().mode != MarkerMode::None
            || self.drawing.read().mode != DrawMode::None
            || self.graphic_meta.read().mode != GraphicMode::None
    }

    fn default_tab(&self) -> PaletteTab {
        let menu = self.menu_state.read();

        if menu.show_marker_selection {
            PaletteTab::Points
        } else if menu.show_draw_selection {
            PaletteTab::Lines
        } else if self.graphic_meta.read().mode != GraphicMode::None {
            PaletteTab::Areas
        } else {
            PaletteTab::Points
        }
    }

    fn set_tab_flags(&self, tab: PaletteTab) {
        let mut menu = self.menu_state.write();

        match tab {
            PaletteTab::Points => {
                menu.show_marker_selection = true;
                menu.show_draw_selection = false;
            }
            PaletteTab::Lines | PaletteTab::Areas => {
                menu.show_marker_selection = false;
                menu.show_draw_selection = true;
            }
        }
    }

    fn show_nav_rail(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        colors: PaletteColors,
        tab: &mut PaletteTab,
    ) {
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Center)),
        );

        child.painter().rect_filled(rect, 0.0, colors.rail);
        child.add_space(14.0);

        if self.nav_button(
            &mut child,
            *tab == PaletteTab::Points,
            PaletteIcon::Circle,
            colors,
        ) {
            *tab = PaletteTab::Points;
            self.set_tab_flags(PaletteTab::Points);
        }

        child.add_space(20.0);

        if self.nav_button(
            &mut child,
            *tab == PaletteTab::Lines,
            PaletteIcon::Line,
            colors,
        ) {
            *tab = PaletteTab::Lines;
            self.set_tab_flags(PaletteTab::Lines);
        }

        child.add_space(20.0);

        if self.nav_button(
            &mut child,
            *tab == PaletteTab::Areas,
            PaletteIcon::Rect,
            colors,
        ) {
            *tab = PaletteTab::Areas;
            self.set_tab_flags(PaletteTab::Areas);
        }
    }

    fn show_main(&mut self, ui: &mut Ui, rect: Rect, colors: PaletteColors, tab: PaletteTab) {
        let header_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + HEADER_H));
        let body_rect = Rect::from_min_max(pos2(rect.left(), header_rect.bottom()), rect.max);

        self.show_header(ui, header_rect, colors, tab);

        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(body_rect)
                .layout(Layout::top_down(Align::Min)),
        );

        body_ui.painter().rect_filled(body_rect, 0.0, colors.bg);

        Frame::new()
            .fill(colors.bg)
            .inner_margin(Margin {
                left: 16,
                right: 34,
                top: 14,
                bottom: 18,
            })
            .show(&mut body_ui, |ui| {
                let body_width = (body_rect.width() - 50.0).max(0.0);

                ui.set_min_width(body_width);
                ui.set_max_width(body_width);

                ScrollArea::vertical()
                    .id_salt("tool_palette_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        self.placement_hint(ui, colors, tab);

                        match tab {
                            PaletteTab::Points => self.points_body(ui, colors),
                            PaletteTab::Lines => self.lines_body(ui, colors),
                            PaletteTab::Areas => self.areas_body(ui, colors),
                        }
                    });
            });
    }

    fn show_header(&mut self, ui: &mut Ui, rect: Rect, colors: PaletteColors, tab: PaletteTab) {
        let mut header_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Min)),
        );

        header_ui.painter().rect_filled(rect, 0.0, colors.header);
        header_ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, colors.border_soft),
        );

        let icon_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 21.0),
            vec2(34.0, 34.0),
        );

        header_ui
            .painter()
            .rect_filled(icon_rect, 8.0, Color32::from_rgb(43, 45, 51));

        header_ui.painter().rect_stroke(
            icon_rect,
            8.0,
            Stroke::new(1.0, colors.border),
            egui::StrokeKind::Inside,
        );

        self.paint_icon(
            &header_ui,
            icon_rect.center(),
            PaletteIcon::Shield,
            colors.text,
            15.0,
        );

        let title_pos = pos2(icon_rect.right() + 10.0, rect.top() + 30.0);
        let subtitle_pos = pos2(icon_rect.right() + 10.0, rect.top() + 49.0);

        header_ui.painter().text(
            title_pos,
            Align2::LEFT_CENTER,
            "Add to Map",
            FontId::proportional(15.0),
            colors.text,
        );

        let subtitle = match tab {
            PaletteTab::Points => {
                let marker = match self.marker_meta.read().mode {
                    MarkerMode::Dot => "Dot",
                    MarkerMode::Text => "Text",
                    MarkerMode::MilSymbol => "MilSymbol",
                    MarkerMode::None => "MilSymbol",
                };

                format!("Marker · {marker}")
            }
            PaletteTab::Lines => "Draw · Lines".to_owned(),
            PaletteTab::Areas => "Draw · Areas".to_owned(),
        };

        header_ui.painter().text(
            subtitle_pos,
            Align2::LEFT_CENTER,
            subtitle,
            FontId::proportional(12.0),
            colors.text_muted,
        );

        let cancel_rect = Rect::from_min_size(
            pos2(rect.right() - 98.0, rect.top() + 22.0),
            vec2(82.0, 32.0),
        );

        let response =
            header_ui.interact(cancel_rect, Id::new("tool_palette_cancel"), Sense::click());

        let cancel_fill = if response.hovered() {
            Color32::from_rgb(72, 28, 34)
        } else {
            colors.danger_bg
        };

        header_ui
            .painter()
            .rect_filled(cancel_rect, 8.0, cancel_fill);

        header_ui.painter().rect_stroke(
            cancel_rect,
            8.0,
            Stroke::new(1.0, colors.danger_border),
            egui::StrokeKind::Inside,
        );

        header_ui.painter().text(
            cancel_rect.center(),
            Align2::CENTER_CENTER,
            "×  Cancel",
            FontId::proportional(13.0),
            colors.danger,
        );

        if response.clicked() {
            self.close_all();
        }
    }

    fn placement_hint(&self, ui: &mut Ui, colors: PaletteColors, tab: PaletteTab) {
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
                hint_line(ui, colors, &format!("{label}: click map to place"));
            } else {
                hint_line(
                    ui,
                    colors,
                    &format!("{label}: {pending}/{min_points} points placed"),
                );
            }

            ui.add_space(16.0);
            ui.ctx().request_repaint();
            return;
        }

        let drawing = self.drawing.read();

        if drawing.mode != DrawMode::None {
            let needed = match drawing.mode {
                DrawMode::Rectangle | DrawMode::Circle => 2,
                DrawMode::None => 0,
            };

            let placed = if drawing.first_point.is_some() { 1 } else { 0 };

            hint_line(
                ui,
                colors,
                &format!("{}: {placed}/{needed} points placed", drawing.mode.as_str()),
            );

            ui.add_space(16.0);
            ui.ctx().request_repaint();
            return;
        }

        let marker_mode = self.marker_meta.read().mode;

        if marker_mode != MarkerMode::None && tab == PaletteTab::Points {
            let label = match marker_mode {
                MarkerMode::Dot => "Dot",
                MarkerMode::Text => "Text",
                MarkerMode::MilSymbol => "MilSymbol",
                MarkerMode::None => "",
            };

            hint_line(ui, colors, &format!("{label}: click map to place"));
            ui.add_space(16.0);
        }
    }

    fn points_body(&mut self, ui: &mut Ui, colors: PaletteColors) {
        let marker_mode = self.marker_meta.read().mode;

        self.section(ui, colors, "POINT TYPE", |this, ui| {
            ui.horizontal(|ui| {
                let chip_w = this.three_col_width(ui);

                if this.choice_chip(
                    ui,
                    chip_w,
                    "Dot",
                    PaletteIcon::Circle,
                    marker_mode == MarkerMode::Dot,
                    colors,
                ) {
                    this.select_dot();
                }

                if this.choice_chip(
                    ui,
                    chip_w,
                    "Text",
                    PaletteIcon::Text,
                    marker_mode == MarkerMode::Text,
                    colors,
                ) {
                    this.select_text();
                }

                if this.choice_chip(
                    ui,
                    chip_w,
                    "MilSym...",
                    PaletteIcon::Shield,
                    marker_mode == MarkerMode::MilSymbol,
                    colors,
                ) {
                    this.select_mil_symbol();
                }
            });
        });

        self.marker_style_body(ui, colors);

        ui.add_space(22.0);

        self.section(ui, colors, "TACTICAL POINTS", |this, ui| {
            let active_graphic = {
                let graphic = this.graphic_meta.read();

                if graphic.mode == GraphicMode::None {
                    None
                } else {
                    Some(graphic.state.graphic)
                }
            };

            ui.horizontal(|ui| {
                let chip_w = this.three_col_width(ui);

                for graphic in GraphicSidc::ALL_POINTS.iter().copied() {
                    if this.choice_chip(
                        ui,
                        chip_w,
                        short_graphic_label(graphic.label()),
                        graphic_icon(graphic),
                        active_graphic == Some(graphic),
                        colors,
                    ) {
                        this.start_graphic(graphic);
                    }
                }
            });
        });

        ui.add_space(22.0);

        if marker_mode == MarkerMode::MilSymbol {
            MilSymbolBuilder::new(self.marker_meta.clone()).show(ui);
        }
    }

    fn lines_body(&mut self, ui: &mut Ui, colors: PaletteColors) {
        let draw_mode = self.drawing.read().mode;

        self.section(ui, colors, "DRAWINGS", |this, ui| {
            let chip_w = this.three_col_width(ui);

            ui.horizontal(|ui| {
                if this.choice_chip(
                    ui,
                    chip_w,
                    "Rectangle",
                    PaletteIcon::Rect,
                    draw_mode == DrawMode::Rectangle,
                    colors,
                ) {
                    this.start_drawing(DrawMode::Rectangle);
                }

                if this.choice_chip(
                    ui,
                    chip_w,
                    "Circle",
                    PaletteIcon::Circle,
                    draw_mode == DrawMode::Circle,
                    colors,
                ) {
                    this.start_drawing(DrawMode::Circle);
                }

                ui.allocate_exact_size(vec2(chip_w, 38.0), Sense::hover());
            });
        });

        self.drawing_style_body(ui, colors);

        ui.add_space(22.0);

        self.section(ui, colors, "TACTICAL LINES", |this, ui| {
            this.graphic_grid(ui, GraphicSidc::ALL_LINES, colors);
        });
    }

    fn areas_body(&mut self, ui: &mut Ui, colors: PaletteColors) {
        self.section(ui, colors, "TACTICAL AREAS", |this, ui| {
            this.graphic_grid(ui, GraphicSidc::ALL_AREAS, colors);
        });
    }

    fn marker_style_body(&mut self, ui: &mut Ui, colors: PaletteColors) {
        let mode = self.marker_meta.read().mode;

        if !matches!(mode, MarkerMode::Dot | MarkerMode::Text) {
            return;
        }

        ui.add_space(22.0);

        self.section(ui, colors, "MARKER STYLE", |this, ui| {
            let style = this.marker_meta.read().style.clone();

            style_row(ui, colors, "Color", |ui| {
                let mut color = style.color;

                if color_picker::color_edit_button_srgba(
                    ui,
                    &mut color,
                    color_picker::Alpha::Opaque,
                )
                .changed()
                {
                    this.marker_meta.write().style.color = color;
                }
            });
        });
    }

    fn drawing_style_body(&mut self, ui: &mut Ui, colors: PaletteColors) {
        let mode = self.drawing.read().mode;

        if !matches!(mode, DrawMode::Rectangle | DrawMode::Circle) {
            return;
        }

        ui.add_space(22.0);

        self.section(ui, colors, "DRAWING STYLE", |this, ui| {
            let style = this.drawing.read().style.clone();

            style_row(ui, colors, "Color", |ui| {
                let mut color = style.color;

                if color_picker::color_edit_button_srgba(
                    ui,
                    &mut color,
                    color_picker::Alpha::Opaque,
                )
                .changed()
                {
                    this.drawing.write().style.color = color;
                }
            });

            ui.add_space(12.0);

            style_row(ui, colors, "Outline", |ui| {
                let mut stroke_width = style.stroke_width;

                if ui
                    .add_sized(
                        [240.0, 20.0],
                        Slider::new(&mut stroke_width, 1.0..=12.0)
                            .show_value(true)
                            .text("px"),
                    )
                    .changed()
                {
                    this.drawing.write().style.stroke_width = stroke_width;
                }
            });

            ui.add_space(12.0);

            style_row(ui, colors, "Fill", |ui| {
                let mut fill = style.fill;

                if ui.checkbox(&mut fill, "").changed() {
                    this.drawing.write().style.fill = fill;
                }
            });
        });
    }

    fn graphic_grid(&self, ui: &mut Ui, graphics: &[GraphicSidc], colors: PaletteColors) {
        let chip_w = self.three_col_width(ui);
        let mut idx = 0;

        let active_graphic = {
            let graphic = self.graphic_meta.read();

            if graphic.mode == GraphicMode::None {
                None
            } else {
                Some(graphic.state.graphic)
            }
        };

        while idx < graphics.len() {
            ui.horizontal(|ui| {
                for col in 0..3 {
                    if let Some(graphic) = graphics.get(idx + col).copied() {
                        if self.choice_chip(
                            ui,
                            chip_w,
                            short_graphic_label(graphic.label()),
                            graphic_icon(graphic),
                            active_graphic == Some(graphic),
                            colors,
                        ) {
                            self.start_graphic(graphic);
                        }
                    } else {
                        ui.allocate_exact_size(vec2(chip_w, 38.0), Sense::hover());
                    }
                }
            });

            idx += 3;

            if idx < graphics.len() {
                ui.add_space(10.0);
            }
        }
    }

    fn section(
        &mut self,
        ui: &mut Ui,
        colors: PaletteColors,
        title: &str,
        add_contents: impl FnOnce(&mut Self, &mut Ui),
    ) {
        ui.label(
            RichText::new(title)
                .size(12.0)
                .strong()
                .color(colors.section),
        );

        ui.add_space(10.0);
        add_contents(self, ui);
    }

    fn nav_button(
        &self,
        ui: &mut Ui,
        active: bool,
        icon: PaletteIcon,
        colors: PaletteColors,
    ) -> bool {
        let (rect, response) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::click());

        let fill = if active {
            Color32::from_rgb(35, 36, 40)
        } else if response.hovered() {
            Color32::from_rgb(23, 25, 30)
        } else {
            Color32::TRANSPARENT
        };

        ui.painter().rect_filled(rect, 10.0, fill);

        self.paint_icon(
            ui,
            rect.center(),
            icon,
            if active {
                colors.text
            } else {
                colors.text_muted
            },
            18.0,
        );

        response.clicked()
    }

    fn choice_chip(
        &self,
        ui: &mut Ui,
        width: f32,
        label: &str,
        icon: PaletteIcon,
        active: bool,
        colors: PaletteColors,
    ) -> bool {
        let (rect, response) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());

        let fill = if active {
            colors.active_chip
        } else if response.hovered() {
            colors.chip_hover
        } else {
            colors.chip
        };

        let text = if active {
            colors.active_chip_text
        } else {
            colors.text
        };

        let stroke = if active {
            Stroke::new(1.0, colors.active_chip)
        } else {
            Stroke::new(1.0, colors.border)
        };

        ui.painter().rect_filled(rect, 8.0, fill);
        ui.painter()
            .rect_stroke(rect, 8.0, stroke, egui::StrokeKind::Inside);

        self.paint_icon(
            ui,
            pos2(rect.left() + 22.0, rect.center().y),
            icon,
            text,
            14.0,
        );

        let text_rect = Rect::from_min_max(
            pos2(rect.left() + 40.0, rect.top()),
            pos2(rect.right() - 8.0, rect.bottom()),
        );

        ui.painter().with_clip_rect(text_rect).text(
            pos2(text_rect.left(), rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.5),
            text,
        );

        response.clicked()
    }

    fn three_col_width(&self, ui: &Ui) -> f32 {
        ((ui.available_width() - 16.0) / 3.0).max(96.0)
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
    }

    fn close_all(&self) {
        self.dismiss();
        self.cancel_drawing();
        self.marker_meta.write().cancel();
        self.cancel_graphic();
    }

    fn paint_icon(
        &self,
        ui: &Ui,
        center: egui::Pos2,
        icon: PaletteIcon,
        color: Color32,
        size: f32,
    ) {
        let painter = ui.painter();
        let stroke = Stroke::new(1.6, color);
        let s = size * 0.5;

        match icon {
            PaletteIcon::Circle => {
                painter.circle_stroke(center, s * 0.72, stroke);
            }

            PaletteIcon::Line => {
                painter.line_segment(
                    [
                        pos2(center.x - s * 0.8, center.y + s * 0.8),
                        pos2(center.x + s * 0.8, center.y - s * 0.8),
                    ],
                    stroke,
                );
            }

            PaletteIcon::Rect => {
                let rect = Rect::from_center_size(center, vec2(size * 0.75, size * 0.75));

                painter.rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
            }

            PaletteIcon::Text => {
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    "T",
                    FontId::proportional(size),
                    color,
                );
            }

            PaletteIcon::Shield => {
                let points = vec![
                    pos2(center.x, center.y - s * 0.85),
                    pos2(center.x + s * 0.62, center.y - s * 0.45),
                    pos2(center.x + s * 0.55, center.y + s * 0.35),
                    pos2(center.x, center.y + s * 0.82),
                    pos2(center.x - s * 0.55, center.y + s * 0.35),
                    pos2(center.x - s * 0.62, center.y - s * 0.45),
                ];

                painter.add(Shape::convex_polygon(points, Color32::TRANSPARENT, stroke));
            }

            PaletteIcon::Target => {
                painter.circle_stroke(center, s * 0.62, stroke);
                painter.circle_filled(center, 1.3, color);

                painter.line_segment(
                    [pos2(center.x - s, center.y), pos2(center.x + s, center.y)],
                    stroke,
                );

                painter.line_segment(
                    [pos2(center.x, center.y - s), pos2(center.x, center.y + s)],
                    stroke,
                );
            }

            PaletteIcon::Pin => {
                painter.circle_stroke(pos2(center.x, center.y - s * 0.2), s * 0.36, stroke);
                painter.circle_filled(pos2(center.x, center.y - s * 0.2), 1.2, color);

                painter.line_segment(
                    [
                        pos2(center.x, center.y + s * 0.1),
                        pos2(center.x, center.y + s * 0.9),
                    ],
                    stroke,
                );
            }

            PaletteIcon::Cbrn => {
                painter.circle_stroke(pos2(center.x, center.y - s * 0.45), s * 0.22, stroke);

                painter.circle_stroke(
                    pos2(center.x - s * 0.45, center.y + s * 0.3),
                    s * 0.22,
                    stroke,
                );

                painter.circle_stroke(
                    pos2(center.x + s * 0.45, center.y + s * 0.3),
                    s * 0.22,
                    stroke,
                );
            }
        }
    }
}

fn hint_line(ui: &mut Ui, colors: PaletteColors, text: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).size(12.0).color(colors.hint));
    });
}

fn style_row(ui: &mut Ui, colors: PaletteColors, label: &str, add_contents: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);

        ui.add_sized(
            [76.0, 22.0],
            egui::Label::new(RichText::new(label).size(13.0).color(colors.text_muted)),
        );

        add_contents(ui);
    });
}

fn graphic_icon(graphic: GraphicSidc) -> PaletteIcon {
    match graphic {
        GraphicSidc::Target => PaletteIcon::Target,
        GraphicSidc::PointOfInterest => PaletteIcon::Pin,
        GraphicSidc::CbrnPoint => PaletteIcon::Cbrn,
        _ if graphic.is_area() => PaletteIcon::Rect,
        _ => PaletteIcon::Line,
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
