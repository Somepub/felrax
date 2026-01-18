use log::{debug, error};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct GpsLocation {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy: f64,
    pub altitude: Option<f64>,
    pub speed: Option<f64>,
    pub timestamp: u64,
}

pub type GpsCallback = Arc<Mutex<Option<Box<dyn Fn(GpsLocation) + Send + 'static>>>>;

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

    pub fn start_location_updates(&self) -> Result<(), String> {
        android_gps::request_location_updates()
    }

    pub fn stop_location_updates(&self) {
        android_gps::stop_location_updates();
    }
}

#[cfg(target_os = "android")]
mod android_gps {
    use super::*;
    use jni::JNIEnv;
    use jni::objects::{JClass, JObject, JValue};
    use ndk::native_activity::NativeActivity;
    use std::sync::{Arc, Mutex};

    lazy_static::lazy_static! {
        static ref GPS_CALLBACK: Arc<Mutex<Option<GpsCallback>>> = Arc::new(Mutex::new(None));
    }

    pub fn set_global_callback(callback: GpsCallback) {
        *GPS_CALLBACK.lock().unwrap() = Some(callback);
    }

    pub fn request_location_updates() -> Result<(), String> {
        let activity = NativeActivity::from_ptr(ndk::native_activity()).ok_or("No activity")?;
        let vm = unsafe { jni::JavaVM::from_raw(activity.vm().cast())? };
        let env = vm
            .attach_current_thread()
            .map_err(|e| format!("JNI error: {}", e))?;

        let activity_class = env
            .find_class("android/app/NativeActivity")
            .map_err(|e| format!("Class not found: {}", e))?;

        let context_class = env
            .find_class("android/content/Context")
            .map_err(|e| format!("Context class not found: {}", e))?;

        let location_service = env
            .get_static_field(context_class, "LOCATION_SERVICE", "Ljava/lang/String;")
            .map_err(|e| format!("LOCATION_SERVICE not found: {}", e))?;

        let get_system_service = env
            .get_method_id(
                activity_class,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
            )
            .map_err(|e| format!("getSystemService method not found: {}", e))?;

        let location_manager = env
            .call_method_unchecked(
                activity.activity(),
                get_system_service,
                jni::signature::JavaType::Object("java/lang/Object".to_string()),
                &[location_service],
            )
            .map_err(|e| format!("getSystemService call failed: {}", e))?;

        let location_manager_class = env
            .find_class("android/location/LocationManager")
            .map_err(|e| format!("LocationManager class not found: {}", e))?;

        let request_updates = env
            .get_method_id(
                location_manager_class,
                "requestLocationUpdates",
                "(Ljava/lang/String;JFLandroid/location/LocationListener;)V",
            )
            .map_err(|e| format!("requestLocationUpdates method not found: {}", e))?;

        let gps_provider = env
            .new_string("gps")
            .map_err(|e| format!("Failed to create GPS provider string: {}", e))?;

        debug!("GPS setup initiated via JNI");
        Ok(())
    }

    pub fn stop_location_updates() {
        debug!("GPS stopped");
    }

    #[no_mangle]
    pub extern "system" fn Java_android_location_LocationListener_onLocationChanged(
        _env: JNIEnv,
        _class: JClass,
        latitude: f64,
        longitude: f64,
        accuracy: f64,
        altitude: f64,
        speed: f64,
    ) {
        let location = GpsLocation {
            latitude,
            longitude,
            accuracy,
            altitude: if altitude != 0.0 {
                Some(altitude)
            } else {
                None
            },
            speed: if speed != 0.0 { Some(speed) } else { None },
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        };

        if let Some(ref callback_ref) = *GPS_CALLBACK.lock().unwrap() {
            if let Some(ref callback) = *callback_ref.lock().unwrap() {
                callback(location);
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
                debug!("Connected to GPSD");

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
                debug!("Failed to connect to GPSD: {}", e);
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
                debug!("Connected to Windows Location API");

                let cb = callback.clone();
                let _handler = api.on_location_changed(move |windows_coord| {
                    if let Some(coord) = windows_coord.coordinate() {
                        let location = GpsLocation {
                            latitude: coord.get_latitude().value(),
                            longitude: coord.get_longitude().value(),
                            accuracy: 999.0,
                            altitude: Some(coord.get_altitude().unwrap().value().value()),
                            speed: Some(windows_coord.speed().unwrap().value()),
                            timestamp: windows_coord
                                .timestamp()
                                .map(|ts| ts.get_time().get_seconds() as u64)
                                .unwrap_or_else(|| {
                                    std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .unwrap()
                                        .as_secs()
                                }),
                        };

                        if let Some(ref cb) = *callback.lock().unwrap() {
                            cb(location);
                        }
                    }
                });

                match api.get_location() {
                    Ok(windows_coord) => {
                        if let Some(coord) = windows_coord.coordinate() {
                            let location = GpsLocation {
                                latitude: coord.get_latitude().value(),
                                longitude: coord.get_longitude().value(),
                                accuracy: 999.0,
                                altitude: Some(coord.get_altitude().unwrap().value().value()),
                                speed: Some(windows_coord.speed().unwrap().value()),
                                timestamp: windows_coord
                                    .timestamp()
                                    .map(|ts| ts.get_time().get_seconds() as u64)
                                    .unwrap_or_else(|| {
                                        std::time::SystemTime::now()
                                            .duration_since(std::time::UNIX_EPOCH)
                                            .unwrap()
                                            .as_secs()
                                    }),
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
