use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::gps::{GpsLocation, GpsSettings},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex},
};
use wasm_bindgen::{JsCast, closure::Closure, prelude::*};

thread_local! {
    static DISPATCHER: RefCell<Option<DispatcherHandle>> = const { RefCell::new(None) };
    static WATCH: RefCell<Option<WasmGpsWatch>> = const { RefCell::new(None) };
}

struct WasmGpsWatch {
    watch_id: i32,
    success: Closure<dyn FnMut(web_sys::Position)>,
    error: Closure<dyn FnMut(web_sys::PositionError)>,
}

pub struct WasmGpsManager {
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
}

impl WasmGpsManager {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        DISPATCHER.with(|cell| {
            *cell.borrow_mut() = Some(dispatcher.clone());
        });

        Self {
            dispatcher,
            settings: Arc::new(Mutex::new(GpsSettings::default())),
        }
    }

    pub fn apply_settings(&self, enabled: bool, interval_ms: i64, _source: i32) {
        let mut settings = self.settings.lock().unwrap();

        settings.enabled = enabled;
        settings.interval_ms = interval_ms.max(100) as u64;
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        DISPATCHER.with(|cell| {
            *cell.borrow_mut() = Some(self.dispatcher.clone());
        });

        start_browser_gps(self.settings.clone())
    }

    pub fn stop_location_updates(&self) -> Result<(), String> {
        stop_browser_gps();
        Ok(())
    }
}

#[wasm_bindgen(js_name = felraxPushGps)]
pub fn felrax_push_gps(
    latitude: f64,
    longitude: f64,
    accuracy: f64,
    altitude: f64,
    speed: f64,
    heading_deg: f64,
    timestamp: u64,
) {
    dispatch_location(GpsLocation {
        latitude,
        longitude,
        accuracy,
        altitude: finite_optional(altitude),
        speed: finite_optional(speed),
        heading_deg: finite_optional(heading_deg),
        timestamp,
        origin: crate::platform::gps::GpsOrigin::Device,
    });
}

fn start_browser_gps(settings: Arc<Mutex<GpsSettings>>) -> Result<(), String> {
    let already_running = WATCH.with(|cell| cell.borrow().is_some());
    if already_running {
        return Ok(());
    }

    let window = web_sys::window().ok_or_else(|| "window unavailable".to_string())?;
    let geolocation = window
        .navigator()
        .geolocation()
        .map_err(|err| format!("geolocation unavailable: {err:?}"))?;

    let last_sent_ms = Rc::new(Cell::new(0.0));

    let success_last_sent_ms = last_sent_ms.clone();
    let success_settings = settings.clone();

    let success =
        Closure::<dyn FnMut(web_sys::Position)>::new(move |position: web_sys::Position| {
            let (enabled, interval_ms) = {
                let settings = success_settings.lock().unwrap();

                (settings.enabled, settings.interval_ms)
            };

            if !enabled {
                return;
            }

            let now_ms = js_sys::Date::now();
            let elapsed_ms = now_ms - success_last_sent_ms.get();

            if elapsed_ms < interval_ms as f64 {
                return;
            }

            let coords = position.coords();

            dispatch_location(GpsLocation {
                latitude: coords.latitude(),
                longitude: coords.longitude(),
                accuracy: coords.accuracy(),
                altitude: coords.altitude(),
                speed: coords.speed(),
                heading_deg: coords.heading(),
                timestamp: (position.timestamp() / 1000.0) as u64,
                origin: crate::platform::gps::GpsOrigin::Device,
            });

            success_last_sent_ms.set(now_ms);
        });

    let error =
        Closure::<dyn FnMut(web_sys::PositionError)>::new(move |err: web_sys::PositionError| {
            match err.code() {
                1 => log::warn!("wasm gps permission denied: {}", err.message()),
                2 => log::warn!("wasm gps unavailable: {}", err.message()),
                3 => log::debug!("wasm gps timed out: {}", err.message()),
                _ => log::warn!(
                    "wasm gps error: code={} message={}",
                    err.code(),
                    err.message()
                ),
            }
        });

    let options = web_sys::PositionOptions::new();
    options.set_enable_high_accuracy(true);
    options.set_maximum_age(60_000);
    options.set_timeout(30_000);

    let _ = geolocation.get_current_position_with_error_callback_and_options(
        success.as_ref().unchecked_ref(),
        Some(error.as_ref().unchecked_ref()),
        &options,
    );

    let watch_id = geolocation
        .watch_position_with_error_callback_and_options(
            success.as_ref().unchecked_ref(),
            Some(error.as_ref().unchecked_ref()),
            &options,
        )
        .map_err(|err| format!("watch_position failed: {err:?}"))?;

    WATCH.with(|cell| {
        *cell.borrow_mut() = Some(WasmGpsWatch {
            watch_id,
            success,
            error,
        });
    });

    Ok(())
}

fn stop_browser_gps() {
    let Some(watch) = WATCH.with(|cell| cell.borrow_mut().take()) else {
        return;
    };

    if let Some(window) = web_sys::window() {
        if let Ok(geolocation) = window.navigator().geolocation() {
            geolocation.clear_watch(watch.watch_id);
        }
    }
}

fn dispatch_location(location: GpsLocation) {
    DISPATCHER.with(|cell| {
        if let Some(dispatcher) = cell.borrow().as_ref() {
            dispatcher.dispatch(DispatcherEvent::Gps(location));
        }
    });
}

fn finite_optional(value: f64) -> Option<f64> {
    if value.is_finite() { Some(value) } else { None }
}
