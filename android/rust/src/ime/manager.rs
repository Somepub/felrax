//! Manager handling for Android IME.

use super::connection::AndroidImeConnectionRegistry;
use super::editable::{AndroidImeEditable, AndroidImeEditableHandler};
use super::jni_view::JImeView;
use jni::objects::JObject;
use jni::Env;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

static GLOBAL_IME: OnceLock<Mutex<ImeManager>> = OnceLock::new();

pub fn init_global(ctx: AndroidImeContext, handler: impl AndroidImeEditableHandler) {
    AndroidImeConnectionRegistry::get().clear();
    let manager = ImeManager::new(ctx, handler);
    if let Some(current) = GLOBAL_IME.get() {
        *current.lock() = manager;
    } else {
        let _ = GLOBAL_IME.set(Mutex::new(manager));
    }
    refresh_safe_insets();
}

pub fn with_ime<R>(f: impl FnOnce(&mut ImeManager) -> R) -> Option<R> {
    let cell = GLOBAL_IME.get()?;
    Some(f(&mut cell.lock()))
}

pub fn keyboard_inset_bottom_px() -> u32 {
    with_ime(|ime| ime.ctx.view.ime_inset_bottom_px().unwrap_or(0)).unwrap_or(0)
}

pub fn keyboard_overlap_bottom_px() -> u32 {
    with_ime(|ime| ime.ctx.view.ime_overlap_bottom_px().unwrap_or(0)).unwrap_or(0)
}

pub fn refresh_safe_insets() {
    let insets =
        with_ime(|ime| ime.ctx.view.safe_insets_px().unwrap_or_default()).unwrap_or_default();
    felrax_egui::set_platform_safe_insets_px(insets);
}

pub fn keyboard_editing_active() -> bool {
    with_ime(|ime| ime.active_key().is_some()).unwrap_or(false)
}

#[derive(Clone)]
pub struct AndroidImeContext {
    pub(super) view: JImeView,
}

impl AndroidImeContext {
    pub fn new<'a>(env: &mut Env<'a>, activity: &JObject<'a>) -> anyhow::Result<Self> {
        Ok(Self {
            view: JImeView::from(env, activity)?,
        })
    }
}

pub struct ImeManager {
    ctx: AndroidImeContext,
    handler: Arc<dyn AndroidImeEditableHandler>,
    active: Option<&'static str>,
    editables: HashMap<&'static str, AndroidImeEditable>,
}

impl ImeManager {
    pub fn new(ctx: AndroidImeContext, handler: impl AndroidImeEditableHandler) -> Self {
        Self {
            ctx,
            handler: Arc::new(handler),
            active: None,
            editables: HashMap::new(),
        }
    }

    pub fn get_or_create(&mut self, key: &'static str) -> &mut AndroidImeEditable {
        self.editables.entry(key).or_insert_with(|| {
            AndroidImeEditable::new_with_shared_handler(self.ctx.clone(), self.handler.clone())
        })
    }

    pub fn activate(&mut self, key: &'static str) -> anyhow::Result<()> {
        if self.active == Some(key) {
            return self.get_or_create(key).ensure_open_and_active();
        }

        if let Some(old) = self.active.take() {
            if let Some(e) = self.editables.get_mut(old) {
                let _ = e.detach();
            }
        }

        self.get_or_create(key).ensure_open_and_active()?;
        self.active = Some(key);
        Ok(())
    }

    pub fn deactivate(&mut self) -> anyhow::Result<()> {
        if let Some(old) = self.active.take() {
            if let Some(e) = self.editables.get_mut(old) {
                e.deactivate()?;
            }
        }
        Ok(())
    }

    pub fn active_key(&self) -> Option<&'static str> {
        self.active
    }

    pub fn viewport_changed(&self) {
        if let Some(active) = self.active.and_then(|key| self.editables.get(key)) {
            active.notify_viewport_changed();
        }
    }

    pub fn hide_keyboard(&mut self, _key: &'static str) {
        let _ = self.ctx.view.hide_keyboard();
        self.active = None;
    }

    pub fn show_keyboard(&mut self, key: &'static str) -> anyhow::Result<()> {
        if self.active != Some(key) || self.ctx.view.ime_inset_bottom_px().unwrap_or(0) == 0 {
            self.activate(key)?;
        }
        self.ctx.view.show_keyboard()
    }
}
