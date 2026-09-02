use crate::{
    dispatcher::DispatcherHandle,
    platform::gps::{LocationCoordinator, ProviderAction, ProviderChannel, ProviderPreference},
};
use parking_lot::Mutex;
use std::{
    sync::{Arc, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

pub struct AndroidGpsManager {
    coordinator: Arc<Mutex<LocationCoordinator>>,
    transition: Arc<Mutex<()>>,
    stop_tx: Mutex<Option<mpsc::Sender<()>>>,
    thread_handle: Mutex<Option<JoinHandle<()>>>,
}

impl AndroidGpsManager {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        android_gps::set_dispatcher(dispatcher);
        let coordinator = Arc::new(Mutex::new(LocationCoordinator::new()));
        android_gps::set_coordinator(coordinator.clone());
        Self {
            coordinator,
            transition: Arc::new(Mutex::new(())),
            stop_tx: Mutex::new(None),
            thread_handle: Mutex::new(None),
        }
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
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
                let _transition = transition.lock();
                let action = { coordinator.lock().tick() };
                if let Some(action) = action {
                    log::info!("Android Auto location provider transition: {:?}", action);
                    android_gps::apply_action(action);
                }
            }
        }));
        Ok(())
    }

    pub fn stop_location_updates(&self) -> Result<(), String> {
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

    pub fn apply_settings(&self, enabled: bool, interval_ms: i64, source: i32) {
        let _transition = self.transition.lock();
        let interval_ms = interval_ms.max(100) as u64;
        let preference = ProviderPreference::from_source(source);
        {
            let mut coordinator = self.coordinator.lock();
            coordinator.configure(
                enabled,
                web_time::Duration::from_millis(interval_ms),
                preference,
            );
        }
        let selected = match preference {
            ProviderPreference::SatelliteOnly => Some(ProviderChannel::Satellite),
            ProviderPreference::NetworkOnly => Some(ProviderChannel::Network),
            ProviderPreference::Auto => {
                let coordinator = self.coordinator.lock();
                coordinator.active()
            }
        };
        if let Err(e) = android_gps::configure(enabled, interval_ms as i64, selected) {
            log::warn!("apply_settings failed: {e}");
        }
    }

    pub fn configure_endpoint(&self, _address: &str, _location_api: &str) {}
}

mod android_gps {
    use super::*;
    use crate::{
        dispatcher::DispatcherEvent,
        platform::{
            self,
            gps::{GpsLocation, GpsOrigin, LocationFixState, LocationProviderKind, LocationStatus},
        },
    };
    use jni::{
        JNIEnv,
        objects::{JClass, JValue},
        sys::{jdouble, jlong},
    };
    use std::sync::OnceLock;

    static DISPATCHER: OnceLock<parking_lot::RwLock<Option<DispatcherHandle>>> = OnceLock::new();
    static COORDINATOR: OnceLock<parking_lot::RwLock<Option<Arc<Mutex<LocationCoordinator>>>>> =
        OnceLock::new();
    static TRANSITION_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    static LAST_STATUS: OnceLock<Mutex<Option<LocationStatus>>> = OnceLock::new();

    fn dispatcher() -> &'static parking_lot::RwLock<Option<DispatcherHandle>> {
        DISPATCHER.get_or_init(|| parking_lot::RwLock::new(None))
    }

    fn coordinator() -> &'static parking_lot::RwLock<Option<Arc<Mutex<LocationCoordinator>>>> {
        COORDINATOR.get_or_init(|| parking_lot::RwLock::new(None))
    }

    fn transition_lock() -> &'static Mutex<()> {
        TRANSITION_LOCK.get_or_init(|| Mutex::new(()))
    }

    fn status_changed(status: &LocationStatus) -> bool {
        let lock = LAST_STATUS.get_or_init(|| Mutex::new(None));
        let mut previous = lock.lock();
        let changed = previous.as_ref().is_none_or(|old| {
            let provider_changed = old.provider != status.provider
                || old.state != status.state
                || old.provider_enabled != status.provider_enabled;
            let satellite_changed = old.satellites_visible != status.satellites_visible
                || old.satellites_used != status.satellites_used;
            provider_changed || (satellite_changed && old.updated_at != status.updated_at)
        });
        if changed {
            *previous = Some(status.clone());
        }
        changed
    }

    fn dispatch_status(status: LocationStatus) {
        if status_changed(&status) {
            if let Some(dispatcher) = dispatcher().read().clone() {
                dispatcher.dispatch(DispatcherEvent::LocationStatus(status));
            }
        }
    }

    pub fn set_dispatcher(dispatcher: DispatcherHandle) {
        *self::dispatcher().write() = Some(dispatcher);
    }

    pub fn set_coordinator(coordinator: Arc<Mutex<LocationCoordinator>>) {
        *self::coordinator().write() = Some(coordinator);
    }

    pub fn start_location_updates() -> Result<(), String> {
        let _transition = transition_lock().lock();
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
        let _transition = transition_lock().lock();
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
    ) -> Result<(), String> {
        let _transition = transition_lock().lock();
        platform::jni::with_env(|env| {
            let class = platform::jni::find_app_class(env, "ee.felrax.runtime.LocationProvider")?;
            env.call_static_method(
                class,
                "configure",
                "(ZJI)V",
                &[
                    JValue::Bool(enabled as u8),
                    JValue::Long(interval_ms),
                    JValue::Int(provider_code(selected)),
                ],
            )
            .map_err(|e| format!("LocationProvider.configure failed: {e:?}"))?;
            Ok(())
        })?;
        let provider = selected
            .map(provider_kind_for_channel)
            .unwrap_or(LocationProviderKind::Unknown);
        dispatch_status(LocationStatus::now(
            provider,
            if enabled {
                LocationFixState::Searching
            } else {
                LocationFixState::Disabled
            },
            enabled && selected.is_some(),
        ));
        Ok(())
    }

    pub fn apply_action(action: ProviderAction) {
        let _transition = transition_lock().lock();
        let is_current = coordinator()
            .read()
            .clone()
            .is_some_and(|coordinator| coordinator.lock().action_is_current(action));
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
        if let Err(error) = select_provider(provider) {
            log::warn!("Unable to apply Android location provider: {error}");
        }
    }

    fn select_provider(provider: Option<ProviderChannel>) -> Result<(), String> {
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
        };

        if let Some(dispatcher) = dispatcher().read().clone() {
            dispatcher.dispatch(DispatcherEvent::Gps(location));
        }
        dispatch_status(LocationStatus::now(
            provider_kind(provider),
            LocationFixState::Fix,
            true,
        ));
        if let Some(coordinator) = coordinator().read().clone() {
            coordinator.lock().observe_fix_age(
                provider_channel(provider),
                web_time::Duration::from_secs(now.saturating_sub(observed_at)),
            );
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
        dispatch_status(status);
        if provider == 1 {
            if let Some(coordinator) = coordinator().read().clone() {
                coordinator.lock().observe_signal(
                    ProviderChannel::Satellite,
                    provider_enabled != 0 && state == 2,
                );
            }
        }
        let action = coordinator().read().clone().and_then(|coordinator| {
            coordinator
                .lock()
                .observe_availability(provider_channel(provider), provider_enabled != 0)
        });
        if let Some(action) = action {
            apply_action(action);
        }
    }

    fn provider_kind(provider: i32) -> LocationProviderKind {
        match provider {
            1 => LocationProviderKind::AndroidGps,
            2 => LocationProviderKind::AndroidNetwork,
            _ => LocationProviderKind::Unknown,
        }
    }

    fn provider_kind_for_channel(provider: ProviderChannel) -> LocationProviderKind {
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
