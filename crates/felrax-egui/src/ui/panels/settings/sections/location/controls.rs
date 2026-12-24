use super::{
    Align, Align2, ComponentInputs, FM, FontId, GpsLocation, GpsOrigin, GpsStateHandle,
    LocationEndpointState, LocationMode, MapStateHandle, R8, Rect, SW, Settings, Stroke,
    StrokeKind, Ui, UiTheme, pos2, vec2,
};
use eframe::egui::Sense;

#[cfg(not(target_arch = "wasm32"))]
use super::{Id, TextInputSpec};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use crate::ui::components::InputWidth;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use felrax_core::platform::location::available_serial_ports;

pub(in crate::ui::panels::settings::sections) fn manual_location_card(
    ui: &mut Ui,
    theme: UiTheme,
    selected: bool,
    enabled: bool,
    device_override: bool,
    subtitle: &str,
) -> (bool, bool) {
    let text = if enabled {
        if selected {
            theme.accent_green
        } else {
            theme.text
        }
    } else {
        theme.text_muted
    };
    let width = ui.available_width();
    let title_galley = ui.painter().layout(
        "Manual position".to_owned(),
        FontId::proportional(FM),
        text,
        (width - 62.0).max(1.0),
    );
    let subtitle_galley = ui.painter().layout(
        subtitle.to_owned(),
        FontId::proportional(9.0),
        theme.text_muted,
        (width - 24.0).max(1.0),
    );
    let status = if device_override {
        "Device fix can override"
    } else {
        "GNSS/network paused"
    };
    let status_galley = ui.painter().layout(
        status.to_owned(),
        FontId::proportional(9.0),
        theme.text_muted,
        (width - 68.0).max(1.0),
    );
    let title_y = 10.0;
    let subtitle_y = (title_y + title_galley.size().y + 3.0).max(30.0);
    let select_height = (subtitle_y + subtitle_galley.size().y + 8.0).max(48.0);
    let bottom_height = (status_galley.size().y + 18.0).max(34.0);
    let height = (select_height + bottom_height).max(82.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let select_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + select_height));
    let override_rect = Rect::from_min_max(pos2(rect.left(), rect.top() + select_height), rect.max);
    let select = ui.interact(
        select_rect,
        ui.scope_id().with("settings_manual_location_select"),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let override_response = ui.interact(
        override_rect,
        ui.scope_id().with("settings_manual_location_override"),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    ui.painter().rect(
        rect,
        R8,
        if selected {
            theme.group_row_active
        } else {
            theme.card
        },
        Stroke::new(
            if selected { 1.5 } else { SW },
            if selected {
                theme.accent_green
            } else {
                theme.primary_soft
            },
        ),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.left_top() + vec2(12.0, title_y), title_galley, text);
    ui.painter().galley(
        rect.left_top() + vec2(12.0, subtitle_y),
        subtitle_galley,
        theme.text_muted,
    );
    ui.painter().galley(
        pos2(
            rect.left() + 12.0,
            rect.top() + select_height + (bottom_height - status_galley.size().y) * 0.5,
        ),
        status_galley,
        theme.text_muted,
    );
    let badge_rect = Rect::from_min_size(
        pos2(rect.right() - 42.0, rect.top() + 9.0),
        vec2(32.0, 18.0),
    );
    ui.painter().rect(
        badge_rect,
        8.0,
        if selected {
            theme.primary_soft
        } else {
            theme.secondary
        },
        Stroke::new(SW, theme.border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        "PIN",
        FontId::proportional(8.0),
        text,
    );
    let switch_rect = Rect::from_center_size(
        pos2(
            rect.right() - 24.0,
            rect.top() + select_height + bottom_height * 0.5,
        ),
        vec2(36.0, 20.0),
    );
    ui.painter().rect(
        switch_rect,
        10.0,
        if device_override {
            theme.accent_green
        } else {
            theme.input
        },
        Stroke::new(
            SW,
            if device_override {
                theme.accent_green
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    ui.painter().circle_filled(
        pos2(
            if device_override {
                switch_rect.right() - 10.0
            } else {
                switch_rect.left() + 10.0
            },
            switch_rect.center().y,
        ),
        7.0,
        if device_override {
            theme.primary_text
        } else {
            theme.text_muted
        },
    );
    (select.clicked(), override_response.clicked())
}

pub(in crate::ui::panels::settings::sections) fn manual_resume_mode(
    mode: LocationMode,
) -> LocationMode {
    match mode {
        LocationMode::Manual => LocationMode::Auto,
        mode => mode,
    }
}

pub(in crate::ui::panels::settings::sections) fn select_location_source(
    settings: &mut Settings,
    map_state: &MapStateHandle,
    gps_state: &GpsStateHandle,
    gps_fix: Option<&GpsLocation>,
    mode: LocationMode,
) -> bool {
    map_state.read().set_manual_location_mode(false);
    if gps_fix.is_some_and(|fix| fix.origin == GpsOrigin::Manual) {
        *gps_state.write() = None;
    }
    settings.manual_location_resume_mode = mode;
    if settings.location_mode == mode {
        false
    } else {
        settings.location_mode = mode;
        true
    }
}

pub(in crate::ui::panels::settings::sections) fn desktop_endpoint_location_mode(
    mode: LocationMode,
) -> bool {
    (cfg!(not(target_arch = "wasm32")) && mode == LocationMode::Radio)
        || (cfg!(target_os = "linux")
            && matches!(
                mode,
                LocationMode::Gnss
                    | LocationMode::Serial
                    | LocationMode::Radio
                    | LocationMode::Network
            ))
        || (cfg!(target_os = "windows")
            && matches!(
                mode,
                LocationMode::Serial | LocationMode::Radio | LocationMode::Network
            ))
}

pub(in crate::ui::panels::settings::sections) fn location_endpoint_card(
    ui: &mut Ui,
    theme: UiTheme,
    endpoint: LocationEndpointState<'_>,
) -> (bool, bool) {
    let LocationEndpointState {
        width,
        selected,
        enabled,
        title,
        subtitle,
        badge,
        spec,
        value,
        description,
    } = endpoint;
    let expanded_height = 108.0;
    let height = if selected { expanded_height } else { 64.0 };
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, height),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if selected {
        theme.group_row_active
    } else {
        theme.card
    };
    let border = if selected {
        theme.accent_green
    } else {
        theme.primary_soft
    };
    ui.painter().rect(
        rect,
        R8,
        fill,
        Stroke::new(if selected { 1.5 } else { SW }, border),
        StrokeKind::Inside,
    );
    let text_color = if enabled {
        if selected {
            theme.accent_green
        } else {
            theme.text
        }
    } else {
        theme.text_muted
    };
    ui.painter().text(
        rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(FM),
        text_color,
    );
    if !selected {
        ui.painter().text(
            rect.left_top() + vec2(12.0, 35.0),
            Align2::LEFT_TOP,
            subtitle,
            FontId::proportional(9.0),
            theme.text_muted,
        );
    }
    if !badge.is_empty() {
        let badge_rect = Rect::from_min_size(
            pos2(rect.right() - 42.0, rect.top() + 9.0),
            vec2(32.0, 18.0),
        );
        ui.painter().rect(
            badge_rect,
            8.0,
            if selected {
                theme.primary_soft
            } else {
                theme.secondary
            },
            Stroke::new(SW, theme.border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            badge_rect.center(),
            Align2::CENTER_CENTER,
            badge,
            FontId::proportional(8.0),
            text_color,
        );
    }

    let field_changed = if selected {
        let input_rect = Rect::from_min_max(
            rect.left_top() + vec2(12.0, 35.0),
            pos2(rect.right() - 12.0, rect.top() + 67.0),
        );
        let mut input_ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(input_rect));
        ComponentInputs::text_input(&mut input_ui, theme, spec, value)
    } else {
        false
    };
    if selected {
        ui.painter().text(
            rect.left_bottom() + vec2(12.0, -9.0),
            Align2::LEFT_BOTTOM,
            description,
            FontId::proportional(9.0),
            theme.text_muted,
        );
    }
    if response.clicked() {
        ui.scroll_to_rect(
            Rect::from_min_size(rect.min, vec2(rect.width(), expanded_height)),
            Some(Align::Center),
        );
    }
    (response.clicked(), field_changed)
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(in crate::ui::panels::settings::sections) fn serial_location_card(
    ui: &mut Ui,
    theme: UiTheme,
    width: f32,
    selected: bool,
    enabled: bool,
    port: &mut String,
    baud_rate: &mut u32,
) -> (bool, bool) {
    let expanded_height = 166.0;
    let height = if selected { expanded_height } else { 64.0 };
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, height),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if selected {
        theme.group_row_active
    } else {
        theme.card
    };
    let border = if selected {
        theme.accent_green
    } else {
        theme.primary_soft
    };
    ui.painter().rect(
        rect,
        R8,
        fill,
        Stroke::new(if selected { 1.5 } else { SW }, border),
        StrokeKind::Inside,
    );
    let text_color = if enabled {
        if selected {
            theme.accent_green
        } else {
            theme.text
        }
    } else {
        theme.text_muted
    };
    ui.painter().text(
        rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        "Serial GPS",
        FontId::proportional(FM),
        text_color,
    );
    ui.painter().text(
        rect.left_top() + vec2(rect.width() - 44.0, 10.0),
        Align2::LEFT_TOP,
        "SER",
        FontId::proportional(8.0),
        text_color,
    );
    if !selected {
        ui.painter().text(
            rect.left_top() + vec2(12.0, 35.0),
            Align2::LEFT_TOP,
            "Direct NMEA receiver",
            FontId::proportional(9.0),
            theme.text_muted,
        );
        return (response.clicked(), false);
    }

    let mut changed = false;
    let ports = available_serial_ports();
    let port_label = if port.is_empty() {
        "Select serial port".to_owned()
    } else {
        port.clone()
    };
    let input_rect = Rect::from_min_max(
        rect.left_top() + vec2(12.0, 35.0),
        pos2(rect.right() - 12.0, rect.top() + 67.0),
    );
    let mut input_ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(input_rect));
    ComponentInputs::combo(
        &mut input_ui,
        "settings.serial_gps_port",
        &port_label,
        InputWidth::Fill,
        theme,
        |ui| {
            if ports.is_empty() {
                ui.label("No serial ports detected");
            }
            for available in &ports {
                if ui.selectable_label(port == available, available).clicked() {
                    port.clone_from(available);
                    changed = true;
                }
            }
        },
    );
    let baud_rect = Rect::from_min_max(
        rect.left_top() + vec2(12.0, 73.0),
        pos2(rect.right() - 12.0, rect.top() + 105.0),
    );
    let mut baud_ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(baud_rect));
    ComponentInputs::combo(
        &mut baud_ui,
        "settings.serial_gps_baud_rate",
        &format!("{baud_rate} baud"),
        InputWidth::Fill,
        theme,
        |ui| {
            for baud in [4800, 9600, 19200, 38400, 57600, 115200] {
                if ui
                    .selectable_label(*baud_rate == baud, format!("{baud} baud"))
                    .clicked()
                {
                    *baud_rate = baud;
                    changed = true;
                }
            }
        },
    );
    ui.painter().text(
        rect.left_bottom() + vec2(12.0, -9.0),
        Align2::LEFT_BOTTOM,
        "Reads NMEA data directly from the selected receiver",
        FontId::proportional(9.0),
        theme.text_muted,
    );
    if response.clicked() {
        ui.scroll_to_rect(
            Rect::from_min_size(rect.min, vec2(rect.width(), expanded_height)),
            Some(Align::Center),
        );
    }
    (response.clicked(), changed)
}

#[cfg(not(target_arch = "wasm32"))]
pub(in crate::ui::panels::settings::sections) fn radio_location_card(
    ui: &mut Ui,
    theme: UiTheme,
    width: f32,
    selected: bool,
    enabled: bool,
    port: &mut u16,
    port_draft: &mut Option<String>,
) -> (bool, bool) {
    let expanded_height = 108.0;
    let height = if selected { expanded_height } else { 64.0 };
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, height),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if selected {
        theme.group_row_active
    } else {
        theme.card
    };
    let border = if selected {
        theme.accent_green
    } else {
        theme.primary_soft
    };
    ui.painter().rect(
        rect,
        R8,
        fill,
        Stroke::new(if selected { 1.5 } else { SW }, border),
        StrokeKind::Inside,
    );
    let text_color = if enabled {
        if selected {
            theme.accent_green
        } else {
            theme.text
        }
    } else {
        theme.text_muted
    };
    ui.painter().text(
        rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        "Radio GNSS",
        FontId::proportional(FM),
        text_color,
    );
    ui.painter().text(
        rect.left_top() + vec2(rect.width() - 44.0, 10.0),
        Align2::LEFT_TOP,
        "UDP",
        FontId::proportional(8.0),
        text_color,
    );
    if !selected {
        ui.painter().text(
            rect.left_top() + vec2(12.0, 35.0),
            Align2::LEFT_TOP,
            "NMEA input from udp",
            FontId::proportional(9.0),
            theme.text_muted,
        );
        return (response.clicked(), false);
    }

    let port_before = *port;
    let input_id = Id::unique("component_text_input").with("settings.radio_gnss_port");
    let is_focused = ui.memory(|memory| memory.focused() == Some(input_id));
    let draft = port_draft.get_or_insert_with(|| port.to_string());
    if !is_focused && draft.parse::<u16>().ok() != Some(*port) {
        *draft = port.to_string();
    }
    let input_rect = Rect::from_min_max(
        rect.left_top() + vec2(12.0, 35.0),
        pos2(rect.right() - 12.0, rect.top() + 73.0),
    );
    let mut input_ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(input_rect));
    ComponentInputs::text_input(
        &mut input_ui,
        theme,
        TextInputSpec::text("settings.radio_gnss_port", "4350").max_chars(5),
        draft,
    );
    let parsed_port = draft.parse::<u16>().ok().filter(|value| *value > 0);
    if let Some(value) = parsed_port {
        *port = value;
    }
    ui.painter().text(
        rect.left_bottom() + vec2(12.0, -9.0),
        Align2::LEFT_BOTTOM,
        if parsed_port.is_some() {
            "Raw NMEA over UDP"
        } else {
            "Port must be 1–65535"
        },
        FontId::proportional(9.0),
        if parsed_port.is_some() {
            theme.text_muted
        } else {
            theme.danger
        },
    );
    if response.clicked() {
        ui.scroll_to_rect(
            Rect::from_min_size(rect.min, vec2(rect.width(), expanded_height)),
            Some(Align::Center),
        );
    }
    (response.clicked(), *port != port_before)
}
