use android_activity::AndroidApp;
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JClass, JObject, JValue},
};
use parking_lot::RwLock;
use std::sync::{Arc, OnceLock};

pub type JniResult<T> = Result<T, String>;

struct AndroidJni {
    vm: Arc<JavaVM>,
    activity: GlobalRef,
    class_loader: GlobalRef,
}

static JNI: OnceLock<RwLock<AndroidJni>> = OnceLock::new();

/// Initializes the process-wide Android JNI context.
///
/// Calling this again replaces the Activity reference while preserving the
/// process-wide JVM. Android can destroy and recreate the NativeActivity while
/// a foreground service keeps this process alive, so retaining the first
/// Activity would leave every later JNI UI call targeting a dead Activity.
pub fn init(app: &AndroidApp) -> JniResult<()> {
    let vm = unsafe {
        Arc::new(
            JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM)
                .map_err(|e| format!("JavaVM::from_raw failed: {e:?}"))?,
        )
    };
    let mut env = vm
        .attach_current_thread()
        .map_err(|e| format!("attach_current_thread failed: {e:?}"))?;
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
    let activity = env
        .new_global_ref(activity)
        .map_err(|e| format!("new_global_ref(activity) failed: {e:?}"))?;
    let loader = env
        .call_method(
            activity.as_obj(),
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )
        .map_err(|e| format!("getClassLoader failed: {e:?}"))?
        .l()
        .map_err(|e| format!("getClassLoader returned invalid object: {e:?}"))?;
    let class_loader = env
        .new_global_ref(loader)
        .map_err(|e| format!("new_global_ref(class loader) failed: {e:?}"))?;
    drop(env);

    let state = AndroidJni {
        vm,
        activity,
        class_loader,
    };

    if let Some(current) = JNI.get() {
        *current.write() = state;
        Ok(())
    } else {
        JNI.set(RwLock::new(state))
            .map_err(|_| "Android JNI context already initialized".to_owned())
    }
}

pub fn with_env<R>(f: impl for<'a> FnOnce(&mut JNIEnv<'a>) -> JniResult<R>) -> JniResult<R> {
    let state = JNI
        .get()
        .ok_or_else(|| "Android JNI context not initialized".to_owned())?;
    let vm = state.read().vm.clone();
    let mut env = vm
        .attach_current_thread()
        .map_err(|e| format!("attach_current_thread failed: {e:?}"))?;
    let result = f(&mut env);
    clear_pending_exception(&mut env);
    result
}

pub fn with_activity<R>(
    f: impl for<'a> FnOnce(&mut JNIEnv<'a>, JObject<'a>) -> JniResult<R>,
) -> JniResult<R> {
    with_env(|env| {
        let activity = JNI
            .get()
            .expect("checked by with_env")
            .read()
            .activity
            .clone();
        let activity = env
            .new_local_ref(activity.as_obj())
            .map_err(|e| format!("new_local_ref(activity) failed: {e:?}"))?;
        f(env, activity)
    })
}

/// Loads an application class through the Activity's class loader. Unlike
/// `JNIEnv::find_class`, this also works on Rust-created/background threads.
pub fn find_app_class<'a>(env: &mut JNIEnv<'a>, dotted_name: &str) -> JniResult<JClass<'a>> {
    let state = JNI
        .get()
        .ok_or_else(|| "Android JNI context not initialized".to_owned())?;
    let class_loader = state.read().class_loader.clone();
    let name = env
        .new_string(dotted_name)
        .map_err(|e| format!("new_string({dotted_name}) failed: {e:?}"))?;
    let class = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&JObject::from(name))],
        )
        .map_err(|e| format!("ClassLoader.loadClass({dotted_name}) failed: {e:?}"))?
        .l()
        .map_err(|e| format!("loadClass returned invalid object: {e:?}"))?;
    Ok(JClass::from(class))
}

fn clear_pending_exception(env: &mut JNIEnv<'_>) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}
