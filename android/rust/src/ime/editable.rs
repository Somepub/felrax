//! Editable handling for Android IME.

use super::callbacks::ConnectionHandler;
use super::connection::AndroidImeConnection;
use super::manager::AndroidImeContext;
use super::text::byte_range_to_utf16_range;
use parking_lot::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::ops::{Deref, DerefMut, Range};
use std::sync::Arc;

pub struct AndroidImeEditable {
    state: Arc<RwLock<AndroidImeEditableState>>,
}

impl AndroidImeEditable {
    pub(super) fn new_with_shared_handler(
        context: AndroidImeContext,
        handler: Arc<dyn AndroidImeEditableHandler>,
    ) -> Self {
        let content = AndroidImeEditableContent {
            text: "".to_string(),
            selection: 0..0,
            composition: None,
        };

        let state = AndroidImeEditableState {
            handler,
            context,
            content,
            connection: None,
        };

        Self {
            state: Arc::new(RwLock::new(state)),
        }
    }

    pub fn content(&self) -> AndroidImeEditableRef<'_> {
        AndroidImeEditableRef {
            guard: self.state.read(),
        }
    }

    pub fn content_mut(&mut self) -> AndroidImeEditableMut<'_> {
        AndroidImeEditableMut {
            modified: false,
            guard: self.state.write(),
        }
    }

    pub fn ensure_open_and_active(&mut self) -> anyhow::Result<()> {
        let mut state = self.state.write();

        if state.connection.is_none() {
            state.connection = Some(AndroidImeConnection::open(
                &state.context,
                ConnectionHandler {
                    state: Arc::downgrade(&self.state),
                },
            )?);
        } else {
            let Some(connection) = state.connection.as_ref() else {
                return Err(anyhow::anyhow!("IME connection disappeared"));
            };
            let id = connection.id();
            state.context.view.activate(id)?;
        }

        Ok(())
    }

    pub fn detach(&mut self) -> anyhow::Result<()> {
        let mut state = self.state.write();
        let Some(conn) = state.connection.take() else {
            return Ok(());
        };
        conn.detach()
    }

    pub fn deactivate(&mut self) -> anyhow::Result<()> {
        let state = self.state.read();
        let Some(conn) = state.connection.as_ref() else {
            return Ok(());
        };
        state.context.view.deactivate(conn.id())
    }

    pub(super) fn notify_viewport_changed(&self) {
        self.state.read().handler.viewport_changed();
    }
}

pub(super) struct AndroidImeEditableState {
    pub(super) handler: Arc<dyn AndroidImeEditableHandler>,
    pub(super) context: AndroidImeContext,
    pub(super) content: AndroidImeEditableContent,
    pub(super) connection: Option<AndroidImeConnection<ConnectionHandler>>,
}

impl AndroidImeEditableState {
    pub(super) fn notify_selection_changed(&self) {
        let Some(connection) = self.connection.as_ref() else {
            return;
        };

        let selection =
            byte_range_to_utf16_range(&self.content.text, self.content.selection.clone());
        let composition = self
            .content
            .composition
            .clone()
            .map(|range| byte_range_to_utf16_range(&self.content.text, range));
        if let Err(e) = self
            .context
            .view
            .update_selection(connection.id(), selection, composition)
        {
            log::error!("failed to update IME selection: {e:?}");
        }
    }
}

pub struct AndroidImeEditableContent {
    pub text: String,
    pub selection: Range<usize>,
    pub composition: Option<Range<usize>>,
}

impl AndroidImeEditableContent {
    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        let len = self.text.len();
        let start = self.text.floor_char_boundary(range.start.min(len));
        let end = self.text.ceil_char_boundary(range.end.min(len));

        self.text.replace_range(start..end, text);

        self.selection.start = start + text.len();
        self.selection.end = self.selection.start;

        self.composition = None;
    }
}

pub struct AndroidImeEditableRef<'a> {
    guard: RwLockReadGuard<'a, AndroidImeEditableState>,
}

impl<'a> Deref for AndroidImeEditableRef<'a> {
    type Target = AndroidImeEditableContent;

    fn deref(&self) -> &Self::Target {
        &self.guard.content
    }
}

pub struct AndroidImeEditableMut<'a> {
    modified: bool,
    guard: RwLockWriteGuard<'a, AndroidImeEditableState>,
}

impl Deref for AndroidImeEditableMut<'_> {
    type Target = AndroidImeEditableContent;

    fn deref(&self) -> &Self::Target {
        &self.guard.content
    }
}

impl DerefMut for AndroidImeEditableMut<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.modified = true;
        &mut self.guard.content
    }
}

impl Drop for AndroidImeEditableMut<'_> {
    fn drop(&mut self) {
        if self.modified {
            self.guard.notify_selection_changed();
        }
    }
}

pub trait AndroidImeEditableHandler: 'static + Send + Sync {
    fn text_updated(&self);

    fn viewport_changed(&self) {
        self.text_updated();
    }

    fn send_key_event(&self, _key_code: i32) -> bool {
        false
    }
    fn perform_context_menu_action(&self, _action: i32) -> bool {
        false
    }
    fn perform_editor_action(&self, _action: i32) -> bool {
        false
    }
}
