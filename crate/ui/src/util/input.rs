use eframe::egui::{Id, TextEdit, Ui};

#[macro_export]
macro_rules! label_input {
    ($ui:ident, $key:literal, $label:literal, $field:expr) => {
        $crate::util::input::labeled_input($ui, $key, $label, $field)
    };
}

#[macro_export]
macro_rules! label_number_input {
    ($ui:ident, $key:literal, $label:literal, $field:expr, $min:expr, $max:expr) => {
        $crate::util::input::labeled_number_input($ui, $key, $label, $field, $min, $max)
    };
}

pub fn labeled_input(ui: &mut Ui, id_salt: &'static str, label: &str, value: &mut String) -> bool {
    ui.vertical(|ui| {
        ui.label(label);
        let w = ui.available_width();
        let edit_id = Id::new("milsymbol_builder_text").with(id_salt);

        #[cfg(target_os = "android")]
        {
            if let Some(changed) = felrax_core::android_ime::with_ime(|ime| {
                use eframe::egui::TextEdit;
                use eframe::egui::text::{CCursor, CCursorRange};
                use log::debug;

                let output = TextEdit::singleline(value)
                    .id(edit_id)
                    .desired_width(w)
                    .show(ui);
                let resp = &output.response;

                if resp.gained_focus() {
                    debug!("IME target requested for {:?} (key={})", edit_id, id_salt);
                    let _ = ime.activate(id_salt);
                    {
                        let mut c = ime.get_or_create(id_salt).content_mut();
                        c.text = value.clone();
                        let end = c.text.len();
                        c.selection = end..end;
                        c.composition = None;
                    }
                }

                if resp.lost_focus() {
                    debug!("IME lost focus for {:?} (key={})", edit_id, id_salt);
                    if ime.active_key() == Some(id_salt) {
                        let _ = ime.deactivate();
                    }
                }

                if ime.active_key() == Some(id_salt) {
                    let ime_text = ime.get_or_create(id_salt).content().text.clone();
                    let text_changed = *value != ime_text;
                    if text_changed {
                        debug!(
                            "IME value changed {:?} for {:?} (key={})",
                            ime_text, edit_id, id_salt
                        );
                        *value = ime_text;
                    }

                    let ime_cursor_byte = ime.get_or_create(id_salt).content().selection.start;
                    let cursor_char = value[..ime_cursor_byte.min(value.len())].chars().count();
                    let mut state = output.state.clone();
                    state
                        .cursor
                        .set_char_range(Some(CCursorRange::one(CCursor::new(cursor_char))));
                    state.store(ui.ctx(), edit_id);

                    if text_changed {
                        return true;
                    }
                }

                resp.changed()
            }) {
                return changed;
            }
        }

        ui.add(TextEdit::singleline(value).id(edit_id).desired_width(w))
            .changed()
    })
    .inner
}

pub fn labeled_number_input(
    ui: &mut Ui,
    id_salt: &'static str,
    label: &str,
    value: &mut u32,
    min: u32,
    max: u32,
) -> bool {
    let edit_id = Id::new("number_input").with(id_salt);

    ui.vertical(|ui| {
        ui.label(label);
        let w = ui.available_width();

        let is_focused = ui.memory(|m| m.has_focus(edit_id));
        if !is_focused {
            ui.data_mut(|d| d.insert_temp(edit_id, value.to_string()));
        }
        let mut buf: String = ui
            .data(|d| d.get_temp::<String>(edit_id))
            .unwrap_or_else(|| value.to_string());

        #[cfg(target_os = "android")]
        {
            if let Some(changed) = felrax_core::android_ime::with_ime(|ime| {
                use eframe::egui::text::{CCursor, CCursorRange};

                let output = TextEdit::singleline(&mut buf)
                    .id(edit_id)
                    .desired_width(w)
                    .show(ui);
                let resp = &output.response;

                if resp.gained_focus() {
                    let _ = ime.activate(id_salt);
                    let mut c = ime.get_or_create(id_salt).content_mut();
                    c.text = buf.clone();
                    let end = c.text.len();
                    c.selection = end..end;
                    c.composition = None;
                }

                if resp.lost_focus() && ime.active_key() == Some(id_salt) {
                    let _ = ime.deactivate();
                }

                let mut text_changed = false;
                if ime.active_key() == Some(id_salt) {
                    let ime_text = ime.get_or_create(id_salt).content().text.clone();
                    text_changed = buf != ime_text;
                    if text_changed {
                        buf = ime_text;
                    }
                    let ime_cursor_byte = ime.get_or_create(id_salt).content().selection.start;
                    let cursor_char = buf[..ime_cursor_byte.min(buf.len())].chars().count();
                    let mut state = output.state.clone();
                    state
                        .cursor
                        .set_char_range(Some(CCursorRange::one(CCursor::new(cursor_char))));
                    state.store(ui.ctx(), edit_id);
                }

                ui.data_mut(|d| d.insert_temp(edit_id, buf.clone()));

                if resp.lost_focus() || resp.changed() || text_changed {
                    if let Ok(v) = buf.trim().parse::<u32>() {
                        let clamped = v.clamp(min, max);
                        if clamped != *value {
                            *value = clamped;
                            return true;
                        }
                    }
                }

                false
            }) {
                return changed;
            }
        }

        let output = ui.add(TextEdit::singleline(&mut buf).id(edit_id).desired_width(w));
        ui.data_mut(|d| d.insert_temp(edit_id, buf.clone()));

        if output.changed() || output.lost_focus() {
            if let Ok(v) = buf.trim().parse::<u32>() {
                let clamped = v.clamp(min, max);
                if clamped != *value {
                    *value = clamped;
                    return true;
                }
            }
        }

        false
    })
    .inner
}

pub fn chat_input(ui: &mut Ui, id_salt: &'static str, value: &mut String) -> bool {
    let w = ui.available_width();
    let edit_id = Id::new("chat_input").with(id_salt);

    #[cfg(target_os = "android")]
    {
        if let Some(changed) = felrax_core::android_ime::with_ime(|ime| {
            use eframe::egui::TextEdit;
            use eframe::egui::text::{CCursor, CCursorRange};

            let output = TextEdit::singleline(value)
                .id(edit_id)
                .desired_width(w)
                .show(ui);
            let resp = &output.response;

            if resp.gained_focus() {
                let _ = ime.activate(id_salt);
                let mut c = ime.get_or_create(id_salt).content_mut();
                c.text = value.clone();
                let end = c.text.len();
                c.selection = end..end;
                c.composition = None;
            }

            if resp.lost_focus() && ime.active_key() == Some(id_salt) {
                let _ = ime.deactivate();
            }

            let mut text_changed = false;

            if ime.active_key() == Some(id_salt) {
                let ime_text = ime.get_or_create(id_salt).content().text.clone();
                text_changed = *value != ime_text;
                if text_changed {
                    *value = ime_text;
                }

                let ime_cursor_byte = ime.get_or_create(id_salt).content().selection.start;

                let cursor_char = value[..ime_cursor_byte.min(value.len())].chars().count();

                let mut state = output.state.clone();
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::one(CCursor::new(cursor_char))));
                state.store(ui.ctx(), edit_id);
            }

            resp.changed() || text_changed
        }) {
            return changed;
        }
    }

    ui.add(TextEdit::singleline(value).id(edit_id).desired_width(w))
        .changed()
}

pub fn group_name_input(ui: &mut Ui, value: &mut String, width: f32) -> bool {
    let w = width;
    let edit_id = Id::new("group_name_input");

    #[cfg(target_os = "android")]
    {
        if let Some(changed) = felrax_core::android_ime::with_ime(|ime| {
            use eframe::egui::TextEdit;
            use eframe::egui::text::{CCursor, CCursorRange};

            let output = TextEdit::singleline(value)
                .id(edit_id)
                .desired_width(w)
                .hint_text("New group name...")
                .show(ui);
            let resp = &output.response;

            if resp.gained_focus() {
                let _ = ime.activate("group_name");
                let mut c = ime.get_or_create("group_name").content_mut();
                c.text = value.clone();
                let end = c.text.len();
                c.selection = end..end;
                c.composition = None;
            }

            if resp.lost_focus() && ime.active_key() == Some("group_name") {
                let _ = ime.deactivate();
            }

            let mut text_changed = false;
            if ime.active_key() == Some("group_name") {
                let ime_text = ime.get_or_create("group_name").content().text.clone();
                text_changed = *value != ime_text;
                if text_changed {
                    *value = ime_text;
                }
                let ime_cursor_byte = ime.get_or_create("group_name").content().selection.start;
                let cursor_char = value[..ime_cursor_byte.min(value.len())].chars().count();
                let mut state = output.state.clone();
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::one(CCursor::new(cursor_char))));
                state.store(ui.ctx(), edit_id);
            }

            resp.changed() || text_changed
        }) {
            return changed;
        }
    }

    ui.add(
        TextEdit::singleline(value)
            .id(edit_id)
            .desired_width(w)
            .hint_text("New group name..."),
    )
    .changed()
}
