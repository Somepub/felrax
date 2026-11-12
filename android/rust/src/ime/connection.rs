//! Connection handling for Android IME.

use super::manager::AndroidImeContext;
use parking_lot::Mutex;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

pub trait AndroidImeConnectionHandler: 'static + Send + Sync {
    fn connection_closed(&self);
    fn send_key_event(&self, key_code: i32) -> bool;
    fn perform_context_menu_action(&self, action: i32) -> bool;
    fn perform_editor_action(&self, action: i32) -> bool;

    fn begin_batch_edit(&self) -> bool;
    fn end_batch_edit(&self) -> bool;

    fn commit_text(&self, text: &str, new_cursor_position: isize) -> bool;
    fn delete_surrounding_text(&self, before: usize, after: usize) -> bool;
    fn delete_surrounding_text_in_code_points(&self, before: usize, after: usize) -> bool;

    fn set_selection(&self, start: usize, end: usize) -> bool;
    fn set_composing_region(&self, start: usize, end: usize) -> bool;
    fn set_composing_text(&self, text: &str, new_cursor_position: isize) -> bool;
    fn finish_composing_text(&self) -> bool;

    fn get_selected_text(&self) -> Option<Cow<'_, str>>;
    fn get_text_after_cursor(&self, count: usize) -> Option<Cow<'_, str>>;
    fn get_text_before_cursor(&self, count: usize) -> Option<Cow<'_, str>>;
    fn get_cursor_caps_mode(&self, req_modes: i32) -> i32;
    fn request_cursor_updates(&self, cursor_update_mode: i32) -> bool;
}

pub struct AndroidImeConnection<T> {
    id: u64,
    handler: Arc<T>,
    context: Option<AndroidImeContext>,
}

impl<T> AndroidImeConnection<T> {
    pub fn open(context: &AndroidImeContext, handler: T) -> anyhow::Result<Self>
    where
        T: AndroidImeConnectionHandler,
    {
        static ID: AtomicU64 = AtomicU64::new(0);

        let id = ID.fetch_add(1, Ordering::Relaxed);
        let handler = Arc::new(handler);

        AndroidImeConnectionRegistry::get().register(id, handler.clone());

        context.view.activate(id)?;
        Ok(Self {
            id,
            handler,
            context: Some(context.clone()),
        })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn detach(mut self) -> anyhow::Result<()> {
        self.detach_private()
    }

    fn detach_private(&mut self) -> anyhow::Result<()> {
        let Some(context) = self.context.take() else {
            return Ok(());
        };

        AndroidImeConnectionRegistry::get().unregister(self.id);
        context.view.deactivate(self.id)
    }
}

impl<T> Drop for AndroidImeConnection<T> {
    fn drop(&mut self) {
        if let Err(e) = self.detach_private() {
            log::error!("failed to deactivate IME connection: {e:?}");
        }
    }
}

impl<T> Deref for AndroidImeConnection<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.handler
    }
}

pub struct AndroidImeConnectionRegistry {
    handlers: Mutex<HashMap<u64, Arc<dyn AndroidImeConnectionHandler>>>,
}

impl AndroidImeConnectionRegistry {
    pub fn get() -> &'static Self {
        static CELL: OnceLock<AndroidImeConnectionRegistry> = OnceLock::new();
        CELL.get_or_init(|| Self {
            handlers: Default::default(),
        })
    }

    pub fn register(&self, id: u64, handler: Arc<dyn AndroidImeConnectionHandler>) {
        self.handlers.lock().insert(id, handler);
    }

    pub fn unregister(&self, id: u64) {
        self.handlers.lock().remove(&id);
    }

    pub fn clear(&self) {
        self.handlers.lock().clear();
    }

    pub fn find_handler(&self, id: u64) -> Option<Arc<dyn AndroidImeConnectionHandler>> {
        self.handlers.lock().get(&id).cloned()
    }
}
