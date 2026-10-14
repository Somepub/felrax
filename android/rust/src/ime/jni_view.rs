use super::callbacks::*;
use jni::objects::*;
use jni::signature::{Primitive, ReturnType};
use jni::{JNIEnv, JavaVM, NativeMethod};
use parking_lot::{Mutex, const_mutex};
use std::ops::Range;
use std::os::raw::c_void;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct JImeView {
    jni: Arc<JImeViewJni>,
    object: GlobalRef,
}

impl JImeView {
    pub fn from<'a>(env: &mut JNIEnv<'a>, activity: &JObject<'a>) -> anyhow::Result<Self> {
        log::trace!("JImeView::from");
        if !env.is_instance_of(activity, "android/app/Activity")? {
            anyhow::bail!("Android IME requires an Activity JNI object");
        }
        let jni = JImeViewJni::load(env, activity)?;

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

    pub fn ime_inset_bottom_px(&self) -> anyhow::Result<u32> {
        let mut env = self.jni.java_vm.attach_current_thread()?;
        let value = unsafe {
            env.call_method_unchecked(
                &self.object,
                self.jni.m_ime_inset_bottom,
                ReturnType::Primitive(Primitive::Int),
                &[],
            )?
        }
        .i()?;
        Ok(value.max(0) as u32)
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
    m_ime_inset_bottom: JMethodID,
}

impl JImeViewJni {
    fn load(env: &mut JNIEnv, activity: &JObject) -> anyhow::Result<Arc<Self>> {
        static CELL: Mutex<Option<Arc<JImeViewJni>>> = const_mutex(None);

        let lock = &mut *CELL.lock();
        if let Some(value) = lock.as_ref() {
            return Ok(value.clone());
        }

        log::trace!("get ImeView glue class");
        let activity_class = env.get_object_class(activity)?;
        let class_loader = env
            .call_method(
                activity_class,
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )?
            .l()?;
        let class_name = env.new_string("ee.felrax.rust.ime.glue.ImeView")?;
        let c_ImeView = env
            .call_method(
                class_loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&JObject::from(class_name))],
            )?
            .l()
            .map(JClass::from)?;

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
        let m_ime_inset_bottom = env.get_method_id(&c_ImeView, "getImeInsetBottom", "()I")?;

        let this = Self {
            java_vm: env.get_java_vm()?,
            class: env.new_global_ref(c_ImeView)?,
            m_from,
            m_activate,
            m_deactivate,
            m_update_selection,
            m_hide_keyboard,
            m_show_keyboard,
            m_ime_inset_bottom,
        };

        Ok(lock.insert(Arc::new(this)).clone())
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
                "nativeViewportChanged",
                "()V",
                Java_ee_felrax_rust_ime_glue_ImeView_nativeViewportChanged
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
