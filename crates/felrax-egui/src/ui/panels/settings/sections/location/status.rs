use super::{
    ActiveLocationState, Align2, ComponentRows, CoordinateFormat, FM, FontId, LocationFixState,
    LocationMode, LocationPowerMode, LocationProviderKind, ManualIntervalUnit,
    NativeLocationPlatform, R8, Rect, ReportingRate, SW, Settings, Stroke, StrokeKind, Ui, UiTheme,
    format_device_last_report, pos2, vec2,
};
use eframe::egui::Sense;

pub(in crate::ui::panels::settings::sections) fn location_share_card(
    ui: &mut Ui,
    theme: UiTheme,
    enabled: &mut bool,
) -> bool {
    ComponentRows::toggle_card(
        ui,
        theme,
        "Share device location",
        "Allow this device to share live and manually placed positions",
        enabled,
        54.0,
        false,
    )
}

pub(in crate::ui::panels::settings::sections) fn coordinate_format_title(
    format: CoordinateFormat,
) -> &'static str {
    match format {
        CoordinateFormat::DecimalDegrees => "Latitude / longitude",
        CoordinateFormat::DegreesMinutes => "Degrees / minutes",
        CoordinateFormat::Mgrs => "Military grid",
        CoordinateFormat::Utm => "UTM",
    }
}

pub(in crate::ui::panels::settings::sections) fn coordinate_format_description(
    format: CoordinateFormat,
) -> &'static str {
    match format {
        CoordinateFormat::DecimalDegrees => "Universal decimal coordinates",
        CoordinateFormat::DegreesMinutes => "Traditional navigation format",
        CoordinateFormat::Mgrs => "Compact tactical grid reference",
        CoordinateFormat::Utm => "Metric projected coordinates",
    }
}

pub(in crate::ui::panels::settings::sections) fn coordinate_format_badge(
    format: CoordinateFormat,
) -> &'static str {
    match format {
        CoordinateFormat::DecimalDegrees => "DD",
        CoordinateFormat::DegreesMinutes => "DMS",
        CoordinateFormat::Mgrs => "MGRS",
        CoordinateFormat::Utm => "UTM",
    }
}

pub(in crate::ui::panels::settings::sections) fn active_location_card(
    ui: &mut Ui,
    theme: UiTheme,
    location: ActiveLocationState<'_>,
) {
    let ActiveLocationState {
        location_enabled,
        manual,
        selected_mode,
        native_platform,
        provider,
        state,
        status_error,
        satellites_visible,
        satellites_used,
        fix,
        cached,
    } = location;
    let source_error = if location_enabled
        && !manual
        && ((selected_mode == LocationMode::Radio && provider == LocationProviderKind::Nmea)
            || (provider == LocationProviderKind::Browser
                && matches!(selected_mode, LocationMode::Auto | LocationMode::WebNetwork)))
    {
        status_error
    } else {
        None
    };
    let active = location_enabled && state == LocationFixState::Fix;
    let title = if !location_enabled {
        "Location disabled"
    } else if manual {
        "Manual position"
    } else if provider == LocationProviderKind::Unknown {
        location_source_title(selected_mode, native_platform)
    } else {
        provider.label()
    };
    let subtitle = if let Some(error) = source_error {
        error.to_owned()
    } else if !location_enabled {
        "Location reporting is disabled".to_owned()
    } else if let Some(fix) = fix {
        let mut value = if manual {
            format!(
                "Last fix: {} · Fixed map location",
                format_device_last_report(fix.timestamp).0
            )
        } else {
            format!(
                "{}: {}",
                if cached { "Last known" } else { "Last fix" },
                format_device_last_report(fix.timestamp).0
            )
        };
        if !manual && provider != LocationProviderKind::WindowsLocation && fix.accuracy > 0.0 {
            value.push_str(&format!(" · accuracy {:.0} m", fix.accuracy));
        }
        value
    } else {
        format!("{} · waiting for a fix", state.label())
    };
    let satellite_status = matches!(
        provider,
        LocationProviderKind::AndroidGps | LocationProviderKind::LinuxGpsd
    )
    .then(|| {
        format!(
            "GNSS: {} visible · {} used",
            satellites_visible, satellites_used
        )
    });
    let width = ui.available_width();
    let title_galley = ui.painter().layout(
        title.to_owned(),
        FontId::proportional(FM),
        theme.text,
        (width - 92.0).max(1.0),
    );
    let subtitle_galley = ui.painter().layout(
        subtitle,
        FontId::proportional(10.0),
        if source_error.is_some() {
            theme.danger
        } else {
            theme.text_muted
        },
        (width - 36.0).max(1.0),
    );
    let title_y = 10.0;
    let subtitle_y = (title_y + title_galley.size().y + 4.0).max(31.0);
    let satellite_galley = satellite_status.map(|status| {
        ui.painter().layout(
            status,
            FontId::proportional(9.0),
            theme.text_muted,
            (width - 36.0).max(1.0),
        )
    });
    let satellite_y = satellite_galley
        .as_ref()
        .map(|_| subtitle_y + subtitle_galley.size().y + 4.0);
    let content_bottom = satellite_galley
        .as_ref()
        .zip(satellite_y)
        .map_or(subtitle_y + subtitle_galley.size().y, |(galley, y)| {
            y + galley.size().y
        });
    let height = 64.0_f32.max(content_bottom + 10.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let fill = if source_error.is_some() {
        theme.danger_bg
    } else if location_enabled {
        theme.card_hover
    } else {
        theme.card
    };
    let border = if source_error.is_some() {
        theme.danger_border
    } else if location_enabled {
        theme.border_active
    } else {
        theme.border
    };
    ui.painter()
        .rect(rect, R8, fill, Stroke::new(SW, border), StrokeKind::Inside);
    let dot = if source_error.is_some() {
        theme.danger
    } else if active {
        theme.accent_green
    } else {
        theme.text_muted
    };
    ui.painter()
        .circle_filled(pos2(rect.left() + 16.0, rect.top() + 16.0), 3.0, dot);
    ui.painter().galley(
        rect.left_top() + vec2(26.0, title_y),
        title_galley,
        theme.text,
    );
    ui.ctx()
        .request_repaint_after(web_time::Duration::from_secs(5));
    ui.painter().galley(
        rect.left_top() + vec2(26.0, subtitle_y),
        subtitle_galley,
        if source_error.is_some() {
            theme.danger
        } else {
            theme.text_muted
        },
    );
    if let (Some(galley), Some(y)) = (satellite_galley, satellite_y) {
        ui.painter()
            .galley(rect.left_top() + vec2(26.0, y), galley, theme.text_muted);
    }
    let badge = if source_error.is_some() {
        "ERROR"
    } else if !location_enabled {
        "OFF"
    } else {
        match state {
            LocationFixState::Fix => "FIX",
            LocationFixState::Searching => "WAIT",
            LocationFixState::Unavailable => "NO FIX",
            LocationFixState::Disabled => "OFF",
        }
    };
    let badge_rect = Rect::from_min_size(
        pos2(rect.right() - 58.0, rect.top() + 10.0),
        vec2(46.0, 18.0),
    );
    ui.painter().rect(
        badge_rect,
        8.0,
        if source_error.is_some() {
            theme.danger_bg
        } else if active {
            theme.primary_soft
        } else {
            theme.secondary
        },
        Stroke::new(SW, border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        badge,
        FontId::proportional(8.0),
        if source_error.is_some() {
            theme.danger
        } else if active {
            theme.accent_green
        } else {
            theme.text_muted
        },
    );
}

pub(in crate::ui::panels::settings::sections) fn location_source_title(
    mode: LocationMode,
    platform: NativeLocationPlatform,
) -> &'static str {
    match mode {
        LocationMode::Auto => "Automatic",
        LocationMode::Native if platform == NativeLocationPlatform::Windows => "Windows location",
        LocationMode::Gnss if platform == NativeLocationPlatform::Android => "Android GNSS",
        LocationMode::Network if platform == NativeLocationPlatform::Android => "Android Network",
        LocationMode::Gnss if platform == NativeLocationPlatform::Linux => "Linux GPSD",
        LocationMode::Serial => "Serial GPS",
        LocationMode::Radio => "Radio GNSS",
        LocationMode::Native | LocationMode::Gnss => "Native location",
        LocationMode::Network => "Network location",
        LocationMode::WebNetwork => "WebView network",
        LocationMode::Manual => "Manual",
    }
}

pub(in crate::ui::panels::settings::sections) fn location_source_description(
    mode: LocationMode,
    platform: NativeLocationPlatform,
) -> &'static str {
    match mode {
        LocationMode::Auto => "Uses the best available signal",
        LocationMode::Native if platform == NativeLocationPlatform::Windows => {
            "Windows location services"
        }
        LocationMode::Gnss if platform == NativeLocationPlatform::Android => {
            "Prefers GNSS, with network fallback until a GNSS fix returns"
        }
        LocationMode::Gnss if platform == NativeLocationPlatform::Linux => "GPSD satellite feed",
        LocationMode::Serial => "Direct NMEA receiver",
        LocationMode::Radio => "NMEA over UDP",
        LocationMode::Native | LocationMode::Gnss => "System location services",
        LocationMode::Network => "Wi-Fi and cellular position",
        LocationMode::WebNetwork => "Browser-provided position",
        LocationMode::Manual => "Keep a fixed chosen position",
    }
}

pub(in crate::ui::panels::settings::sections) fn location_source_badge(
    mode: LocationMode,
) -> &'static str {
    match mode {
        LocationMode::Auto => "AUTO",
        LocationMode::Native | LocationMode::Gnss => "GPS",
        LocationMode::Serial => "SER",
        LocationMode::Radio => "UDP",
        LocationMode::Network => "NET",
        LocationMode::WebNetwork => "WEB",
        LocationMode::Manual => "PIN",
    }
}

pub(in crate::ui::panels::settings::sections) fn reporting_rate_title(
    rate: ReportingRate,
) -> &'static str {
    match rate {
        ReportingRate::Realtime => "Realtime",
        ReportingRate::VeryFast => "Very fast",
        ReportingRate::Fast => "Fast",
        ReportingRate::Default => "Default",
        ReportingRate::Slow => "Slow",
        ReportingRate::BatterySaver => "Battery saver",
        ReportingRate::Manual => "Custom",
    }
}

pub(in crate::ui::panels::settings::sections) fn reporting_rate_description(
    rate: ReportingRate,
) -> &'static str {
    match rate {
        ReportingRate::Realtime => "Continuous tracking",
        ReportingRate::VeryFast => "Near-live movement",
        ReportingRate::Fast => "Frequent active updates",
        ReportingRate::Default => "Balanced power",
        ReportingRate::Slow => "Low power consumption",
        ReportingRate::BatterySaver => "Lower power consumption",
        ReportingRate::Manual => "Your own interval",
    }
}

pub(in crate::ui::panels::settings::sections) fn reporting_rate_badge(
    rate: ReportingRate,
    settings: &Settings,
) -> String {
    match rate {
        ReportingRate::Realtime => "1s".to_owned(),
        ReportingRate::VeryFast => "30s".to_owned(),
        ReportingRate::Fast => "1min".to_owned(),
        ReportingRate::Default => "5min".to_owned(),
        ReportingRate::Slow => "10min".to_owned(),
        ReportingRate::BatterySaver => "15min".to_owned(),
        ReportingRate::Manual => format!(
            "{}{}",
            settings.manual_interval_seconds,
            match settings.manual_interval_unit {
                ManualIntervalUnit::Seconds => "s",
                ManualIntervalUnit::Minutes => "m",
            }
        ),
    }
}

pub(in crate::ui::panels::settings::sections) fn location_power_title(
    mode: LocationPowerMode,
) -> &'static str {
    mode.label()
}

pub(in crate::ui::panels::settings::sections) fn location_status_matches(
    mode: LocationMode,
    provider: LocationProviderKind,
) -> bool {
    match mode {
        LocationMode::Auto => provider != LocationProviderKind::Unknown,
        LocationMode::Native => provider != LocationProviderKind::Browser,
        LocationMode::Gnss if cfg!(target_os = "android") => matches!(
            provider,
            LocationProviderKind::AndroidGps | LocationProviderKind::AndroidNetwork
        ),
        LocationMode::Gnss => matches!(
            provider,
            LocationProviderKind::AndroidGps
                | LocationProviderKind::WindowsLocation
                | LocationProviderKind::LinuxGpsd
        ),
        LocationMode::Serial => provider == LocationProviderKind::SerialGps,
        LocationMode::Radio => provider == LocationProviderKind::Nmea,
        LocationMode::Network => matches!(
            provider,
            LocationProviderKind::AndroidNetwork | LocationProviderKind::NetworkLocation
        ),
        LocationMode::WebNetwork => provider == LocationProviderKind::Browser,
        LocationMode::Manual => provider == LocationProviderKind::Unknown,
    }
}
