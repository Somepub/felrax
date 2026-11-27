//! JNI helpers for platform services.

use android_activity::AndroidApp;
use jni::{
    Env, EnvUnowned, JavaVM,
    objects::{Global, JClass, JObject, JValue},
};
use parking_lot::RwLock;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, OnceLock},
};

pub type JniResult<T> = Result<T, String>;

struct AndroidJni {
    vm: Arc<JavaVM>,
    context: Global<JObject<'static>>,
    class_loader: Global<JObject<'static>>,
    activity: Option<Global<JObject<'static>>>,
}

static JNI: OnceLock<RwLock<AndroidJni>> = OnceLock::new();

pub fn init(app: &AndroidApp) -> JniResult<()> {
    let vm = unsafe { Arc::new(JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM)) };
    vm.attach_current_thread(|env| -> jni::errors::Result<JniResult<()>> {
        let result = (|| {
            let activity =
                unsafe { JObject::from_raw(env, app.activity_as_ptr() as jni::sys::jobject) };
            let context = env
                .call_method(
                    &activity,
                    jni::jni_str!("getApplicationContext"),
                    jni::jni_sig!("()Landroid/content/Context;"),
                    &[],
                )
                .map_err(|e| format!("getApplicationContext failed: {e:?}"))?
                .l()
                .map_err(|e| format!("getApplicationContext returned invalid object: {e:?}"))?;
            install(vm.clone(), env, context, Some(&activity))
        })();
        Ok(result)
    })
    .map_err(|e| format!("attach_current_thread failed: {e:?}"))?
}

pub fn init_from_context(env: &mut Env<'_>, context: JObject<'_>) -> JniResult<()> {
    let vm = Arc::new(
        env.get_java_vm()
            .map_err(|e| format!("get_java_vm failed: {e:?}"))?,
    );
    let application_context = env
        .call_method(
            &context,
            jni::jni_str!("getApplicationContext"),
            jni::jni_sig!("()Landroid/content/Context;"),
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
    env: &mut Env<'_>,
    context: JObject<'_>,
    activity: Option<&JObject<'_>>,
) -> JniResult<()> {
    let context = env
        .new_global_ref(context)
        .map_err(|e| format!("new_global_ref(context) failed: {e:?}"))?;
    let loader = env
        .call_method(
            &context,
            jni::jni_str!("getClassLoader"),
            jni::jni_sig!("()Ljava/lang/ClassLoader;"),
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

pub fn with_env<R>(f: impl for<'a> FnOnce(&mut Env<'a>) -> JniResult<R>) -> JniResult<R> {
    let state = JNI
        .get()
        .ok_or_else(|| "Android JNI context not initialized".to_owned())?;
    let vm = state.read().vm.clone();
    vm.attach_current_thread(|env| -> jni::errors::Result<JniResult<R>> {
        match catch_unwind(AssertUnwindSafe(|| f(env))) {
            Ok(result) => Ok(result),
            Err(_) => Ok(Err("Android JNI callback panicked".to_owned())),
        }
    })
    .map_err(|e| format!("attach_current_thread failed: {e:?}"))?
}

pub fn with_activity<R>(
    f: impl for<'a> FnOnce(&mut Env<'a>, JObject<'a>) -> JniResult<R>,
) -> JniResult<R> {
    with_env(|env| {
        let Some(jni) = JNI.get() else {
            return Err("Android JNI context not initialized".to_owned());
        };
        let jni = jni.read();
        let Some(activity) = jni.activity.as_ref() else {
            return Err("Android Activity is not available".to_owned());
        };
        let activity = env
            .new_local_ref(activity.as_obj())
            .map_err(|e| format!("new_local_ref(activity) failed: {e:?}"))?;
        f(env, activity)
    })
}

pub fn microphone_permission_granted() -> JniResult<bool> {
    with_activity(|env, activity| {
        env.call_method(
            &activity,
            jni::jni_str!("microphonePermissionGranted"),
            jni::jni_sig!("()Z"),
            &[],
        )
        .map_err(|error| format!("FelraxActivity.microphonePermissionGranted failed: {error:?}"))?
        .z()
        .map_err(|error| format!("microphone permission result was invalid: {error:?}"))
    })
}

pub fn request_microphone_permission() -> JniResult<()> {
    with_activity(|env, activity| {
        env.call_method(
            &activity,
            jni::jni_str!("requestMicrophonePermission"),
            jni::jni_sig!("()V"),
            &[],
        )
        .map_err(|error| format!("FelraxActivity.requestMicrophonePermission failed: {error:?}"))?;
        Ok(())
    })
}

pub fn set_microphone_foreground_active(active: bool) -> JniResult<()> {
    with_activity(|env, activity| {
        env.call_method(
            &activity,
            jni::jni_str!("setMicrophoneForegroundActive"),
            jni::jni_sig!("(Z)V"),
            &[JValue::Bool(active)],
        )
        .map_err(|error| {
            format!("FelraxActivity.setMicrophoneForegroundActive failed: {error:?}")
        })?;
        Ok(())
    })
}

pub fn set_activity(env: &mut Env<'_>, activity: &JObject<'_>) -> JniResult<()> {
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
    f: impl for<'a> FnOnce(&mut Env<'a>, JObject<'a>) -> JniResult<R>,
) -> JniResult<R> {
    with_env(|env| {
        let Some(jni) = JNI.get() else {
            return Err("Android JNI context not initialized".to_owned());
        };
        let jni = jni.read();
        let context = env
            .new_local_ref(jni.context.as_obj())
            .map_err(|e| format!("new_local_ref(context) failed: {e:?}"))?;
        f(env, context)
    })
}

pub fn find_app_class<'a>(env: &mut Env<'a>, dotted_name: &str) -> JniResult<JClass<'a>> {
    let state = JNI
        .get()
        .ok_or_else(|| "Android JNI context not initialized".to_owned())?;
    let state = state.read();
    let name = env
        .new_string(dotted_name)
        .map_err(|e| format!("new_string({dotted_name}) failed: {e:?}"))?;
    let class_loader = env
        .new_local_ref(state.class_loader.as_obj())
        .map_err(|e| format!("new_local_ref(class loader) failed: {e:?}"))?;
    let class = env
        .call_method(
            class_loader,
            jni::jni_str!("loadClass"),
            jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
            &[JValue::Object(&JObject::from(name))],
        )
        .map_err(|e| format!("ClassLoader.loadClass({dotted_name}) failed: {e:?}"))?
        .l()
        .map_err(|e| format!("loadClass returned invalid object: {e:?}"))?;
    env.cast_local::<JClass>(class)
        .map_err(|e| format!("loadClass returned an invalid class: {e:?}"))
}

pub fn with_unowned_env<R>(
    env: &mut EnvUnowned<'_>,
    f: impl for<'a> FnOnce(&mut Env<'a>) -> jni::errors::Result<R>,
) -> R
where
    R: Default,
{
    env.with_env(f)
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}
