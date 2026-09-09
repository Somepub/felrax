use android_activity::AndroidApp;
use jni::{
    objects::{GlobalRef, JClass, JObject, JValue},
    JNIEnv, JavaVM,
};
use parking_lot::RwLock;
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, OnceLock},
};

pub type JniResult<T> = Result<T, String>;

struct AndroidJni {
    vm: Arc<JavaVM>,
    context: GlobalRef,
    class_loader: GlobalRef,
    activity: Option<GlobalRef>,
}

static JNI: OnceLock<RwLock<AndroidJni>> = OnceLock::new();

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
    let result = (|| {
        let context = env
            .call_method(
                &activity,
                "getApplicationContext",
                "()Landroid/content/Context;",
                &[],
            )
            .map_err(|e| format!("getApplicationContext failed: {e:?}"))?
            .l()
            .map_err(|e| format!("getApplicationContext returned invalid object: {e:?}"))?;
        install(vm.clone(), &mut env, context, Some(&activity))
    })();
    std::mem::forget(activity);
    result
}

pub fn init_from_context(env: &mut JNIEnv<'_>, context: JObject<'_>) -> JniResult<()> {
    let vm = Arc::new(
        env.get_java_vm()
            .map_err(|e| format!("get_java_vm failed: {e:?}"))?,
    );
    let application_context = env
        .call_method(
            &context,
            "getApplicationContext",
            "()Landroid/content/Context;",
            &[],
        )
        .map_err(|e| format!("getApplicationContext failed: {e:?}"))?
        .l()
        .map_err(|e| format!("getApplicationContext returned invalid object: {e:?}"))?;
    let context = if application_context.is_null() {
        context
    } else {
        application_context
    };
    install(vm, env, context, None)
}

fn install(
    vm: Arc<JavaVM>,
    env: &mut JNIEnv<'_>,
    context: JObject<'_>,
    activity: Option<&JObject<'_>>,
) -> JniResult<()> {
    let context = env
        .new_global_ref(context)
        .map_err(|e| format!("new_global_ref(context) failed: {e:?}"))?;
    let loader = env
        .call_method(
            context.as_obj(),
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
    let activity = activity
        .map(|value| {
            env.new_global_ref(value)
                .map_err(|e| format!("new_global_ref(activity) failed: {e:?}"))
        })
        .transpose()?;
    let state = AndroidJni {
        vm,
        context,
        class_loader,
        activity,
    };

    if let Some(current) = JNI.get() {
        let mut current = current.write();
        current.vm = state.vm;
        current.context = state.context;
        current.class_loader = state.class_loader;
        if state.activity.is_some() {
            current.activity = state.activity;
        }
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

    env.push_local_frame(64)
        .map_err(|e| format!("push_local_frame failed: {e:?}"))?;
    let result = match catch_unwind(AssertUnwindSafe(|| f(&mut env))) {
        Ok(result) => result,
        Err(_) => Err("Android JNI callback panicked".to_owned()),
    };
    clear_pending_exception(&mut env);

    let pop_result = unsafe { env.pop_local_frame(&JObject::null()) };
    if result.is_ok() {
        if let Err(error) = pop_result {
            return Err(format!("pop_local_frame failed: {error:?}"));
        }
    }
    result
}

pub fn with_activity<R>(
    f: impl for<'a> FnOnce(&mut JNIEnv<'a>, JObject<'a>) -> JniResult<R>,
) -> JniResult<R> {
    with_env(|env| {
        let Some(jni) = JNI.get() else {
            return Err("Android JNI context not initialized".to_owned());
        };
        let activity = jni
            .read()
            .activity
            .clone()
            .ok_or_else(|| "Android Activity is not available".to_owned())?;
        let activity = env
            .new_local_ref(activity.as_obj())
            .map_err(|e| format!("new_local_ref(activity) failed: {e:?}"))?;
        f(env, activity)
    })
}

pub fn set_activity(env: &mut JNIEnv<'_>, activity: &JObject<'_>) -> JniResult<()> {
    let state = JNI
        .get()
        .ok_or_else(|| "Android JNI context not initialized".to_owned())?;
    let activity = env
        .new_global_ref(activity)
        .map_err(|e| format!("new_global_ref(activity) failed: {e:?}"))?;
    state.write().activity = Some(activity);
    Ok(())
}

pub fn with_context<R>(
    f: impl for<'a> FnOnce(&mut JNIEnv<'a>, JObject<'a>) -> JniResult<R>,
) -> JniResult<R> {
    with_env(|env| {
        let Some(jni) = JNI.get() else {
            return Err("Android JNI context not initialized".to_owned());
        };
        let context = jni.read().context.clone();
        let context = env
            .new_local_ref(context.as_obj())
            .map_err(|e| format!("new_local_ref(context) failed: {e:?}"))?;
        f(env, context)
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
