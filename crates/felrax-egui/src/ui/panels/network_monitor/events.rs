use super::labels::{
    destination_label, direction_color, event_icon, format_event_time, format_exact_size,
    source_label, status_label,
};
use super::summary::{event_group_label, group_label};
use super::{
    DirectionFilter, EVENT_ROW_HEIGHT, EventKind, GroupId, KindFilter, NetworkDirection,
    NetworkEvent, NetworkEventStatus, NetworkIngressSource, SourceFilter, display_group_id,
    ellipsize,
};
use crate::ui::components::tokens::{
    BTN_ICON, F8, F9, F11, FMONO, FMS, R4, R6, R8, R10, S6, S8, S12, S16, SECTION_ICON, SW,
};
use crate::ui::components::{
    ActionButtonSpec, ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentIcons,
    UiIcon, UiTheme,
};
use eframe::egui::{
    Align2, Color32, FontId, Frame, Label, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use std::collections::BTreeMap;

pub(super) struct PageNavigation {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) total: usize,
    pub(super) page: usize,
    pub(super) max_page: usize,
}

pub(super) fn filter_button(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    selected: bool,
    select: impl FnOnce(),
) {
    if ComponentButtons::action_button(
        ui,
        ActionButtonSpec {
            theme,
            label,
            id: ui.scope_id().with(("network_direction", label)),
            variant: if selected {
                ButtonVariant::Selected
            } else {
                ButtonVariant::Ghost
            },
            content: ButtonContent::Text,
            size: ButtonSize::Tiny,
            enabled: true,
        },
    ) {
        select();
    }
}

pub(super) fn kind_button(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    selected: bool,
    select: impl FnOnce(),
) {
    let clicked = ComponentButtons::action_button(
        ui,
        ActionButtonSpec {
            theme,
            label,
            id: ui.scope_id().with(("network_kind", label)),
            variant: if selected {
                ButtonVariant::Selected
            } else {
                ButtonVariant::Ghost
            },
            content: ButtonContent::Text,
            size: ButtonSize::Tiny,
            enabled: true,
        },
    );
    if clicked {
        select();
    }
}

pub(super) fn source_button(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    selected: bool,
    select: impl FnOnce(),
) {
    if ComponentButtons::action_button(
        ui,
        ActionButtonSpec {
            theme,
            label,
            id: ui.scope_id().with(("network_source", label)),
            variant: if selected {
                ButtonVariant::Selected
            } else {
                ButtonVariant::Ghost
            },
            content: ButtonContent::Text,
            size: ButtonSize::Tiny,
            enabled: true,
        },
    ) {
        select();
    }
}

pub(super) fn tiny_text_button(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    variant: ButtonVariant,
) -> bool {
    ComponentButtons::action_button(
        ui,
        ActionButtonSpec {
            theme,
            label,
            id: ui.scope_id().with(("network_page", label)),
            variant,
            content: ButtonContent::Text,
            size: ButtonSize::Tiny,
            enabled: true,
        },
    )
}

pub(super) fn tiny_icon_button(ui: &mut Ui, theme: UiTheme, icon: UiIcon, label: &str) -> bool {
    ComponentButtons::action_button(
        ui,
        ActionButtonSpec {
            theme,
            label,
            id: ui.scope_id().with(("network_scroll", label)),
            variant: ButtonVariant::Secondary,
            content: ButtonContent::IconOnly(icon),
            size: ButtonSize::Tiny,
            enabled: true,
        },
    )
}

pub(super) fn show_event_row(
    ui: &mut Ui,
    theme: UiTheme,
    event: &NetworkEvent,
    groups: &BTreeMap<GroupId, String>,
    selected: bool,
) -> bool {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), EVENT_ROW_HEIGHT), Sense::click());
    let response = ui.interact(
        rect,
        ui.scope_id().with(("network_event", event.sequence)),
        Sense::click(),
    );
    paint_card(ui, rect, theme, false, selected);
    let direction_color = if matches!(event.status, NetworkEventStatus::Discarded { .. }) {
        theme.danger
    } else {
        direction_color(theme, event.direction)
    };
    paint_icon_box(ui, rect, event_icon(event), direction_color);

    let text_left = rect.left() + 48.0;
    let text_right = rect.right() - 28.0;
    let clip = Rect::from_min_max(pos2(text_left, rect.top()), pos2(text_right, rect.bottom()));
    let painter = ui.painter().with_clip_rect(clip);
    let type_chars = ((clip.width() - 88.0) / 7.0).floor().max(8.0) as usize;
    painter.text(
        pos2(text_left, rect.top() + 20.0),
        Align2::LEFT_CENTER,
        format_event_time(event.observed_at_ms),
        FontId::monospace(FMONO),
        theme.text_muted,
    );
    painter.text(
        pos2(text_left + 86.0, rect.top() + 20.0),
        Align2::LEFT_CENTER,
        ellipsize(&event.message_type, type_chars),
        FontId::monospace(FMS),
        direction_color,
    );

    let kind = event_kind(event);
    let kind_label = event_kind_label(kind);
    let group = event_group_label(event, groups);
    let badge_width = kind_label.len() as f32 * 6.0 + S12;
    let badge = Rect::from_min_size(pos2(text_left, rect.top() + 34.0), vec2(badge_width, 18.0));
    painter.rect_filled(badge, R4, kind_color(theme, kind).gamma_multiply(0.18));
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        kind_label,
        FontId::monospace(F8),
        kind_color(theme, kind),
    );
    let mut meta_left = badge.right() + S6;
    if event.self_sent {
        let self_badge = Rect::from_min_size(pos2(meta_left, rect.top() + 34.0), vec2(34.0, 18.0));
        painter.rect_filled(self_badge, R4, theme.secondary);
        painter.text(
            self_badge.center(),
            Align2::CENTER_CENTER,
            "SELF",
            FontId::monospace(F8),
            theme.text,
        );
        meta_left = self_badge.right() + S6;
    }
    let meta = format!(
        "{} to {} · env {} · {}{}",
        source_label(event),
        destination_label(event),
        format_exact_size(event.envelope_bytes),
        group,
        match &event.status {
            NetworkEventStatus::Discarded { reason } => format!(" · discarded: {reason}"),
            _ => String::new(),
        }
    );
    painter.text(
        pos2(meta_left, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        ellipsize(
            &meta,
            ((clip.right() - meta_left) / 6.5).floor().max(8.0) as usize,
        ),
        FontId::monospace(FMONO),
        theme.text_muted,
    );
    ComponentIcons::paint(
        ui,
        pos2(rect.right() - S16, rect.center().y),
        if selected {
            UiIcon::CaretDown
        } else {
            UiIcon::CaretRight
        },
        theme.text_muted,
        BTN_ICON,
    );
    response.clicked()
}

pub(super) fn show_event_detail(
    ui: &mut Ui,
    theme: UiTheme,
    event: &NetworkEvent,
    groups: &BTreeMap<GroupId, String>,
) {
    Frame::new()
        .fill(Color32::from_rgb(9, 17, 24))
        .stroke(Stroke::new(SW, theme.border_soft))
        .corner_radius(R8)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(detail_title(event))
                            .monospace()
                            .size(F11)
                            .strong()
                            .color(theme.text),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{} payload · {} envelope",
                            format_exact_size(event.payload_bytes),
                            format_exact_size(event.envelope_bytes)
                        ))
                        .monospace()
                        .size(F9)
                        .color(theme.text_muted),
                    );
                });
            });
            ui.add_space(S8);
            ui.label(
                RichText::new(event_metadata_text(event, groups))
                    .monospace()
                    .size(FMONO)
                    .color(theme.text_muted),
            );
            ui.add_space(S8);
            Frame::new()
                .fill(Color32::from_rgb(5, 14, 21))
                .corner_radius(R6)
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.add(
                        Label::new(
                            RichText::new(&event.protobuf_detail)
                                .monospace()
                                .size(FMONO)
                                .color(theme.section),
                        )
                        .selectable(true)
                        .wrap(),
                    );
                });
        });
}

pub(super) fn paint_card(ui: &Ui, rect: Rect, theme: UiTheme, hovered: bool, selected: bool) {
    ui.painter().rect_filled(
        rect,
        R10,
        if hovered || selected {
            theme.card_hover
        } else {
            theme.card
        },
    );
    ui.painter().rect_stroke(
        rect,
        R10,
        Stroke::new(
            SW,
            if selected {
                theme.border_active
            } else {
                theme.border_soft
            },
        ),
        StrokeKind::Inside,
    );
}

pub(super) fn paint_icon_box(ui: &mut Ui, rect: Rect, icon: UiIcon, color: Color32) {
    let icon_rect =
        Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), vec2(34.0, 34.0));
    ui.painter()
        .rect_filled(icon_rect, R8, color.gamma_multiply(0.18));
    ui.painter().rect_stroke(
        icon_rect,
        R8,
        Stroke::new(SW, color.gamma_multiply(0.35)),
        StrokeKind::Inside,
    );
    ComponentIcons::paint(ui, icon_rect.center(), icon, color, SECTION_ICON);
}

pub(super) fn event_visible(
    event: &NetworkEvent,
    direction: DirectionFilter,
    kind: KindFilter,
    source: SourceFilter,
    query: &str,
    groups: &BTreeMap<GroupId, String>,
) -> bool {
    if event.message_type == "control/replay-status" {
        return false;
    }
    let direction_matches = match direction {
        DirectionFilter::All => true,
        DirectionFilter::Rx => event.direction == NetworkDirection::Inbound,
        DirectionFilter::Tx => event.direction == NetworkDirection::Outbound,
    };
    let kind_matches = match kind {
        KindFilter::All => true,
        KindFilter::Map => event_kind(event) == EventKind::Map,
        KindFilter::Pli => event_kind(event) == EventKind::Pli,
        KindFilter::Chat => event_kind(event) == EventKind::Chat,
        KindFilter::Media => event_kind(event) == EventKind::Media,
        KindFilter::Group => event_kind(event) == EventKind::Group,
        KindFilter::Discovery => event_kind(event) == EventKind::Discovery,
        KindFilter::Direct => event_kind(event) == EventKind::Direct,
        KindFilter::Control => event_kind(event) == EventKind::Control,
    };
    let source_matches = match source {
        SourceFilter::All => true,
        SourceFilter::Stream => {
            event.direction == NetworkDirection::Inbound
                && event.source == NetworkIngressSource::Stream
        }
        SourceFilter::History => {
            event.direction == NetworkDirection::Inbound
                && event.source == NetworkIngressSource::History
        }
        SourceFilter::Cache => {
            event.direction == NetworkDirection::Inbound
                && event.source == NetworkIngressSource::Cache
        }
        SourceFilter::Control => {
            event.direction == NetworkDirection::Inbound
                && event.source == NetworkIngressSource::Control
        }
    };
    if !direction_matches || !kind_matches || !source_matches {
        return false;
    }
    let query = query.trim().to_ascii_lowercase();
    query.is_empty()
        || format!(
            "{} {} {} {} {}",
            event.message_type,
            event.message_id,
            event_group_label(event, groups),
            source_label(event),
            status_label(&event.status)
        )
        .to_ascii_lowercase()
        .contains(&query)
}

pub(super) fn event_kind(event: &NetworkEvent) -> EventKind {
    let message_type = event.message_type.as_str();
    if message_type.starts_with("app/pli/") || message_type == "cache/map-object/pli" {
        EventKind::Pli
    } else if message_type.starts_with("cache/map-object/") {
        EventKind::Map
    } else if message_type.starts_with("app/chat/") {
        EventKind::Chat
    } else if message_type.starts_with("app/picture/")
        || message_type.starts_with("app/stream/")
        || message_type.starts_with("app/camera/")
    {
        EventKind::Media
    } else if message_type.starts_with("app/group/") {
        EventKind::Group
    } else if message_type.starts_with("app/") {
        EventKind::Map
    } else if message_type.starts_with("discovery/") {
        EventKind::Discovery
    } else if message_type.starts_with("static/") || message_type.starts_with("transport/") {
        EventKind::Direct
    } else {
        EventKind::Control
    }
}

pub(super) fn detail_title(event: &NetworkEvent) -> &'static str {
    match event.message_type.as_str() {
        "app/pli/update" => "PLI update",
        "app/chat/send" => "Chat message",
        "app/picture/send" => "Picture",
        "app/feature/move" => "Feature move",
        "discovery/invite" => "Group invite",
        "discovery/roster-sync" => "Group roster sync",
        "discovery/presence" => "Group presence",
        "discovery/announcement" => "Device announcement",
        "discovery/invite-decision" => "Invite decision",
        "control/replay-status" => "Replay status",
        "control/ack" => "Acknowledgement",
        _ if event.message_type.starts_with("app/") => "Application",
        _ if event.message_type.starts_with("discovery/") => "Discovery",
        _ => "Envelope",
    }
}

pub(super) fn event_kind_label(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Map => "MAP",
        EventKind::Pli => "PLI",
        EventKind::Chat => "CHAT",
        EventKind::Media => "MEDIA",
        EventKind::Group => "GROUP",
        EventKind::Discovery => "DISC",
        EventKind::Direct => "DIRECT",
        EventKind::Control => "CTRL",
        EventKind::History => "HISTORY",
    }
}

pub(super) fn kind_color(theme: UiTheme, kind: EventKind) -> Color32 {
    match kind {
        EventKind::Map => theme.accent_green,
        EventKind::Pli => theme.primary,
        EventKind::Chat => theme.public_badge,
        EventKind::Media => theme.section,
        EventKind::Group => theme.toggle_tx_text,
        EventKind::Discovery => Color32::from_rgb(34, 211, 238),
        EventKind::Direct => theme.accent_green,
        EventKind::Control => theme.danger,
        EventKind::History => theme.section,
    }
}

pub(super) fn is_history_rx(event: &NetworkEvent) -> bool {
    event.source == NetworkIngressSource::History && event.direction == NetworkDirection::Inbound
}

pub(super) fn is_cache_restore_parent(event: &NetworkEvent) -> bool {
    event.source == NetworkIngressSource::Cache
        && event.direction == NetworkDirection::Inbound
        && event.message_type == "cache/map-objects"
}

pub(super) fn is_cache_restore_event(event: &NetworkEvent) -> bool {
    event.source == NetworkIngressSource::Cache && event.direction == NetworkDirection::Inbound
}

pub(super) fn cache_restore_duration(event: &NetworkEvent) -> Option<u64> {
    event.protobuf_detail.lines().find_map(|line| {
        line.strip_prefix("Duration: ")?
            .strip_suffix(" ms")?
            .parse()
            .ok()
    })
}

pub(super) fn event_metadata_text(
    event: &NetworkEvent,
    groups: &BTreeMap<GroupId, String>,
) -> String {
    let direction = match event.direction {
        NetworkDirection::Inbound => "inbound",
        NetworkDirection::Outbound => "outbound",
    };
    let group = if event.group_ids.is_empty() {
        "GLOBAL".to_owned()
    } else {
        event
            .group_ids
            .iter()
            .map(|group_id| {
                format!(
                    "{} ({})",
                    group_label(Some(*group_id), groups),
                    display_group_id(*group_id)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "Observed: {}\nDirection: {} · Source: {} · Status: {}\nGroup: {}\nSelf: {}",
        format_event_time(event.observed_at_ms),
        direction,
        source_label(event),
        status_label(&event.status),
        group,
        event.self_sent,
    )
}
