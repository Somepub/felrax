use eframe::egui::{
    self, Align2, Color32, ComboBox, FontId, Frame, Id, Margin, Rect, RichText, Sense, Stroke,
    TextEdit, Ui, pos2, vec2,
};

use super::{SettingsColors, SettingsIcon};

pub(crate) fn card(ui: &mut Ui, colors: SettingsColors, add_contents: impl FnOnce(&mut Ui)) {
    let outer_width = ui.available_width();

    Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(10.0)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width((outer_width - 32.0).max(0.0));
            ui.set_max_width((outer_width - 32.0).max(0.0));

            add_contents(ui);
        });
}

pub(crate) fn section_header(ui: &mut Ui, colors: SettingsColors, icon: SettingsIcon, title: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());

        paint_icon(ui, rect.center(), icon, colors.text_muted, 14.0);

        ui.add_space(4.0);

        ui.label(
            RichText::new(title)
                .size(12.0)
                .strong()
                .color(colors.section),
        );
    });
}

pub(crate) fn select_row(
    ui: &mut Ui,
    colors: SettingsColors,
    label: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.set_min_height(38.0);

        ui.add_sized(
            [82.0, 22.0],
            egui::Label::new(RichText::new(label).size(14.0).color(colors.text_muted)),
        );

        add_contents(ui);
    });
}

pub(crate) fn text_input(
    ui: &mut Ui,
    colors: SettingsColors,
    id: &'static str,
    value: &mut String,
    hint: &str,
) -> bool {
    let mut changed = false;

    ui.scope(|ui| {
        let style = ui.style_mut();

        style.visuals.extreme_bg_color = colors.input;
        style.visuals.widgets.inactive.bg_fill = colors.input;
        style.visuals.widgets.hovered.bg_fill = colors.input_hover;
        style.visuals.widgets.active.bg_fill = colors.input_hover;
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, colors.border);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, colors.border);

        let response = ui.add_sized(
            [ui.available_width(), 38.0],
            TextEdit::singleline(value)
                .id_source(id)
                .hint_text(RichText::new(hint).color(colors.text_muted))
                .text_color(colors.text)
                .frame(
                    Frame::new()
                        .fill(colors.input)
                        .stroke(Stroke::new(1.0, colors.border))
                        .corner_radius(7.0)
                        .inner_margin(Margin::symmetric(10, 7)),
                ),
        );

        changed |= response.changed();
    });

    changed
}

pub(crate) fn styled_combo(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    selected_text: &str,
    colors: SettingsColors,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.scope(|ui| {
        let style = ui.style_mut();

        style.spacing.interact_size.y = 36.0;
        style.visuals.widgets.inactive.bg_fill = colors.input;
        style.visuals.widgets.hovered.bg_fill = colors.input_hover;
        style.visuals.widgets.active.bg_fill = colors.input_hover;

        style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, colors.text);
        style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, colors.text);
        style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, colors.text);

        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, colors.border);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, colors.border);

        ComboBox::from_id_salt(id)
            .selected_text(RichText::new(selected_text).color(colors.text).size(14.0))
            .width(180.0)
            .show_ui(ui, add_contents);
    });
}

pub(crate) fn enabled_toggle(
    ui: &mut Ui,
    colors: SettingsColors,
    label: &str,
    value: &mut bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());

    let box_rect = Rect::from_min_size(pos2(rect.left(), rect.center().y - 10.0), vec2(20.0, 20.0));

    let fill = if *value { colors.primary } else { colors.input };
    let stroke = if *value {
        Stroke::new(1.0, colors.primary)
    } else {
        Stroke::new(1.0, colors.border)
    };

    ui.painter().rect_filled(box_rect, 5.0, fill);
    ui.painter()
        .rect_stroke(box_rect, 5.0, stroke, egui::StrokeKind::Inside);

    if *value {
        paint_icon(
            ui,
            box_rect.center(),
            SettingsIcon::Check,
            colors.primary_text,
            13.0,
        );
    }

    ui.painter().text(
        pos2(box_rect.right() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        colors.text,
    );

    ui.painter().text(
        pos2(rect.right(), rect.center().y),
        Align2::RIGHT_CENTER,
        if *value { "On" } else { "Off" },
        FontId::proportional(12.0),
        colors.text_muted,
    );

    if response.clicked() {
        *value = !*value;
        return true;
    }

    false
}

pub(crate) fn danger_button(
    ui: &Ui,
    rect: Rect,
    colors: SettingsColors,
    label: &str,
    id: Id,
) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        Color32::from_rgb(72, 28, 34)
    } else {
        colors.danger_bg
    };

    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, colors.danger_border),
        egui::StrokeKind::Inside,
    );

    paint_icon(
        ui,
        pos2(rect.left() + 17.0, rect.center().y),
        SettingsIcon::Close,
        colors.danger,
        12.0,
    );

    ui.painter().text(
        pos2(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        colors.danger,
    );

    response.clicked()
}

pub(crate) fn secondary_button(
    ui: &Ui,
    rect: Rect,
    colors: SettingsColors,
    label: &str,
    id: Id,
) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        colors.secondary_hover
    } else {
        colors.secondary
    };

    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, colors.border),
        egui::StrokeKind::Inside,
    );

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(14.0),
        colors.text,
    );

    response.clicked()
}

pub(crate) fn primary_button(
    ui: &Ui,
    rect: Rect,
    colors: SettingsColors,
    label: &str,
    id: Id,
) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        Color32::from_rgb(250, 250, 252)
    } else {
        colors.primary
    };

    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().text(
        pos2(rect.left() + 21.0, rect.center().y),
        Align2::CENTER_CENTER,
        "✓",
        FontId::proportional(13.0),
        colors.primary_text,
    );

    ui.painter().text(
        pos2(rect.left() + 39.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        colors.primary_text,
    );

    response.clicked()
}

pub(crate) fn paint_icon(
    ui: &Ui,
    center: egui::Pos2,
    icon: SettingsIcon,
    color: Color32,
    size: f32,
) {
    let painter = ui.painter();
    let stroke = Stroke::new(1.6, color);
    let s = size * 0.5;

    match icon {
        SettingsIcon::Settings => {
            painter.circle_stroke(center, s * 0.52, stroke);

            for i in 0..6 {
                let a = i as f32 * std::f32::consts::TAU / 6.0;
                let inner = pos2(center.x + a.cos() * s * 0.72, center.y + a.sin() * s * 0.72);
                let outer = pos2(center.x + a.cos() * s, center.y + a.sin() * s);

                painter.line_segment([inner, outer], stroke);
            }

            painter.circle_filled(center, 1.5, color);
        }

        SettingsIcon::Radio => {
            painter.circle_stroke(center, s * 0.62, stroke);
            painter.line_segment(
                [
                    pos2(center.x - s * 0.7, center.y + s * 0.8),
                    pos2(center.x + s * 0.7, center.y + s * 0.8),
                ],
                stroke,
            );
            painter.circle_filled(center, 1.5, color);
        }

        SettingsIcon::MapPin => {
            painter.circle_stroke(pos2(center.x, center.y - s * 0.25), s * 0.38, stroke);
            painter.circle_filled(pos2(center.x, center.y - s * 0.25), 1.2, color);

            painter.line_segment(
                [
                    pos2(center.x, center.y + s * 0.1),
                    pos2(center.x, center.y + s * 0.9),
                ],
                stroke,
            );
        }

        SettingsIcon::Check => {
            painter.line_segment(
                [
                    pos2(center.x - s * 0.55, center.y),
                    pos2(center.x - s * 0.15, center.y + s * 0.42),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x - s * 0.15, center.y + s * 0.42),
                    pos2(center.x + s * 0.62, center.y - s * 0.45),
                ],
                stroke,
            );
        }

        SettingsIcon::Close => {
            painter.line_segment(
                [
                    pos2(center.x - s * 0.55, center.y - s * 0.55),
                    pos2(center.x + s * 0.55, center.y + s * 0.55),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x + s * 0.55, center.y - s * 0.55),
                    pos2(center.x - s * 0.55, center.y + s * 0.55),
                ],
                stroke,
            );
        }
    }
}
