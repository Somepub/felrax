use eframe::egui::{
    Align2, ComboBox, FontId, Frame, Label, Margin, Rect, RichText, Slider, Stroke, TextEdit, Ui,
    pos2, vec2,
};

use super::UiTheme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    Text,
    Password,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputWidth {
    Fill,
    Exact(f32),
}

impl InputWidth {
    fn resolve(self, ui: &Ui) -> f32 {
        match self {
            Self::Fill => ui.available_width(),
            Self::Exact(width) => width,
        }
    }
}

pub struct ComponentInputs;

impl ComponentInputs {
    pub fn text_input(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash,
        value: &mut String,
        hint: &str,
    ) -> bool {
        Self::text_field(ui, theme, id, value, hint, InputKind::Text, InputWidth::Fill)
    }

    pub fn password_input(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash,
        value: &mut String,
        width: InputWidth,
        hint: &str,
    ) -> bool {
        Self::text_field(ui, theme, id, value, hint, InputKind::Password, width)
    }

    pub fn text_field(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash,
        value: &mut String,
        hint: &str,
        kind: InputKind,
        width: InputWidth,
    ) -> bool {
        let mut changed = false;

        ui.scope(|ui| {
            Self::apply_input_style(ui, theme);

            let mut edit = TextEdit::singleline(value)
                .id_source(id)
                .hint_text(RichText::new(hint).color(theme.text_muted))
                .text_color(theme.text);

            if kind == InputKind::Password {
                edit = edit
                    .font(eframe::egui::TextStyle::Monospace)
                    .password(true);
            } else {
                edit = edit.frame(
                    Frame::new()
                        .fill(theme.input)
                        .stroke(Stroke::new(1.0, theme.border))
                        .corner_radius(7.0)
                        .inner_margin(Margin::symmetric(10, 7)),
                );
            }

            let height = match kind {
                InputKind::Text => 38.0,
                InputKind::Password => 36.0,
            };

            let response = ui.add_sized([width.resolve(ui), height], edit);

            changed = response.changed();
        });

        changed
    }

    pub fn combo(
        ui: &mut Ui,
        id: impl std::hash::Hash,
        selected_text: &str,
        width: InputWidth,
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
                    RichText::new(Self::shorten(selected_text, 22))
                        .color(theme.text)
                        .size(14.0),
                )
                .width(width.resolve(ui))
                .show_ui(ui, add_contents);
        });
    }

    pub fn select_row(
        ui: &mut Ui,
        theme: UiTheme,
        label: &str,
        add_contents: impl FnOnce(&mut Ui),
    ) {
        ui.horizontal(|ui| {
            ui.set_min_height(38.0);

            ui.add_sized(
                [82.0, 22.0],
                Label::new(RichText::new(label).size(14.0).color(theme.text_muted)),
            );

            add_contents(ui);
        });
    }

    pub fn slider_value_row(
        ui: &mut Ui,
        theme: UiTheme,
        value: &mut i32,
        range: std::ops::RangeInclusive<i32>,
        step: i32,
        suffix: &str,
    ) -> bool {
        let mut changed = false;

        ui.horizontal(|ui| {
            ui.set_min_height(30.0);

            let slider_w = (ui.available_width() - 58.0).max(40.0);

            let response = ui.add_sized(
                [slider_w, 20.0],
                Slider::new(value, range).step_by(step as f64),
            );

            changed = response.changed();

            let value_rect = Rect::from_min_size(
                pos2(ui.cursor().min.x + 4.0, ui.cursor().min.y),
                vec2(46.0, 22.0),
            );

            ui.painter().rect_filled(value_rect, 5.0, theme.input);

            ui.painter().text(
                value_rect.center(),
                Align2::CENTER_CENTER,
                format!("{value}{suffix}"),
                FontId::proportional(11.0),
                theme.text,
            );

            ui.allocate_exact_size(vec2(54.0, 22.0), eframe::egui::Sense::hover());
        });

        changed
    }

    fn apply_input_style(ui: &mut Ui, theme: UiTheme) {
        let style = ui.style_mut();

        style.visuals.extreme_bg_color = theme.input;
        style.visuals.widgets.inactive.bg_fill = theme.input;
        style.visuals.widgets.hovered.bg_fill = theme.input_hover;
        style.visuals.widgets.active.bg_fill = theme.input_hover;

        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, theme.border);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, theme.border);
        style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, theme.border_active);
    }

    fn shorten(text: &str, max: usize) -> String {
        if text.chars().count() <= max {
            return text.to_owned();
        }

        let mut out = text.chars().take(max.saturating_sub(1)).collect::<String>();
        out.push('…');
        out
    }
}
