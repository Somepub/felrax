// Android IME (soft keyboard) integration for the Rust UI layer.
// What it does:
// - Bridges Android's InputMethod/InputConnection callbacks (Java) into Rust via JNI.
// - Maintains editable text state: text, selection, and composing region.
// - Routes IME operations to the currently focused editable and notifies app code.
// Most of the code from https://github.com/MatrixDev/android-ime-rs

use crate::platform::jni::with_activity;
use jni::objects::*;
use jni::signature::{Primitive, ReturnType};
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean, jint, jlong, jstring};
use jni::{JNIEnv, JavaVM, NativeMethod};
use parking_lot::{Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard, const_mutex};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut, Range};
use std::os::raw::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};

static GLOBAL_IME: OnceLock<parking_lot::Mutex<ImeManager>> = OnceLock::new();

pub fn init_global(ctx: AndroidImeContext, handler: impl AndroidImeEditableHandler) {
    let manager = ImeManager::new(ctx, handler);
    if let Some(current) = GLOBAL_IME.get() {
        *current.lock() = manager;
    } else {
        let _ = GLOBAL_IME.set(parking_lot::Mutex::new(manager));
    }
}

pub fn with_ime<R>(f: impl FnOnce(&mut ImeManager) -> R) -> Option<R> {
    let cell = GLOBAL_IME.get()?;
    Some(f(&mut *cell.lock()))
}

pub fn keyboard_inset_bottom_px() -> u32 {
    with_activity(|env, activity| {
        env.call_method(activity, "imeInsetBottom", "()I", &[])
            .map_err(|error| format!("FelraxActivity.imeInsetBottom failed: {error:?}"))?
            .i()
            .map(|value| value.max(0) as u32)
            .map_err(|error| {
                format!("FelraxActivity.imeInsetBottom returned invalid data: {error:?}")
            })
    })
    .unwrap_or(0)
}

pub fn keyboard_editing_active() -> bool {
    with_ime(|ime| ime.active_key().is_some()).unwrap_or(false)
}

#[derive(Clone)]
pub struct AndroidImeContext {
    view: JImeView,
}

impl AndroidImeContext {
    pub fn new<'a>(env: &mut JNIEnv<'a>, activity: &JObject<'a>) -> anyhow::Result<Self> {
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

        // Detach the old active editable if it exists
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

    pub fn hide_keyboard(&mut self, _key: &'static str) {
        let _ = self.ctx.view.hide_keyboard();
        self.active = None;
    }

    pub fn show_keyboard(&mut self, key: &'static str) -> anyhow::Result<()> {
        if self.active == Some(key) {
            self.ctx.view.show_keyboard()
        } else {
            self.activate(key)
        }
    }
}

pub struct AndroidImeEditable {
    state: Arc<RwLock<AndroidImeEditableState>>,
}

impl AndroidImeEditable {
    fn new_with_shared_handler(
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

    // Open keyboard and make sure its active per input key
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

    // Hide keyboard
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
}

struct AndroidImeEditableState {
    handler: Arc<dyn AndroidImeEditableHandler>,
    context: AndroidImeContext,
    content: AndroidImeEditableContent,
    connection: Option<AndroidImeConnection<ConnectionHandler>>,
}

impl AndroidImeEditableState {
    fn notify_selection_changed(&self) {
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

    pub fn find_handler(&self, id: u64) -> Option<Arc<dyn AndroidImeConnectionHandler>> {
        self.handlers.lock().get(&id).cloned()
    }
}

// Android needs to understand what func are available and thus needs classes.dex
// This is compiled with Android side -> .jar to .dex
const CLASSES_DEX: &[u8] = include_bytes!("classes.dex");

// JNI bridge
#[derive(Clone)]
struct JImeView {
    jni: Arc<JImeViewJni>,
    object: GlobalRef,
}

impl JImeView {
    pub fn from<'a>(env: &mut JNIEnv<'a>, activity: &JObject<'a>) -> anyhow::Result<Self> {
        log::trace!("JImeView::from");
        if !env.is_instance_of(activity, "android/app/Activity")? {
            anyhow::bail!("Android IME requires an Activity JNI object");
        }
        let jni = JImeViewJni::load(env)?;

        let object = unsafe {
            env.call_static_method_unchecked(
                &jni.class,
                jni.m_from,
                ReturnType::Object,
                &[JValue::Object(activity).as_jni()],
            )?
        };

        let object = JObject::try_from(object)?;
        let object = env.new_global_ref(object)?;
        Ok(Self { jni, object })
    }

    pub fn activate(&self, id: u64) -> anyhow::Result<()> {
        log::trace!("JImeView::activate: id = {id}");
        let mut env = self.jni.java_vm.attach_current_thread()?;
        unsafe {
            env.call_method_unchecked(
                &self.object,
                self.jni.m_activate,
                ReturnType::Primitive(Primitive::Void),
                &[JValue::from(id as i64).as_jni()],
            )?;
        }
        Ok(())
    }

    pub fn deactivate(&self, id: u64) -> anyhow::Result<()> {
        log::trace!("JImeView::deactivate: id = {id}");
        let mut env = self.jni.java_vm.attach_current_thread()?;
        unsafe {
            env.call_method_unchecked(
                &self.object,
                self.jni.m_deactivate,
                ReturnType::Primitive(Primitive::Void),
                &[JValue::from(id as i64).as_jni()],
            )?;
        }
        Ok(())
    }

    pub fn update_selection(
        &self,
        id: u64,
        selection: Range<usize>,
        composition: Option<Range<usize>>,
    ) -> anyhow::Result<()> {
        log::trace!(
            "JImeView::update_selection: id = {id}, selection = {selection:?}, composition = {composition:?}"
        );

        let mut env = self.jni.java_vm.attach_current_thread()?;
        let composition = composition.unwrap_or_default();

        unsafe {
            env.call_method_unchecked(
                &self.object,
                self.jni.m_update_selection,
                ReturnType::Primitive(Primitive::Void),
                &[
                    JValue::from(id as i64).as_jni(),
                    JValue::from(selection.start as i32).as_jni(),
                    JValue::from(selection.end as i32).as_jni(),
                    JValue::from(composition.start as i32).as_jni(),
                    JValue::from(composition.end as i32).as_jni(),
                ],
            )?;
        }

        Ok(())
    }

    pub fn hide_keyboard(&self) -> anyhow::Result<()> {
        let mut env = self.jni.java_vm.attach_current_thread()?;
        unsafe {
            env.call_method_unchecked(
                &self.object,
                self.jni.m_hide_keyboard,
                ReturnType::Primitive(Primitive::Void),
                &[],
            )?;
        }
        Ok(())
    }

    pub fn show_keyboard(&self) -> anyhow::Result<()> {
        let mut env = self.jni.java_vm.attach_current_thread()?;
        unsafe {
            env.call_method_unchecked(
                &self.object,
                self.jni.m_show_keyboard,
                ReturnType::Primitive(Primitive::Void),
                &[],
            )?;
        }
        Ok(())
    }
}

struct JImeViewJni {
    java_vm: JavaVM,
    class: GlobalRef,
    m_from: JStaticMethodID,
    m_activate: JMethodID,
    m_deactivate: JMethodID,
    m_update_selection: JMethodID,
    m_hide_keyboard: JMethodID,
    m_show_keyboard: JMethodID,
}

impl JImeViewJni {
    fn load(env: &mut JNIEnv) -> anyhow::Result<Arc<Self>> {
        static CELL: Mutex<Option<Arc<JImeViewJni>>> = const_mutex(None);

        let lock = &mut *CELL.lock();
        if let Some(value) = lock.as_ref() {
            return Ok(value.clone());
        }

        log::trace!("loading custom class loader");
        let class_loader = Self::load_classes_dex(env)?;

        log::trace!("get ImeView glue class");
        let c_ImeView_name = env.new_string("ee.felrax.rust.ime.glue.ImeView")?;
        let c_ImeView = env.call_method(
            class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&JObject::from(c_ImeView_name))],
        )?;
        let c_ImeView = JClass::from(c_ImeView.l()?);

        log::trace!("register ImeView native methods");
        Self::register_native_methods(env, &c_ImeView)?;

        let m_from = env.get_static_method_id(
            &c_ImeView,
            "from",
            "(Landroid/app/Activity;)Lee/felrax/rust/ime/glue/ImeView;",
        )?;
        let m_activate = env.get_method_id(&c_ImeView, "activate", "(J)V")?;
        let m_deactivate = env.get_method_id(&c_ImeView, "deactivate", "(J)V")?;
        let m_update_selection = env.get_method_id(&c_ImeView, "updateSelection", "(JIIII)V")?;
        let m_hide_keyboard = env.get_method_id(&c_ImeView, "hideKeyboard", "()V")?;
        let m_show_keyboard = env.get_method_id(&c_ImeView, "showKeyboard", "()V")?;

        let this = Self {
            java_vm: env.get_java_vm()?,
            class: env.new_global_ref(c_ImeView)?,
            m_from,
            m_activate,
            m_deactivate,
            m_update_selection,
            m_hide_keyboard,
            m_show_keyboard,
        };

        Ok(lock.insert(Arc::new(this)).clone())
    }

    fn load_classes_dex<'a>(env: &mut JNIEnv<'a>) -> anyhow::Result<JObject<'a>> {
        let thread = env
            .call_static_method(
                "java/lang/Thread",
                "currentThread",
                "()Ljava/lang/Thread;",
                &[],
            )?
            .l()?;

        let parent_loader = env
            .call_method(
                thread,
                "getContextClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )?
            .l()?;

        let dex_buffer = &mut Vec::from(CLASSES_DEX);
        let dex_buffer =
            unsafe { env.new_direct_byte_buffer(dex_buffer.as_mut_ptr(), dex_buffer.len())? };

        let c_DexClassLoader = env.find_class("dalvik/system/InMemoryDexClassLoader")?;
        let dex_class_loader = env.new_object(
            c_DexClassLoader,
            "(Ljava/nio/ByteBuffer;Ljava/lang/ClassLoader;)V",
            &[JValue::Object(&dex_buffer), JValue::Object(&parent_loader)],
        )?;

        Ok(dex_class_loader)
    }

    fn register_native_methods<'a>(env: &mut JNIEnv<'a>, class: &JClass<'a>) -> anyhow::Result<()> {
        macro_rules! native_method {
            ($name:literal, $sig:literal, $f:ident) => {
                NativeMethod {
                    name: $name.into(),
                    sig: $sig.into(),
                    fn_ptr: $f as *mut c_void,
                }
            };
        }

        let methods = [
            native_method!(
                "nativeConnectionClosed",
                "(J)V",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeConnectionClosed
            ),
            native_method!(
                "nativeSendKeyEvent",
                "(JI)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeSendKeyEvent
            ),
            native_method!(
                "nativePerformContextMenuAction",
                "(JI)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativePerformContextMenuAction
            ),
            native_method!(
                "nativePerformEditorAction",
                "(JI)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativePerformEditorAction
            ),
            native_method!(
                "nativeBeginBatchEdit",
                "(J)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeBeginBatchEdit
            ),
            native_method!(
                "nativeEndBatchEdit",
                "(J)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeEndBatchEdit
            ),
            native_method!(
                "nativeCommitText",
                "(JLjava/lang/String;I)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeCommitText
            ),
            native_method!(
                "nativeDeleteSurroundingText",
                "(JII)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeDeleteSurroundingText
            ),
            native_method!(
                "nativeDeleteSurroundingTextInCodePoints",
                "(JII)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeDeleteSurroundingTextInCodePoints
            ),
            native_method!(
                "nativeSetComposingRegion",
                "(JII)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeSetComposingRegion
            ),
            native_method!(
                "nativeSetComposingText",
                "(JLjava/lang/String;I)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeSetComposingText
            ),
            native_method!(
                "nativeSetSelection",
                "(JII)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeSetSelection
            ),
            native_method!(
                "nativeFinishComposingText",
                "(J)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeFinishComposingText
            ),
            native_method!(
                "nativeGetSelectedText",
                "(J)Ljava/lang/String;",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeGetSelectedText
            ),
            native_method!(
                "nativeGetTextAfterCursor",
                "(JI)Ljava/lang/String;",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeGetTextAfterCursor
            ),
            native_method!(
                "nativeGetTextBeforeCursor",
                "(JI)Ljava/lang/String;",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeGetTextBeforeCursor
            ),
            native_method!(
                "nativeGetCursorCapsMode",
                "(JI)I",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeGetCursorCapsMode
            ),
            native_method!(
                "nativeRequestCursorUpdates",
                "(JI)Z",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeRequestCursorUpdates
            ),
        ];

        env.register_native_methods(class, &methods)?;
        Ok(())
    }
}

struct ConnectionHandler {
    state: Weak<RwLock<AndroidImeEditableState>>,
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
                // delete selection
                content.replace(content.selection.clone(), "");
            } else if key_code == KEYCODE_DEL {
                // backspace: delete 1 char before cursor
                delete_text_before_in_utf16_code_units(
                    &mut content.text,
                    &mut content.selection,
                    1,
                );
            } else {
                // forward delete: delete 1 char after cursor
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
        state.read().handler.perform_context_menu_action(action)
    }

    fn perform_editor_action(&self, action: i32) -> bool {
        log::trace!("perform_editor_action: action = {action}");
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        state.read().handler.perform_editor_action(action)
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
                .min(content.text.len()); // clamp before boundary check to prevent crash
            cursor = content.text.ceil_char_boundary(cursor);
            content.selection = cursor..cursor;
        } else {
            let mut cursor = content.selection.start;
            cursor = cursor
                .saturating_add_signed(new_cursor_position)
                .min(content.text.len()); // clamp before boundary check to prevent crash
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
    _env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
) {
    with_handler_t(id, (), |h| Ok(h.connection_closed()))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeSendKeyEvent<'a>(
    _env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
    keyCode: jint,
) -> jboolean {
    with_handler(id, |h| Ok(h.send_key_event(keyCode)))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativePerformContextMenuAction<'a>(
    _env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
    actionId: jint,
) -> jboolean {
    with_handler(id, |h| Ok(h.perform_context_menu_action(actionId)))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativePerformEditorAction<'a>(
    _env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
    editorAction: jint,
) -> jboolean {
    with_handler(id, |h| Ok(h.perform_editor_action(editorAction)))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeBeginBatchEdit<'a>(
    _env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
) -> jboolean {
    with_handler(id, |h| Ok(h.begin_batch_edit()))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeEndBatchEdit<'a>(
    _env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
) -> jboolean {
    with_handler(id, |h| Ok(h.end_batch_edit()))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeCommitText<'a>(
    env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
    text: JString<'a>,
    new_cursor_position: jint,
) -> jboolean {
    with_handler(id, |h| {
        let text = unsafe { env.get_string_unchecked(&text)? };
        let text = text.to_string_lossy();
        Ok(h.commit_text(text.as_ref(), new_cursor_position.try_into()?))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeDeleteSurroundingText<'a>(
    _env: JNIEnv<'a>,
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
    _env: JNIEnv<'a>,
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
    _env: JNIEnv<'a>,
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
    _env: JNIEnv<'a>,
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
    env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
    text: JString<'a>,
    new_cursor_position: jint,
) -> jboolean {
    with_handler(id, |h| {
        let text = unsafe { env.get_string_unchecked(&text)? };
        let text = text.to_string_lossy();
        Ok(h.set_composing_text(text.as_ref(), new_cursor_position.try_into()?))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeFinishComposingText<'a>(
    _env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
) -> jboolean {
    with_handler(id, |h| Ok(h.finish_composing_text()))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeGetSelectedText<'a>(
    env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
) -> jstring {
    with_handler_t(id, std::ptr::null_mut(), |h| {
        let Some(text) = h.get_selected_text() else {
            return Ok(std::ptr::null_mut());
        };
        Ok(env.new_string(text)?.into_raw())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeGetTextAfterCursor<'a>(
    env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
    n: jint,
) -> jstring {
    with_handler_t(id, std::ptr::null_mut(), |h| {
        let Some(text) = h.get_text_after_cursor(usize::try_from(n)?) else {
            return Ok(std::ptr::null_mut());
        };
        Ok(env.new_string(text)?.into_raw())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeGetTextBeforeCursor<'a>(
    env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
    n: jint,
) -> jstring {
    with_handler_t(id, std::ptr::null_mut(), |h| {
        let Some(text) = h.get_text_before_cursor(usize::try_from(n)?) else {
            return Ok(std::ptr::null_mut());
        };
        Ok(env.new_string(text)?.into_raw())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeGetCursorCapsMode<'a>(
    _env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
    reqModes: jint,
) -> jint {
    with_handler_t(id, 0, |h| Ok(h.get_cursor_caps_mode(reqModes)))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_ee_felrax_rust_ime_glue_ImeView_nativeRequestCursorUpdates<'a>(
    _env: JNIEnv<'a>,
    _object: JObject<'a>,
    id: jlong,
    cursorUpdateMode: jint,
) -> jboolean {
    with_handler(id, |h| Ok(h.request_cursor_updates(cursorUpdateMode)))
}

fn with_handler<F>(id: jlong, f: F) -> jboolean
where
    F: FnOnce(&dyn AndroidImeConnectionHandler) -> anyhow::Result<bool>,
{
    with_handler_t(id, JNI_FALSE, |h| {
        Ok(match f(h)? {
            true => JNI_TRUE,
            false => JNI_FALSE,
        })
    })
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

fn delete_text_after_in_utf16_code_units(
    text: &mut String,
    selection: &mut Range<usize>,
    mut after: usize,
) {
    if after == 0 {
        return;
    }
    let mut remove_end = selection.end;
    let mut chars = text[selection.end..].chars();

    while after > 0 {
        let Some(ch) = chars.next() else {
            return;
        };
        after = match after.checked_sub(ch.len_utf16()) {
            Some(e) => e,
            None => return,
        };
        remove_end += ch.len_utf8();
    }
    text.replace_range(selection.end..remove_end, "");
}

fn delete_text_before_in_utf16_code_units(
    text: &mut String,
    selection: &mut Range<usize>,
    mut before: usize,
) {
    if before == 0 {
        return;
    }

    let mut new_selection_start = selection.start;
    let mut new_selection_end = selection.end;

    while before > 0 {
        new_selection_start = text.floor_char_boundary(new_selection_start.saturating_sub(1));
        new_selection_end = text.floor_char_boundary(new_selection_end.saturating_sub(1));

        let Some(ch) = text[new_selection_start..].chars().next() else {
            return;
        };
        before = match before.checked_sub(ch.len_utf16()) {
            Some(e) => e,
            None => return,
        };
    }

    text.replace_range(new_selection_start..selection.start, "");
    selection.start = new_selection_start;
    selection.end = new_selection_end;
}

fn delete_text_after_in_utf16_code_points(
    text: &mut String,
    selection: &mut Range<usize>,
    after: usize,
) {
    if after == 0 {
        return;
    }
    let mut remove_end = selection.end;
    for _ in 0..after {
        remove_end = text.ceil_char_boundary(remove_end.saturating_add(1));
    }
    text.replace_range(selection.end..remove_end, "");
}

fn delete_text_before_in_utf16_code_points(
    text: &mut String,
    selection: &mut Range<usize>,
    before: usize,
) {
    if before == 0 {
        return;
    }
    let mut new_selection_start = selection.start;
    let mut new_selection_end = selection.end;

    for _ in 0..before {
        new_selection_start = text.floor_char_boundary(new_selection_start.saturating_sub(1));
        new_selection_end = text.floor_char_boundary(new_selection_end.saturating_sub(1));
    }

    text.replace_range(new_selection_start..selection.start, "");
    selection.start = new_selection_start;
    selection.end = new_selection_end;
}

fn get_slice_after(text: &str, index: usize, max_chars_len: usize) -> Option<&str> {
    if !text.is_char_boundary(index) {
        return None;
    }
    let mut end = index;
    for ch in text[index..].chars().take(max_chars_len) {
        end += ch.len_utf8();
    }
    Some(&text[index..end])
}

fn get_slice_before(text: &str, index: usize, max_chars_len: usize) -> Option<&str> {
    if !text.is_char_boundary(index) {
        return None;
    }
    let mut start = index;
    for _ in 0..max_chars_len {
        start = match start.checked_sub(1) {
            None => break,
            Some(e) => text.floor_char_boundary(e),
        };
    }
    Some(&text[start..index])
}

fn utf16_range_to_byte_range(text: &str, range: Range<usize>) -> Range<usize> {
    let start = utf16_index_to_byte_index(text, range.start.min(range.end));
    let end = utf16_index_to_byte_index(text, range.start.max(range.end));
    start..end
}

fn utf16_index_to_byte_index(text: &str, utf16_index: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        if units >= utf16_index {
            return byte;
        }
        units += ch.len_utf16();
        if units > utf16_index {
            return byte + ch.len_utf8();
        }
    }
    text.len()
}

fn byte_range_to_utf16_range(text: &str, range: Range<usize>) -> Range<usize> {
    byte_index_to_utf16_index(text, range.start)..byte_index_to_utf16_index(text, range.end)
}

fn byte_index_to_utf16_index(text: &str, byte_index: usize) -> usize {
    let byte_index = text.floor_char_boundary(byte_index.min(text.len()));
    text[..byte_index].encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::{byte_range_to_utf16_range, utf16_range_to_byte_range};

    #[test]
    fn android_utf16_selection_round_trips_utf8_text() {
        let text = "A😀B";
        assert_eq!(utf16_range_to_byte_range(text, 1..3), 1..5);
        assert_eq!(byte_range_to_utf16_range(text, 1..5), 1..3);
        assert_eq!(utf16_range_to_byte_range(text, 4..4), 6..6);
    }
}
