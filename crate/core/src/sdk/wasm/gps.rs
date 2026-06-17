use crate::gps::{GpsLocation, GpsSettings};
use wasm_bindgen::prelude::*;
use web_sys::{Geolocation, PositionOptions, console};

#[wasm_bindgen]
pub struct WasmGps {
    inner: std::sync::Arc<WasmGpsInner>,
}

struct WasmGpsInner {
    callback: std::sync::Mutex<Option<js_sys::Function>>,
    watch_id: std::sync::Mutex<Option<i32>>,
    settings: std::sync::Mutex<GpsSettings>,
    latest: std::sync::Mutex<Option<GpsLocation>>,
}

#[wasm_bindgen]
impl WasmGps {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        console::log_1(&"WasmGps::new".into());
        Self {
            inner: std::sync::Arc::new(WasmGpsInner {
                callback: std::sync::Mutex::new(None),
                watch_id: std::sync::Mutex::new(None),
                settings: std::sync::Mutex::new(GpsSettings::default()),
                latest: std::sync::Mutex::new(None),
            }),
        }
    }

    #[wasm_bindgen]
    pub fn on_location(&self, cb: js_sys::Function) {
        if let Some(ref loc) = *self.inner.latest.lock().unwrap() {
            let _ = cb.call1(&JsValue::NULL, &location_to_js(loc));
        }
        *self.inner.callback.lock().unwrap() = Some(cb);
    }

    #[wasm_bindgen]
    pub fn start(&self) -> Result<(), JsValue> {
        console::log_1(&"WasmGps::start".into());
        let geo = geolocation().ok_or_else(|| JsValue::from_str("Geolocation not available"))?;

        self.stop_watch();

        let settings = self.inner.settings.lock().unwrap().clone();
        let inner = self.inner.clone();

        let success = Closure::wrap(Box::new(move |pos: web_sys::Position| {
            let coords = pos.coords();
            let loc = GpsLocation {
                latitude: coords.latitude(),
                longitude: coords.longitude(),
                accuracy: coords.accuracy(),
                altitude: coords.altitude(),
                speed: coords.speed().map(|s| s as f64),
                heading_deg: coords.heading().map(|h| h as f64),
                timestamp: pos.timestamp() as u64,
            };
            if let Some(ref cb) = *inner.callback.lock().unwrap() {
                let _ = cb.call1(&JsValue::NULL, &location_to_js(&loc));
            }
        }) as Box<dyn Fn(web_sys::Position)>);

        let error = Closure::wrap(Box::new(move |err: web_sys::PositionError| {
            log::warn!(
                "Geolocation error: {:?} (code {})",
                err.message(),
                err.code()
            );
        }) as Box<dyn Fn(web_sys::PositionError)>);

        let opts = PositionOptions::new();
        opts.set_enable_high_accuracy(settings.interval_ms <= 2000);
        opts.set_timeout(settings.interval_ms.max(5000) as u32);
        opts.set_maximum_age(settings.interval_ms.min(30000) as u32);

        match geo.watch_position_with_error_callback_and_options(
            success.as_ref().unchecked_ref(),
            Some(error.as_ref().unchecked_ref()),
            &opts,
        ) {
            Ok(id) => {
                *self.inner.watch_id.lock().unwrap() = Some(id);
                success.forget();
                error.forget();
                Ok(())
            }
            Err(e) => Err(JsValue::from_str(&format!(
                "Failed to start geolocation watch: {:?}",
                e
            ))),
        }
    }

    #[wasm_bindgen]
    pub fn stop(&self) {
        self.stop_watch();
    }

    #[wasm_bindgen]
    pub fn push_location(
        &self,
        latitude: f64,
        longitude: f64,
        accuracy: f64,
        altitude: Option<f64>,
        speed: Option<f64>,
        heading_deg: Option<f64>,
        timestamp: f64,
    ) {
        let loc = GpsLocation {
            latitude,
            longitude,
            accuracy,
            altitude,
            speed,
            heading_deg,
            timestamp: timestamp as u64,
        };
        *self.inner.latest.lock().unwrap() = Some(loc.clone());
        if let Some(ref cb) = *self.inner.callback.lock().unwrap() {
            let _ = cb.call1(&JsValue::NULL, &location_to_js(&loc));
        }
    }

    #[wasm_bindgen]
    pub fn apply_settings(&self, enabled: bool, interval_ms: u64) {
        let mut s = self.inner.settings.lock().unwrap();
        s.enabled = enabled;
        s.interval_ms = interval_ms;
    }

    fn stop_watch(&self) {
        if let Some(id) = *self.inner.watch_id.lock().unwrap() {
            if let Some(geo) = geolocation() {
                geo.clear_watch(id);
            }
            *self.inner.watch_id.lock().unwrap() = None;
        }
    }
}

fn geolocation() -> Option<Geolocation> {
    web_sys::window()?.navigator().geolocation().ok()
}

fn location_to_js(loc: &GpsLocation) -> JsValue {
    let obj = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&obj, &"latitude".into(), &loc.latitude.into());
    let _ = js_sys::Reflect::set(&obj, &"longitude".into(), &loc.longitude.into());
    let _ = js_sys::Reflect::set(&obj, &"accuracy".into(), &loc.accuracy.into());
    if let Some(alt) = loc.altitude {
        let _ = js_sys::Reflect::set(&obj, &"altitude".into(), &alt.into());
    }
    if let Some(s) = loc.speed {
        let _ = js_sys::Reflect::set(&obj, &"speed".into(), &s.into());
    }
    if let Some(h) = loc.heading_deg {
        let _ = js_sys::Reflect::set(&obj, &"heading".into(), &h.into());
    }
    let _ = js_sys::Reflect::set(&obj, &"timestamp".into(), &loc.timestamp.into());
    obj.into()
}
