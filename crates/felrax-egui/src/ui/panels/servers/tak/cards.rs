//! TAK server cards and status details.

use crate::ui::components::tokens::{
    F8, F9, F10, F11, FM, R4, R8, S4, S6, S8, S10, SECTION_ICON, SW,
};
use crate::ui::components::{
    ActionButtonSpec, ButtonContent, ButtonSize, ButtonSpec, ButtonVariant, ComponentButtons,
    ComponentIcons, UiIcon, UiTheme,
};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{
    Align, Frame, Id, Layout, Margin, RichText, Sense, Stroke, StrokeKind, Ui, vec2,
};
use felrax_core::profile::{TakServer, TakServerConnectionState, TakServerStatus};
use felrax_core::time::now_ts;

pub(super) enum TakServerCardAction {
    None,
    ToggleEnabled,
    ToggleSend,
    ToggleReceive,
    ToggleLocation,
    Edit,
    Remove,
}

pub(super) fn tak_server_card(
    ui: &mut Ui,
    theme: UiTheme,
    server: &TakServer,
    status: Option<&TakServerStatus>,
    runtime: &UiRuntime,
) -> TakServerCardAction {
    let mut action = TakServerCardAction::None;
    let fill = if server.enabled {
        theme.accent_green.gamma_multiply(0.10)
    } else {
        theme.card
    };
    let stroke = if server.enabled {
        Stroke::new(SW, theme.accent_green.gamma_multiply(0.65))
    } else {
        Stroke::new(SW, theme.border)
    };
    Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(R8)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                ui.painter().rect_filled(
                    icon_rect,
                    R8,
                    if server.enabled {
                        theme.primary_soft
                    } else {
                        theme.secondary
                    },
                );
                ui.painter()
                    .rect_stroke(icon_rect, R8, stroke, StrokeKind::Inside);
                ComponentIcons::paint(
                    ui,
                    icon_rect.center(),
                    UiIcon::NetworkWeb,
                    if server.enabled {
                        theme.accent_green
                    } else {
                        theme.text_muted
                    },
                    SECTION_ICON,
                );
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&server.name)
                                .size(FM)
                                .color(theme.text)
                                .strong(),
                        );
                        Frame::new()
                            .fill(theme.bg.gamma_multiply(0.75))
                            .stroke(Stroke::new(SW, theme.border))
                            .corner_radius(R4)
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(server.protocol.label())
                                        .size(F8)
                                        .color(theme.text_muted)
                                        .monospace(),
                                );
                            });
                    });
                    ui.label(
                        RichText::new(server.address())
                            .size(F10)
                            .color(theme.text_muted)
                            .monospace(),
                    );
                    if let Some(callsign) = server
                        .tak_callsign
                        .as_deref()
                        .filter(|callsign| !callsign.trim().is_empty())
                    {
                        ui.label(
                            RichText::new(format!("TAK callsign: {callsign}"))
                                .size(F9)
                                .color(theme.text_muted),
                        );
                    }
                    show_tak_server_details(ui, theme, server, status, runtime);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (_, toggle_rect) = ui.allocate_space(vec2(38.0, 22.0));
                    if ComponentButtons::toggle(
                        ui,
                        toggle_rect,
                        theme,
                        server.enabled,
                        Id::unique(("tak_server_enabled", &server.id)),
                        true,
                    ) {
                        action = TakServerCardAction::ToggleEnabled;
                    }
                });
            });
            ui.add_space(S10);
            ui.separator();
            ui.add_space(S6);
            server_toggle_row(
                ui,
                theme,
                "Send to server",
                server.send_to_tak,
                Id::unique(("tak_server_send", &server.id)),
                &mut action,
                TakServerCardAction::ToggleSend,
            );
            ui.add_space(S6);
            server_toggle_row(
                ui,
                theme,
                "Send location",
                server.send_location_to_tak,
                Id::unique(("tak_server_location", &server.id)),
                &mut action,
                TakServerCardAction::ToggleLocation,
            );
            ui.add_space(S6);
            server_toggle_row(
                ui,
                theme,
                "Receive from server",
                server.receive_from_tak,
                Id::unique(("tak_server_receive", &server.id)),
                &mut action,
                TakServerCardAction::ToggleReceive,
            );
            ui.add_space(S8);
            ui.horizontal(|ui| {
                if ComponentButtons::action_button(
                    ui,
                    ActionButtonSpec {
                        theme,
                        label: "Edit",
                        id: Id::unique(("tak_server_edit", &server.id)),
                        variant: ButtonVariant::Secondary,
                        content: ButtonContent::IconLeading(UiIcon::Pencil),
                        size: ButtonSize::Compact,
                        enabled: true,
                    },
                ) {
                    action = TakServerCardAction::Edit;
                }
                if ComponentButtons::action_button(
                    ui,
                    ActionButtonSpec {
                        theme,
                        label: "Remove",
                        id: Id::unique(("tak_server_remove", &server.id)),
                        variant: ButtonVariant::Danger,
                        content: ButtonContent::IconLeading(UiIcon::Trash),
                        size: ButtonSize::Compact,
                        enabled: true,
                    },
                ) {
                    action = TakServerCardAction::Remove;
                }
            });
        });
    action
}

pub(super) fn show_tak_server_details(
    ui: &mut Ui,
    theme: UiTheme,
    server: &TakServer,
    status: Option<&TakServerStatus>,
    runtime: &UiRuntime,
) {
    let Some(status) = status else {
        if server.enabled {
            ui.label(
                RichText::new("Connection: starting…")
                    .size(F9)
                    .color(theme.text_muted),
            );
        } else {
            ui.label(
                RichText::new("Connection: disabled")
                    .size(F9)
                    .color(theme.text_muted),
            );
        }
        return;
    };
    let (connection_label, connection_color) = match status.connection {
        TakServerConnectionState::Disabled => ("Disabled", theme.text_muted),
        TakServerConnectionState::Connecting => ("Connecting", theme.text_muted),
        TakServerConnectionState::Connected => ("Connected", theme.accent_green),
        TakServerConnectionState::Reconnecting => ("Reconnecting", theme.danger),
    };
    ui.label(
        RichText::new(format!("Connection: {connection_label}"))
            .size(F9)
            .color(connection_color),
    );
    if let Some(error) = &status.last_error {
        ui.label(
            RichText::new(format!("Last connection error: {error}"))
                .size(F8)
                .color(theme.danger),
        );
    }
    if status.pending_outbound > 0 || status.dropped_outbound > 0 {
        ui.label(
            RichText::new(format!(
                "CoT queue: {} pending · {} dropped",
                status.pending_outbound, status.dropped_outbound
            ))
            .size(F8)
            .color(if status.dropped_outbound > 0 {
                theme.danger
            } else {
                theme.text_muted
            }),
        );
    }
    if status.last_received_at.is_some() || status.last_sent_at.is_some() {
        let now = now_ts().seconds.max(0) as u64;
        let received = status
            .last_received_at
            .map(|timestamp| format!("RX {}s ago", now.saturating_sub(timestamp)))
            .unwrap_or_else(|| "RX never".to_owned());
        let sent = status
            .last_sent_at
            .map(|timestamp| format!("TX {}s ago", now.saturating_sub(timestamp)))
            .unwrap_or_else(|| "TX never".to_owned());
        ui.label(
            RichText::new(format!("CoT activity: {received} · {sent}"))
                .size(F8)
                .color(theme.text_muted),
        );
    }

    if status.missions_checked {
        ui.collapsing(
            RichText::new(format!("Data Sync missions ({})", status.missions.len()))
                .size(F8)
                .color(theme.text_muted),
            |ui| {
                for mission in &status.missions {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&mission.name).size(F8));
                        if ui.small_button("Sync CoT").clicked() {
                            let _ = runtime.sync_tak_mission(&server.id, mission.name.clone());
                        }
                        if ui.small_button("Files").clicked() {
                            let _ =
                                runtime.list_tak_mission_files(&server.id, mission.name.clone());
                        }
                    });
                    if let Some(description) =
                        mission.description.as_deref().filter(|v| !v.is_empty())
                    {
                        ui.label(RichText::new(description).size(F8).color(theme.text_muted));
                    }
                    if let Some(contents) = status.mission_contents.get(&mission.name) {
                        if contents.is_empty() {
                            ui.label(
                                RichText::new("No mission files")
                                    .size(F8)
                                    .color(theme.text_muted),
                            );
                        }
                        for content in contents {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&content.name).size(F8));
                                if let Some(size) = content.size {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} KB",
                                            size.saturating_add(1023) / 1024
                                        ))
                                        .size(F8)
                                        .color(theme.text_muted),
                                    );
                                }
                                if ui.small_button("Download").clicked() {
                                    let _ = runtime.download_tak_mission_file(
                                        &server.id,
                                        mission.name.clone(),
                                        content.clone(),
                                    );
                                }
                            });
                        }
                    }
                }
            },
        );
    } else {
        ui.label(
            RichText::new("Data Sync missions: loading…")
                .size(F9)
                .color(theme.text_muted),
        );
    }
    if let Some(error) = &status.missions_error {
        ui.label(
            RichText::new(format!("Mission sync failed: {error}"))
                .size(F8)
                .color(theme.danger),
        );
    }
    if let Some(directory) = &status.package_directory {
        ui.label(
            RichText::new(format!("Mission files saved under: {directory}"))
                .size(F8)
                .color(theme.text_muted),
        );
    }
}

pub(super) fn server_toggle_row(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    checked: bool,
    id: Id,
    action: &mut TakServerCardAction,
    clicked_action: TakServerCardAction,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(F11).color(theme.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (_, toggle_rect) = ui.allocate_space(vec2(38.0, 22.0));
            if ComponentButtons::toggle(ui, toggle_rect, theme, checked, id, true) {
                *action = clicked_action;
            }
        });
    });
}

pub(super) fn empty_servers_card(ui: &mut Ui, theme: UiTheme) {
    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R8)
        .inner_margin(Margin::symmetric(12, 24))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("No TAK servers configured yet")
                        .size(F11)
                        .color(theme.text_muted),
                );
            });
        });
}

pub(super) fn field_label(ui: &mut Ui, theme: UiTheme, label: &str) {
    ui.label(
        RichText::new(label)
            .size(F11)
            .color(theme.text_muted)
            .strong(),
    );
    ui.add_space(S4);
}

pub(super) fn full_width_button(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    id: Id,
    variant: ButtonVariant,
    content: ButtonContent,
    enabled: bool,
) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ButtonSize::Regular.height()));
    ComponentButtons::button(
        ui,
        ButtonSpec {
            rect,
            theme,
            label,
            id,
            variant,
            content,
            enabled,
        },
    )
}
