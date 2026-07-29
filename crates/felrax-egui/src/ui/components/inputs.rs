use super::UiTheme;
use super::tokens::*;
use eframe::egui::{
    Align2, ComboBox, FontId, Frame, Id, Label, Margin, Rect, RichText, Slider, Stroke, TextEdit,
    TextStyle, Ui, pos2, vec2,
};

#[cfg(target_os = "android")]
use felrax_core::platform::ime::with_ime;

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

#[derive(Clone, Copy, Debug)]
pub struct TextInputSpec {
    pub ime_key: &'static str,
    pub width: InputWidth,
    pub kind: InputKind,
    pub hint: &'static str,
    pub max_chars: Option<usize>,
}

impl TextInputSpec {
    pub fn text(ime_key: &'static str, hint: &'static str) -> Self {
        Self {
            ime_key,
            width: InputWidth::Fill,
            kind: InputKind::Text,
            hint,
            max_chars: None,
        }
    }

    pub fn password(ime_key: &'static str, hint: &'static str, width: InputWidth) -> Self {
        Self {
            ime_key,
            width,
            kind: InputKind::Password,
            hint,
            max_chars: None,
        }
    }

    pub fn width(mut self, width: InputWidth) -> Self {
        self.width = width;
        self
    }

    pub fn max_chars(mut self, max_chars: usize) -> Self {
        self.max_chars = Some(max_chars);
        self
    }
}

pub struct ComponentInputs;

impl ComponentInputs {
    pub fn text_input(
        ui: &mut Ui,
        theme: UiTheme,
        spec: TextInputSpec,
        value: &mut String,
    ) -> bool {
        Self::text_field(ui, theme, spec, value)
    }

    pub fn password_input(
        ui: &mut Ui,
        theme: UiTheme,
        ime_key: &'static str,
        value: &mut String,
        width: InputWidth,
        hint: &'static str,
    ) -> bool {
        Self::text_field(
            ui,
            theme,
            TextInputSpec::password(ime_key, hint, width),
            value,
        )
    }

    pub fn chat_input(
        ui: &mut Ui,
        theme: UiTheme,
        ime_key: &'static str,
        value: &mut String,
    ) -> bool {
        Self::text_field(
            ui,
            theme,
            TextInputSpec {
                ime_key,
                width: InputWidth::Fill,
                kind: InputKind::Text,
                hint: "Message...",
                max_chars: None,
            },
            value,
        )
    }

    pub fn text_field(
        ui: &mut Ui,
        theme: UiTheme,
        spec: TextInputSpec,
        value: &mut String,
    ) -> bool {
        let mut changed = false;
        let width = spec.width.resolve(ui);
        let id = Id::new("component_text_input").with(spec.ime_key);

        ui.scope(|ui| {
            Self::apply_input_style(ui, theme);

            changed = Self::singleline(ui, theme, id, spec, width, value);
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

            style.spacing.interact_size.y = SEGMENT_H;

            style.visuals.widgets.inactive.bg_fill = theme.input;
            style.visuals.widgets.hovered.bg_fill = theme.input_hover;
            style.visuals.widgets.active.bg_fill = theme.input_hover;

            style.visuals.widgets.inactive.fg_stroke = Stroke::new(SW, theme.text);
            style.visuals.widgets.hovered.fg_stroke = Stroke::new(SW, theme.text);
            style.visuals.widgets.active.fg_stroke = Stroke::new(SW, theme.text);

            style.visuals.widgets.inactive.bg_stroke = Stroke::new(SW, theme.border);
            style.visuals.widgets.hovered.bg_stroke = Stroke::new(SW, theme.border);

            ComboBox::from_id_salt(id)
                .selected_text(
                    RichText::new(Self::shorten(selected_text, 22))
                        .color(theme.text)
                        .size(FM),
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
                Label::new(RichText::new(label).size(FM).color(theme.text_muted)),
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

            ui.painter().rect_filled(value_rect, R5, theme.input);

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

    fn singleline(
        ui: &mut Ui,
        theme: UiTheme,
        id: Id,
        spec: TextInputSpec,
        width: f32,
        value: &mut String,
    ) -> bool {
        #[cfg(target_os = "android")]
        {
            if let Some(changed) = Self::singleline_android(ui, theme, id, spec, width, value) {
                return changed;
            }
        }

        let edit = Self::text_edit(theme, spec, value).id(id);

        ui.add_sized([width, Self::height(spec.kind)], edit)
            .changed()
    }

    #[cfg(target_os = "android")]
    fn singleline_android(
        ui: &mut Ui,
        theme: UiTheme,
        id: Id,
        spec: TextInputSpec,
        width: f32,
        value: &mut String,
    ) -> Option<bool> {
        with_ime(|ime| {
            use eframe::egui::text::{CCursor, CCursorRange};

            ui.style_mut().spacing.interact_size.y = Self::height(spec.kind);
            let output = Self::text_edit(theme, spec, value)
                .id(id)
                .desired_width(width)
                .show(ui);

            let response = &output.response;

            if response.gained_focus() {
                let _ = ime.activate(spec.ime_key);

                let mut content = ime.get_or_create(spec.ime_key).content_mut();
                content.text = value.clone();
                content.selection = output
                    .state
                    .cursor
                    .char_range()
                    .map(|range| {
                        let primary = char_to_byte_index(value, range.primary.index);
                        let secondary = char_to_byte_index(value, range.secondary.index);
                        primary.min(secondary)..primary.max(secondary)
                    })
                    .unwrap_or_else(|| {
                        let end = content.text.len();
                        end..end
                    });
                content.composition = None;
            } else if response.is_pointer_button_down_on()
                || response.clicked()
                || response.dragged()
            {
                if response.clicked() {
                    // Keep the existing input connection. Restarting it on every
                    // cursor tap races with setSelection and resets the caret.
                    let _ = ime.show_keyboard(spec.ime_key);
                }

                // TextEdit performs its cursor hit-test on the pointer-down
                // frame, before `clicked()` becomes true. Synchronize that
                // post-hit-test state immediately; otherwise the old Android
                // selection below overwrites it before the release frame.
                if let Some(range) = output.state.cursor.char_range() {
                    let primary = char_to_byte_index(value, range.primary.index);
                    let secondary = char_to_byte_index(value, range.secondary.index);
                    let mut content = ime.get_or_create(spec.ime_key).content_mut();
                    content.selection = primary.min(secondary)..primary.max(secondary);
                    content.composition = None;
                }
            }

            if response.lost_focus() && ime.active_key() == Some(spec.ime_key) {
                let _ = ime.deactivate();
            }

            let mut changed = response.changed();

            if ime.active_key() == Some(spec.ime_key) {
                let content = ime.get_or_create(spec.ime_key).content();
                let mut ime_text = content.text.clone();
                let ime_selection = content.selection.clone();

                drop(content);

                if spec
                    .max_chars
                    .is_some_and(|max| felrax_core::text::truncate_chars(&mut ime_text, max))
                {
                    let mut content = ime.get_or_create(spec.ime_key).content_mut();
                    content.text = ime_text.clone();
                    let end = content.text.len();
                    content.selection = ime_selection.start.min(end)..ime_selection.end.min(end);
                    content.composition = None;
                }

                if *value != ime_text {
                    *value = ime_text;
                    changed = true;
                }

                let cursor_start = byte_to_char_index(value, ime_selection.start);
                let cursor_end = byte_to_char_index(value, ime_selection.end);

                let mut state = output.state.clone();
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(cursor_start),
                    CCursor::new(cursor_end),
                )));
                state.store(ui.ctx(), id);
            }

            if response.has_focus() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(16));
                response.scroll_to_me(Some(eframe::egui::Align::Center));
            }

            changed
        })
    }

    fn text_edit<'a>(theme: UiTheme, spec: TextInputSpec, value: &'a mut String) -> TextEdit<'a> {
        let mut edit = TextEdit::singleline(value)
            .hint_text(RichText::new(spec.hint).color(theme.text_muted))
            .text_color(theme.text);

        match spec.kind {
            InputKind::Text => {
                edit = edit.frame(
                    Frame::new()
                        .fill(theme.input)
                        .stroke(Stroke::new(SW, theme.border))
                        .corner_radius(R7)
                        .inner_margin(Margin::symmetric(10, 7)),
                );
            }
            InputKind::Password => {
                edit = edit.font(TextStyle::Monospace).password(true);
            }
        }

        if let Some(max_chars) = spec.max_chars {
            edit = edit.char_limit(max_chars);
        }

        edit
    }

    fn height(kind: InputKind) -> f32 {
        match kind {
            InputKind::Text => INPUT_H,
            InputKind::Password => SEGMENT_H,
        }
    }

    fn apply_input_style(ui: &mut Ui, theme: UiTheme) {
        let style = ui.style_mut();

        style.visuals.extreme_bg_color = theme.input;
        style.visuals.widgets.inactive.bg_fill = theme.input;
        style.visuals.widgets.hovered.bg_fill = theme.input_hover;
        style.visuals.widgets.active.bg_fill = theme.input_hover;

        style.visuals.widgets.inactive.bg_stroke = Stroke::new(SW, theme.border);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(SW, theme.border);
        style.visuals.widgets.active.bg_stroke = Stroke::new(SW, theme.border_active);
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

fn byte_to_char_index(text: &str, byte: usize) -> usize {
    let byte = byte.min(text.len());
    if byte == text.len() {
        return text.chars().count();
    }

    let safe_byte = text
        .char_indices()
        .map(|(index, _)| index)
        .take_while(|index| *index <= byte)
        .last()
        .unwrap_or(0);

    text[..safe_byte].chars().count()
}

fn char_to_byte_index(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .map(|(byte, _)| byte)
        .nth(char_index)
        .unwrap_or(text.len())
}

#[cfg(test)]
mod cursor_index_tests {
    use super::{byte_to_char_index, char_to_byte_index};

    #[test]
    fn text_end_maps_after_the_last_character() {
        assert_eq!(byte_to_char_index("abcd", 4), 4);
        assert_eq!(char_to_byte_index("abcd", 4), 4);
    }

    #[test]
    fn utf8_text_end_maps_after_the_last_character() {
        let text = "A😀B";
        assert_eq!(byte_to_char_index(text, text.len()), 3);
        assert_eq!(char_to_byte_index(text, 3), text.len());
    }
}
