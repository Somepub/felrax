use eframe::egui::{self, Align2, FontId, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

use super::{PaletteColors, PaletteIcon};

impl super::ToolPalette {
    pub(crate) fn nav_button(
        &self,
        ui: &mut Ui,
        active: bool,
        icon: PaletteIcon,
        colors: PaletteColors,
    ) -> bool {
        let (rect, response) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::click());

        let fill = if active {
            eframe::egui::Color32::from_rgb(35, 36, 40)
        } else if response.hovered() {
            eframe::egui::Color32::from_rgb(23, 25, 30)
        } else {
            eframe::egui::Color32::TRANSPARENT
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

    pub(crate) fn choice_chip(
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

    pub(crate) fn section(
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

    pub(crate) fn three_col_width(&self, ui: &Ui) -> f32 {
        ((ui.available_width() - 16.0) / 3.0).max(96.0)
    }
}

pub(crate) fn hint_line(ui: &mut Ui, colors: PaletteColors, text: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).size(12.0).color(colors.hint));
    });
}

pub(crate) fn style_row(
    ui: &mut Ui,
    colors: PaletteColors,
    label: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);

        ui.add_sized(
            [76.0, 22.0],
            egui::Label::new(RichText::new(label).size(13.0).color(colors.text_muted)),
        );

        add_contents(ui);
    });
}
