use android_activity::AndroidApp;
use jni::JavaVM;
use jni::objects::{GlobalRef, JObject};
use jni::sys::jobject;
use log::warn;
use std::sync::{Arc, OnceLock};

struct ActivityJni {
    vm: Arc<JavaVM>,
    activity: GlobalRef,
    class_loader: GlobalRef,
}

static ACTIVITY_JNI: OnceLock<ActivityJni> = OnceLock::new();

pub fn init_activity_jni(app: &AndroidApp) {
    let vm: Arc<JavaVM> = unsafe {
        Arc::new(
            JavaVM::from_raw(app.vm_as_ptr() as *mut *const jni::sys::JNIInvokeInterface_)
                .expect("JavaVM::from_raw"),
        )
    };
    let activity = {
        let env = vm.attach_current_thread().expect("attach");
        let act_obj = unsafe { JObject::from_raw(app.activity_as_ptr() as *mut _) };
        env.new_global_ref(act_obj).expect("global_ref")
    };
    // Store the app's class loader so background threads can find app classes
    let class_loader = {
        let mut env = vm.attach_current_thread().expect("attach");
        let act_obj = unsafe { JObject::from_raw(app.activity_as_ptr() as *mut _) };
        let act_class = env.get_object_class(&act_obj).expect("get_object_class");
        let cl = env
            .call_method(
                act_class,
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )
            .expect("getClassLoader");
        env.new_global_ref(cl.l().expect("classloader"))
            .expect("global_ref")
    };
    let _ = ACTIVITY_JNI.set(ActivityJni {
        vm,
        activity,
        class_loader,
    });
}

pub fn with_jvm<T>(f: impl FnOnce(&mut jni::JNIEnv) -> T) -> Option<T> {
    if let Some(jni) = ACTIVITY_JNI.get() {
        let mut env = jni.vm.attach_current_thread().ok()?;
        Some(f(&mut env))
    } else {
        None
    }
}

/// Find a class using the app's class loader (works from background threads).
pub fn find_app_class<'a>(
    env: &mut jni::JNIEnv<'a>,
    name: &str,
) -> Option<jni::objects::JClass<'a>> {
    let jni = ACTIVITY_JNI.get()?;
    let jname = env.new_string(name).ok()?;
    let result = env
        .call_method(
            &jni.class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[(&jname).into()],
        )
        .ok()?;
    let obj = result.l().ok()?;
    Some(jni::objects::JClass::from(obj))
}

pub fn with_activity<R>(
    f: impl FnOnce(&mut jni::JNIEnv, JObject) -> Result<R, String>,
) -> Option<R> {
    if let Some(jni) = ACTIVITY_JNI.get() {
        let mut env = jni
            .vm
            .attach_current_thread()
            .map_err(|e| warn!("jni_util: attach_current_thread: {e:?}"))
            .ok()?;
        let activity = env
            .new_local_ref(jni.activity.as_obj())
            .map_err(|e| warn!("jni_util: new_local_ref: {e:?}"))
            .ok()?;
        let result = f(&mut env, activity);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        result.map_err(|e| warn!("jni_util: {e}")).ok()
    } else {
        let ctx = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }
            .map_err(|e| warn!("jni_util: JavaVM::from_raw: {e:?}"))
            .ok()?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| warn!("jni_util: attach_current_thread: {e:?}"))
            .ok()?;
        let activity = unsafe { JObject::from_raw(ctx.context() as jobject) };
        let result = f(&mut env, activity);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        result.map_err(|e| warn!("jni_util: {e}")).ok()
    }
}
