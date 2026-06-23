use android_activity::AndroidApp;
use log::debug;

use crate::{
    map::dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::{GpsLocation, GpsSettings},
};

pub struct AndroidGpsManager;

impl AndroidGpsManager {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        android_gps::set_dispatcher(dispatcher);

        Self
    }

    pub fn start_location_updates(&self, _app: &AndroidApp) -> Result<(), String> {
        android_gps::start_location_updates()
    }

    pub fn stop_location_updates(&self, _app: &AndroidApp) -> Result<(), String> {
        android_gps::stop_location_updates()
    }

    pub fn apply_settings(&self, enabled: bool, interval_ms: i64, source: i32) {
        if let Err(e) = android_gps::apply_settings(enabled, interval_ms, source) {
            log::warn!("apply_settings failed: {e}");
        }
    }
}

mod android_gps {
    use super::*;

    use std::sync::OnceLock;

    use jni::{
        JNIEnv,
        objects::{JClass, JValue},
        sys::jdouble,
    };

    static DISPATCHER: OnceLock<DispatcherHandle> = OnceLock::new();

    pub fn set_dispatcher(dispatcher: DispatcherHandle) {
        let _ = DISPATCHER.set(dispatcher);
    }

    fn load_location_provider_class<'a>(
        env: &mut jni::JNIEnv<'a>,
        activity: &jni::objects::GlobalRef,
    ) -> Result<jni::objects::JObject<'a>, String> {
        let class_loader = env
            .call_method(
                activity.as_obj(),
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )
            .map_err(|e| format!("{e:?}"))?
            .l()
            .map_err(|e| format!("{e:?}"))?;

        let name = env
            .new_string("ee.felrax.android.LocationProvider")
            .map_err(|e| format!("{e:?}"))?;

        let name_obj = jni::objects::JObject::from(name);

        env.call_method(
            class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name_obj)],
        )
        .map_err(|e| format!("{e:?}"))?
        .l()
        .map_err(|e| format!("{e:?}"))
    }

    pub fn start_location_updates() -> Result<(), String> {
        let ctx = ndk_context::android_context();

        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{e:?}"))?;

        let mut env = vm.attach_current_thread().map_err(|e| format!("{e:?}"))?;

        let activity =
            unsafe { jni::objects::JObject::from_raw(ctx.context() as jni::sys::jobject) };

        let activity = env.new_global_ref(activity).map_err(|e| format!("{e:?}"))?;

        let cls = load_location_provider_class(&mut env, &activity)?;

        env.call_static_method(
            JClass::from(cls),
            "startFromContext",
            "(Landroid/content/Context;)V",
            &[JValue::Object(activity.as_obj())],
        )
        .map_err(|e| format!("{e:?}"))?;

        Ok(())
    }

    pub fn stop_location_updates() -> Result<(), String> {
        let ctx = ndk_context::android_context();

        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{e:?}"))?;

        let mut env = vm.attach_current_thread().map_err(|e| format!("{e:?}"))?;

        let activity =
            unsafe { jni::objects::JObject::from_raw(ctx.context() as jni::sys::jobject) };

        let activity = env.new_global_ref(activity).map_err(|e| format!("{e:?}"))?;

        let cls = load_location_provider_class(&mut env, &activity)?;

        env.call_static_method(JClass::from(cls), "stop", "()V", &[])
            .map_err(|e| format!("{e:?}"))?;

        Ok(())
    }

    pub fn apply_settings(enabled: bool, interval_ms: i64, source: i32) -> Result<(), String> {
        let ctx = ndk_context::android_context();

        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{e:?}"))?;

        let mut env = vm.attach_current_thread().map_err(|e| format!("{e:?}"))?;

        let activity =
            unsafe { jni::objects::JObject::from_raw(ctx.context() as jni::sys::jobject) };

        let activity = env.new_global_ref(activity).map_err(|e| format!("{e:?}"))?;

        let cls = load_location_provider_class(&mut env, &activity)?;

        let cls = JClass::from(cls);

        env.call_static_method(&cls, "setEnabled", "(Z)V", &[JValue::Bool(enabled as u8)])
            .map_err(|e| format!("{e:?}"))?;

        env.call_static_method(&cls, "setIntervalMs", "(J)V", &[JValue::Long(interval_ms)])
            .map_err(|e| format!("{e:?}"))?;

        env.call_static_method(&cls, "setMode", "(I)V", &[JValue::Int(source)])
            .map_err(|e| format!("{e:?}"))?;

        Ok(())
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_ee_felrax_android_LocationProvider_nativeOnLocationChanged(
        _env: JNIEnv,
        _class: JClass,
        latitude: jdouble,
        longitude: jdouble,
        accuracy: jdouble,
        altitude: jdouble,
        speed: jdouble,
        bearing: f64,
    ) {
        debug!("GPS {} {} acc={}", latitude, longitude, accuracy,);

        let heading_deg = if bearing >= 0.0 { Some(bearing) } else { None };

        let location = GpsLocation {
            latitude,
            longitude,
            accuracy,
            altitude: Some(altitude),
            speed: Some(speed),
            heading_deg,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        };

        if let Some(dispatcher) = DISPATCHER.get() {
            dispatcher.dispatch(DispatcherEvent::Gps(location));
        }
    }
}
