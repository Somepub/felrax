//! Android handling for platform plugins.

use jni::{
    Env,
    objects::{JObject, JObjectArray, JString, JValue},
    signature::RuntimeMethodSignature,
    strings::JNIString,
};

use crate::platform::{
    jni as platform_jni,
    plugins::{BackendPluginStatus, InstalledPlugin},
};

type JniResult<T> = Result<T, String>;

pub fn init() -> Result<(), String> {
    platform_jni::with_env(|_| Ok(()))
}

fn with_env<R>(f: impl for<'a> FnOnce(&mut Env<'a>, JObject<'a>) -> JniResult<R>) -> JniResult<R> {
    platform_jni::with_context(f)
}

fn call_get_string(env: &mut Env<'_>, object: &JObject<'_>, getter: &str) -> JniResult<String> {
    let method = JNIString::from(getter);
    let value = env
        .call_method(object, &method, jni::jni_sig!("()Ljava/lang/String;"), &[])
        .map_err(|e| format!("{getter}() failed: {e:?}"))?
        .l()
        .map_err(|e| format!("{getter}() returned invalid object: {e:?}"))?;

    let string = env
        .cast_local::<JString>(value)
        .map_err(|e| format!("{getter}() returned a non-string object: {e:?}"))?;

    string
        .try_to_string(env)
        .map_err(|e| format!("get_string({getter}) failed: {e:?}"))
}

pub fn discover() -> Vec<InstalledPlugin> {
    let result = with_env(|env, context| {
        let class = platform_jni::find_app_class(env, "ee.felrax.runtime.PluginDiscovery")?;

        let array_object = env
            .call_static_method(
                class,
                jni::jni_str!("discover"),
                jni::jni_sig!("(Landroid/content/Context;)[Lee/felrax/runtime/DiscoveredPlugin;"),
                &[JValue::Object(&context)],
            )
            .map_err(|e| format!("PluginDiscovery.discover failed: {e:?}"))?
            .l()
            .map_err(|e| format!("PluginDiscovery.discover returned invalid object: {e:?}"))?;

        let array = env
            .cast_local::<JObjectArray>(array_object)
            .map_err(|e| format!("PluginDiscovery.discover returned a non-array object: {e:?}"))?;

        let len = array
            .len(env)
            .map_err(|e| format!("get_array_length failed: {e:?}"))?;

        let mut out = Vec::with_capacity(len as usize);

        for i in 0..len {
            let object = array
                .get_element(env, i)
                .map_err(|e| format!("get_object_array_element({i}) failed: {e:?}"))?;

            out.push(InstalledPlugin {
                package_name: call_get_string(env, &object, "getPackageName")?,
                service_name: call_get_string(env, &object, "getServiceName")?,
                id: call_get_string(env, &object, "getId")?,
                name: call_get_string(env, &object, "getName")?,
                version: call_get_string(env, &object, "getVersion")?,
                api_version: env
                    .call_method(
                        &object,
                        jni::jni_str!("getApiVersion"),
                        jni::jni_sig!("()I"),
                        &[],
                    )
                    .map_err(|e| format!("getApiVersion() failed: {e:?}"))?
                    .i()
                    .map_err(|e| format!("getApiVersion() returned invalid int: {e:?}"))?
                    as u32,
                capabilities: call_get_string(env, &object, "getCapabilities")?
                    .split(',')
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .collect(),
                development: cfg!(debug_assertions)
                    && env
                        .call_method(
                            &object,
                            jni::jni_str!("getDevelopment"),
                            jni::jni_sig!("()Z"),
                            &[],
                        )
                        .map_err(|e| format!("getDevelopment() failed: {e:?}"))?
                        .z()
                        .map_err(|e| format!("getDevelopment() returned invalid boolean: {e:?}"))?,
            });
        }

        Ok(out)
    });

    match result {
        Ok(plugins) => plugins,
        Err(e) => {
            log::error!("Android plugin discovery failed: {e}");
            Vec::new()
        }
    }
}

pub fn start(plugin: &InstalledPlugin, token: &str) -> Result<(), String> {
    call_bool_static(
        "start",
        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",
        &plugin.package_name,
        &plugin.service_name,
        Some((&plugin.id, token)),
    )
}

pub fn stop(plugin: &InstalledPlugin) -> Result<(), String> {
    call_bool_static(
        "stop",
        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Z",
        &plugin.package_name,
        &plugin.service_name,
        None,
    )
}

pub(crate) fn status(plugin_id: &str) -> BackendPluginStatus {
    let result = with_env(|env, _context| {
        let class = platform_jni::find_app_class(env, "ee.felrax.runtime.PluginDiscovery")?;
        let plugin_id = env
            .new_string(plugin_id)
            .map_err(|e| format!("new_string(plugin_id) failed: {e:?}"))?;
        let plugin_id = JObject::from(plugin_id);
        env.call_static_method(
            class,
            jni::jni_str!("status"),
            jni::jni_sig!("(Ljava/lang/String;)I"),
            &[JValue::Object(&plugin_id)],
        )
        .map_err(|e| format!("PluginDiscovery.status failed: {e:?}"))?
        .i()
        .map_err(|e| format!("PluginDiscovery.status returned invalid int: {e:?}"))
    });

    match result {
        Ok(1 | 2) => BackendPluginStatus::Alive,
        Ok(3) => BackendPluginStatus::Crashed("Android plugin service disconnected".to_owned()),
        Ok(_) => BackendPluginStatus::Stopped,
        Err(error) => BackendPluginStatus::Crashed(error),
    }
}

pub(crate) fn uninstall(plugin: &InstalledPlugin) -> Result<(), String> {
    let result = with_env(|env, context| {
        let class = platform_jni::find_app_class(env, "ee.felrax.runtime.PluginDiscovery")?;
        let package_name = env
            .new_string(&plugin.package_name)
            .map_err(|e| format!("new_string(package_name) failed: {e:?}"))?;
        let package_name = JObject::from(package_name);
        env.call_static_method(
            class,
            jni::jni_str!("uninstall"),
            jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;)Z"),
            &[JValue::Object(&context), JValue::Object(&package_name)],
        )
        .map_err(|e| format!("PluginDiscovery.uninstall failed: {e:?}"))?
        .z()
        .map_err(|e| format!("PluginDiscovery.uninstall returned invalid bool: {e:?}"))
    });

    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err("Android rejected the uninstall request".to_owned()),
        Err(error) => Err(error),
    }
}

fn call_bool_static(
    method: &str,
    signature: &str,
    package_name: &str,
    service_name: &str,
    credentials: Option<(&str, &str)>,
) -> Result<(), String> {
    let result = with_env(|env, context| {
        let class = platform_jni::find_app_class(env, "ee.felrax.runtime.PluginDiscovery")?;

        let package_name = env
            .new_string(package_name)
            .map_err(|e| format!("new_string(package_name) failed: {e:?}"))?;

        let service_name = env
            .new_string(service_name)
            .map_err(|e| format!("new_string(service_name) failed: {e:?}"))?;

        let plugin_id = credentials
            .map(|(plugin_id, _)| plugin_id)
            .unwrap_or_default();
        let token = credentials.map(|(_, token)| token).unwrap_or_default();
        let plugin_id = env
            .new_string(plugin_id)
            .map_err(|e| format!("new_string(plugin_id) failed: {e:?}"))?;
        let token = env
            .new_string(token)
            .map_err(|e| format!("new_string(token) failed: {e:?}"))?;
        let package_name_object = JObject::from(package_name);
        let service_name_object = JObject::from(service_name);
        let mut args = vec![
            JValue::Object(&context),
            JValue::Object(&package_name_object),
            JValue::Object(&service_name_object),
        ];
        let plugin_id_object = JObject::from(plugin_id);
        let token_object = JObject::from(token);
        if credentials.is_some() {
            args.push(JValue::Object(&plugin_id_object));
            args.push(JValue::Object(&token_object));
        }
        let method_name = JNIString::from(method);
        let signature = RuntimeMethodSignature::from_str(signature)
            .map_err(|error| format!("PluginDiscovery.{method} signature invalid: {error:?}"))?;
        env.call_static_method(class, &method_name, signature.method_signature(), &args)
            .map_err(|e| format!("PluginDiscovery.{method} failed: {e:?}"))?
            .z()
            .map_err(|e| format!("PluginDiscovery.{method} returned invalid bool: {e:?}"))
    });

    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!("Android plugin {method} was rejected")),
        Err(error) => Err(format!("Android plugin {method} failed: {error}")),
    }
}
