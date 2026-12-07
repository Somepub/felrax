//! Android handling for GPS providers.

use crate::platform;
use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::gps::{
        GpsLocation, GpsOrigin, GpsSettings, LocationCoordinator, LocationFixState,
        LocationProviderKind, LocationStatus, ProviderAction, ProviderChannel, ProviderPreference,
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
    last_status: Mutex<Option<platform::gps::LocationStatus>>,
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
            radio_port: Arc::new(Mutex::new(4350)),
            radio_stop_tx: Mutex::new(None),
            radio_thread_handle: Mutex::new(None),
        }
    }

    pub fn dispatch_external_location(
        &self,
        latitude: f64,
        longitude: f64,
        altitude: Option<f64>,
        speed: Option<f64>,
        heading_deg: Option<f64>,
        timestamp: u64,
    ) -> bool {
        let location = GpsLocation {
            latitude,
            longitude,
            accuracy: 0.0,
            altitude,
            speed,
            heading_deg,
            timestamp,
            origin: GpsOrigin::Device,
            provider: LocationProviderKind::External,
            elapsed_realtime_ns: None,
        };
        let accepted = self.dispatch_location(location);
        if accepted {
            self.dispatch_status(LocationStatus::now(
                LocationProviderKind::External,
                LocationFixState::Fix,
                true,
            ));
        }
        accepted
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        if self.runtime_settings.lock().preference == ProviderPreference::Radio {
            return self.start_radio_location_updates();
        }
        android_gps::start_location_updates()?;
        if self.thread_handle.lock().is_some() {
            return Ok(());
        }
        let (stop_tx, stop_rx) = mpsc::channel();
        let coordinator = self.coordinator.clone();
        let transition = self.transition.clone();
        *self.stop_tx.lock() = Some(stop_tx);
        *self.thread_handle.lock() = Some(thread::spawn(move || {
            while stop_rx.recv_timeout(Duration::from_secs(1)).is_err() {
                let action = {
                    let _transition = transition.lock();
                    coordinator.lock().tick()
                };
                if let Some(action) = action {
                    log::info!("Android Auto location provider transition: {:?}", action);
                    if let Some(context) = platform::try_get_platform_context()
                        && let Some(manager) = context.gps.as_ref()
                    {
                        manager.apply_provider_action(action);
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
        android_gps::stop_location_updates()
    }

    pub fn apply_settings(&self, settings: GpsSettings) {
        let previous = *self.runtime_settings.lock();
        *self.runtime_settings.lock() = settings;
        if previous.preference != settings.preference {
            *self.last_location.lock() = None;
        }
        if previous.preference == ProviderPreference::Radio
            && settings.preference != ProviderPreference::Radio
        {
            self.stop_radio_location_updates();
        }
        if settings.preference == ProviderPreference::Radio {
            if let Err(error) = self.stop_location_updates() {
                log::debug!("Android location provider already stopped: {error}");
            }
            return;
        }
        let selected = {
            let _transition = self.transition.lock();
            let mut coordinator = self.coordinator.lock();
            let action = coordinator.configure(
                settings.enabled,
                web_time::Duration::from_millis(settings.interval_ms),
                settings.preference,
            );

            action
                .and_then(|action| match action {
                    ProviderAction::Select(provider) => Some(provider),
                    ProviderAction::Stop => None,
                })
                .or_else(|| coordinator.active())
        };
        if let Err(e) = android_gps::configure(
            settings.enabled,
            settings.interval_ms as i64,
            selected,
            settings.power_mode.native_code(),
            settings.preference == ProviderPreference::Auto,
        ) {
            log::warn!("apply_settings failed: {e}");
        }
        self.dispatch_status(LocationStatus::now(
            selected
                .map(android_gps::provider_kind_for_channel)
                .unwrap_or(LocationProviderKind::Unknown),
            if !settings.enabled {
                LocationFixState::Disabled
            } else if selected.is_some() {
                LocationFixState::Searching
            } else {
                LocationFixState::Unavailable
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

    fn dispatch_location(&self, location: GpsLocation) -> bool {
        let Some(location) = location.sanitized() else {
            log::warn!("Discarding Android location with invalid coordinates or values");
            return false;
        };
        let max_accuracy = if location.provider == LocationProviderKind::AndroidNetwork {
            5_000.0
        } else {
            1_000.0
        };
        if location.accuracy > max_accuracy {
            log::debug!(
                "Discarding Android location with poor accuracy provider={} accuracy={}m",
                location.provider.label(),
                location.accuracy
            );
            return false;
        }
        if let Some(previous) = self.last_location.lock().as_ref() {
            let crosses_external_source = previous.provider == LocationProviderKind::External
                || location.provider == LocationProviderKind::External;
            if !crosses_external_source && !plausible_successor(previous, &location) {
                log::warn!(
                    "Discarding implausible Android location jump provider={} accuracy={}m",
                    location.provider.label(),
                    location.accuracy
                );
                return false;
            }
        }
        let accepted = self
            .dispatcher
            .dispatch(DispatcherEvent::Gps(location.clone()));
        if accepted {
            *self.last_location.lock() = Some(location);
        }
        accepted
    }

    fn dispatch_heading(&self, heading_deg: f64) {
        if self.last_location.lock().is_none() {
            return;
        }
        self.dispatcher
            .dispatch(DispatcherEvent::Heading(heading_deg));
    }

    fn apply_provider_action(&self, action: ProviderAction) {
        let is_current = {
            let _transition = self.transition.lock();
            self.coordinator.lock().action_is_current(action)
        };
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

fn plausible_successor(previous: &GpsLocation, current: &GpsLocation) -> bool {
    let elapsed_seconds = match (previous.elapsed_realtime_ns, current.elapsed_realtime_ns) {
        (Some(previous), Some(current)) if current >= previous => {
            (current - previous) as f64 / 1_000_000_000.0
        }
        _ if current.timestamp >= previous.timestamp => {
            (current.timestamp - previous.timestamp) as f64
        }
        _ => return true,
    };
    if elapsed_seconds >= 120.0 {
        return true;
    }
    let distance = distance_meters(
        previous.latitude,
        previous.longitude,
        current.latitude,
        current.longitude,
    );
    let accuracy_budget = previous.accuracy.max(current.accuracy).max(5.0) * 3.0;
    let movement_budget = 250.0 + elapsed_seconds.max(0.0) * 100.0 + accuracy_budget;
    distance <= movement_budget
}

fn distance_meters(a_lat: f64, a_lon: f64, b_lat: f64, b_lon: f64) -> f64 {
    let lat1 = a_lat.to_radians();
    let lat2 = b_lat.to_radians();
    let dlat = lat2 - lat1;
    let dlon = (b_lon - a_lon).to_radians();
    let h = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    6_371_000.0 * (2.0 * h.sqrt().atan2((1.0 - h).sqrt()))
}

mod android_gps {
    use super::*;
    use crate::platform::{
        self,
        gps::{
            GpsLocation, GpsOrigin, LocationFixState, LocationProviderKind, LocationStatus,
            apply_profile_settings,
        },
    };
    use jni::{
        EnvUnowned,
        objects::{JClass, JValue},
        sys::{jdouble, jlong},
    };
    pub fn start_location_updates() -> Result<(), String> {
        platform::jni::with_context(|env, context| {
            let class = platform::jni::find_app_class(env, "ee.felrax.runtime.LocationProvider")?;
            env.call_static_method(
                class,
                jni::jni_str!("startFromContext"),
                jni::jni_sig!("(Landroid/content/Context;)V"),
                &[JValue::Object(&context)],
            )
            .map_err(|e| format!("LocationProvider.startFromContext failed: {e:?}"))?;
            Ok(())
        })
    }

    pub fn stop_location_updates() -> Result<(), String> {
        platform::jni::with_env(|env| {
            let class = platform::jni::find_app_class(env, "ee.felrax.runtime.LocationProvider")?;
            env.call_static_method(class, jni::jni_str!("stop"), jni::jni_sig!("()V"), &[])
                .map_err(|e| format!("LocationProvider.stop failed: {e:?}"))?;
            Ok(())
        })
    }

    pub fn configure(
        enabled: bool,
        interval_ms: i64,
        selected: Option<ProviderChannel>,
        power_mode: i32,
        automatic: bool,
    ) -> Result<(), String> {
        platform::jni::with_env(|env| {
            let class = platform::jni::find_app_class(env, "ee.felrax.runtime.LocationProvider")?;
            env.call_static_method(
                class,
                jni::jni_str!("configure"),
                jni::jni_sig!("(ZJIIZ)V"),
                &[
                    JValue::Bool(enabled),
                    JValue::Long(interval_ms),
                    JValue::Int(provider_code(selected)),
                    JValue::Int(power_mode),
                    JValue::Bool(automatic),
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
                jni::jni_str!("selectProvider"),
                jni::jni_sig!("(I)V"),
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
        _env: EnvUnowned<'_>,
        _class: JClass<'_>,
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
            altitude: altitude.is_finite().then_some(altitude),
            speed: (speed.is_finite() && speed >= 0.0).then_some(speed),
            heading_deg,
            timestamp: observed_at,
            origin: GpsOrigin::Device,
            provider: provider_kind(provider),
            elapsed_realtime_ns: u64::try_from(elapsed_realtime_ns)
                .ok()
                .filter(|value| *value > 0),
        };

        if let Some(context) = platform::try_get_platform_context()
            && let Some(manager) = context.gps.as_ref()
            && manager.dispatch_location(location)
        {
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

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnHeadingChanged(
        _env: EnvUnowned<'_>,
        _class: JClass<'_>,
        heading_deg: jdouble,
    ) {
        if !heading_deg.is_finite() {
            return;
        }
        if let Some(context) = platform::try_get_platform_context()
            && let Some(manager) = context.gps.as_ref()
        {
            manager.dispatch_heading(heading_deg);
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnGnssStatus(
        _env: EnvUnowned<'_>,
        _class: JClass<'_>,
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
        let availability_only = state == 4;
        let mut status = LocationStatus::now(
            provider_kind(provider),
            match state {
                0 => LocationFixState::Unavailable,
                2 => LocationFixState::Fix,
                3 => LocationFixState::Disabled,
                _ => LocationFixState::Searching,
            },
            provider_enabled,
        );
        status.satellites_used = used_in_fix.clamp(0, u16::MAX as i32) as u16;
        status.satellites_visible = satellite_count.clamp(0, u16::MAX as i32) as u16;
        if let Some(context) = platform::try_get_platform_context()
            && let Some(manager) = context.gps.as_ref()
        {
            if !availability_only {
                manager.dispatch_status(status);
            }
            if provider == 1 {
                manager
                    .coordinator
                    .lock()
                    .observe_signal(ProviderChannel::Satellite, provider_enabled && state == 2);
            }
            let action = {
                let mut coordinator = manager.coordinator.lock();
                let availability_action = if state == 3 {
                    None
                } else {
                    coordinator.observe_availability(provider_channel(provider), provider_enabled)
                };
                availability_action.or_else(|| coordinator.tick())
            };
            if let Some(action) = action {
                manager.apply_provider_action(action);
            }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnPermissionDenied(
        _env: EnvUnowned<'_>,
        _class: JClass<'_>,
    ) -> bool {
        disable_location_sharing("Android location permission denied")
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnStopSharingRequested(
        _env: EnvUnowned<'_>,
        _class: JClass<'_>,
    ) -> bool {
        disable_location_sharing("notification stop action")
    }

    fn disable_location_sharing(reason: &str) -> bool {
        let Some(context) = platform::try_get_platform_context() else {
            log::warn!("Unable to disable location sharing before runtime startup reason={reason}");
            return false;
        };
        log::info!("Disabling device location sharing reason={reason}");
        let settings = context.profile_store.edit(|profile| {
            profile.settings.location_enabled = false;
            profile.settings.clone()
        });
        if let Some(manager) = context.gps.as_ref()
            && let Err(error) = apply_profile_settings(manager, &settings)
        {
            log::warn!("Unable to apply disabled location sharing state: {error}");
        }
        true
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
