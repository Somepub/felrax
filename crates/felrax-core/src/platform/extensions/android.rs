use android_activity::AndroidApp;
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JClass, JObject, JObjectArray, JString, JValue},
};
use log::error;
use std::sync::{Arc, OnceLock};

use crate::platform::extensions::Extension;

static JNI: OnceLock<AndroidExtensionJni> = OnceLock::new();

struct AndroidExtensionJni {
    vm: Arc<JavaVM>,
    context: GlobalRef,
}

type JniResult<T> = Result<T, String>;

pub fn init(app: &AndroidApp) -> Result<(), String> {
    if JNI.get().is_some() {
        return Ok(());
    }

    let vm = unsafe {
        Arc::new(
            JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM)
                .map_err(|e| format!("JavaVM::from_raw failed: {e:?}"))?,
        )
    };

    let context = {
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| format!("attach_current_thread failed: {e:?}"))?;

        let activity = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };

        env.new_global_ref(activity)
            .map_err(|e| format!("new_global_ref(activity) failed: {e:?}"))?
    };

    JNI.set(AndroidExtensionJni { vm, context })
        .map_err(|_| "Android extension JNI already initialized".to_string())?;

    Ok(())
}

fn with_env<R>(
    f: impl for<'a> FnOnce(&mut JNIEnv<'a>, JObject<'a>) -> JniResult<R>,
) -> JniResult<R> {
    let state = JNI
        .get()
        .ok_or_else(|| "Android extension JNI not initialized".to_string())?;

    let mut env = state
        .vm
        .attach_current_thread()
        .map_err(|e| format!("attach_current_thread failed: {e:?}"))?;

    let context = env
        .new_local_ref(state.context.as_obj())
        .map_err(|e| format!("new_local_ref(context) failed: {e:?}"))?;

    f(&mut env, context)
}

fn load_class_with_context_loader<'env>(
    env: &mut JNIEnv<'env>,
    context: &JObject<'env>,
    dotted_name: &str,
) -> JniResult<JClass<'env>> {
    let loader = env
        .call_method(context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| format!("getClassLoader failed: {e:?}"))?
        .l()
        .map_err(|e| format!("getClassLoader returned invalid object: {e:?}"))?;

    let name = env
        .new_string(dotted_name)
        .map_err(|e| format!("new_string({dotted_name}) failed: {e:?}"))?;

    let class_object = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&JObject::from(name))],
        )
        .map_err(|e| format!("ClassLoader.loadClass({dotted_name}) failed: {e:?}"))?
        .l()
        .map_err(|e| format!("loadClass returned invalid object: {e:?}"))?;

    Ok(JClass::from(class_object))
}

fn call_get_string(env: &mut JNIEnv<'_>, object: &JObject<'_>, getter: &str) -> JniResult<String> {
    let value = env
        .call_method(object, getter, "()Ljava/lang/String;", &[])
        .map_err(|e| format!("{getter}() failed: {e:?}"))?
        .l()
        .map_err(|e| format!("{getter}() returned invalid object: {e:?}"))?;

    let string = JString::from(value);

    env.get_string(&string)
        .map(|s| s.to_string_lossy().to_string())
        .map_err(|e| format!("get_string({getter}) failed: {e:?}"))
}

pub fn discover() -> Vec<Extension> {
    let result = with_env(|env, context| {
        let class =
            load_class_with_context_loader(env, &context, "ee.felrax.android.PluginDiscovery")?;

        let array_object = env
            .call_static_method(
                class,
                "discover",
                "(Landroid/content/Context;)[Lee/felrax/android/DiscoveredPlugin;",
                &[JValue::Object(&context)],
            )
            .map_err(|e| format!("PluginDiscovery.discover failed: {e:?}"))?
            .l()
            .map_err(|e| format!("PluginDiscovery.discover returned invalid object: {e:?}"))?;

        let array = JObjectArray::from(array_object);

        let len = env
            .get_array_length(&array)
            .map_err(|e| format!("get_array_length failed: {e:?}"))?;

        let mut out = Vec::with_capacity(len as usize);

        for i in 0..len {
            let object = env
                .get_object_array_element(&array, i)
                .map_err(|e| format!("get_object_array_element({i}) failed: {e:?}"))?;

            out.push(Extension {
                package_name: call_get_string(env, &object, "getPackageName")?,
                service_name: call_get_string(env, &object, "getServiceName")?,
                id: call_get_string(env, &object, "getId")?,
                name: call_get_string(env, &object, "getName")?,
                version: call_get_string(env, &object, "getVersion")?,
            });
        }

        Ok(out)
    });

    match result {
        Ok(extensions) => extensions,
        Err(e) => {
            error!("Android extension discover failed: {e}");
            Vec::new()
        }
    }
}

pub fn start(extension: &Extension) -> bool {
    call_bool_static(
        "start",
        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Z",
        &extension.package_name,
        &extension.service_name,
    )
}

pub fn stop(extension: &Extension) -> bool {
    call_bool_static(
        "stop",
        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Z",
        &extension.package_name,
        &extension.service_name,
    )
}

pub fn is_running(extension_id: &str) -> bool {
    let _ = extension_id;

    // If you want true state here, add PluginDiscovery.isRunning(context, id): Boolean on Kotlin side.
    true
}

fn call_bool_static(method: &str, signature: &str, package_name: &str, service_name: &str) -> bool {
    let result = with_env(|env, context| {
        let class =
            load_class_with_context_loader(env, &context, "ee.felrax.android.PluginDiscovery")?;

        let package_name = env
            .new_string(package_name)
            .map_err(|e| format!("new_string(package_name) failed: {e:?}"))?;

        let service_name = env
            .new_string(service_name)
            .map_err(|e| format!("new_string(service_name) failed: {e:?}"))?;

        env.call_static_method(
            class,
            method,
            signature,
            &[
                JValue::Object(&context),
                JValue::Object(&JObject::from(package_name)),
                JValue::Object(&JObject::from(service_name)),
            ],
        )
        .map_err(|e| format!("PluginDiscovery.{method} failed: {e:?}"))?
        .z()
        .map_err(|e| format!("PluginDiscovery.{method} returned invalid bool: {e:?}"))
    });

    match result {
        Ok(ok) => ok,
        Err(e) => {
            error!("Android extension {method} failed: {e}");
            false
        }
    }
}
