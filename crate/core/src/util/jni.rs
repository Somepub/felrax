use jni::objects::JObject;
use jni::sys::jobject;
use log::warn;

pub fn with_activity<R>(
    f: impl FnOnce(&mut jni::JNIEnv, JObject) -> Result<R, String>,
) -> Option<R> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }
        .map_err(|e| warn!("jni_util: JavaVM::from_raw failed: {e:?}"))
        .ok()?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|e| warn!("jni_util: attach_current_thread failed: {e:?}"))
        .ok()?;
    let activity = unsafe { JObject::from_raw(ctx.context() as jobject) };
    f(&mut env, activity)
        .map_err(|e| warn!("jni_util: {e}"))
        .ok()
}
