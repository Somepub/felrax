use super::events::event_visible;
use super::labels::format_bytes;
use super::{
    DirectionFilter, GroupId, KindFilter, NetworkDirection, NetworkEvent, NetworkEventStatus,
    NetworkIngressSource, NetworkTotals, ProfileStoreHandle, SourceFilter, display_group_id,
    total_label_font, total_row_height, total_value_font,
};
use crate::ui::components::UiTheme;
use crate::ui::components::tokens::{F9, R8, SW};
use eframe::egui::{
    Align2, Color32, FontId, Frame, Margin, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use std::{collections::BTreeMap, sync::Arc};

pub(super) fn visible_totals(
    events: &[Arc<NetworkEvent>],
    direction: DirectionFilter,
    kind: KindFilter,
    source: SourceFilter,
    query: &str,
    groups: &BTreeMap<GroupId, String>,
) -> NetworkTotals {
    let mut totals = NetworkTotals::default();
    for event in events
        .iter()
        .filter(|event| event_visible(event, direction, kind, source, query, groups))
    {
        match event.direction {
            NetworkDirection::Inbound => {
                totals.inbound_count = totals.inbound_count.saturating_add(1);
                totals.inbound_bytes = totals
                    .inbound_bytes
                    .saturating_add(event.envelope_bytes as u64);
            }
            NetworkDirection::Outbound => {
                totals.outbound_count = totals.outbound_count.saturating_add(1);
                totals.outbound_bytes = totals
                    .outbound_bytes
                    .saturating_add(event.envelope_bytes as u64);
            }
        }
        if matches!(&event.status, NetworkEventStatus::Discarded { .. }) {
            totals.discarded_count = totals.discarded_count.saturating_add(1);
            totals.discarded_bytes = totals
                .discarded_bytes
                .saturating_add(event.envelope_bytes as u64);
        }
    }
    totals
}

pub(super) fn show_load_summary(ui: &mut Ui, theme: UiTheme, events: &[Arc<NetworkEvent>]) {
    let mut cache = 0_u64;
    let mut history = 0_u64;
    let mut stream = 0_u64;
    let mut discarded = 0_u64;
    for event in events {
        if event.direction != NetworkDirection::Inbound {
            continue;
        }
        match event.source {
            NetworkIngressSource::Cache => cache = cache.saturating_add(1),
            NetworkIngressSource::History
            | NetworkIngressSource::Snapshot
            | NetworkIngressSource::Archive => history = history.saturating_add(1),
            NetworkIngressSource::RouteHistory => {}
            NetworkIngressSource::Stream => stream = stream.saturating_add(1),
            NetworkIngressSource::Control => {}
        }
        if matches!(event.status, NetworkEventStatus::Discarded { .. }) {
            discarded = discarded.saturating_add(1);
        }
    }
    let replay = replay_progress(events);
    let replay_text = replay.map_or_else(String::new, |(active, scanned, _total, server_total)| {
        let server_text = if server_total > 0 {
            format!(" · server total {server_total}")
        } else {
            Default::default()
        };
        if active {
            format!(" · replay scanning {scanned}{server_text}")
        } else {
            format!(" · replay complete {scanned} scanned{server_text}")
        }
    });
    let text = format!(
        "Loaded · cache {cache} · history {history} · live {stream} · discarded {discarded}{replay_text}"
    );
    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(SW, theme.border_soft))
        .corner_radius(R8)
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .monospace()
                    .size(F9)
                    .color(theme.text_muted),
            );
        });
}

pub(super) fn replay_progress(events: &[Arc<NetworkEvent>]) -> Option<(bool, u64, u64, u64)> {
    let event = events
        .iter()
        .rev()
        .find(|event| event.message_type == "control/replay-status")?;
    let active = parse_replay_field(&event.protobuf_detail, "active")? == "true";
    let scanned = parse_replay_field(&event.protobuf_detail, "scanned")?
        .parse()
        .ok()?;
    let total = parse_replay_field(&event.protobuf_detail, "total")?
        .parse()
        .ok()?;
    let server_total = parse_replay_field(&event.protobuf_detail, "Server total")
        .and_then(|value| value.parse().ok())
        .unwrap_or_default();
    Some((active, scanned, total, server_total))
}

pub(super) fn parse_replay_field<'a>(detail: &'a str, field: &str) -> Option<&'a str> {
    let marker = format!("{field}: ");
    let value = detail.split_once(marker.as_str())?.1;
    Some(value.split([',', '\n', '}']).next()?.trim())
}

pub(super) fn show_totals(ui: &mut Ui, theme: UiTheme, totals: NetworkTotals) {
    ui.columns(4, |columns| {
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
            theme.accent_green,
        );
        total_column(
            &mut columns[2],
            theme,
            "TX",
            totals.outbound_count,
            totals.outbound_bytes,
            theme.public_badge,
        );
        total_column(
            &mut columns[3],
            theme,
            "DROP",
            totals.discarded_count,
            totals.discarded_bytes,
            theme.danger,
        );
    });
}

pub(super) fn total_column(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    count: u64,
    bytes: u64,
    color: Color32,
) {
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), total_row_height()),
        Sense::hover(),
    );
    ui.painter().text(
        pos2(rect.left(), rect.top()),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(total_label_font()),
        color,
    );
    ui.painter().text(
        pos2(rect.left(), rect.bottom()),
        Align2::LEFT_BOTTOM,
        format!("{count} · {}", format_bytes(bytes)),
        FontId::proportional(total_value_font()),
        theme.text_muted,
    );
}

pub(super) fn group_names(profile_store: &ProfileStoreHandle) -> BTreeMap<GroupId, String> {
    profile_store
        .profile()
        .read()
        .groups
        .entries
        .values()
        .map(|group| (group.id, group.name.clone()))
        .collect()
}

pub(super) fn event_group_label(
    event: &NetworkEvent,
    groups: &BTreeMap<GroupId, String>,
) -> String {
    let first = event.group_ids.first().copied().or(event.group_id);
    let label = group_label(first, groups);
    if event.group_ids.len() > 1 {
        format!("{label} +{} more", event.group_ids.len() - 1)
    } else {
        label
    }
}

pub(super) fn group_label(group_id: Option<GroupId>, groups: &BTreeMap<GroupId, String>) -> String {
    let Some(group_id) = group_id else {
        return "GLOBAL".to_owned();
    };
    groups.get(&group_id).cloned().unwrap_or_else(|| {
        let id = display_group_id(group_id);
        format!("{}…{}", &id[..4], &id[id.len() - 4..])
    })
}
