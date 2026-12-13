mod controls;
mod option_card;
mod status;

#[cfg(not(target_arch = "wasm32"))]
pub(super) use controls::radio_location_card;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) use controls::serial_location_card;
pub(super) use controls::{
    desktop_endpoint_location_mode, location_endpoint_card, manual_location_card,
    manual_resume_mode, select_location_source,
};
pub(super) use option_card::location_option_card;
pub(super) use status::{
    active_location_card, coordinate_format_badge, coordinate_format_description,
    coordinate_format_title, location_power_title, location_share_card, location_source_badge,
    location_source_description, location_source_title, location_status_matches,
    reporting_rate_badge, reporting_rate_description, reporting_rate_title,
};

#[cfg(not(target_arch = "wasm32"))]
use super::super::Id;
use super::super::{
    Align, Align2, ComponentInputs, ComponentRows, FM, FontId, GpsLocation, GpsOrigin,
    GpsStateHandle, LocationFixState, LocationMode, LocationPowerMode, LocationProviderKind,
    ManualIntervalUnit, MapStateHandle, R8, Rect, ReportingRate, SW, Settings, Stroke, StrokeKind,
    TextInputSpec, Ui, UiTheme, format_device_last_report, pos2, vec2,
};
use felrax_core::profile::{CoordinateFormat, NativeLocationPlatform};

pub(super) struct ActiveLocationState<'a> {
    pub(super) location_enabled: bool,
    pub(super) manual: bool,
    pub(super) selected_mode: LocationMode,
    pub(super) native_platform: NativeLocationPlatform,
    pub(super) provider: LocationProviderKind,
    pub(super) state: LocationFixState,
    pub(super) status_error: Option<&'a str>,
    pub(super) satellites_visible: u16,
    pub(super) satellites_used: u16,
    pub(super) fix: Option<&'a GpsLocation>,
    pub(super) cached: bool,
}

pub(super) struct LocationEndpointState<'a> {
    pub(super) width: f32,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) title: &'a str,
    pub(super) subtitle: &'a str,
    pub(super) badge: &'a str,
    pub(super) spec: TextInputSpec,
    pub(super) value: &'a mut String,
    pub(super) description: &'a str,
}

pub(super) struct LocationOptionState<'a> {
    pub(super) width: f32,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) title: &'a str,
    pub(super) subtitle: &'a str,
    pub(super) badge: &'a str,
}
