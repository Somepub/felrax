use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentIcons,
        ComponentPanelControls, PanelShell, UiIcon, UiTheme, tokens::*,
    },
    state::UiStateHandle,
};
use eframe::egui::{
    Align2, Color32, FontId, Label, Rect, RichText, ScrollArea, Sense, Stroke, Ui, pos2, vec2,
};
use felrax_core::{
    group::{GroupId, display_group_id},
    network::mls_worker::MlsWorkerHandle,
    network::monitor::{
        NetworkDirection, NetworkEvent, NetworkEventStatus, NetworkIngressSource, NetworkMonitor,
        NetworkMonitorSnapshot, NetworkTotals,
    },
    profile::ProfileStoreHandle,
    text::ellipsize,
};
use parking_lot::Mutex;
use std::{collections::BTreeMap, sync::Arc};
use web_time::Duration;

const EVENT_ROW_HEIGHT: f32 = 66.0;

pub struct NetworkMonitorPanel {
    menu_state: UiStateHandle,
    monitor: NetworkMonitor,
    profile_store: ProfileStoreHandle,
    mls_worker: MlsWorkerHandle,
    selected_event: Mutex<Option<u64>>,
    frame_snapshot: Mutex<Option<(u64, NetworkMonitorSnapshot)>>,
}

impl NetworkMonitorPanel {
    pub fn new(
        menu_state: UiStateHandle,
        monitor: NetworkMonitor,
        profile_store: ProfileStoreHandle,
        mls_worker: MlsWorkerHandle,
    ) -> Self {
        Self {
            menu_state,
            monitor,
            profile_store,
            mls_worker,
            selected_event: Mutex::new(None),
            frame_snapshot: Mutex::new(None),
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        if !self.menu_state.read().show_network_monitor {
            return;
        }

        ui.ctx().request_repaint_after(Duration::from_millis(250));
        let frame = ui.ctx().cumulative_frame_nr();
        let snapshot = {
            let mut cached = self.frame_snapshot.lock();
            if cached
                .as_ref()
                .is_none_or(|(cached_frame, _)| *cached_frame != frame)
            {
                *cached = Some((frame, self.monitor.snapshot()));
            }
            cached
                .as_ref()
                .expect("frame snapshot initialized")
                .1
                .clone()
        };
        let groups = group_names(&self.profile_store);
        let retained = snapshot.events.len();
        let worker = self.mls_worker.snapshot();
        let events = if snapshot.totals.omitted_events == 0 {
            format!("{retained} live events")
        } else {
            format!(
                "{retained} recent · {} older",
                snapshot.totals.omitted_events
            )
        };
        let subtitle = format!(
            "{events} · MLS q{} · {}ms · {} done · {} err · {} merged",
            worker.queued, worker.last_work_ms, worker.processed, worker.failed, worker.coalesced
        );

        let response = PanelShell::new("network_monitor_panel")
            .title("Network monitor")
            .subtitle(subtitle)
            .icon(UiIcon::Pulse)
            .header_actions_width(44.0)
            .body_scroll(false)
            .show_with_header_actions_and_footer(
                ui,
                |ui, theme| {
                    if ComponentPanelControls::button(
                        ui,
                        theme,
                        "network_monitor_clear",
                        UiIcon::Trash,
                        false,
                        "Clear network monitor",
                    ) {
                        self.monitor.clear();
                        *self.selected_event.lock() = None;
                    }
                },
                |ui, theme| show_events(ui, theme, &snapshot.events, &groups, &self.selected_event),
                |ui, theme| show_totals(ui, theme, snapshot.totals),
            );

        if response.close_clicked {
            self.menu_state.write().show_network_monitor = false;
        }
    }
}

fn show_events(
    ui: &mut Ui,
    theme: UiTheme,
    events: &[Arc<NetworkEvent>],
    groups: &BTreeMap<GroupId, String>,
    selected_event: &Mutex<Option<u64>>,
) {
    let selected = *selected_event.lock();
    if let Some(sequence) = selected {
        if let Some(event) = events.iter().find(|event| event.sequence == sequence) {
            show_event_detail(ui, theme, event, groups, selected_event);
            return;
        }
        *selected_event.lock() = None;
    }
    if events.is_empty() {
        let rect = ui.available_rect_before_wrap();
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Waiting for network activity…",
            FontId::proportional(FM),
            theme.text_muted,
        );
        return;
    }

    ScrollArea::vertical()
        .id_salt("network_monitor_events")
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show_rows(ui, EVENT_ROW_HEIGHT, events.len(), |ui, rows| {
            for index in rows {
                let event = &events[index];
                let clicked = ui
                    .push_id(event.sequence, |ui| {
                        show_event_row(ui, theme, event, groups)
                    })
                    .inner;
                if clicked {
                    *selected_event.lock() = Some(event.sequence);
                }
            }
        });
}

fn show_event_detail(
    ui: &mut Ui,
    theme: UiTheme,
    event: &NetworkEvent,
    groups: &BTreeMap<GroupId, String>,
    selected_event: &Mutex<Option<u64>>,
) {
    let detail_text = full_event_text(event, groups);
    ui.horizontal(|ui| {
        if ComponentButtons::action_button(
            ui,
            theme,
            "Events",
            ui.id().with("network_event_back"),
            ButtonVariant::Secondary,
            ButtonContent::IconLeading(UiIcon::ArrowLeft),
            ButtonSize::Compact,
            true,
        ) {
            *selected_event.lock() = None;
        }
        if ComponentButtons::action_button(
            ui,
            theme,
            "Copy",
            ui.id().with("network_event_copy"),
            ButtonVariant::Secondary,
            ButtonContent::IconLeading(UiIcon::Copy),
            ButtonSize::Compact,
            true,
        ) {
            ui.ctx().copy_text(detail_text.clone());
        }
    });
    ui.add_space(S8);
    ui.label(
        RichText::new(format!(
            "{} · {} · {}",
            event.message_type,
            group_label(event.group_id, groups),
            event.message_id
        ))
        .color(direction_color(theme, event.direction))
        .size(FM),
    );
    ui.label(
        RichText::new(event_metadata_text(event, groups))
            .monospace()
            .size(FMONO)
            .color(theme.text_muted),
    );
    ui.add_space(S8);
    ui.label(RichText::new("PROTOBUF").size(F10).color(theme.section));
    ui.add_space(S4);
    ScrollArea::vertical()
        .id_salt("network_event_detail")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add(
                Label::new(
                    RichText::new(&event.protobuf_detail)
                        .monospace()
                        .size(FMONO)
                        .color(theme.text_muted),
                )
                .selectable(true)
                .wrap(),
            );
        });
}

fn event_metadata_text(event: &NetworkEvent, groups: &BTreeMap<GroupId, String>) -> String {
    let direction = match event.direction {
        NetworkDirection::Inbound => "inbound",
        NetworkDirection::Outbound => "outbound",
    };
    let group = event.group_id.map_or_else(
        || "GLOBAL".to_owned(),
        |group_id| {
            format!(
                "{} ({})",
                group_label(Some(group_id), groups),
                display_group_id(group_id)
            )
        },
    );
    format!(
        "Observed: {} ({} ms)\nDirection: {}\nSource: {}\nStatus: {}\nGroup: {}\nPayload: {}\nEnvelope: {}\nSelf: {}",
        format_event_time(event.observed_at_ms),
        event.observed_at_ms,
        direction,
        source_label(event),
        status_label(event.status),
        group,
        format_bytes(event.payload_bytes as u64),
        format_bytes(event.envelope_bytes as u64),
        event.self_sent,
    )
}

fn full_event_text(event: &NetworkEvent, groups: &BTreeMap<GroupId, String>) -> String {
    format!(
        "{} · {} · {}\n{}\n\nPROTOBUF\n{}",
        event.message_type,
        group_label(event.group_id, groups),
        event.message_id,
        event_metadata_text(event, groups),
        event.protobuf_detail
    )
}

fn show_event_row(
    ui: &mut Ui,
    theme: UiTheme,
    event: &NetworkEvent,
    groups: &BTreeMap<GroupId, String>,
) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, EVENT_ROW_HEIGHT), Sense::click());
    let direction_color = direction_color(theme, event.direction);
    let fill = if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };
    ui.painter()
        .rect_filled(rect.shrink2(vec2(0.0, 3.0)), R8, fill);
    ui.painter().rect_stroke(
        rect.shrink2(vec2(0.0, 3.0)),
        R8,
        Stroke::new(SW, theme.border_soft),
        eframe::egui::StrokeKind::Inside,
    );

    let icon_center = pos2(rect.left() + 18.0, rect.center().y);
    ComponentIcons::paint(
        ui,
        icon_center,
        match event.direction {
            NetworkDirection::Inbound => UiIcon::Download,
            NetworkDirection::Outbound => UiIcon::Upload,
        },
        direction_color,
        SECTION_ICON,
    );

    let text_left = rect.left() + 36.0;
    let text_right = rect.right() - S8;
    let clip = Rect::from_min_max(pos2(text_left, rect.top()), pos2(text_right, rect.bottom()));
    let painter = ui.painter().with_clip_rect(clip);
    let time = format_event_time(event.observed_at_ms);
    let group = group_label(event.group_id, groups);
    let type_chars = ((clip.width() - 94.0) / 7.0).floor().max(8.0) as usize;
    let type_label = ellipsize(&event.message_type, type_chars);
    painter.text(
        pos2(text_left, rect.top() + 19.0),
        Align2::LEFT_CENTER,
        time,
        FontId::monospace(FMONO),
        theme.text_muted,
    );
    painter.text(
        pos2(text_left + 82.0, rect.top() + 19.0),
        Align2::LEFT_CENTER,
        type_label,
        FontId::proportional(FS),
        direction_color,
    );

    let detail = format!(
        "{} · {} · {} / {} · {}{}",
        source_label(event),
        status_label(event.status),
        format_bytes(event.payload_bytes as u64),
        format_bytes(event.envelope_bytes as u64),
        group,
        if event.self_sent { " · SELF" } else { "" }
    );
    let detail_chars = (clip.width() / 6.5).floor().max(10.0) as usize;
    painter.text(
        pos2(text_left, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        ellipsize(&detail, detail_chars),
        FontId::monospace(FMONO),
        status_color(theme, event.status),
    );

    response.clone().on_hover_text(format!(
        "{}\n{}\nMessage {}\nPayload {} · Envelope {}",
        event.message_type,
        group_label(event.group_id, groups),
        event.message_id,
        format_bytes(event.payload_bytes as u64),
        format_bytes(event.envelope_bytes as u64)
    ));
    response.clicked()
}

fn show_totals(ui: &mut Ui, theme: UiTheme, totals: NetworkTotals) {
    ui.columns(3, |columns| {
        total_column(
            &mut columns[0],
            theme,
            "ALL",
            totals.total_count(),
            totals.total_bytes(),
            theme.text,
        );
        total_column(
            &mut columns[1],
            theme,
            "RX",
            totals.inbound_count,
            totals.inbound_bytes,
            theme.public_badge,
        );
        total_column(
            &mut columns[2],
            theme,
            "TX",
            totals.outbound_count,
            totals.outbound_bytes,
            theme.accent_green,
        );
    });
}

fn total_column(ui: &mut Ui, theme: UiTheme, label: &str, count: u64, bytes: u64, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left(), rect.top()),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(F10),
        color,
    );
    ui.painter().text(
        pos2(rect.left(), rect.top() + 17.0),
        Align2::LEFT_TOP,
        format!("{count} · {}", format_bytes(bytes)),
        FontId::proportional(FS),
        theme.text_muted,
    );
}

fn group_names(profile_store: &ProfileStoreHandle) -> BTreeMap<GroupId, String> {
    profile_store
        .profile()
        .read()
        .groups
        .entries
        .values()
        .map(|group| (group.id, group.name.clone()))
        .collect()
}

fn group_label(group_id: Option<GroupId>, groups: &BTreeMap<GroupId, String>) -> String {
    let Some(group_id) = group_id else {
        return "GLOBAL".to_owned();
    };
    groups.get(&group_id).cloned().unwrap_or_else(|| {
        let id = display_group_id(group_id);
        format!("{}…{}", &id[..4], &id[id.len() - 4..])
    })
}

fn direction_color(theme: UiTheme, direction: NetworkDirection) -> Color32 {
    match direction {
        NetworkDirection::Inbound => theme.public_badge,
        NetworkDirection::Outbound => theme.accent_green,
    }
}

fn status_color(theme: UiTheme, status: NetworkEventStatus) -> Color32 {
    match status {
        NetworkEventStatus::Failed => theme.danger,
        NetworkEventStatus::Queued | NetworkEventStatus::Coalesced => theme.section,
        NetworkEventStatus::Received | NetworkEventStatus::Delivered { .. } => theme.text_muted,
    }
}

fn status_label(status: NetworkEventStatus) -> String {
    match status {
        NetworkEventStatus::Received => "received".to_owned(),
        NetworkEventStatus::Delivered { transports } => format!("sent ×{transports}"),
        NetworkEventStatus::Queued => "queued".to_owned(),
        NetworkEventStatus::Coalesced => "coalesced".to_owned(),
        NetworkEventStatus::Failed => "failed".to_owned(),
    }
}

fn source_label(event: &NetworkEvent) -> &'static str {
    match event.direction {
        NetworkDirection::Outbound => "app",
        NetworkDirection::Inbound => match event.source {
            NetworkIngressSource::Stream => "stream",
            NetworkIngressSource::History => "history",
            NetworkIngressSource::Cache => "cache",
            NetworkIngressSource::Control => "control",
        },
    }
}

fn format_event_time(timestamp_ms: u64) -> String {
    let millis = timestamp_ms % 1_000;
    let seconds = (timestamp_ms / 1_000) % 86_400;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        seconds / 3_600,
        (seconds % 3_600) / 60,
        seconds % 60,
        millis
    )
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1_024 {
        format!("{bytes} B")
    } else if bytes < 1_048_576 {
        format!("{:.1} KiB", bytes as f64 / 1_024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / 1_048_576.0)
    }
}
