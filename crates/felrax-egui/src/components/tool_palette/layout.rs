use eframe::egui::{
    self, Align, Align2, FontId, Frame, Id, Layout, Margin, Rect, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, pos2, vec2,
};
use felrax_core::map::handler::{drawing::DrawMode, marker::MarkerMode, milgraphic::GraphicMode};

use super::widgets::hint_line;
use super::{HEADER_H, PaletteColors, PaletteIcon, PaletteTab};

impl super::ToolPalette {
    pub(crate) fn show_nav_rail(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        colors: PaletteColors,
        tab: &mut PaletteTab,
    ) {
        ui.painter().rect_filled(rect, 0.0, colors.rail);

        let mut rail = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );

        rail.add_space(20.0);
        rail.vertical_centered(|ui| {
            if self.nav_button(ui, *tab == PaletteTab::Points, PaletteIcon::Pin, colors) {
                *tab = PaletteTab::Points;
                self.set_tab_flags(*tab);
            }

            ui.add_space(16.0);

            if self.nav_button(ui, *tab == PaletteTab::Lines, PaletteIcon::Line, colors) {
                *tab = PaletteTab::Lines;
                self.set_tab_flags(*tab);
            }

            ui.add_space(16.0);

            if self.nav_button(ui, *tab == PaletteTab::Areas, PaletteIcon::Rect, colors) {
                *tab = PaletteTab::Areas;
                self.set_tab_flags(*tab);
            }
        });
    }

    pub(crate) fn show_main(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        colors: PaletteColors,
        tab: PaletteTab,
    ) {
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
        let header_ui = ui.new_child(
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

        header_ui.painter().rect_filled(
            icon_rect,
            8.0,
            eframe::egui::Color32::from_rgb(43, 45, 51),
        );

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
            eframe::egui::Color32::from_rgb(72, 28, 34)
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

    pub(super) fn placement_hint(&self, ui: &mut Ui, colors: PaletteColors, tab: PaletteTab) {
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
}
