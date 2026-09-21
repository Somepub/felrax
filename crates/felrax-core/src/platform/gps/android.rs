use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::gps::{
        GpsLocation, GpsSettings, LocationCoordinator, LocationFixState, LocationProviderKind,
        LocationStatus, ProviderAction, ProviderChannel, ProviderPreference,
    },
};
use parking_lot::Mutex;
use std::{
    sync::{Arc, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

pub struct AndroidGpsManager {
    dispatcher: DispatcherHandle,
    runtime_settings: Mutex<GpsSettings>,
    coordinator: Arc<Mutex<LocationCoordinator>>,
    transition: Arc<Mutex<()>>,
    last_status: Mutex<Option<crate::platform::gps::LocationStatus>>,
    last_location: Mutex<Option<GpsLocation>>,
    stop_tx: Mutex<Option<mpsc::Sender<()>>>,
    thread_handle: Mutex<Option<JoinHandle<()>>>,
    radio_port: Arc<Mutex<u16>>,
    radio_stop_tx: Mutex<Option<mpsc::Sender<()>>>,
    radio_thread_handle: Mutex<Option<JoinHandle<()>>>,
}

impl AndroidGpsManager {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        let coordinator = Arc::new(Mutex::new(LocationCoordinator::new()));
        Self {
            dispatcher,
            runtime_settings: Mutex::new(GpsSettings::default()),
            coordinator,
            transition: Arc::new(Mutex::new(())),
            last_status: Mutex::new(None),
            last_location: Mutex::new(None),
            stop_tx: Mutex::new(None),
            thread_handle: Mutex::new(None),
            radio_port: Arc::new(Mutex::new(4349)),
            radio_stop_tx: Mutex::new(None),
            radio_thread_handle: Mutex::new(None),
        }
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        if self.runtime_settings.lock().preference == ProviderPreference::Radio {
            return self.start_radio_location_updates();
        }
        let _transition = self.transition.lock();
        android_gps::start_location_updates()?;
        if self.thread_handle.lock().is_some() {
            return Ok(());
        }
        let (stop_tx, stop_rx) = mpsc::channel();
        let coordinator = self.coordinator.clone();
        let transition = self.transition.clone();
        *self.stop_tx.lock() = Some(stop_tx);
        *self.thread_handle.lock() = Some(thread::spawn(move || {
            while stop_rx.recv_timeout(Duration::from_secs(5)).is_err() {
                let action = {
                    let _transition = transition.lock();
                    coordinator.lock().tick()
                };
                if let Some(action) = action {
                    log::info!("Android Auto location provider transition: {:?}", action);
                    if let Some(context) = crate::platform::try_get_platform_context() {
                        if let Some(manager) = context.gps.as_ref() {
                            manager.apply_provider_action(action);
                        }
                    }
                }
            }
        }));
        Ok(())
    }

    pub fn stop_location_updates(&self) -> Result<(), String> {
        self.stop_radio_location_updates();
        *self.last_location.lock() = None;
        if let Some(stop_tx) = self.stop_tx.lock().take() {
            let _ = stop_tx.send(());
        }
        if let Some(handle) = self.thread_handle.lock().take() {
            let _ = handle.join();
        }
        self.coordinator.lock().stop();
        let _transition = self.transition.lock();
        android_gps::stop_location_updates()
    }

    pub fn apply_settings(&self, settings: GpsSettings) {
        let preference_changed = {
            let mut current = self.runtime_settings.lock();
            let changed = current.preference != settings.preference;
            *current = settings;
            changed
        };
        let location_updates_running =
            self.thread_handle.lock().is_some() || self.radio_thread_handle.lock().is_some();
        if preference_changed && location_updates_running {
            let _ = self.stop_location_updates();
            let _ = self.start_location_updates();
            return;
        }
        if settings.preference == ProviderPreference::Radio {
            let _transition = self.transition.lock();
            self.coordinator.lock().stop();
            if let Err(error) = android_gps::stop_location_updates() {
                log::debug!("Android location provider already stopped: {error}");
            }
            return;
        }
        let _transition = self.transition.lock();
        {
            let mut coordinator = self.coordinator.lock();
            coordinator.configure(
                settings.enabled,
                web_time::Duration::from_millis(settings.interval_ms),
                settings.preference,
            );
        }
        let selected = match settings.preference {
            ProviderPreference::SatelliteOnly => Some(ProviderChannel::Satellite),
            ProviderPreference::Serial => Some(ProviderChannel::Satellite),
            ProviderPreference::Radio => None,
            ProviderPreference::NetworkOnly => Some(ProviderChannel::Network),
            ProviderPreference::Auto => {
                let coordinator = self.coordinator.lock();
                coordinator.active()
            }
        };
        if let Err(e) = android_gps::configure(
            settings.enabled,
            settings.interval_ms as i64,
            selected,
            settings.power_mode.native_code(),
        ) {
            log::warn!("apply_settings failed: {e}");
        }
        self.dispatch_status(LocationStatus::now(
            selected
                .map(android_gps::provider_kind_for_channel)
                .unwrap_or(LocationProviderKind::Unknown),
            if settings.enabled {
                LocationFixState::Searching
            } else {
                LocationFixState::Disabled
            },
            settings.enabled && selected.is_some(),
        ));
    }

    pub fn configure_endpoint(
        &self,
        _address: &str,
        _serial_port: &str,
        _serial_baud_rate: u32,
        radio_port: u16,
        _location_api: &str,
    ) {
        let mut configured = self.radio_port.lock();
        let changed = *configured != radio_port;
        *configured = radio_port;
        drop(configured);
        if changed && self.radio_thread_handle.lock().is_some() {
            self.stop_radio_location_updates();
            let _ = self.start_radio_location_updates();
        }
    }

    fn start_radio_location_updates(&self) -> Result<(), String> {
        if self.radio_thread_handle.lock().is_some() {
            return Ok(());
        }
        let (stop_tx, stop_rx) = mpsc::channel();
        let dispatcher = self.dispatcher.clone();
        let port = *self.radio_port.lock();
        *self.radio_stop_tx.lock() = Some(stop_tx);
        *self.radio_thread_handle.lock() = Some(thread::spawn(move || {
            super::radio::run_radio(dispatcher, port, stop_rx);
        }));
        Ok(())
    }

    fn stop_radio_location_updates(&self) {
        if let Some(stop_tx) = self.radio_stop_tx.lock().take() {
            let _ = stop_tx.send(());
        }
        if let Some(handle) = self.radio_thread_handle.lock().take() {
            let _ = handle.join();
        }
    }

    fn dispatch_status(&self, status: LocationStatus) {
        let mut previous = self.last_status.lock();
        let changed = previous.as_ref().is_none_or(|old| {
            old.provider != status.provider
                || old.state != status.state
                || old.provider_enabled != status.provider_enabled
                || (old.satellites_visible != status.satellites_visible
                    && old.updated_at != status.updated_at)
                || (old.satellites_used != status.satellites_used
                    && old.updated_at != status.updated_at)
        });
        if changed {
            *previous = Some(status.clone());
            self.dispatcher
                .dispatch(DispatcherEvent::LocationStatus(status));
        }
    }

    fn dispatch_location(&self, location: GpsLocation) {
        *self.last_location.lock() = Some(location.clone());
        self.dispatcher.dispatch(DispatcherEvent::Gps(location));
    }

    fn dispatch_heading(&self, heading_deg: f64) {
        if self.last_location.lock().is_none() {
            return;
        }
        self.dispatcher
            .dispatch(DispatcherEvent::Heading(heading_deg));
    }

    fn apply_provider_action(&self, action: ProviderAction) {
        let _transition = self.transition.lock();
        let is_current = self.coordinator.lock().action_is_current(action);
        if !is_current {
            log::debug!(
                "Ignoring stale Android location provider transition: {:?}",
                action
            );
            return;
        }
        let provider = match action {
            ProviderAction::Select(provider) => Some(provider),
            ProviderAction::Stop => None,
        };
        if let Err(error) = android_gps::select_provider(provider) {
            log::warn!("Unable to apply Android location provider: {error}");
        }
    }
}

mod android_gps {
    use super::*;
    use crate::platform::{
        self,
        gps::{GpsLocation, GpsOrigin, LocationFixState, LocationProviderKind, LocationStatus},
    };
    use jni::{
        JNIEnv,
        objects::{JClass, JValue},
        sys::{jdouble, jlong},
    };
    pub fn start_location_updates() -> Result<(), String> {
        platform::jni::with_context(|env, context| {
            let class = platform::jni::find_app_class(env, "ee.felrax.runtime.LocationProvider")?;
            env.call_static_method(
                class,
                "startFromContext",
                "(Landroid/content/Context;)V",
                &[JValue::Object(&context)],
            )
            .map_err(|e| format!("LocationProvider.startFromContext failed: {e:?}"))?;
            Ok(())
        })
    }

    pub fn stop_location_updates() -> Result<(), String> {
        platform::jni::with_env(|env| {
            let class = platform::jni::find_app_class(env, "ee.felrax.runtime.LocationProvider")?;
            env.call_static_method(class, "stop", "()V", &[])
                .map_err(|e| format!("LocationProvider.stop failed: {e:?}"))?;
            Ok(())
        })
    }

    pub fn configure(
        enabled: bool,
        interval_ms: i64,
        selected: Option<ProviderChannel>,
        power_mode: i32,
    ) -> Result<(), String> {
        platform::jni::with_env(|env| {
            let class = platform::jni::find_app_class(env, "ee.felrax.runtime.LocationProvider")?;
            env.call_static_method(
                class,
                "configure",
                "(ZJII)V",
                &[
                    JValue::Bool(enabled as u8),
                    JValue::Long(interval_ms),
                    JValue::Int(provider_code(selected)),
                    JValue::Int(power_mode),
                ],
            )
            .map_err(|e| format!("LocationProvider.configure failed: {e:?}"))?;
            Ok(())
        })?;
        Ok(())
    }

    pub fn select_provider(provider: Option<ProviderChannel>) -> Result<(), String> {
        platform::jni::with_env(|env| {
            let class = platform::jni::find_app_class(env, "ee.felrax.runtime.LocationProvider")?;
            env.call_static_method(
                class,
                "selectProvider",
                "(I)V",
                &[JValue::Int(provider_code(provider))],
            )
            .map_err(|e| format!("LocationProvider.selectProvider failed: {e:?}"))?;
            Ok(())
        })
    }

    fn provider_code(provider: Option<ProviderChannel>) -> i32 {
        match provider {
            Some(ProviderChannel::Satellite) => 1,
            Some(ProviderChannel::Network) => 2,
            None => 0,
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnLocationChanged(
        _env: JNIEnv,
        _class: JClass,
        latitude: jdouble,
        longitude: jdouble,
        accuracy: jdouble,
        altitude: jdouble,
        speed: jdouble,
        bearing: f64,
        provider: i32,
        timestamp: jlong,
        elapsed_realtime_ns: jlong,
    ) {
        log::trace!("GPS {} {} acc={}", latitude, longitude, accuracy,);

        let heading_deg = if bearing >= 0.0 { Some(bearing) } else { None };

        let now = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let observed_at = u64::try_from(timestamp)
            .ok()
            .filter(|value| *value > 0)
            .unwrap_or(now);
        let location = GpsLocation {
            latitude,
            longitude,
            accuracy,
            altitude: Some(altitude),
            speed: Some(speed),
            heading_deg,
            timestamp: observed_at,
            origin: GpsOrigin::Device,
            provider: provider_kind(provider),
            elapsed_realtime_ns: u64::try_from(elapsed_realtime_ns)
                .ok()
                .filter(|value| *value > 0),
        };

        if let Some(context) = platform::try_get_platform_context() {
            if let Some(manager) = context.gps.as_ref() {
                manager.dispatch_location(location);
                manager.dispatch_status(LocationStatus::now(
                    provider_kind(provider),
                    LocationFixState::Fix,
                    true,
                ));
                manager.coordinator.lock().observe_fix_age(
                    provider_channel(provider),
                    web_time::Duration::from_secs(now.saturating_sub(observed_at)),
                );
            }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnHeadingChanged(
        _env: JNIEnv,
        _class: JClass,
        heading_deg: jdouble,
    ) {
        if !heading_deg.is_finite() {
            return;
        }
        if let Some(context) = platform::try_get_platform_context() {
            if let Some(manager) = context.gps.as_ref() {
                manager.dispatch_heading(heading_deg);
            }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnGnssStatus(
        _env: JNIEnv,
        _class: JClass,
        provider: i32,
        state: i32,
        used_in_fix: i32,
        satellite_count: i32,
        provider_enabled: jni::sys::jboolean,
    ) {
        log::trace!(
            "Android GNSS status satellites={} used_in_fix={} has_fix={}",
            satellite_count,
            used_in_fix,
            state == 2
        );
        let mut status = LocationStatus::now(
            provider_kind(provider),
            match state {
                0 => LocationFixState::Unavailable,
                2 => LocationFixState::Fix,
                3 => LocationFixState::Disabled,
                _ => LocationFixState::Searching,
            },
            provider_enabled != 0,
        );
        status.satellites_used = used_in_fix.clamp(0, u16::MAX as i32) as u16;
        status.satellites_visible = satellite_count.clamp(0, u16::MAX as i32) as u16;
        if let Some(context) = platform::try_get_platform_context() {
            if let Some(manager) = context.gps.as_ref() {
                manager.dispatch_status(status);
                if provider == 1 {
                    manager.coordinator.lock().observe_signal(
                        ProviderChannel::Satellite,
                        provider_enabled != 0 && state == 2,
                    );
                }
                let action = manager
                    .coordinator
                    .lock()
                    .observe_availability(provider_channel(provider), provider_enabled != 0);
                if let Some(action) = action {
                    manager.apply_provider_action(action);
                }
            }
        }
    }

    fn provider_kind(provider: i32) -> LocationProviderKind {
        match provider {
            1 => LocationProviderKind::AndroidGps,
            2 => LocationProviderKind::AndroidNetwork,
            _ => LocationProviderKind::Unknown,
        }
    }

    pub(super) fn provider_kind_for_channel(provider: ProviderChannel) -> LocationProviderKind {
        match provider {
            ProviderChannel::Satellite => LocationProviderKind::AndroidGps,
            ProviderChannel::Network => LocationProviderKind::AndroidNetwork,
        }
    }

    fn provider_channel(provider: i32) -> ProviderChannel {
        if provider == 2 {
            ProviderChannel::Network
        } else {
            ProviderChannel::Satellite
        }
    }
}
