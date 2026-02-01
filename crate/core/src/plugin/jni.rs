use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};

use crate::plugin::get_host_bus;
use android_activity::AndroidApp;
use jni::{
    JNIEnv, JavaVM,
    errors::Error as JniError,
    objects::{GlobalRef, JByteArray, JClass, JObject, JObjectArray, JString, JValue},
    sys::jbyteArray,
};
use log::{debug, error};

static DISCOVERY: OnceLock<DiscoveryJni> = OnceLock::new();

struct DiscoveryJni {
    vm: Arc<JavaVM>,
    ctx: GlobalRef,
}

type JniResult<T> = Result<T, JniError>;

#[derive(Debug, Clone)]
pub struct DiscoveredPlugin {
    pub package_name: String,
    pub service_name: String,
    pub id: String,
    pub name: String,
    pub version: String,
}

pub fn init_discovery(vm: Arc<JavaVM>, ctx: GlobalRef) {
    let _ = DISCOVERY.set(DiscoveryJni { vm, ctx });
}

fn with_env<R>(
    f: impl for<'a> FnOnce(&mut JNIEnv<'a>, JObject<'a>) -> JniResult<R>,
) -> JniResult<R> {
    let st = DISCOVERY.get().expect("init_discovery not called");
    let mut env = st.vm.attach_current_thread()?;
    let ctx = env.new_local_ref(st.ctx.as_obj())?;
    f(&mut env, ctx)
}

fn load_class_with_ctx_loader<'env>(
    env: &mut JNIEnv<'env>,
    ctx: &JObject<'env>,
    dotted_name: &str,
) -> JniResult<JClass<'env>> {
    let loader = env
        .call_method(ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
        .l()?;

    let name = env.new_string(dotted_name)?;

    let cls_obj = env
        .call_method(
            loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&JObject::from(name))],
        )?
        .l()?;

    Ok(JClass::from(cls_obj))
}

fn call_get_string(env: &mut JNIEnv<'_>, obj: &JObject<'_>, getter: &str) -> JniResult<String> {
    let v = env
        .call_method(obj, getter, "()Ljava/lang/String;", &[])?
        .l()?;
    let js = JString::from(v);
    Ok(env.get_string(&js)?.to_string_lossy().to_string())
}

pub fn discover_plugins() -> Vec<DiscoveredPlugin> {
    let res: JniResult<Vec<DiscoveredPlugin>> = with_env(|env, ctx| {
        let cls = load_class_with_ctx_loader(env, &ctx, "ee.felrax.android.PluginDiscovery")?;

        let arr = env
            .call_static_method(
                cls,
                "discover",
                "(Landroid/content/Context;)[Lee/felrax/android/DiscoveredPlugin;",
                &[JValue::Object(&ctx)],
            )?
            .l()?;

        let arr = JObjectArray::from(arr);
        let len = env.get_array_length(&arr)?;

        let mut out = Vec::with_capacity(len as usize);
        for i in 0..len {
            let obj = env.get_object_array_element(&arr, i)?;

            let package_name = call_get_string(env, &obj, "getPackageName")?;
            let service_name = call_get_string(env, &obj, "getServiceName")?;
            let id = call_get_string(env, &obj, "getId")?;
            let name = call_get_string(env, &obj, "getName")?;
            let version = call_get_string(env, &obj, "getVersion")?;

            out.push(DiscoveredPlugin {
                package_name,
                service_name,
                id,
                name,
                version,
            });
        }

        Ok(out)
    });

    match res {
        Ok(v) => v,
        Err(e) => {
            error!("discover_plugins JNI error: {:?}", e);
            Vec::new()
        }
    }
}

pub fn start_plugin(package_name: &str, service_name: &str) -> bool {
    let res: JniResult<bool> = with_env(|env, ctx| {
        let cls = load_class_with_ctx_loader(env, &ctx, "ee.felrax.android.PluginDiscovery")?;

        let pkg = env.new_string(package_name)?;
        let svc = env.new_string(service_name)?;

        let ok = env
            .call_static_method(
                cls,
                "start",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Z",
                &[
                    JValue::Object(&ctx),
                    JValue::Object(&JObject::from(pkg)),
                    JValue::Object(&JObject::from(svc)),
                ],
            )?
            .z()?;

        Ok(ok)
    });

    match res {
        Ok(v) => v,
        Err(e) => {
            error!("start_plugin JNI error: {:?}", e);
            false
        }
    }
}

pub fn stop_plugin(package_name: &str, service_name: &str) -> bool {
    let res: JniResult<bool> = with_env(|env, ctx| {
        let cls = load_class_with_ctx_loader(env, &ctx, "ee.felrax.android.PluginDiscovery")?;

        let pkg = env.new_string(package_name)?;
        let svc = env.new_string(service_name)?;

        let ok = env
            .call_static_method(
                cls,
                "stop",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Z",
                &[
                    JValue::Object(&ctx),
                    JValue::Object(&JObject::from(pkg)),
                    JValue::Object(&JObject::from(svc)),
                ],
            )?
            .z()?;

        Ok(ok)
    });

    match res {
        Ok(v) => v,
        Err(e) => {
            error!("stop_plugin JNI error: {:?}", e);
            false
        }
    }
}

pub fn init_discovery_from_app(app: &AndroidApp) {
    let vm: Arc<JavaVM> = unsafe {
        Arc::new(
            JavaVM::from_raw(app.vm_as_ptr() as *mut *const jni::sys::JNIInvokeInterface_)
                .expect("JavaVM::from_raw failed"),
        )
    };

    let mut env = vm
        .attach_current_thread()
        .expect("attach_current_thread failed");

    let activity_obj = unsafe { JObject::from_raw(app.activity_as_ptr() as *mut _) };
    let activity = env
        .new_global_ref(activity_obj)
        .expect("new_global_ref(activity) failed");

    init_discovery(vm.clone(), activity);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_PluginNative_sendMessage(
    mut env: JNIEnv,
    _class: JClass,
    _bus_handle: i64,
    bytes: JByteArray,
) -> jbyteArray {
    let in_bytes = match env.convert_byte_array(bytes) {
        Ok(v) => v,
        Err(_) => return std::ptr::null_mut(),
    };

    let out = get_host_bus().submit_message(&in_bytes);

    match env.byte_array_from_slice(&out) {
        Ok(arr) => arr.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_PluginNative_pollEvent(
    mut env: JNIEnv,
    _class: JClass,
    _bus_handle: i64,
) -> jbyteArray {
    let res = catch_unwind(AssertUnwindSafe(|| {
        let Some(out) = get_host_bus().try_poll_event_bytes() else {
            return std::ptr::null_mut();
        };
        match env.byte_array_from_slice(&out) {
            Ok(arr) => arr.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    }));

    res.unwrap_or(std::ptr::null_mut())
}
