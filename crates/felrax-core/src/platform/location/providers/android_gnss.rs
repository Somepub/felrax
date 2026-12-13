//! Android's satellite location source.

use crate::platform::location::{
    AndroidLocationManager, GpsLocation, GpsOrigin, LocationEndpoints, LocationFixState,
    LocationProvider, LocationProviderKind, LocationSettings, LocationStatus, ProviderChannel,
    ProviderPreference,
};
use jni::{
    EnvUnowned,
    objects::JClass,
    sys::{jdouble, jlong},
};

pub(crate) const ANDROID_PROVIDER_ID: i32 = 1;

pub(crate) struct AndroidGnssProvider;

impl LocationProvider for AndroidGnssProvider {
    fn configure_endpoints(&self, _: &LocationEndpoints) {}

    fn apply_settings(&self, mut settings: LocationSettings) {
        settings.preference = ProviderPreference::Auto;
        if let Some(context) = crate::platform::try_get_platform_context() {
            context.android_location_provider.apply_settings(settings);
        }
    }

    fn start_updates(&self) -> Result<(), String> {
        let context = crate::platform::try_get_platform_context()
            .ok_or_else(|| "Android platform is not initialized".to_owned())?;
        context
            .android_location_provider
            .select_provider(Some(channel()))
    }

    fn stop_updates(&self) -> Result<(), String> {
        let context = crate::platform::try_get_platform_context()
            .ok_or_else(|| "Android platform is not initialized".to_owned())?;
        context.android_location_provider.select_provider(None)
    }
}

pub(crate) const fn kind() -> LocationProviderKind {
    LocationProviderKind::AndroidGps
}

pub(crate) const fn channel() -> ProviderChannel {
    ProviderChannel::Satellite
}

pub(crate) fn dispatch_location(
    manager: &AndroidLocationManager,
    mut location: GpsLocation,
    fix_age: web_time::Duration,
) {
    location.provider = kind();
    if manager.dispatch_location(location) {
        manager.dispatch_status(LocationStatus::now(kind(), LocationFixState::Fix, true));
        manager
            .coordinator
            .lock()
            .observe_fix_age(channel(), fix_age);
    }
}

pub(crate) fn dispatch_status(
    manager: &AndroidLocationManager,
    state: i32,
    satellites_used: i32,
    satellites_visible: i32,
    provider_enabled: bool,
    availability_only: bool,
) {
    let mut status = LocationStatus::now(kind(), fix_state(state), provider_enabled);
    status.satellites_used = satellites_used.clamp(0, u16::MAX as i32) as u16;
    status.satellites_visible = satellites_visible.clamp(0, u16::MAX as i32) as u16;
    if !availability_only {
        manager.dispatch_status(status);
    }
    let action = {
        let mut coordinator = manager.coordinator.lock();
        let availability_action = if state == 3 {
            None
        } else {
            coordinator.observe_availability(channel(), provider_enabled)
        };
        availability_action.or_else(|| coordinator.tick())
    };
    if let Some(action) = action {
        manager.apply_provider_action(action);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnGnssLocationChanged(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    latitude: jdouble,
    longitude: jdouble,
    accuracy: jdouble,
    altitude: jdouble,
    speed: jdouble,
    bearing: jdouble,
    timestamp: jlong,
    elapsed_realtime_ns: jlong,
) {
    let Some(context) = crate::platform::try_get_platform_context() else {
        return;
    };
    let now = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let observed_at = u64::try_from(timestamp)
        .ok()
        .filter(|value| *value > 0)
        .unwrap_or(now);
    dispatch_location(
        &context.android_location_provider,
        GpsLocation {
            latitude,
            longitude,
            accuracy,
            altitude: altitude.is_finite().then_some(altitude),
            speed: (speed.is_finite() && speed >= 0.0).then_some(speed),
            heading_deg: (bearing >= 0.0).then_some(bearing),
            timestamp: observed_at,
            origin: GpsOrigin::Device,
            provider: kind(),
            elapsed_realtime_ns: u64::try_from(elapsed_realtime_ns)
                .ok()
                .filter(|value| *value > 0),
        },
        web_time::Duration::from_secs(now.saturating_sub(observed_at)),
    );
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnGnssAcquisitionInterval(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    interval_ms: jlong,
) {
    if let Some(context) = crate::platform::try_get_platform_context() {
        let interval = web_time::Duration::from_millis(interval_ms.max(1) as u64);
        context
            .android_location_provider
            .coordinator
            .lock()
            .set_satellite_acquisition(interval, web_time::Instant::now());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnGnssProbeFix(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) {
    if let Some(context) = crate::platform::try_get_platform_context() {
        context
            .android_location_provider
            .coordinator
            .lock()
            .observe_signal(channel(), true);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnGnssStatus(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    state: i32,
    satellites_used: i32,
    satellites_visible: i32,
    provider_enabled: jni::sys::jboolean,
) {
    if let Some(context) = crate::platform::try_get_platform_context() {
        dispatch_status(
            &context.android_location_provider,
            state,
            satellites_used,
            satellites_visible,
            provider_enabled,
            state == 4,
        );
    }
}

fn fix_state(state: i32) -> LocationFixState {
    match state {
        0 => LocationFixState::Unavailable,
        2 => LocationFixState::Fix,
        3 => LocationFixState::Disabled,
        _ => LocationFixState::Searching,
    }
}
