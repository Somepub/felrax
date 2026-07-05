use super::{UiIcon, UiTheme, paint_icon, phosphor_icon};
use eframe::egui::{
    self, Align2, Color32, ComboBox, FontId, Frame, Id, Margin, Rect, RichText, Sense, Stroke,
    TextEdit, Ui, pos2, vec2,
};

pub fn card(ui: &mut Ui, theme: UiTheme, add_contents: impl FnOnce(&mut Ui)) {
    let outer_width = ui.available_width();

    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(10.0)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width((outer_width - 32.0).max(0.0));
            ui.set_max_width((outer_width - 32.0).max(0.0));
            add_contents(ui);
        });
}

pub fn section_title(ui: &mut Ui, theme: UiTheme, title: &str) {
    ui.label(
        RichText::new(title)
            .size(12.0)
            .strong()
            .color(theme.section),
    );
}

pub fn section_header(ui: &mut Ui, theme: UiTheme, icon: UiIcon, title: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());

        phosphor_icon(ui, rect.center(), icon, theme.text_muted, 14.0);

        ui.add_space(4.0);

        section_title(ui, theme, title);
    });
}

pub fn text_input(
    ui: &mut Ui,
    theme: UiTheme,
    id: impl std::hash::Hash,
    value: &mut String,
    hint: &str,
) -> bool {
    let mut changed = false;

    ui.scope(|ui| {
        let style = ui.style_mut();

        style.visuals.extreme_bg_color = theme.input;
        style.visuals.widgets.inactive.bg_fill = theme.input;
        style.visuals.widgets.hovered.bg_fill = theme.input_hover;
        style.visuals.widgets.active.bg_fill = theme.input_hover;
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, theme.border);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, theme.border);

        let response = ui.add_sized(
            [ui.available_width(), 38.0],
            TextEdit::singleline(value)
                .id_source(id)
                .hint_text(RichText::new(hint).color(theme.text_muted))
                .text_color(theme.text)
                .frame(
                    Frame::new()
                        .fill(theme.input)
                        .stroke(Stroke::new(1.0, theme.border))
                        .corner_radius(7.0)
                        .inner_margin(Margin::symmetric(10, 7)),
                ),
        );

        changed |= response.changed();
    });

    changed
}

pub fn styled_combo(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    selected_text: &str,
    width: f32,
    theme: UiTheme,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.scope(|ui| {
        let style = ui.style_mut();

        style.spacing.interact_size.y = 36.0;
        style.visuals.widgets.inactive.bg_fill = theme.input;
        style.visuals.widgets.hovered.bg_fill = theme.input_hover;
        style.visuals.widgets.active.bg_fill = theme.input_hover;

        style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, theme.text);
        style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, theme.text);
        style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, theme.text);

        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, theme.border);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, theme.border);

        ComboBox::from_id_salt(id)
            .selected_text(
                RichText::new(shorten(selected_text, 22))
                    .color(theme.text)
                    .size(14.0),
            )
            .width(width)
            .show_ui(ui, add_contents);
    });
}

pub fn toolbar_button(
    ui: &mut Ui,
    rect: Rect,
    theme: UiTheme,
    icon: UiIcon,
    label: &str,
    id: Id,
) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        theme.secondary_hover
    } else {
        theme.secondary
    };

    ui.painter().rect_filled(rect, 7.0, fill);
    ui.painter().rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, theme.border),
        eframe::egui::StrokeKind::Inside,
    );

    phosphor_icon(
        ui,
        pos2(rect.left() + 20.0, rect.center().y),
        icon,
        theme.text,
        13.0,
    );

    ui.painter().text(
        pos2(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        theme.text,
    );

    response.clicked()
}

pub fn icon_button(ui: &mut Ui, rect: Rect, theme: UiTheme, icon: UiIcon, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        theme.secondary_hover
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().rect_filled(rect, 7.0, fill);
    phosphor_icon(ui, rect.center(), icon, theme.text_muted, 15.0);

    response.clicked()
}

pub fn secondary_button(ui: &Ui, rect: Rect, theme: UiTheme, label: &str, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        theme.secondary_hover
    } else {
        theme.secondary
    };

    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, theme.border),
        eframe::egui::StrokeKind::Inside,
    );

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(14.0),
        theme.text,
    );

    response.clicked()
}

pub fn primary_button(ui: &mut Ui, rect: Rect, theme: UiTheme, label: &str, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        theme.primary_hover
    } else {
        theme.primary
    };

    ui.painter().rect_filled(rect, 8.0, fill);

    phosphor_icon(
        ui,
        pos2(rect.left() + 21.0, rect.center().y),
        UiIcon::Check,
        theme.primary_text,
        13.0,
    );

    ui.painter().text(
        pos2(rect.left() + 39.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        theme.primary_text,
    );

    response.clicked()
}

pub fn status_pill(ui: &Ui, rect: Rect, theme: UiTheme, text: &str, active: bool) {
    let fill = if active {
        Color32::from_rgb(42, 42, 47)
    } else {
        Color32::from_rgb(28, 28, 28)
    };

    ui.painter().rect_filled(rect, 10.0, fill);

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(10.0),
        if active {
            theme.primary
        } else {
            theme.text_muted
        },
    );
}

pub fn checkbox_tile(ui: &mut Ui, rect: Rect, theme: UiTheme, checked: bool, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if checked { theme.primary } else { theme.input };
    let stroke = if checked {
        Stroke::new(1.0, theme.primary)
    } else {
        Stroke::new(1.0, theme.border)
    };

    ui.painter().rect_filled(rect, 4.0, fill);
    ui.painter()
        .rect_stroke(rect, 4.0, stroke, eframe::egui::StrokeKind::Inside);

    if checked {
        phosphor_icon(ui, rect.center(), UiIcon::Check, theme.primary_text, 12.0);
    }

    response.clicked()
}

fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }

    let mut out = text.chars().take(max.saturating_sub(1)).collect::<String>();
    out.push('…');
    out
}
