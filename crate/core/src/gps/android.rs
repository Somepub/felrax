use crate::gps::GpsCallback;
use android_activity::AndroidApp;
use log::{debug, error, info};
use std::sync::{Arc, Mutex};

pub struct AndroidGpsManager {
    callback: GpsCallback,
}

impl AndroidGpsManager {
    pub fn new() -> Self {
        Self {
            callback: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_location_callback<F>(&self, callback: F)
    where
        F: Fn(GpsLocation) + Send + 'static,
    {
        *self.callback.lock().unwrap() = Some(Box::new(callback));
        android_gps::set_global_callback(self.callback.clone());
    }

    pub fn start_location_updates(&self, _app: &AndroidApp) -> Result<(), String> {
        android_gps::start_location_updates()
    }

    pub fn stop_location_updates(&self, _app: &AndroidApp) -> Result<(), String> {
        android_gps::stop_location_updates()
    }
}

mod android_gps {
    use super::*;
    use jni::objects::{JClass, JObject, JValue};
    use jni::sys::jdouble;
    use jni::{JNIEnv, JavaVM};
    use ndk_context::android_context;

    lazy_static::lazy_static! {
        static ref GPS_CALLBACK: Arc<Mutex<Option<GpsCallback>>> =
            Arc::new(Mutex::new(None));
    }

    pub fn set_global_callback(callback: GpsCallback) {
        *GPS_CALLBACK.lock().unwrap() = Some(callback);
    }

    pub fn start_location_updates() -> Result<(), String> {
        let ctx = ndk_context::android_context();

        let vm =
            unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{:?}", e))?;

        let mut env = vm.attach_current_thread().map_err(|e| format!("{:?}", e))?;

        let activity =
            unsafe { jni::objects::JObject::from_raw(ctx.context() as jni::sys::jobject) };
        let activity = env
            .new_global_ref(activity)
            .map_err(|e| format!("{:?}", e))?;

        let class_loader = env
            .call_method(
                activity.as_obj(),
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )
            .map_err(|e| format!("{:?}", e))?
            .l()
            .map_err(|e| format!("{:?}", e))?;

        let name = env
            .new_string("ee.felrax.android.LocationProvider")
            .map_err(|e| format!("{:?}", e))?;

        let name_obj = jni::objects::JObject::from(name);

        let location_provider_class = env
            .call_method(
                class_loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[jni::objects::JValue::Object(&name_obj)],
            )
            .map_err(|e| format!("{:?}", e))?
            .l()
            .map_err(|e| format!("{:?}", e))?;

        env.call_static_method(
            jni::objects::JClass::from(location_provider_class),
            "start",
            "(Landroid/app/Activity;)V",
            &[jni::objects::JValue::Object(activity.as_obj())],
        )
        .map_err(|e| format!("{:?}", e))?;

        Ok(())
    }

    pub fn stop_location_updates() -> Result<(), String> {
        let ctx = ndk_context::android_context();

        let vm =
            unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{:?}", e))?;

        let mut env = vm.attach_current_thread().map_err(|e| format!("{:?}", e))?;

        let activity =
            unsafe { jni::objects::JObject::from_raw(ctx.context() as jni::sys::jobject) };
        let activity = env
            .new_global_ref(activity)
            .map_err(|e| format!("{:?}", e))?;

        let class_loader = env
            .call_method(
                activity.as_obj(),
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )
            .map_err(|e| format!("{:?}", e))?
            .l()
            .map_err(|e| format!("{:?}", e))?;

        let name = env
            .new_string("ee.felrax.android.LocationProvider")
            .map_err(|e| format!("{:?}", e))?;

        let name_obj = jni::objects::JObject::from(name);

        let location_provider_class = env
            .call_method(
                class_loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[jni::objects::JValue::Object(&name_obj)],
            )
            .map_err(|e| format!("{:?}", e))?
            .l()
            .map_err(|e| format!("{:?}", e))?;

        env.call_static_method(
            jni::objects::JClass::from(location_provider_class),
            "stop",
            "(Landroid/app/Activity;)V",
            &[jni::objects::JValue::Object(activity.as_obj())],
        )
        .map_err(|e| format!("{:?}", e))?;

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
        info!("GPS {} {} acc={}", latitude, longitude, accuracy);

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

        let cb_opt = { GPS_CALLBACK.lock().unwrap().clone() };

        if let Some(cb_arc) = cb_opt {
            if let Some(cb) = cb_arc.lock().unwrap().as_ref() {
                cb(location);
            }
        }
    }
}
