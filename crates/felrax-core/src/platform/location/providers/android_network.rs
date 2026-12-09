//! Android's network-assisted location source.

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

pub(crate) const ANDROID_PROVIDER_ID: i32 = 2;

pub(crate) struct AndroidNetworkProvider;

impl LocationProvider for AndroidNetworkProvider {
    fn configure_endpoints(&self, _: &LocationEndpoints) {}

    fn apply_settings(&self, mut settings: LocationSettings) {
        settings.preference = ProviderPreference::NetworkOnly;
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
    LocationProviderKind::AndroidNetwork
}

pub(crate) const fn channel() -> ProviderChannel {
    ProviderChannel::Network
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
    provider_enabled: bool,
    availability_only: bool,
) {
    if !availability_only {
        manager.dispatch_status(LocationStatus::now(
            kind(),
            fix_state(state),
            provider_enabled,
        ));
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
pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnNetworkLocationChanged(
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
pub extern "system" fn Java_ee_felrax_runtime_LocationProvider_nativeOnNetworkStatus(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    state: i32,
    provider_enabled: jni::sys::jboolean,
) {
    if let Some(context) = crate::platform::try_get_platform_context() {
        dispatch_status(
            &context.android_location_provider,
            state,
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
