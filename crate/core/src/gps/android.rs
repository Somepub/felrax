use crate::gps::GpsCallback;
use android_activity::AndroidApp;
use log::debug;
use std::sync::{Arc, Mutex};

use crate::gps::GpsLocation;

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

pub fn apply_settings(enabled: bool, interval_ms: i64, source: i32) {
    if let Err(e) = android_gps::apply_settings(enabled, interval_ms, source) {
        log::warn!("apply_settings failed: {e}");
    }
}

mod android_gps {
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::felrax_message::feature::Geom;
    use crate::felrax_message::{
        Envelope, Event, Feature, FeatureAdded, Pli, Point, Version, envelope, event,
    };
    use crate::plugin::get_host_bus;

    use super::*;
    use jni::JNIEnv;
    use jni::objects::{JClass, JValue};
    use jni::sys::jdouble;
    use prost_types::Timestamp;
    use uuid::Uuid;

    lazy_static::lazy_static! {
        static ref GPS_CALLBACK: Arc<Mutex<Option<GpsCallback>>> =
            Arc::new(Mutex::new(None));
    }

    pub fn set_global_callback(callback: GpsCallback) {
        *GPS_CALLBACK.lock().unwrap() = Some(callback);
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
        debug!("GPS {} {} acc={}", latitude, longitude, accuracy);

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
                cb(location.clone());
            }
        }

        let bus = get_host_bus();
        let device = bus.device();

        let groups = device.active_send_groups();
        if groups.is_empty() {
            return;
        }

        for group_id in groups {
            let feature = Feature {
                uid: device.uid.clone(),
                style: None,
                pos: Some(Point {
                    lat: location.latitude,
                    lon: location.longitude,
                }),
                geom: Some(Geom::Pli(Pli {
                    uid: device.uid.clone(),
                    callsign: device.callsign.clone(),
                    ts: location.timestamp,
                })),
            };

            let env = Envelope {
                version: Version::Version1 as i32,
                uid: Uuid::new_v4().to_string(),
                ts: Some(now_ts()),
                sender_uid: device.uid.clone(),
                group: group_id,
                body: Some(envelope::Body::Event(Event {
                    ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                        feature: Some(feature),
                    })),
                })),
            };

            let _ = bus.publish_event(env);
        }
    }

    fn now_ts() -> Timestamp {
        let d = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();

        Timestamp {
            seconds: d.as_secs() as i64,
            nanos: 0,
        }
    }
}
