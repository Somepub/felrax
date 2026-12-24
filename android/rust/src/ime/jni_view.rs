//! JNI entry points for Android text input views.

use super::callbacks::{
    Java_ee_felrax_rust_ime_glue_ImeView_nativeBeginBatchEdit,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeCommitText,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeConnectionClosed,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeDeleteSurroundingText,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeDeleteSurroundingTextInCodePoints,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeEndBatchEdit,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeFinishComposingText,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeGetCursorCapsMode,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeGetSelectedText,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeGetTextAfterCursor,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeGetTextBeforeCursor,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeHostReady,
    Java_ee_felrax_rust_ime_glue_ImeView_nativePerformContextMenuAction,
    Java_ee_felrax_rust_ime_glue_ImeView_nativePerformEditorAction,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeRequestCursorUpdates,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeSendKeyEvent,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeSetComposingRegion,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeSetComposingText,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeSetSelection,
    Java_ee_felrax_rust_ime_glue_ImeView_nativeViewportChanged,
};
use jni::objects::{Global, JClass, JObject, JValue};
use jni::{Env, JavaVM, NativeMethod};
use parking_lot::Mutex;
use std::ops::Range;
use std::os::raw::c_void;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct JImeView {
    jni: Arc<JImeViewJni>,
    object: Arc<Global<JObject<'static>>>,
}

impl JImeView {
    pub fn from<'a>(env: &mut Env<'a>, activity: &JObject<'a>) -> anyhow::Result<Self> {
        log::trace!("JImeView::from");
        if !env.is_instance_of(activity, jni::jni_str!("android/app/Activity"))? {
            anyhow::bail!("Android IME requires an Activity JNI object");
        }
        let jni = JImeViewJni::load(env, activity)?;
        let object = env
            .call_static_method(
                &jni.class,
                jni::jni_str!("from"),
                jni::jni_sig!("(Landroid/app/Activity;)Lee/felrax/rust/ime/glue/ImeView;"),
                &[JValue::Object(activity)],
            )?
            .l()?;
        let object = Arc::new(env.new_global_ref(object)?);
        Ok(Self { jni, object })
    }

    pub fn activate(&self, id: u64) -> anyhow::Result<()> {
        log::trace!("JImeView::activate: id = {id}");
        self.jni.java_vm.attach_current_thread(|env| {
            env.call_method(
                self.object.as_obj(),
                jni::jni_str!("activate"),
                jni::jni_sig!("(J)V"),
                &[JValue::Long(id as i64)],
            )?;
            Ok(())
        })
    }

    pub fn deactivate(&self, id: u64) -> anyhow::Result<()> {
        log::trace!("JImeView::deactivate: id = {id}");
        self.jni.java_vm.attach_current_thread(|env| {
            env.call_method(
                self.object.as_obj(),
                jni::jni_str!("deactivate"),
                jni::jni_sig!("(J)V"),
                &[JValue::Long(id as i64)],
            )?;
            Ok(())
        })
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
        self.jni.java_vm.attach_current_thread(|env| {
            let composition = composition.unwrap_or_default();
            env.call_method(
                self.object.as_obj(),
                jni::jni_str!("updateSelection"),
                jni::jni_sig!("(JIIII)V"),
                &[
                    JValue::Long(id as i64),
                    JValue::Int(selection.start as i32),
                    JValue::Int(selection.end as i32),
                    JValue::Int(composition.start as i32),
                    JValue::Int(composition.end as i32),
                ],
            )?;
            Ok(())
        })
    }

    pub fn hide_keyboard(&self) -> anyhow::Result<()> {
        self.jni.java_vm.attach_current_thread(|env| {
            env.call_method(
                self.object.as_obj(),
                jni::jni_str!("hideKeyboard"),
                jni::jni_sig!("()V"),
                &[],
            )?;
            Ok(())
        })
    }

    pub fn show_keyboard(&self) -> anyhow::Result<()> {
        self.jni.java_vm.attach_current_thread(|env| {
            env.call_method(
                self.object.as_obj(),
                jni::jni_str!("showKeyboard"),
                jni::jni_sig!("()V"),
                &[],
            )?;
            Ok(())
        })
    }

    pub fn ime_inset_bottom_px(&self) -> anyhow::Result<u32> {
        self.ime_bottom_px(false)
    }

    pub fn ime_overlap_bottom_px(&self) -> anyhow::Result<u32> {
        self.ime_bottom_px(true)
    }

    pub fn safe_insets_px(&self) -> anyhow::Result<[u32; 4]> {
        self.jni.java_vm.attach_current_thread(|env| {
            let left = env
                .call_method(
                    self.object.as_obj(),
                    jni::jni_str!("getSafeInsetLeft"),
                    jni::jni_sig!("()I"),
                    &[],
                )?
                .i()?;
            let top = env
                .call_method(
                    self.object.as_obj(),
                    jni::jni_str!("getSafeInsetTop"),
                    jni::jni_sig!("()I"),
                    &[],
                )?
                .i()?;
            let right = env
                .call_method(
                    self.object.as_obj(),
                    jni::jni_str!("getSafeInsetRight"),
                    jni::jni_sig!("()I"),
                    &[],
                )?
                .i()?;
            let bottom = env
                .call_method(
                    self.object.as_obj(),
                    jni::jni_str!("getSafeInsetBottom"),
                    jni::jni_sig!("()I"),
                    &[],
                )?
                .i()?;
            Ok([
                left.max(0) as u32,
                top.max(0) as u32,
                right.max(0) as u32,
                bottom.max(0) as u32,
            ])
        })
    }

    fn ime_bottom_px(&self, overlap: bool) -> anyhow::Result<u32> {
        self.jni.java_vm.attach_current_thread(|env| {
            let value = if overlap {
                env.call_method(
                    self.object.as_obj(),
                    jni::jni_str!("getImeOverlapBottom"),
                    jni::jni_sig!("()I"),
                    &[],
                )?
            } else {
                env.call_method(
                    self.object.as_obj(),
                    jni::jni_str!("getImeInsetBottom"),
                    jni::jni_sig!("()I"),
                    &[],
                )?
            }
            .i()?;
            Ok(value.max(0) as u32)
        })
    }
}

struct JImeViewJni {
    java_vm: JavaVM,
    class: Global<JClass<'static>>,
}

impl JImeViewJni {
    fn load<'a>(env: &mut Env<'a>, activity: &JObject<'a>) -> anyhow::Result<Arc<Self>> {
        static CELL: Mutex<Option<Arc<JImeViewJni>>> = Mutex::new(None);

        let lock = &mut *CELL.lock();
        if let Some(value) = lock.as_ref() {
            return Ok(value.clone());
        }

        log::trace!("get ImeView glue class");
        let activity_class = env.get_object_class(activity)?;
        let class_loader = env
            .call_method(
                activity_class,
                jni::jni_str!("getClassLoader"),
                jni::jni_sig!("()Ljava/lang/ClassLoader;"),
                &[],
            )?
            .l()?;
        let class_name = env.new_string("ee.felrax.rust.ime.glue.ImeView")?;
        let class_object = env
            .call_method(
                class_loader,
                jni::jni_str!("loadClass"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
                &[JValue::Object(class_name.as_ref())],
            )?
            .l()?;
        let class = env.cast_local::<JClass>(class_object)?;

        log::trace!("register ImeView native methods");
        Self::register_native_methods(env, &class)?;

        let this = Self {
            java_vm: env.get_java_vm()?,
            class: env.new_global_ref(class)?,
        };

        Ok(lock.insert(Arc::new(this)).clone())
    }

    fn register_native_methods<'a>(env: &mut Env<'a>, class: &JClass<'a>) -> anyhow::Result<()> {
        macro_rules! native_method {
            ($name:literal, $sig:literal, $f:ident) => {
                unsafe {
                    NativeMethod::from_raw_parts(
                        jni::jni_str!($name),
                        jni::jni_sig_jstr!($sig),
                        $f as *const () as *mut c_void,
                    )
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
                "nativeViewportChanged",
                "()V",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeViewportChanged
            ),
            native_method!(
                "nativeHostReady",
                "()V",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeHostReady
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

        unsafe { env.register_native_methods(class, &methods) }?;
        Ok(())
    }
}
