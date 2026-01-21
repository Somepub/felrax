use log::{debug, error, info};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct GpsLocation {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy: f64,
    pub altitude: Option<f64>,
    pub speed: Option<f64>,
    pub heading_deg: Option<f64>,
    pub timestamp: u64,
}

pub type GpsCallback = Arc<Mutex<Option<Box<dyn Fn(GpsLocation) + Send + 'static>>>>;

#[cfg(target_os = "android")]
use android_activity::AndroidApp;

#[cfg(target_os = "android")]
pub struct AndroidGpsManager {
    callback: GpsCallback,
}

#[cfg(target_os = "android")]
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

#[cfg(target_os = "android")]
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

#[cfg(not(target_os = "android"))]
pub struct DesktopGpsManager {
    callback: GpsCallback,
}

#[cfg(not(target_os = "android"))]
impl DesktopGpsManager {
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
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        return self.start_gpsd();

        #[cfg(target_os = "windows")]
        return self.start_windows_location();

        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        Err("GPS not supported on this platform".to_string())
    }

    #[cfg(target_os = "linux")]
    fn start_gpsd(&self) -> Result<(), String> {
        use gpsd_proto::{GpsdConnection, ResponseData};
        use std::thread;

        let callback = self.callback.clone();

        thread::spawn(move || match GpsdConnection::new("127.0.0.1", 2947) {
            Ok(mut conn) => {
                info!("Connected to GPSD");

                if let Err(e) = conn.watch(true, Some(true)) {
                    error!("Failed to enable GPS watch: {}", e);
                    return;
                }

                loop {
                    match conn.get_response() {
                        Ok(response) => {
                            for data in response {
                                if let ResponseData::Tpv(tpv) = data {
                                    if let (Some(lat), Some(lon)) = (tpv.lat, tpv.lon) {
                                        let location = GpsLocation {
                                            latitude: lat,
                                            longitude: lon,
                                            accuracy: tpv.eph.unwrap_or(999.0),
                                            altitude: tpv.alt,
                                            speed: tpv.speed,
                                            timestamp: std::time::SystemTime::now()
                                                .duration_since(std::time::UNIX_EPOCH)
                                                .unwrap()
                                                .as_secs(),
                                        };

                                        if let Some(ref cb) = *callback.lock().unwrap() {
                                            cb(location);
                                        }
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            error!("GPS error: {}", e);
                            break;
                        }
                    }
                }
            }
            Err(e) => {
                error!("Failed to connect to GPSD: {}", e);
            }
        });

        Ok(())
    }

    #[cfg(target_os = "windows")]
    fn start_windows_location(&self) -> Result<(), String> {
        use irox_winlocation_api::WindowsLocationAPI;
        use std::thread;

        let callback = self.callback.clone();

        thread::spawn(move || match WindowsLocationAPI::connect() {
            Ok(api) => {
                info!("Connected to Windows Location API");

                let cb = callback.clone();
                let _handler = api.on_location_changed(move |windows_coord| {
                    if let Some(coord) = windows_coord.coordinate() {
                        debug!("Got Windows location: {:?}", coord);
                        let altitude = match coord.get_altitude() {
                            Some(alt) => Some(alt.value().value()),
                            None => None,
                        };

                        let speed = match windows_coord.speed() {
                            Some(s) => Some(s.value()),
                            None => None,
                        };

                        let heading_deg = match windows_coord.heading() {
                            Some(h) => Some(h.angle().value()),
                            None => None,
                        };

                        let timestamp = match windows_coord.timestamp() {
                            Some(ts) => ts.get_time().get_seconds() as u64,
                            None => std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs(),
                        };

                        let location = GpsLocation {
                            latitude: coord.get_latitude().value(),
                            longitude: coord.get_longitude().value(),
                            accuracy: 999.0,
                            altitude,
                            speed,
                            heading_deg,
                            timestamp,
                        };

                        if let Some(ref cb) = *callback.lock().unwrap() {
                            cb(location);
                        }
                    }
                });

                match api.get_location() {
                    Ok(windows_coord) => {
                        if let Some(coord) = windows_coord.coordinate() {
                            debug!("Got Windows location: {:?}", coord);
                            let altitude = match coord.get_altitude() {
                                Some(alt) => Some(alt.value().value()),
                                None => None,
                            };

                            let speed = match windows_coord.speed() {
                                Some(s) => Some(s.value()),
                                None => None,
                            };

                            let heading_deg = match windows_coord.heading() {
                                Some(h) => Some(h.angle().value()),
                                None => None,
                            };

                            let timestamp = match windows_coord.timestamp() {
                                Some(ts) => ts.get_time().get_seconds() as u64,
                                None => std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_secs(),
                            };

                            let location = GpsLocation {
                                latitude: coord.get_latitude().value(),
                                longitude: coord.get_longitude().value(),
                                accuracy: 999.0, // Is it possible to get this value?
                                altitude: altitude,
                                speed: speed,
                                heading_deg: heading_deg,
                                timestamp: timestamp,
                            };

                            if let Some(ref cb) = *cb.lock().unwrap() {
                                cb(location);
                            }
                        }
                    }
                    Err(e) => {
                        error!("Failed to get initial location: {}", e);
                    }
                }

                loop {
                    thread::sleep(std::time::Duration::from_secs(1));
                }
            }
            Err(e) => {
                error!("Failed to initialize Windows Location API: {}", e);
            }
        });

        Ok(())
    }
}

#[cfg(target_os = "android")]
pub type GpsManager = AndroidGpsManager;

#[cfg(not(target_os = "android"))]
pub type GpsManager = DesktopGpsManager;
