//! WebAssembly runtime behavior for GPS providers.

use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::gps::{
        GpsLocation, GpsOrigin, GpsSettings, LocationFixState, LocationProviderKind, LocationStatus,
    },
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
    poll_id: i32,
    _success: Closure<dyn FnMut(web_sys::Position)>,
    _error: Closure<dyn FnMut(web_sys::PositionError)>,
    _poll: Closure<dyn FnMut()>,
    _resume: Closure<dyn FnMut()>,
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

    pub fn apply_settings(&self, new_settings: GpsSettings) {
        let mut settings = self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let changed = *settings != new_settings;
        *settings = new_settings;
        drop(settings);

        if changed {
            stop_browser_gps();
        }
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

    pub fn configure_endpoint(
        &self,
        _address: &str,
        _serial_port: &str,
        _serial_baud_rate: u32,
        _radio_port: u16,
        _location_api: &str,
    ) {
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
        origin: GpsOrigin::Device,
        provider: super::LocationProviderKind::Browser,
        elapsed_realtime_ns: None,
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
    dispatch_status(LocationFixState::Searching, true);

    let last_sent_ms = Rc::new(Cell::new(
        js_sys::Date::now()
            - settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .interval_ms as f64,
    ));

    let success_last_sent_ms = last_sent_ms.clone();
    let success_settings = settings.clone();

    let success =
        Closure::<dyn FnMut(web_sys::Position)>::new(move |position: web_sys::Position| {
            let (enabled, interval_ms) = {
                let settings = success_settings
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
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
                origin: GpsOrigin::Device,
                provider: super::LocationProviderKind::Browser,
                elapsed_realtime_ns: None,
            });
            dispatch_status(LocationFixState::Fix, true);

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
            let state = if err.code() == 3 {
                LocationFixState::Searching
            } else {
                LocationFixState::Unavailable
            };
            dispatch_status(state, false);
        });

    let interval_ms = settings
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .interval_ms
        .max(1_000);
    let options = web_sys::PositionOptions::new();
    options.set_enable_high_accuracy(true);
    options.set_maximum_age(if interval_ms <= 1_000 {
        0
    } else {
        interval_ms.min(60_000) as u32
    });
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

    let poll_geolocation = geolocation.clone();
    let poll_options = options.clone();
    let poll_success = success.as_ref().unchecked_ref::<js_sys::Function>().clone();
    let poll_error = error.as_ref().unchecked_ref::<js_sys::Function>().clone();
    let poll = Closure::<dyn FnMut()>::new(move || {
        let _ = poll_geolocation.get_current_position_with_error_callback_and_options(
            &poll_success,
            Some(&poll_error),
            &poll_options,
        );
    });
    let poll_id = window
        .set_interval_with_callback_and_timeout_and_arguments_0(
            poll.as_ref().unchecked_ref(),
            interval_ms.min(i32::MAX as u64) as i32,
        )
        .map_err(|err| format!("location polling timer failed: {err:?}"))?;

    let resume_settings = settings.clone();
    let resume_last_sent_ms = last_sent_ms.clone();
    let resume = Closure::<dyn FnMut()>::new(move || {
        let (enabled, interval_ms) = {
            let settings = resume_settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (settings.enabled, settings.interval_ms)
        };
        if !enabled {
            return;
        }
        let elapsed_ms = js_sys::Date::now() - resume_last_sent_ms.get();
        let restart_after = (interval_ms.saturating_mul(2)).max(30_000) as f64;
        if resume_last_sent_ms.get() > 0.0 && elapsed_ms >= restart_after {
            stop_browser_gps();
            let _ = start_browser_gps(resume_settings.clone());
        }
    });
    window
        .add_event_listener_with_callback("pageshow", resume.as_ref().unchecked_ref())
        .map_err(|err| format!("location resume listener failed: {err:?}"))?;
    window
        .add_event_listener_with_callback("focus", resume.as_ref().unchecked_ref())
        .map_err(|err| format!("location focus listener failed: {err:?}"))?;

    WATCH.with(|cell| {
        *cell.borrow_mut() = Some(WasmGpsWatch {
            watch_id,
            poll_id,
            _success: success,
            _error: error,
            _poll: poll,
            _resume: resume,
        });
    });

    Ok(())
}

fn stop_browser_gps() {
    let Some(watch) = WATCH.with(|cell| cell.borrow_mut().take()) else {
        return;
    };

    if let Some(window) = web_sys::window() {
        window.clear_interval_with_handle(watch.poll_id);
        let _ = window.remove_event_listener_with_callback(
            "pageshow",
            watch._resume.as_ref().unchecked_ref(),
        );
        let _ = window
            .remove_event_listener_with_callback("focus", watch._resume.as_ref().unchecked_ref());
        if let Ok(geolocation) = window.navigator().geolocation() {
            geolocation.clear_watch(watch.watch_id);
        }
    }
    dispatch_status(LocationFixState::Disabled, false);
}

fn dispatch_location(location: GpsLocation) {
    DISPATCHER.with(|cell| {
        if let Some(dispatcher) = cell.borrow().as_ref() {
            dispatcher.dispatch(DispatcherEvent::Gps(location));
        }
    });
}

fn dispatch_status(state: LocationFixState, provider_enabled: bool) {
    DISPATCHER.with(|cell| {
        if let Some(dispatcher) = cell.borrow().as_ref() {
            dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                LocationProviderKind::Browser,
                state,
                provider_enabled,
            )));
        }
    });
}

fn finite_optional(value: f64) -> Option<f64> {
    if value.is_finite() { Some(value) } else { None }
}
