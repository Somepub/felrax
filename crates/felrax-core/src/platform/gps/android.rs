use android_activity::AndroidApp;
use log::trace;

use crate::dispatcher::DispatcherHandle;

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
    use crate::{
        dispatcher::DispatcherEvent,
        platform::gps::{GpsLocation, GpsOrigin},
    };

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

    pub fn start_location_updates() -> Result<(), String> {
        crate::platform::jni::with_activity(|env, activity| {
            let class =
                crate::platform::jni::find_app_class(env, "ee.felrax.android.LocationProvider")?;
            env.call_static_method(
                class,
                "startFromContext",
                "(Landroid/content/Context;)V",
                &[JValue::Object(&activity)],
            )
            .map_err(|e| format!("LocationProvider.startFromContext failed: {e:?}"))?;
            Ok(())
        })
    }

    pub fn stop_location_updates() -> Result<(), String> {
        crate::platform::jni::with_env(|env| {
            let class =
                crate::platform::jni::find_app_class(env, "ee.felrax.android.LocationProvider")?;
            env.call_static_method(class, "stop", "()V", &[])
                .map_err(|e| format!("LocationProvider.stop failed: {e:?}"))?;
            Ok(())
        })
    }

    pub fn apply_settings(enabled: bool, interval_ms: i64, source: i32) -> Result<(), String> {
        crate::platform::jni::with_env(|env| {
            let class =
                crate::platform::jni::find_app_class(env, "ee.felrax.android.LocationProvider")?;
            env.call_static_method(&class, "setEnabled", "(Z)V", &[JValue::Bool(enabled as u8)])
                .map_err(|e| format!("LocationProvider.setEnabled failed: {e:?}"))?;
            env.call_static_method(
                &class,
                "setIntervalMs",
                "(J)V",
                &[JValue::Long(interval_ms)],
            )
            .map_err(|e| format!("LocationProvider.setIntervalMs failed: {e:?}"))?;
            env.call_static_method(class, "setMode", "(I)V", &[JValue::Int(source)])
                .map_err(|e| format!("LocationProvider.setMode failed: {e:?}"))?;
            Ok(())
        })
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
        trace!("GPS {} {} acc={}", latitude, longitude, accuracy,);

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
            origin: GpsOrigin::Device,
        };

        if let Some(dispatcher) = DISPATCHER.get() {
            dispatcher.dispatch(DispatcherEvent::Gps(location));
        }
    }
}
