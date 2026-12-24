//! Native callbacks for Android IME.

use super::connection::{AndroidImeConnectionHandler, AndroidImeConnectionRegistry};
use super::editable::AndroidImeEditableState;
use super::manager::with_ime;
use super::text::{
    delete_text_after_in_utf16_code_points, delete_text_after_in_utf16_code_units,
    delete_text_before_in_utf16_code_points, delete_text_before_in_utf16_code_units,
    get_slice_after, get_slice_before, utf16_range_to_byte_range,
};
use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JObject, JString};
use jni::sys::{jboolean, jint, jlong, jstring, JNI_FALSE};
use jni::EnvUnowned;
use parking_lot::RwLock;
use std::borrow::Cow;
use std::sync::Weak;

pub(super) struct ConnectionHandler {
    pub(super) state: Weak<RwLock<AndroidImeEditableState>>,
}

impl AndroidImeConnectionHandler for ConnectionHandler {
    fn connection_closed(&self) {
        log::trace!("connection_closed");
    }

    fn send_key_event(&self, key_code: i32) -> bool {
        log::trace!("send_key_event: key_code = {key_code}");
        let Some(state) = self.state.upgrade() else {
            return false;
        };

        if state.read().handler.send_key_event(key_code) {
            return true;
        }

        const KEYCODE_DEL: i32 = 67;
        const KEYCODE_FORWARD_DEL: i32 = 112;

        if key_code == KEYCODE_DEL || key_code == KEYCODE_FORWARD_DEL {
            let state = &mut *state.write();
            let content = &mut state.content;

            if content.selection.start != content.selection.end {
                content.replace(content.selection.clone(), "");
            } else if key_code == KEYCODE_DEL {
                delete_text_before_in_utf16_code_units(
                    &mut content.text,
                    &mut content.selection,
                    1,
                );
            } else {
                delete_text_after_in_utf16_code_units(&mut content.text, &mut content.selection, 1);
            }

            state.notify_selection_changed();
            state.handler.text_updated();
            return true;
        }

        false
    }

    fn perform_context_menu_action(&self, action: i32) -> bool {
        log::trace!("perform_context_menu_action: action = {action}");
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let handled = state.read().handler.perform_context_menu_action(action);
        handled
    }

    fn perform_editor_action(&self, action: i32) -> bool {
        log::trace!("perform_editor_action: action = {action}");
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let handled = state.read().handler.perform_editor_action(action);
        handled
    }

    fn begin_batch_edit(&self) -> bool {
        log::trace!("begin_batch_edit");
        false
    }
    fn end_batch_edit(&self) -> bool {
        log::trace!("end_batch_edit");
        false
    }

    fn commit_text(&self, text: &str, new_cursor_position: isize) -> bool {
        log::trace!("commit_text: text = {text}, new_cursor_position = {new_cursor_position}");

        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let state = &mut *state.write();
        let content = &mut state.content;

        match content.composition.take() {
            Some(r) => content.replace(r, text),
            None => content.replace(content.selection.clone(), text),
        }
        content.composition = None;

        if new_cursor_position > 0 {
            let mut cursor = content.selection.end;
            cursor = cursor
                .saturating_add_signed(new_cursor_position)
                .saturating_sub(1)
                .min(content.text.len());
            cursor = content.text.ceil_char_boundary(cursor);
            content.selection = cursor..cursor;
        } else {
            let mut cursor = content.selection.start;
            cursor = cursor
                .saturating_add_signed(new_cursor_position)
                .min(content.text.len());
            cursor = content.text.floor_char_boundary(cursor);
            content.selection = cursor..cursor;
        }
        state.notify_selection_changed();
        state.handler.text_updated();
        true
    }

    fn delete_surrounding_text(&self, before: usize, after: usize) -> bool {
        log::trace!("delete_surrounding_text: before = {before}, after = {after}");
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let state = &mut *state.write();
        let content = &mut state.content;

        delete_text_after_in_utf16_code_units(&mut content.text, &mut content.selection, after);
        delete_text_before_in_utf16_code_units(&mut content.text, &mut content.selection, before);

        state.notify_selection_changed();
        state.handler.text_updated();
        true
    }

    fn delete_surrounding_text_in_code_points(&self, before: usize, after: usize) -> bool {
        log::trace!("delete_surrounding_text_in_code_points: before = {before}, after = {after}");
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let state = &mut *state.write();
        let content = &mut state.content;

        delete_text_after_in_utf16_code_points(&mut content.text, &mut content.selection, after);
        delete_text_before_in_utf16_code_points(&mut content.text, &mut content.selection, before);

        state.notify_selection_changed();
        state.handler.text_updated();
        true
    }

    fn set_selection(&self, start: usize, end: usize) -> bool {
        log::trace!("set_selection: start = {start}, end = {end}");
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let state = &mut *state.write();

        state.content.selection = utf16_range_to_byte_range(&state.content.text, start..end);

        state.notify_selection_changed();
        state.handler.text_updated();
        true
    }

    fn set_composing_region(&self, start: usize, end: usize) -> bool {
        log::trace!("set_composing_region: start = {start}, end = {end}");
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let state = &mut *state.write();

        state.content.composition =
            Some(utf16_range_to_byte_range(&state.content.text, start..end));

        state.handler.text_updated();
        true
    }

    fn set_composing_text(&self, text: &str, new_cursor_position: isize) -> bool {
        log::trace!(
            "set_composing_text: text = {text}, new_cursor_position = {new_cursor_position}"
        );

        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let state = &mut *state.write();
        let content = &mut state.content;

        match content.composition.take() {
            Some(r) => {
                let start = r.start;
                content.replace(r, text);
                content.composition = Some(start..(start + text.len()));
            }
            None => {
                let selection = content.selection.clone();
                let start = selection.start;
                content.replace(selection, text);
                content.composition = Some(start..(start + text.len()));
            }
        }

        if new_cursor_position > 0 {
            let mut cursor = content.selection.end;
            cursor = cursor
                .saturating_add_signed(new_cursor_position)
                .saturating_sub(1)
                .min(content.text.len());
            cursor = content.text.ceil_char_boundary(cursor);
            content.selection = cursor..cursor;
        } else {
            let mut cursor = content.selection.start;
            cursor = cursor
                .saturating_add_signed(new_cursor_position)
                .min(content.text.len());
            cursor = content.text.floor_char_boundary(cursor);
            content.selection = cursor..cursor;
        }

        state.handler.text_updated();
        true
    }

    fn finish_composing_text(&self) -> bool {
        log::trace!("finish_composing_text");
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let state = &mut *state.write();
        state.content.composition = None;
        state.handler.text_updated();
        true
    }

    fn get_selected_text(&self) -> Option<Cow<'_, str>> {
        log::trace!("get_selected_text");
        let state = self.state.upgrade()?;
        let state = &mut *state.write();
        let s = state.content.text.get(state.content.selection.clone())?;
        Some(Cow::Owned(s.to_owned()))
    }

    fn get_text_after_cursor(&self, count: usize) -> Option<Cow<'_, str>> {
        log::trace!("get_text_after_cursor: count = {count}");
        let state = self.state.upgrade()?;
        let state = &mut *state.write();
        let s = get_slice_after(&state.content.text, state.content.selection.end, count)?;
        Some(Cow::Owned(s.to_owned()))
    }

    fn get_text_before_cursor(&self, count: usize) -> Option<Cow<'_, str>> {
        log::trace!("get_text_before_cursor: count = {count}");
        let state = self.state.upgrade()?;
        let state = &mut *state.write();
        let s = get_slice_before(&state.content.text, state.content.selection.end, count)?;
        Some(Cow::Owned(s.to_owned()))
    }

    fn get_cursor_caps_mode(&self, req_modes: i32) -> i32 {
        log::trace!("get_cursor_caps_mode: req_modes = {req_modes}");
        0
    }

    fn request_cursor_updates(&self, cursor_update_mode: i32) -> bool {
        log::trace!("request_cursor_updates: cursor_update_mode = {cursor_update_mode}");
        false
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeConnectionClosed<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
) {
    with_handler_t(id, (), |h| {
        let _: () = h.connection_closed();
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeViewportChanged<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
) {
    super::manager::refresh_safe_insets();
    with_ime(|ime| ime.viewport_changed());
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeHostReady<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
) {
    crate::on_android_ime_host_ready();
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeSendKeyEvent<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    key_code: jint,
) -> jboolean {
    with_handler(id, |h| Ok(h.send_key_event(key_code)))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativePerformContextMenuAction<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    action_id: jint,
) -> jboolean {
    with_handler(id, |h| Ok(h.perform_context_menu_action(action_id)))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativePerformEditorAction<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    editor_action: jint,
) -> jboolean {
    with_handler(id, |h| Ok(h.perform_editor_action(editor_action)))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeBeginBatchEdit<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
) -> jboolean {
    with_handler(id, |h| Ok(h.begin_batch_edit()))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeEndBatchEdit<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
) -> jboolean {
    with_handler(id, |h| Ok(h.end_batch_edit()))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeCommitText<'a>(
    mut env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    text: JString<'a>,
    new_cursor_position: jint,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        let text = text.try_to_string(env)?;
        Ok(with_handler(id, |h| {
            Ok(h.commit_text(&text, new_cursor_position.try_into()?))
        }))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeDeleteSurroundingText<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    before: jint,
    after: jint,
) -> jboolean {
    with_handler(id, |h| {
        Ok(h.delete_surrounding_text(usize::try_from(before)?, usize::try_from(after)?))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeDeleteSurroundingTextInCodePoints<
    'a,
>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    before: jint,
    after: jint,
) -> jboolean {
    with_handler(id, |h| {
        Ok(h.delete_surrounding_text_in_code_points(
            usize::try_from(before)?,
            usize::try_from(after)?,
        ))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeSetSelection<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    start: jint,
    end: jint,
) -> jboolean {
    with_handler(id, |h| {
        Ok(h.set_selection(usize::try_from(start)?, usize::try_from(end)?))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeSetComposingRegion<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    start: jint,
    end: jint,
) -> jboolean {
    with_handler(id, |h| {
        Ok(h.set_composing_region(usize::try_from(start)?, usize::try_from(end)?))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeSetComposingText<'a>(
    mut env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    text: JString<'a>,
    new_cursor_position: jint,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        let text = text.try_to_string(env)?;
        Ok(with_handler(id, |h| {
            Ok(h.set_composing_text(&text, new_cursor_position.try_into()?))
        }))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeFinishComposingText<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
) -> jboolean {
    with_handler(id, |h| Ok(h.finish_composing_text()))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeGetSelectedText<'a>(
    mut env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
) -> jstring {
    env.with_env(|env| -> jni::errors::Result<jstring> {
        Ok(with_handler_t(id, std::ptr::null_mut(), |h| {
            let Some(text) = h.get_selected_text() else {
                return Ok(std::ptr::null_mut());
            };
            Ok(env.new_string(text)?.into_raw())
        }))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeGetTextAfterCursor<'a>(
    mut env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    n: jint,
) -> jstring {
    env.with_env(|env| -> jni::errors::Result<jstring> {
        Ok(with_handler_t(id, std::ptr::null_mut(), |h| {
            let Some(text) = h.get_text_after_cursor(usize::try_from(n)?) else {
                return Ok(std::ptr::null_mut());
            };
            Ok(env.new_string(text)?.into_raw())
        }))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeGetTextBeforeCursor<'a>(
    mut env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    n: jint,
) -> jstring {
    env.with_env(|env| -> jni::errors::Result<jstring> {
        Ok(with_handler_t(id, std::ptr::null_mut(), |h| {
            let Some(text) = h.get_text_before_cursor(usize::try_from(n)?) else {
                return Ok(std::ptr::null_mut());
            };
            Ok(env.new_string(text)?.into_raw())
        }))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeGetCursorCapsMode<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    req_modes: jint,
) -> jint {
    with_handler_t(id, 0, |h| Ok(h.get_cursor_caps_mode(req_modes)))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeRequestCursorUpdates<'a>(
    _env: EnvUnowned<'a>,
    _object: JObject<'a>,
    id: jlong,
    cursor_update_mode: jint,
) -> jboolean {
    with_handler(id, |h| Ok(h.request_cursor_updates(cursor_update_mode)))
}

fn with_handler<F>(id: jlong, f: F) -> jboolean
where
    F: FnOnce(&dyn AndroidImeConnectionHandler) -> anyhow::Result<bool>,
{
    with_handler_t(id, JNI_FALSE, |h| f(h))
}

fn with_handler_t<F, T>(id: jlong, fallback: T, f: F) -> T
where
    F: FnOnce(&dyn AndroidImeConnectionHandler) -> anyhow::Result<T>,
{
    let id = u64::from_ne_bytes(id.to_ne_bytes());
    match AndroidImeConnectionRegistry::get().find_handler(id) {
        None => fallback,
        Some(h) => f(&*h).unwrap_or(fallback),
    }
}
