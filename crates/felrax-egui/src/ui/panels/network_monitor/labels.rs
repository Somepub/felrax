use super::format_timestamp_local_millis;
use super::{NetworkDirection, NetworkEvent, NetworkEventStatus, NetworkIngressSource, PAGE_SIZE};
use crate::ui::components::UiIcon;
use crate::ui::components::UiTheme;
use eframe::egui::Color32;

pub(super) fn direction_color(theme: UiTheme, direction: NetworkDirection) -> Color32 {
    match direction {
        NetworkDirection::Inbound => theme.accent_green,
        NetworkDirection::Outbound => theme.public_badge,
    }
}

pub(super) fn event_icon(event: &NetworkEvent) -> UiIcon {
    if matches!(event.status, NetworkEventStatus::Discarded { .. }) {
        return UiIcon::Alert;
    }
    match event.direction {
        NetworkDirection::Outbound => UiIcon::Upload,
        NetworkDirection::Inbound => match event.source {
            NetworkIngressSource::Stream => UiIcon::Download,
            NetworkIngressSource::History => UiIcon::Clock,
            NetworkIngressSource::Snapshot => UiIcon::Local,
            NetworkIngressSource::Archive => UiIcon::Clock,
            NetworkIngressSource::RouteHistory => UiIcon::Navigation,
            NetworkIngressSource::Cache => UiIcon::Local,
            NetworkIngressSource::Control => UiIcon::Settings,
        },
    }
}

pub(super) fn status_label(status: &NetworkEventStatus) -> String {
    match status {
        NetworkEventStatus::Received => "received".to_owned(),
        NetworkEventStatus::Delivered { transports } => format!("sent ×{transports}"),
        NetworkEventStatus::Queued => "queued".to_owned(),
        NetworkEventStatus::Acknowledged { ok } => {
            if *ok {
                "acknowledged".to_owned()
            } else {
                "acknowledgement failed".to_owned()
            }
        }
        NetworkEventStatus::Coalesced => "coalesced".to_owned(),
        NetworkEventStatus::Deferred { reason } => format!("deferred: {reason}"),
        NetworkEventStatus::Replayed => "replayed".to_owned(),
        NetworkEventStatus::Failed => "failed".to_owned(),
        NetworkEventStatus::Discarded { reason } => format!("discarded: {reason}"),
    }
}

pub(super) fn source_label(event: &NetworkEvent) -> &'static str {
    match event.direction {
        NetworkDirection::Outbound => "core",
        NetworkDirection::Inbound => match event.source {
            NetworkIngressSource::Stream => "stream",
            NetworkIngressSource::History => "history",
            NetworkIngressSource::Snapshot => "current state",
            NetworkIngressSource::Archive => "chat archive",
            NetworkIngressSource::RouteHistory => "route history",
            NetworkIngressSource::Cache => "cache",
            NetworkIngressSource::Control => "control",
        },
    }
}

pub(super) fn destination_label(event: &NetworkEvent) -> &'static str {
    match event.direction {
        NetworkDirection::Inbound => "core",
        NetworkDirection::Outbound => "transport",
    }
}

pub(super) fn format_event_time(timestamp_ms: u64) -> String {
    format_timestamp_local_millis(timestamp_ms)
}

pub(super) fn format_bytes(bytes: u64) -> String {
    if bytes < 1_024 {
        format!("{bytes} B")
    } else if bytes < 1_048_576 {
        format!("{:.1} KiB", bytes as f64 / 1_024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / 1_048_576.0)
    }
}

pub(super) fn format_exact_size(bytes: usize) -> String {
    format!("{} ({} B)", format_bytes(bytes as u64), bytes)
}

pub(super) fn page_range(total: usize, page: usize) -> (usize, usize, usize) {
    let latest_start = total.saturating_sub(PAGE_SIZE);
    let max_page = latest_start.div_ceil(PAGE_SIZE);
    let page = page.min(max_page);
    let start = latest_start.saturating_sub(page.saturating_mul(PAGE_SIZE));
    (start, (start + PAGE_SIZE).min(total), max_page)
}
