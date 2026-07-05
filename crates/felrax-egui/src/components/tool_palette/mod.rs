use crate::components::{
    UiIcon, UiStateHandle, UiTheme, icon_button, milsymbol::MilSymbolBuilder, phosphor_icon,
    section_title,
};
use eframe::egui::{
    self, Align, Align2, Area, Color32, FontId, Frame, Id, Layout, Margin, Order, Rect, RichText,
    ScrollArea, Sense, Slider, Stroke, Ui, UiBuilder, color_picker, pos2, vec2,
};
use felrax_core::{
    map::handler::{
        drawing::{DrawMode, DrawingStateHandle},
        marker::{MarkerMode, MarkerStateHandle},
        milgraphic::{GraphicMetaHandle, GraphicMode},
    },
    milgraphics::GraphicSidc,
};

pub const TOOL_PALETTE_W: f32 = 572.0;
const NAV_W: f32 = 54.0;
const HEADER_H: f32 = 76.0;
const PORTRAIT_HEIGHT_FRACTION: f32 = 0.45;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PaletteTab {
    Points,
    Lines,
    Areas,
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
        let theme = UiTheme::tactical_dark();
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
                    .fill(theme.bg)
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

                        self.show_nav_rail(ui, rail_rect, theme, &mut tab);
                        self.show_main(ui, main_rect, theme, tab);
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

    fn show_nav_rail(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, tab: &mut PaletteTab) {
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Center)),
        );

        child
            .painter()
            .rect_filled(rect, 0.0, Color32::from_rgb(8, 9, 12));
        child.add_space(14.0);

        if self.nav_button(
            &mut child,
            *tab == PaletteTab::Points,
            UiIcon::Circle,
            theme,
        ) {
            *tab = PaletteTab::Points;
            self.set_tab_flags(PaletteTab::Points);
        }

        child.add_space(20.0);

        if self.nav_button(&mut child, *tab == PaletteTab::Lines, UiIcon::Line, theme) {
            *tab = PaletteTab::Lines;
            self.set_tab_flags(PaletteTab::Lines);
        }

        child.add_space(20.0);

        if self.nav_button(&mut child, *tab == PaletteTab::Areas, UiIcon::Rect, theme) {
            *tab = PaletteTab::Areas;
            self.set_tab_flags(PaletteTab::Areas);
        }
    }

    fn show_main(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, tab: PaletteTab) {
        let header_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + HEADER_H));
        let body_rect = Rect::from_min_max(pos2(rect.left(), header_rect.bottom()), rect.max);

        self.show_header(ui, header_rect, theme, tab);

        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(body_rect)
                .layout(Layout::top_down(Align::Min)),
        );

        body_ui.painter().rect_filled(body_rect, 0.0, theme.bg);

        Frame::new()
            .fill(theme.bg)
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

                        self.placement_hint(ui, theme, tab);

                        match tab {
                            PaletteTab::Points => self.points_body(ui, theme),
                            PaletteTab::Lines => self.lines_body(ui, theme),
                            PaletteTab::Areas => self.areas_body(ui, theme),
                        }
                    });
            });
    }

    fn show_header(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, tab: PaletteTab) {
        let mut header_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Min)),
        );

        header_ui.painter().rect_filled(rect, 0.0, theme.header);
        header_ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme.border_soft),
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
            Stroke::new(1.0, theme.border),
            egui::StrokeKind::Inside,
        );

        phosphor_icon(
            &mut header_ui,
            icon_rect.center(),
            UiIcon::Pin,
            theme.text,
            15.0,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 10.0, rect.top() + 30.0),
            Align2::LEFT_CENTER,
            "Add to Map",
            FontId::proportional(15.0),
            theme.text,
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
            pos2(icon_rect.right() + 10.0, rect.top() + 49.0),
            Align2::LEFT_CENTER,
            subtitle,
            FontId::proportional(12.0),
            theme.text_muted,
        );

        let close_rect = Rect::from_min_size(
            pos2(rect.right() - 52.0, rect.top() + 22.0),
            vec2(36.0, 36.0),
        );

        if icon_button(
            &mut header_ui,
            close_rect,
            theme,
            UiIcon::Close,
            Id::new("tool_palette_close"),
        ) {
            self.close_all();
        }
    }

    fn placement_hint(&self, ui: &mut Ui, theme: UiTheme, tab: PaletteTab) {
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
                theme,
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

            hint_line(ui, theme, &format!("{label}: click map to place"));
            ui.add_space(16.0);
        }
    }

    fn points_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let marker_mode = self.marker_meta.read().mode;

        self.section(ui, theme, "POINT TYPE", |this, ui| {
            let chip_w = this.three_col_width(ui);

            egui::Grid::new("point_type_grid")
                .num_columns(3)
                .spacing(vec2(2.0, 2.0))
                .min_col_width(0.0)
                .max_col_width(92.0)
                .show(ui, |ui| {
                    if this.choice_chip(
                        ui,
                        chip_w,
                        "Dot",
                        UiIcon::Circle,
                        marker_mode == MarkerMode::Dot,
                        theme,
                    ) {
                        this.select_dot();
                    }

                    if this.choice_chip(
                        ui,
                        chip_w,
                        "Text",
                        UiIcon::Text,
                        marker_mode == MarkerMode::Text,
                        theme,
                    ) {
                        this.select_text();
                    }

                    if this.choice_chip(
                        ui,
                        chip_w,
                        "MilSym...",
                        UiIcon::Pin,
                        marker_mode == MarkerMode::MilSymbol,
                        theme,
                    ) {
                        this.select_mil_symbol();
                    }

                    ui.end_row();
                });
        });

        self.marker_style_body(ui, theme);

        ui.add_space(22.0);

        self.section(ui, theme, "TACTICAL POINTS", |this, ui| {
            let active_graphic = {
                let graphic = this.graphic_meta.read();

                if graphic.mode == GraphicMode::None {
                    None
                } else {
                    Some(graphic.state.graphic)
                }
            };

            this.graphic_grid(ui, GraphicSidc::ALL_POINTS, theme);
        });

        ui.add_space(22.0);

        if marker_mode == MarkerMode::MilSymbol {
            MilSymbolBuilder::new(self.marker_meta.clone()).show(ui);
        }
    }

    fn lines_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let draw_mode = self.drawing.read().mode;

        self.section(ui, theme, "DRAWINGS", |this, ui| {
            let chip_w = this.three_col_width(ui);

            egui::Grid::new("drawings_grid")
                .num_columns(3)
                .spacing(vec2(2.0, 2.0))
                .min_col_width(0.0)
                .max_col_width(92.0)
                .show(ui, |ui| {
                    if this.choice_chip(
                        ui,
                        chip_w,
                        "Rectangle",
                        UiIcon::Rect,
                        draw_mode == DrawMode::Rectangle,
                        theme,
                    ) {
                        this.start_drawing(DrawMode::Rectangle);
                    }

                    if this.choice_chip(
                        ui,
                        chip_w,
                        "Circle",
                        UiIcon::Circle,
                        draw_mode == DrawMode::Circle,
                        theme,
                    ) {
                        this.start_drawing(DrawMode::Circle);
                    }

                    ui.allocate_exact_size(vec2(chip_w, 38.0), Sense::hover());
                    ui.end_row();
                });
        });

        self.drawing_style_body(ui, theme);

        ui.add_space(22.0);

        self.section(ui, theme, "TACTICAL LINES", |this, ui| {
            this.graphic_grid(ui, GraphicSidc::ALL_LINES, theme);
        });
    }

    fn areas_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        self.section(ui, theme, "TACTICAL AREAS", |this, ui| {
            this.graphic_grid(ui, GraphicSidc::ALL_AREAS, theme);
        });
    }

    fn marker_style_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mode = self.marker_meta.read().mode;

        if !matches!(mode, MarkerMode::Dot | MarkerMode::Text) {
            return;
        }

        ui.add_space(22.0);

        self.section(ui, theme, "MARKER STYLE", |this, ui| {
            let style = this.marker_meta.read().style.clone();

            style_row(ui, theme, "Color", |ui| {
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

    fn drawing_style_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mode = self.drawing.read().mode;

        if !matches!(mode, DrawMode::Rectangle | DrawMode::Circle) {
            return;
        }

        ui.add_space(22.0);

        self.section(ui, theme, "DRAWING STYLE", |this, ui| {
            let style = this.drawing.read().style;

            style_row(ui, theme, "Color", |ui| {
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

            style_row(ui, theme, "Outline", |ui| {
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

            style_row(ui, theme, "Fill", |ui| {
                let mut fill = style.fill;

                if ui.checkbox(&mut fill, "").changed() {
                    this.drawing.write().style.fill = fill;
                }
            });
        });
    }

    fn graphic_grid(&self, ui: &mut Ui, graphics: &[GraphicSidc], theme: UiTheme) {
        let chip_w = self.three_col_width(ui);

        let active_graphic = {
            let graphic = self.graphic_meta.read();

            if graphic.mode == GraphicMode::None {
                None
            } else {
                Some(graphic.state.graphic)
            }
        };

        egui::Grid::new(format!("graphic_grid_{:?}", graphics.as_ptr()))
            .num_columns(3)
            .spacing(vec2(2.0, 2.0))
            .min_col_width(0.0)
            .max_col_width(92.0)
            .show(ui, |ui| {
                for (idx, graphic) in graphics.iter().copied().enumerate() {
                    if self.choice_chip(
                        ui,
                        chip_w,
                        short_graphic_label(graphic.label()),
                        graphic_icon(graphic),
                        active_graphic == Some(graphic),
                        theme,
                    ) {
                        self.start_graphic(graphic);
                    }

                    if (idx + 1) % 3 == 0 {
                        ui.end_row();
                    }
                }

                let remainder = graphics.len() % 3;
                if remainder != 0 {
                    for _ in remainder..3 {
                        ui.allocate_exact_size(vec2(chip_w, 38.0), Sense::hover());
                    }
                    ui.end_row();
                }
            });
    }

    fn section(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        title: &str,
        add_contents: impl FnOnce(&mut Self, &mut Ui),
    ) {
        section_title(ui, theme, title);
        ui.add_space(10.0);
        add_contents(self, ui);
    }

    fn nav_button(&self, ui: &mut Ui, active: bool, icon: UiIcon, theme: UiTheme) -> bool {
        let (rect, response) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::click());

        let fill = if active {
            Color32::from_rgb(35, 36, 40)
        } else if response.hovered() {
            Color32::from_rgb(23, 25, 30)
        } else {
            Color32::TRANSPARENT
        };

        ui.painter().rect_filled(rect, 10.0, fill);

        phosphor_icon(
            ui,
            rect.center(),
            icon,
            if active { theme.text } else { theme.text_muted },
            18.0,
        );

        response.clicked()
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
        let (rect, response) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());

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

        let stroke = if active {
            Stroke::new(1.0, theme.primary)
        } else {
            Stroke::new(1.0, theme.border)
        };

        ui.painter().rect_filled(rect, 8.0, fill);
        ui.painter()
            .rect_stroke(rect, 8.0, stroke, egui::StrokeKind::Inside);

        phosphor_icon(
            ui,
            pos2(rect.left() + 16.0, rect.center().y),
            icon,
            text_color,
            12.0,
        );

        let text_rect = Rect::from_min_max(
            pos2(rect.left() + 36.0, rect.top()),
            pos2(rect.right() - 8.0, rect.bottom()),
        );

        if text_rect.width() > 0.0 {
            let galley = ui.painter().layout(
                label.to_owned(),
                FontId::proportional(12.0),
                text_color,
                text_rect.width(),
            );

            let text_pos = pos2(
                text_rect.left(),
                text_rect.center().y - galley.size().y * 0.5,
            );

            ui.painter()
                .with_clip_rect(text_rect)
                .galley(text_pos, galley, text_color);
        }

        response.clicked()
    }

    fn three_col_width(&self, ui: &Ui) -> f32 {
        124.00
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
}

fn hint_line(ui: &mut Ui, theme: UiTheme, text: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).size(12.0).color(theme.text_muted));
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

fn danger_button(ui: &Ui, rect: Rect, theme: UiTheme, label: &str, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        theme.danger_bg_hover
    } else {
        theme.danger_bg
    };

    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, theme.danger_border),
        egui::StrokeKind::Inside,
    );

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        theme.danger,
    );

    response.clicked()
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
