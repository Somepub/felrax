//! WebAssembly runtime behavior for GPS providers.

use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::location::{
        GpsLocation, GpsOrigin, LocationEndpoints, LocationFixState, LocationProvider,
        LocationProviderKind, LocationSettings, LocationStatus,
    },
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex},
};
use wasm_bindgen::{JsCast, closure::Closure, prelude::wasm_bindgen};

thread_local! {
    static DISPATCHER: RefCell<Option<DispatcherHandle>> = const { RefCell::new(None) };
    static WATCH: RefCell<Option<WasmGpsWatch>> = const { RefCell::new(None) };
}

struct WasmGpsWatch {
    active: Rc<Cell<bool>>,
    watch_id: Option<i32>,
    poll_id: Option<i32>,
    success: js_sys::Function,
    error: js_sys::Function,
    poll: js_sys::Function,
    resume: js_sys::Function,
}

impl Drop for WasmGpsWatch {
    fn drop(&mut self) {
        self.active.set(false);
        if let Some(window) = web_sys::window() {
            if let Some(poll_id) = self.poll_id {
                window.clear_interval_with_handle(poll_id);
            }
            let _ = window.remove_event_listener_with_callback("pageshow", &self.resume);
            let _ = window.remove_event_listener_with_callback("focus", &self.resume);
            if let Some(watch_id) = self.watch_id
                && let Ok(geolocation) = window.navigator().geolocation()
            {
                geolocation.clear_watch(watch_id);
            }
        }
    }
}

pub struct BrowserLocationProvider {
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<LocationSettings>>,
}

impl BrowserLocationProvider {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        DISPATCHER.with(|cell| {
            *cell.borrow_mut() = Some(dispatcher.clone());
        });

        Self {
            dispatcher,
            settings: Arc::new(Mutex::new(LocationSettings::default())),
        }
    }

    pub fn apply_settings(&self, new_settings: LocationSettings) {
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

        if let Err(error) = start_browser_gps(self.settings.clone()) {
            dispatch_status(LocationFixState::Unavailable, true, Some(error.clone()));
            return Err(error);
        }
        Ok(())
    }

    pub fn stop_location_updates(&self) -> Result<(), String> {
        stop_browser_gps();
        Ok(())
    }
}

impl LocationProvider for BrowserLocationProvider {
    fn configure_endpoints(&self, _: &LocationEndpoints) {}

    fn apply_settings(&self, settings: LocationSettings) {
        BrowserLocationProvider::apply_settings(self, settings);
    }

    fn start_updates(&self) -> Result<(), String> {
        self.start_location_updates()
    }

    fn stop_updates(&self) -> Result<(), String> {
        self.stop_location_updates()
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

fn start_browser_gps(settings: Arc<Mutex<LocationSettings>>) -> Result<(), String> {
    let already_running = WATCH.with(|cell| cell.borrow().is_some());
    if already_running {
        return Ok(());
    }

    let window = web_sys::window().ok_or_else(|| "window unavailable".to_string())?;
    let geolocation = window
        .navigator()
        .geolocation()
        .map_err(|err| format!("geolocation unavailable: {err:?}"))?;
    dispatch_status(LocationFixState::Searching, true, None);

    let last_sent_ms = Rc::new(Cell::new(
        js_sys::Date::now()
            - settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .interval_ms as f64,
    ));

    let active = Rc::new(Cell::new(true));
    let success_active = active.clone();
    let error_active = active.clone();
    let poll_active = active.clone();
    let resume_active = active.clone();
    let success_last_sent_ms = last_sent_ms.clone();
    let success_settings = settings.clone();

    let success = Closure::<dyn Fn(web_sys::Position)>::new(move |position: web_sys::Position| {
        if !success_active.get() {
            return;
        }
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
        dispatch_status(LocationFixState::Fix, true, None);

        success_last_sent_ms.set(now_ms);
    })
    .into_js_value()
    .unchecked_into::<js_sys::Function>();

    let error =
        Closure::<dyn Fn(web_sys::PositionError)>::new(move |err: web_sys::PositionError| {
            if !error_active.get() {
                return;
            }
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
            dispatch_status(state, false, Some(err.message()));
        })
        .into_js_value()
        .unchecked_into::<js_sys::Function>();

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

    let poll_geolocation = geolocation.clone();
    let poll_options = options.clone();
    let poll_success = success.clone();
    let poll_error = error.clone();
    let poll = Closure::<dyn Fn()>::new(move || {
        if !poll_active.get() {
            return;
        }
        let _ = poll_geolocation.get_current_position_with_error_callback_and_options(
            &poll_success,
            Some(&poll_error),
            &poll_options,
        );
    })
    .into_js_value()
    .unchecked_into::<js_sys::Function>();

    let resume_settings = settings.clone();
    let resume_last_sent_ms = last_sent_ms.clone();
    let resume = Closure::<dyn Fn()>::new(move || {
        if !resume_active.get() {
            return;
        }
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
    // Pending getCurrentPosition calls cannot be cancelled. JavaScript owns their
    // callbacks until completion; the active flag rejects results after teardown.
    let mut watch = WasmGpsWatch {
        active,
        watch_id: None,
        poll_id: None,
        success,
        error,
        poll,
        resume: resume.into_js_value().unchecked_into(),
    };
    watch.watch_id = Some(
        geolocation
            .watch_position_with_error_callback_and_options(
                &watch.success,
                Some(&watch.error),
                &options,
            )
            .map_err(|err| format!("watch_position failed: {err:?}"))?,
    );
    watch.poll_id = Some(
        window
            .set_interval_with_callback_and_timeout_and_arguments_0(
                &watch.poll,
                interval_ms.min(i32::MAX as u64) as i32,
            )
            .map_err(|err| format!("location polling timer failed: {err:?}"))?,
    );
    window
        .add_event_listener_with_callback("pageshow", &watch.resume)
        .map_err(|err| format!("location resume listener failed: {err:?}"))?;
    window
        .add_event_listener_with_callback("focus", &watch.resume)
        .map_err(|err| format!("location focus listener failed: {err:?}"))?;
    let _ = geolocation.get_current_position_with_error_callback_and_options(
        &watch.success,
        Some(&watch.error),
        &options,
    );
    WATCH.with(|cell| {
        *cell.borrow_mut() = Some(watch);
    });

    Ok(())
}

fn stop_browser_gps() {
    let Some(watch) = WATCH.with(|cell| cell.borrow_mut().take()) else {
        return;
    };

    drop(watch);
    dispatch_status(LocationFixState::Disabled, false, None);
}

fn dispatch_location(location: GpsLocation) {
    DISPATCHER.with(|cell| {
        if let Some(dispatcher) = cell.borrow().as_ref() {
            dispatcher.dispatch(DispatcherEvent::Gps(location));
        }
    });
}

fn dispatch_status(state: LocationFixState, provider_enabled: bool, error: Option<String>) {
    DISPATCHER.with(|cell| {
        if let Some(dispatcher) = cell.borrow().as_ref() {
            let mut status =
                LocationStatus::now(LocationProviderKind::Browser, state, provider_enabled);
            status.error = error;
            dispatcher.dispatch(DispatcherEvent::LocationStatus(status));
        }
    });
}

fn finite_optional(value: f64) -> Option<f64> {
    if value.is_finite() { Some(value) } else { None }
}
