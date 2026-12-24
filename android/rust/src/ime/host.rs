//! Host handling for Android IME.

use super::{
    keyboard_editing_active, keyboard_inset_bottom_px, keyboard_overlap_bottom_px, with_ime,
};
use felrax_core::ui_profile;
use felrax_egui::{KeyboardHost, KeyboardState};
use std::sync::Arc;

pub struct AndroidKeyboardHost;

impl KeyboardHost for AndroidKeyboardHost {
    fn inset_bottom_px(&self) -> u32 {
        if ui_profile::embedded_host() {
            keyboard_overlap_bottom_px()
        } else {
            keyboard_inset_bottom_px()
        }
    }

    fn editing_active(&self) -> bool {
        keyboard_editing_active()
    }

    fn activate(&self, key: &'static str, state: KeyboardState) -> Result<(), String> {
        with_ime(|ime| {
            ime.activate(key).map_err(|error| error.to_string())?;
            let editable = ime.get_or_create(key);
            let mut content = editable.content_mut();
            content.text = state.text;
            content.selection = state.selection;
            content.composition = state.composition;
            Ok(())
        })
        .ok_or_else(|| "Android IME is not initialized".to_owned())?
    }

    fn show_keyboard(&self, key: &'static str) -> Result<(), String> {
        with_ime(|ime| ime.show_keyboard(key).map_err(|error| error.to_string()))
            .ok_or_else(|| "Android IME is not initialized".to_owned())?
    }

    fn deactivate(&self) -> Result<(), String> {
        with_ime(|ime| ime.deactivate().map_err(|error| error.to_string()))
            .ok_or_else(|| "Android IME is not initialized".to_owned())?
    }

    fn state(&self, key: &'static str) -> Option<KeyboardState> {
        with_ime(|ime| {
            if ime.active_key() != Some(key) {
                return None;
            }
            let content = ime.get_or_create(key).content();
            Some(KeyboardState {
                text: content.text.clone(),
                selection: content.selection.clone(),
                composition: content.composition.clone(),
            })
        })
        .flatten()
    }

    fn update(&self, key: &'static str, state: KeyboardState) -> Result<(), String> {
        with_ime(|ime| {
            let editable = ime.get_or_create(key);
            let mut content = editable.content_mut();
            content.text = state.text;
            content.selection = state.selection;
            content.composition = state.composition;
            Ok(())
        })
        .ok_or_else(|| "Android IME is not initialized".to_owned())?
    }
}

pub fn install() {
    felrax_egui::install_keyboard_host(Arc::new(AndroidKeyboardHost));
}
