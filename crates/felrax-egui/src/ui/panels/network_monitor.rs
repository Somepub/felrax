use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentIcons,
        ComponentInputs, ComponentPanelControls, PanelShell, TextInputSpec, UiIcon, UiTheme,
        tokens::*,
    },
    state::UiStateHandle,
};
use eframe::egui::{
    Align, Align2, Color32, FontId, Frame, Label, Layout, Margin, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use felrax_core::{
    group::{GroupId, display_group_id},
    network::{
        mls_worker::MlsWorkerHandle,
        monitor::{
            NetworkDirection, NetworkEvent, NetworkEventStatus, NetworkIngressSource,
            NetworkMonitor, NetworkMonitorSnapshot, NetworkTotals,
        },
    },
    profile::ProfileStoreHandle,
    text::ellipsize,
};
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use web_time::Duration;

const EVENT_ROW_HEIGHT: f32 = 64.0;
const HISTORY_BURST_WINDOW_MS: u64 = 2_000;
const HISTORY_BURST_MIN_EVENTS: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DirectionFilter {
    #[default]
    All,
    Rx,
    Tx,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum KindFilter {
    #[default]
    All,
    App,
    Stream,
    Cache,
    History,
    Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EventKind {
    App,
    Stream,
    Cache,
    History,
    Control,
}

pub struct NetworkMonitorPanel {
    menu_state: UiStateHandle,
    monitor: NetworkMonitor,
    profile_store: ProfileStoreHandle,
    mls_worker: MlsWorkerHandle,
    selected_event: Mutex<Option<u64>>,
    query: Mutex<String>,
    direction_filter: Mutex<DirectionFilter>,
    kind_filter: Mutex<KindFilter>,
    paused: Mutex<bool>,
    paused_snapshot: Mutex<Option<NetworkMonitorSnapshot>>,
    open_bursts: Mutex<BTreeSet<u64>>,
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
            query: Mutex::new(String::new()),
            direction_filter: Mutex::new(DirectionFilter::All),
            kind_filter: Mutex::new(KindFilter::All),
            paused: Mutex::new(false),
            paused_snapshot: Mutex::new(None),
            open_bursts: Mutex::new(BTreeSet::new()),
            frame_snapshot: Mutex::new(None),
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        if !self.menu_state.read().show_network_monitor {
            return;
        }

        ui.ctx().request_repaint_after(Duration::from_millis(250));
        let live_snapshot = self.live_snapshot(ui);
        let paused = *self.paused.lock();
        let snapshot = if paused {
            self.paused_snapshot
                .lock()
                .clone()
                .unwrap_or_else(|| live_snapshot.clone())
        } else {
            live_snapshot
        };
        let groups = group_names(&self.profile_store);
        let worker = self.mls_worker.snapshot();
        let direction = *self.direction_filter.lock();
        let kind = *self.kind_filter.lock();
        let query = self.query.lock().clone();
        let filtered_totals = visible_totals(&snapshot.events, direction, kind, &query, &groups);
        let subtitle = format!(
            "{} · {} events · MLS q{} · {} ms · {} errors",
            if paused { "PAUSED" } else { "LIVE" },
            snapshot.events.len(),
            worker.queued,
            worker.last_work_ms,
            worker.failed
        );

        let response = PanelShell::new("network_monitor_panel")
            .title("Network monitor")
            .title_badge(if paused { "PAUSED" } else { "LIVE" })
            .subtitle(subtitle)
            .icon(UiIcon::Pulse)
            .header_actions_width(88.0)
            .body_scroll(false)
            .show_with_header_actions_and_footer(
                ui,
                |ui, theme| {
                    if ComponentPanelControls::button(
                        ui,
                        theme,
                        "network_monitor_pause",
                        if paused { UiIcon::Play } else { UiIcon::Pause },
                        paused,
                        if paused {
                            "Resume monitor"
                        } else {
                            "Pause monitor"
                        },
                    ) {
                        let mut state = self.paused.lock();
                        *state = !*state;
                        if *state {
                            *self.paused_snapshot.lock() = Some(snapshot.clone());
                        } else {
                            *self.paused_snapshot.lock() = None;
                        }
                    }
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
                        *self.paused_snapshot.lock() = None;
                        self.open_bursts.lock().clear();
                    }
                },
                |ui, theme| self.show_body(ui, theme, &snapshot.events, &groups),
                |ui, theme| show_totals(ui, theme, filtered_totals),
            );

        if response.close_clicked {
            self.menu_state.write().show_network_monitor = false;
        }
    }

    fn live_snapshot(&self, ui: &Ui) -> NetworkMonitorSnapshot {
        let frame = ui.ctx().cumulative_frame_nr();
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
    }

    fn show_body(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        events: &[Arc<NetworkEvent>],
        groups: &BTreeMap<GroupId, String>,
    ) {
        let mut query = self.query.lock();
        ComponentInputs::text_input(
            ui,
            theme,
            TextInputSpec::text("network_monitor.search", "Filter topic, device, group…")
                .max_chars(100),
            &mut query,
        );
        ui.add_space(S8);

        let mut direction = self.direction_filter.lock();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = S4;
            ui.label(
                UiIcon::Funnel
                    .rich_text()
                    .size(BTN_ICON)
                    .color(theme.text_muted),
            );
            filter_button(ui, theme, "ALL", *direction == DirectionFilter::All, || {
                *direction = DirectionFilter::All;
            });
            filter_button(ui, theme, "RX", *direction == DirectionFilter::Rx, || {
                *direction = DirectionFilter::Rx;
            });
            filter_button(ui, theme, "TX", *direction == DirectionFilter::Tx, || {
                *direction = DirectionFilter::Tx;
            });
        });
        drop(direction);

        let mut kind = self.kind_filter.lock();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(S4, S4);
            kind_button(ui, theme, "ALL", *kind == KindFilter::All, || {
                *kind = KindFilter::All;
            });
            kind_button(ui, theme, "APP", *kind == KindFilter::App, || {
                *kind = KindFilter::App;
            });
            kind_button(ui, theme, "STREAM", *kind == KindFilter::Stream, || {
                *kind = KindFilter::Stream
            });
            kind_button(ui, theme, "CACHE", *kind == KindFilter::Cache, || {
                *kind = KindFilter::Cache
            });
            kind_button(ui, theme, "HISTORY", *kind == KindFilter::History, || {
                *kind = KindFilter::History
            });
            kind_button(ui, theme, "CONTROL", *kind == KindFilter::Control, || {
                *kind = KindFilter::Control
            });
        });
        drop(kind);
        ui.add_space(S8);
        ui.separator();
        ui.add_space(S8);

        let direction = *self.direction_filter.lock();
        let kind = *self.kind_filter.lock();
        let filtered = events
            .iter()
            .rev()
            .filter(|event| event_visible(event, direction, kind, &query, groups))
            .cloned()
            .collect::<Vec<_>>();
        drop(query);

        if filtered.is_empty() {
            let rect = ui.available_rect_before_wrap();
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                if events.is_empty() {
                    "Waiting for network activity…"
                } else {
                    "No network events match these filters"
                },
                FontId::proportional(FM),
                theme.text_muted,
            );
            return;
        }

        ScrollArea::vertical()
            .id_salt("network_monitor_events")
            .auto_shrink([false, false])
            .show(ui, |ui| self.show_stream(ui, theme, &filtered, groups));
    }

    fn show_stream(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        events: &[Arc<NetworkEvent>],
        groups: &BTreeMap<GroupId, String>,
    ) {
        let mut index = 0;
        while index < events.len() {
            let first = &events[index];
            if is_history_rx(first) {
                let mut end = index + 1;
                while end < events.len()
                    && is_history_rx(&events[end])
                    && first
                        .observed_at_ms
                        .saturating_sub(events[end].observed_at_ms)
                        <= HISTORY_BURST_WINDOW_MS
                {
                    end += 1;
                }
                if end - index >= HISTORY_BURST_MIN_EVENTS {
                    self.show_history_burst(ui, theme, &events[index..end], groups);
                    index = end;
                    continue;
                }
            }
            self.show_event(ui, theme, first, groups);
            index += 1;
        }
    }

    fn show_history_burst(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        events: &[Arc<NetworkEvent>],
        groups: &BTreeMap<GroupId, String>,
    ) {
        let id = events[0].sequence;
        let open = self.open_bursts.lock().contains(&id);
        let bytes = events
            .iter()
            .map(|event| event.envelope_bytes as u64)
            .sum::<u64>();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        let response = ui.interact(rect, ui.id().with(("history_burst", id)), Sense::click());
        paint_card(ui, rect, theme, response.hovered(), open);
        paint_icon_box(
            ui,
            rect,
            UiIcon::Pulse,
            kind_color(theme, EventKind::History),
        );
        let text_left = rect.left() + 48.0;
        ui.painter().text(
            pos2(text_left, rect.top() + 20.0),
            Align2::LEFT_CENTER,
            "History burst",
            FontId::monospace(FMS),
            kind_color(theme, EventKind::History),
        );
        ui.painter().text(
            pos2(text_left, rect.top() + 40.0),
            Align2::LEFT_CENTER,
            format!(
                "{}–{} · {} RX · {}",
                format_event_time(events.last().expect("burst is non-empty").observed_at_ms),
                format_event_time(events[0].observed_at_ms),
                events.len(),
                format_bytes(bytes)
            ),
            FontId::monospace(FMONO),
            theme.text_muted,
        );
        ComponentIcons::paint(
            ui,
            pos2(rect.right() - S16, rect.center().y),
            if open {
                UiIcon::CaretDown
            } else {
                UiIcon::CaretRight
            },
            theme.text_muted,
            BTN_ICON,
        );
        if response.clicked() {
            let mut bursts = self.open_bursts.lock();
            if open {
                bursts.remove(&id);
            } else {
                bursts.insert(id);
            }
        }
        ui.add_space(S6);
        if open {
            Frame::new()
                .fill(theme.card.gamma_multiply(0.86))
                .stroke(Stroke::new(SW, theme.border_soft))
                .corner_radius(R8)
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    for event in events {
                        self.show_event(ui, theme, event, groups);
                    }
                });
            ui.add_space(S6);
        }
    }

    fn show_event(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        event: &NetworkEvent,
        groups: &BTreeMap<GroupId, String>,
    ) {
        let selected = *self.selected_event.lock() == Some(event.sequence);
        if show_event_row(ui, theme, event, groups, selected) {
            *self.selected_event.lock() = if selected { None } else { Some(event.sequence) };
        }
        if selected {
            show_event_detail(ui, theme, event, groups);
        }
        ui.add_space(S6);
    }
}

fn filter_button(ui: &mut Ui, theme: UiTheme, label: &str, selected: bool, select: impl FnOnce()) {
    if ComponentButtons::action_button(
        ui,
        theme,
        label,
        ui.id().with(("network_direction", label)),
        if selected {
            ButtonVariant::Selected
        } else {
            ButtonVariant::Ghost
        },
        ButtonContent::Text,
        ButtonSize::Compact,
        true,
    ) {
        select();
    }
}

fn kind_button(ui: &mut Ui, theme: UiTheme, label: &str, selected: bool, select: impl FnOnce()) {
    let clicked = ComponentButtons::action_button(
        ui,
        theme,
        label,
        ui.id().with(("network_kind", label)),
        if selected {
            ButtonVariant::Selected
        } else {
            ButtonVariant::Ghost
        },
        ButtonContent::Text,
        ButtonSize::Compact,
        true,
    );
    if clicked {
        select();
    }
}

fn show_event_row(
    ui: &mut Ui,
    theme: UiTheme,
    event: &NetworkEvent,
    groups: &BTreeMap<GroupId, String>,
    selected: bool,
) -> bool {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), EVENT_ROW_HEIGHT), Sense::hover());
    let response = ui.interact(
        rect,
        ui.id().with(("network_event", event.sequence)),
        Sense::click(),
    );
    paint_card(ui, rect, theme, response.hovered(), selected);
    let direction_color = direction_color(theme, event.direction);
    paint_icon_box(
        ui,
        rect,
        match event.direction {
            NetworkDirection::Inbound => UiIcon::Download,
            NetworkDirection::Outbound => UiIcon::Upload,
        },
        direction_color,
    );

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
    let group = group_label(event.group_id, groups);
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
        "{} → {} · {} · {}",
        source_label(event),
        if event.direction == NetworkDirection::Outbound {
            group.as_str()
        } else {
            "app"
        },
        format_bytes(event.envelope_bytes as u64),
        group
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

fn show_event_detail(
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
                            format_bytes(event.payload_bytes as u64),
                            format_bytes(event.envelope_bytes as u64)
                        ))
                        .monospace()
                        .size(F9)
                        .color(theme.text_muted),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ComponentButtons::action_button(
                        ui,
                        theme,
                        "Copy",
                        ui.id().with(("network_copy", event.sequence)),
                        ButtonVariant::Secondary,
                        ButtonContent::IconOnly(UiIcon::Copy),
                        ButtonSize::Compact,
                        true,
                    ) {
                        ui.ctx().copy_text(full_event_text(event, groups));
                    }
                    ui.label(
                        RichText::new("TREE")
                            .monospace()
                            .size(F9)
                            .strong()
                            .color(theme.primary),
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

fn paint_card(ui: &Ui, rect: Rect, theme: UiTheme, hovered: bool, selected: bool) {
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

fn paint_icon_box(ui: &mut Ui, rect: Rect, icon: UiIcon, color: Color32) {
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

fn visible_totals(
    events: &[Arc<NetworkEvent>],
    direction: DirectionFilter,
    kind: KindFilter,
    query: &str,
    groups: &BTreeMap<GroupId, String>,
) -> NetworkTotals {
    let mut totals = NetworkTotals::default();
    for event in events
        .iter()
        .filter(|event| event_visible(event, direction, kind, query, groups))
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
    }
    totals
}

fn event_visible(
    event: &NetworkEvent,
    direction: DirectionFilter,
    kind: KindFilter,
    query: &str,
    groups: &BTreeMap<GroupId, String>,
) -> bool {
    let direction_matches = match direction {
        DirectionFilter::All => true,
        DirectionFilter::Rx => event.direction == NetworkDirection::Inbound,
        DirectionFilter::Tx => event.direction == NetworkDirection::Outbound,
    };
    let kind_matches = match kind {
        KindFilter::All => true,
        KindFilter::App => event_kind(event) == EventKind::App,
        KindFilter::Stream => event_kind(event) == EventKind::Stream,
        KindFilter::Cache => event_kind(event) == EventKind::Cache,
        KindFilter::History => event_kind(event) == EventKind::History,
        KindFilter::Control => event_kind(event) == EventKind::Control,
    };
    if !direction_matches || !kind_matches {
        return false;
    }
    let query = query.trim().to_ascii_lowercase();
    query.is_empty()
        || format!(
            "{} {} {} {} {}",
            event.message_type,
            event.message_id,
            group_label(event.group_id, groups),
            source_label(event),
            status_label(event.status)
        )
        .to_ascii_lowercase()
        .contains(&query)
}

fn event_kind(event: &NetworkEvent) -> EventKind {
    if event.source == NetworkIngressSource::History {
        EventKind::History
    } else if event.source == NetworkIngressSource::Cache {
        EventKind::Cache
    } else if event.message_type.starts_with("app/") {
        EventKind::App
    } else if event.message_type.starts_with("discovery/")
        || event.message_type.contains("stream")
        || event.source == NetworkIngressSource::Stream
            && event.message_type.starts_with("app/webrtc")
    {
        EventKind::Stream
    } else {
        EventKind::Control
    }
}

fn detail_title(event: &NetworkEvent) -> &'static str {
    if event.message_type.starts_with("app/") {
        "ApplicationEnvelope"
    } else if event.message_type.starts_with("discovery/") {
        "DiscoveryEnvelope"
    } else {
        "Envelope"
    }
}

fn event_kind_label(kind: EventKind) -> &'static str {
    match kind {
        EventKind::App => "APP",
        EventKind::Stream => "STREAM",
        EventKind::Cache => "CACHE",
        EventKind::History => "HISTORY",
        EventKind::Control => "CONTROL",
    }
}

fn kind_color(theme: UiTheme, kind: EventKind) -> Color32 {
    match kind {
        EventKind::App => theme.accent_green,
        EventKind::Stream => theme.public_badge,
        EventKind::Cache => Color32::from_rgb(250, 204, 21),
        EventKind::History => theme.section,
        EventKind::Control => theme.danger,
    }
}

fn is_history_rx(event: &NetworkEvent) -> bool {
    event.source == NetworkIngressSource::History && event.direction == NetworkDirection::Inbound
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
        "Observed: {}\nDirection: {} · Source: {} · Status: {}\nGroup: {}\nMessage: {} · Self: {}",
        format_event_time(event.observed_at_ms),
        direction,
        source_label(event),
        status_label(event.status),
        group,
        event.message_id,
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
        NetworkDirection::Inbound => theme.accent_green,
        NetworkDirection::Outbound => theme.public_badge,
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
