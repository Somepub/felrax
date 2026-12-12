//! Network monitor panel for application panels.

use crate::ui::components::ActionButtonSpec;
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
use felrax_core::ui_profile;
use felrax_core::{
    group::{GroupId, display_group_id},
    network::{
        monitor::{
            NetworkDirection, NetworkEvent, NetworkEventStatus, NetworkIngressSource,
            NetworkMonitor, NetworkMonitorSnapshot, NetworkTotals,
        },
        protocol_worker::GroupMessageWorkerHandle,
    },
    plugin::PluginCommand,
    profile::ProfileStoreHandle,
    text::ellipsize,
    time::format_timestamp_local_millis,
};
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use web_time::{Duration, Instant};

const EVENT_ROW_HEIGHT: f32 = 64.0;
const HISTORY_BURST_WINDOW_MS: u64 = 2_000;
const HISTORY_BURST_MIN_EVENTS: usize = 6;
const CACHE_BURST_WINDOW_MS: u64 = 2_000;
const PAGE_SIZE: usize = 120;
fn total_row_height() -> f32 {
    if ui_profile::compact_ui() { 24.0 } else { 30.0 }
}

fn total_label_font() -> f32 {
    if ui_profile::compact_ui() { F8 } else { F9 }
}

fn total_value_font() -> f32 {
    if ui_profile::compact_ui() { F8 } else { F10 }
}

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
    Map,
    Pli,
    Chat,
    Media,
    Group,
    Discovery,
    Direct,
    Control,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SourceFilter {
    #[default]
    All,
    Stream,
    History,
    Cache,
    Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EventKind {
    Map,
    Pli,
    Chat,
    Media,
    Group,
    Discovery,
    Direct,
    Control,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScrollTarget {
    Top,
    Bottom,
}

pub struct NetworkMonitorPanel {
    menu_state: UiStateHandle,
    monitor: NetworkMonitor,
    profile_store: ProfileStoreHandle,
    protocol_worker: GroupMessageWorkerHandle,
    selected_event: Mutex<Option<u64>>,
    query: Mutex<String>,
    direction_filter: Mutex<DirectionFilter>,
    kind_filter: Mutex<KindFilter>,
    source_filter: Mutex<SourceFilter>,
    paused: Mutex<bool>,
    paused_snapshot: Mutex<Option<Arc<NetworkMonitorSnapshot>>>,
    open_bursts: Mutex<BTreeSet<u64>>,
    frame_snapshot: Mutex<Option<(Instant, Arc<NetworkMonitorSnapshot>)>>,
    chrome_visible: Mutex<bool>,
    page: Mutex<usize>,
    scroll_target: Mutex<Option<ScrollTarget>>,
}

impl NetworkMonitorPanel {
    pub fn new(
        menu_state: UiStateHandle,
        monitor: NetworkMonitor,
        profile_store: ProfileStoreHandle,
        protocol_worker: GroupMessageWorkerHandle,
    ) -> Self {
        Self {
            menu_state,
            monitor,
            profile_store,
            protocol_worker,
            selected_event: Mutex::new(None),
            query: Mutex::new(String::new()),
            direction_filter: Mutex::new(DirectionFilter::All),
            kind_filter: Mutex::new(KindFilter::All),
            source_filter: Mutex::new(SourceFilter::All),
            paused: Mutex::new(false),
            paused_snapshot: Mutex::new(None),
            open_bursts: Mutex::new(BTreeSet::new()),
            frame_snapshot: Mutex::new(None),
            chrome_visible: Mutex::new(true),
            page: Mutex::new(0),
            scroll_target: Mutex::new(Some(ScrollTarget::Bottom)),
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        if !self.menu_state.read().show_network_monitor {
            return;
        }

        ui.ctx().request_repaint_after(Duration::from_millis(250));
        let live_snapshot = self.live_snapshot();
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
        let worker = self.protocol_worker.snapshot();
        let direction = *self.direction_filter.lock();
        let kind = *self.kind_filter.lock();
        let source = *self.source_filter.lock();
        let query = self.query.lock().clone();
        let chrome_visible = *self.chrome_visible.lock();
        let filtered_totals =
            visible_totals(&snapshot.events, direction, kind, source, &query, &groups);
        let subtitle = format!(
            "{} · {} events · q{} · {} ms · {} errors",
            if paused { "PAUSED" } else { "LIVE" },
            snapshot.events.len(),
            worker.queued,
            worker.last_work_ms,
            worker.failed
        );

        let header_actions_width = if ui_profile::compact_ui() {
            128.0
        } else {
            88.0
        };
        let footer_height = if ui_profile::compact_ui() { 42.0 } else { 52.0 };

        let response = PanelShell::new("network_monitor_panel")
            .title("Network monitor")
            .title_badge(if paused { "PAUSED" } else { "LIVE" })
            .subtitle(subtitle)
            .icon(UiIcon::Pulse)
            .header_actions_width(header_actions_width)
            .body_scroll(false)
            .footer_height(footer_height)
            .show_with_header_actions_and_optional_footer(
                ui,
                chrome_visible,
                |ui, theme| {
                    if ui_profile::compact_ui()
                        && ComponentPanelControls::button_without_tooltip(
                            ui,
                            theme,
                            "network_monitor_chrome",
                            UiIcon::Funnel,
                            chrome_visible,
                        )
                    {
                        *self.chrome_visible.lock() = !chrome_visible;
                    }
                    if ComponentPanelControls::button_without_tooltip(
                        ui,
                        theme,
                        "network_monitor_pause",
                        if paused { UiIcon::Play } else { UiIcon::Pause },
                        paused,
                    ) {
                        let mut state = self.paused.lock();
                        *state = !*state;
                        if *state {
                            *self.paused_snapshot.lock() = Some(snapshot.clone());
                        } else {
                            *self.paused_snapshot.lock() = None;
                        }
                    }
                    if ComponentPanelControls::button_without_tooltip(
                        ui,
                        theme,
                        "network_monitor_clear",
                        UiIcon::Trash,
                        false,
                    ) {
                        if self.profile_store.is_hosted_view() {
                            self.profile_store
                                .forward_hosted_command(PluginCommand::ClearNetworkMonitor);
                        } else {
                            self.monitor.clear();
                        }
                        *self.selected_event.lock() = None;
                        *self.paused_snapshot.lock() = None;
                        self.open_bursts.lock().clear();
                        *self.page.lock() = 0;
                        *self.scroll_target.lock() = Some(ScrollTarget::Bottom);
                    }
                },
                |ui, theme| self.show_body(ui, theme, &snapshot.events, &groups, chrome_visible),
                |ui, theme| show_totals(ui, theme, filtered_totals),
            );

        if response.close_clicked {
            self.menu_state.write().show_network_monitor = false;
        }
    }

    fn live_snapshot(&self) -> Arc<NetworkMonitorSnapshot> {
        let mut cached = self.frame_snapshot.lock();
        if cached
            .as_ref()
            .is_none_or(|(captured_at, _)| captured_at.elapsed() >= Duration::from_millis(100))
        {
            *cached = Some((Instant::now(), Arc::new(self.monitor.snapshot())));
        }
        cached
            .as_ref()
            .map(|(_, snapshot)| snapshot.clone())
            .unwrap_or_else(|| Arc::new(NetworkMonitorSnapshot::default()))
    }

    fn show_body(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        events: &[Arc<NetworkEvent>],
        groups: &BTreeMap<GroupId, String>,
        chrome_visible: bool,
    ) {
        if chrome_visible {
            let mut query = self.query.lock();
            let previous_query = query.clone();
            ComponentInputs::text_input(
                ui,
                theme,
                TextInputSpec::text("network_monitor.search", "Filter topic, device, group…")
                    .max_chars(100),
                &mut query,
            );
            if *query != previous_query {
                *self.page.lock() = 0;
                *self.scroll_target.lock() = Some(ScrollTarget::Bottom);
            }
            drop(query);
            ui.add_space(S6);

            let mut direction = self.direction_filter.lock();
            let previous_direction = *direction;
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
                    *self.page.lock() = 0;
                });
                filter_button(ui, theme, "RX", *direction == DirectionFilter::Rx, || {
                    *direction = DirectionFilter::Rx;
                    *self.page.lock() = 0;
                });
                filter_button(ui, theme, "TX", *direction == DirectionFilter::Tx, || {
                    *direction = DirectionFilter::Tx;
                    *self.page.lock() = 0;
                });
            });
            if *direction != previous_direction {
                *self.page.lock() = 0;
                *self.scroll_target.lock() = Some(ScrollTarget::Bottom);
            }
            drop(direction);

            let mut source = self.source_filter.lock();
            let previous_source = *source;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(S4, S4);
                source_button(ui, theme, "ALL", *source == SourceFilter::All, || {
                    *source = SourceFilter::All;
                    *self.page.lock() = 0;
                });
                source_button(ui, theme, "STREAM", *source == SourceFilter::Stream, || {
                    *source = SourceFilter::Stream;
                    *self.page.lock() = 0;
                });
                source_button(
                    ui,
                    theme,
                    "HISTORY",
                    *source == SourceFilter::History,
                    || {
                        *source = SourceFilter::History;
                        *self.page.lock() = 0;
                    },
                );
                source_button(ui, theme, "CACHE", *source == SourceFilter::Cache, || {
                    *source = SourceFilter::Cache;
                    *self.page.lock() = 0;
                });
                source_button(ui, theme, "CTRL", *source == SourceFilter::Control, || {
                    *source = SourceFilter::Control;
                    *self.page.lock() = 0;
                });
            });
            if *source != previous_source {
                *self.page.lock() = 0;
                *self.scroll_target.lock() = Some(ScrollTarget::Bottom);
            }
            drop(source);

            let mut kind = self.kind_filter.lock();
            let previous_kind = *kind;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(S4, S4);
                kind_button(ui, theme, "ALL", *kind == KindFilter::All, || {
                    *kind = KindFilter::All;
                    *self.page.lock() = 0;
                });
                kind_button(ui, theme, "MAP", *kind == KindFilter::Map, || {
                    *kind = KindFilter::Map;
                    *self.page.lock() = 0;
                });
                kind_button(ui, theme, "PLI", *kind == KindFilter::Pli, || {
                    *kind = KindFilter::Pli;
                    *self.page.lock() = 0;
                });
                kind_button(ui, theme, "CHAT", *kind == KindFilter::Chat, || {
                    *kind = KindFilter::Chat;
                    *self.page.lock() = 0;
                });
                kind_button(ui, theme, "MEDIA", *kind == KindFilter::Media, || {
                    *kind = KindFilter::Media;
                    *self.page.lock() = 0;
                });
                kind_button(ui, theme, "GROUP", *kind == KindFilter::Group, || {
                    *kind = KindFilter::Group;
                    *self.page.lock() = 0;
                });
                kind_button(ui, theme, "DISC", *kind == KindFilter::Discovery, || {
                    *kind = KindFilter::Discovery;
                    *self.page.lock() = 0;
                });
                kind_button(ui, theme, "DIRECT", *kind == KindFilter::Direct, || {
                    *kind = KindFilter::Direct;
                    *self.page.lock() = 0;
                });
                kind_button(ui, theme, "CTRL", *kind == KindFilter::Control, || {
                    *kind = KindFilter::Control;
                    *self.page.lock() = 0;
                });
            });
            if *kind != previous_kind {
                *self.page.lock() = 0;
                *self.scroll_target.lock() = Some(ScrollTarget::Bottom);
            }
            drop(kind);
            ui.add_space(S6);
            ui.separator();
            ui.add_space(S6);
        }

        show_load_summary(ui, theme, events);
        ui.add_space(S6);

        let direction = *self.direction_filter.lock();
        let kind = *self.kind_filter.lock();
        let source = *self.source_filter.lock();
        let query = self.query.lock().clone();
        let filtered = events
            .iter()
            .filter(|event| event_visible(event, direction, kind, source, &query, groups))
            .cloned()
            .collect::<Vec<_>>();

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

        let total = filtered.len();
        let (_, _, max_page) = page_range(total, 0);
        let page = {
            let mut page = self.page.lock();
            *page = (*page).min(max_page);
            *page
        };
        let (start, end, _) = page_range(total, page);
        self.show_page_navigation(
            ui,
            theme,
            PageNavigation {
                start,
                end,
                total,
                page,
                max_page,
            },
        );
        ui.add_space(S4);

        let scroll_target = self.scroll_target.lock().take();
        ScrollArea::vertical()
            .id_salt("network_monitor_events")
            .auto_shrink([false, false])
            .stick_to_bottom(page == 0)
            .show(ui, |ui| {
                let top = ui.allocate_space(vec2(1.0, 1.0)).1;
                self.show_stream(ui, theme, &filtered[start..end], groups);
                let bottom = ui.allocate_space(vec2(1.0, 1.0)).1;
                match scroll_target {
                    Some(ScrollTarget::Top) => ui.scroll_to_rect(top, Some(Align::TOP)),
                    Some(ScrollTarget::Bottom) => ui.scroll_to_rect(bottom, Some(Align::BOTTOM)),
                    None => {}
                }
            });
    }

    fn show_page_navigation(&self, ui: &mut Ui, theme: UiTheme, navigation: PageNavigation) {
        let PageNavigation {
            start,
            end,
            total,
            page,
            max_page,
        } = navigation;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{}–{} of {total}", start + 1, end))
                    .monospace()
                    .size(F9)
                    .color(theme.text_muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tiny_icon_button(ui, theme, UiIcon::ArrowDown, "Latest") {
                    *self.page.lock() = 0;
                    *self.scroll_target.lock() = Some(ScrollTarget::Bottom);
                }
                if tiny_icon_button(ui, theme, UiIcon::ArrowUp, "Top") {
                    *self.scroll_target.lock() = Some(ScrollTarget::Top);
                }
                if page > 0 && tiny_text_button(ui, theme, "Later", ButtonVariant::Secondary) {
                    *self.page.lock() = page - 1;
                    *self.scroll_target.lock() = Some(if page == 1 {
                        ScrollTarget::Bottom
                    } else {
                        ScrollTarget::Top
                    });
                }
                if page < max_page
                    && tiny_text_button(ui, theme, "Earlier", ButtonVariant::Secondary)
                {
                    *self.page.lock() = page + 1;
                    *self.scroll_target.lock() = Some(ScrollTarget::Top);
                }
            });
        });
    }

    fn show_stream(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        events: &[Arc<NetworkEvent>],
        groups: &BTreeMap<GroupId, String>,
    ) {
        let mut index = 0;
        let mut slot = 0;
        while index < events.len() {
            let first = &events[index];
            if is_cache_restore_event(first) {
                let mut end = index + 1;
                while end < events.len()
                    && is_cache_restore_event(&events[end])
                    && events[end]
                        .observed_at_ms
                        .saturating_sub(first.observed_at_ms)
                        <= CACHE_BURST_WINDOW_MS
                {
                    end += 1;
                }
                ui.push_id(("network_monitor_slot", slot), |ui| {
                    self.show_cache_burst(ui, theme, &events[index..end], groups);
                });
                index = end;
                slot += 1;
                continue;
            }
            if is_history_rx(first) {
                let mut end = index + 1;
                while end < events.len()
                    && is_history_rx(&events[end])
                    && events[end]
                        .observed_at_ms
                        .saturating_sub(first.observed_at_ms)
                        <= HISTORY_BURST_WINDOW_MS
                {
                    end += 1;
                }
                if end - index >= HISTORY_BURST_MIN_EVENTS {
                    ui.push_id(("network_monitor_slot", slot), |ui| {
                        self.show_history_burst(ui, theme, &events[index..end], groups);
                    });
                    index = end;
                    slot += 1;
                    continue;
                }
            }
            ui.push_id(("network_monitor_slot", slot), |ui| {
                self.show_event(ui, theme, first, groups);
            });
            index += 1;
            slot += 1;
        }
    }

    fn show_cache_burst(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        events: &[Arc<NetworkEvent>],
        groups: &BTreeMap<GroupId, String>,
    ) {
        let id = events[0].sequence;
        let open = self.open_bursts.lock().contains(&id);
        let has_parent = is_cache_restore_parent(&events[0]);
        let objects = events.len().saturating_sub(usize::from(has_parent));
        let bytes = events
            .iter()
            .skip(usize::from(has_parent))
            .map(|event| event.payload_bytes as u64)
            .sum::<u64>();
        let duration_ms = has_parent
            .then(|| cache_restore_duration(&events[0]))
            .flatten()
            .unwrap_or_else(|| {
                events
                    .last()
                    .map(|event| {
                        event
                            .observed_at_ms
                            .saturating_sub(events[0].observed_at_ms)
                    })
                    .unwrap_or_default()
            });
        let duration = format!(" · {duration_ms} ms");
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
        let response = ui.interact(
            rect,
            ui.scope_id().with(("cache_burst", id)),
            Sense::click(),
        );
        paint_card(ui, rect, theme, false, open);
        paint_icon_box(ui, rect, UiIcon::Local, theme.section);
        let text_left = rect.left() + 48.0;
        ui.painter().text(
            pos2(text_left, rect.top() + 20.0),
            Align2::LEFT_CENTER,
            "Cache restore",
            FontId::monospace(FMS),
            theme.section,
        );
        ui.painter().text(
            pos2(text_left, rect.top() + 40.0),
            Align2::LEFT_CENTER,
            format!(
                "{} · {} item(s) · {}{}",
                format_event_time(events[0].observed_at_ms),
                objects,
                format_bytes(bytes),
                duration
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
                    for (slot, event) in events.iter().skip(usize::from(has_parent)).enumerate() {
                        ui.push_id(("cache_event_slot", slot), |ui| {
                            self.show_event(ui, theme, event, groups);
                        });
                    }
                });
            ui.add_space(S6);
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
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
        let response = ui.interact(
            rect,
            ui.scope_id().with(("history_burst", id)),
            Sense::click(),
        );
        paint_card(ui, rect, theme, false, open);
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
                format_event_time(events[0].observed_at_ms),
                format_event_time(
                    events
                        .last()
                        .map_or(events[0].observed_at_ms, |event| event.observed_at_ms)
                ),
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
                    for (slot, event) in events.iter().enumerate() {
                        ui.push_id(("history_event_slot", slot), |ui| {
                            self.show_event(ui, theme, event, groups);
                        });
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

struct PageNavigation {
    start: usize,
    end: usize,
    total: usize,
    page: usize,
    max_page: usize,
}

fn filter_button(ui: &mut Ui, theme: UiTheme, label: &str, selected: bool, select: impl FnOnce()) {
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

fn kind_button(ui: &mut Ui, theme: UiTheme, label: &str, selected: bool, select: impl FnOnce()) {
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

fn source_button(ui: &mut Ui, theme: UiTheme, label: &str, selected: bool, select: impl FnOnce()) {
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

fn tiny_text_button(ui: &mut Ui, theme: UiTheme, label: &str, variant: ButtonVariant) -> bool {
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

fn tiny_icon_button(ui: &mut Ui, theme: UiTheme, icon: UiIcon, label: &str) -> bool {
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

fn show_event_row(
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

fn show_load_summary(ui: &mut Ui, theme: UiTheme, events: &[Arc<NetworkEvent>]) {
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

fn replay_progress(events: &[Arc<NetworkEvent>]) -> Option<(bool, u64, u64, u64)> {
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

fn parse_replay_field<'a>(detail: &'a str, field: &str) -> Option<&'a str> {
    let marker = format!("{field}: ");
    let value = detail.split_once(marker.as_str())?.1;
    Some(value.split([',', '\n', '}']).next()?.trim())
}

fn event_visible(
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

fn event_kind(event: &NetworkEvent) -> EventKind {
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

fn detail_title(event: &NetworkEvent) -> &'static str {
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

fn event_kind_label(kind: EventKind) -> &'static str {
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

fn kind_color(theme: UiTheme, kind: EventKind) -> Color32 {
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

fn is_history_rx(event: &NetworkEvent) -> bool {
    event.source == NetworkIngressSource::History && event.direction == NetworkDirection::Inbound
}

fn is_cache_restore_parent(event: &NetworkEvent) -> bool {
    event.source == NetworkIngressSource::Cache
        && event.direction == NetworkDirection::Inbound
        && event.message_type == "cache/map-objects"
}

fn is_cache_restore_event(event: &NetworkEvent) -> bool {
    event.source == NetworkIngressSource::Cache && event.direction == NetworkDirection::Inbound
}

fn cache_restore_duration(event: &NetworkEvent) -> Option<u64> {
    event.protobuf_detail.lines().find_map(|line| {
        line.strip_prefix("Duration: ")?
            .strip_suffix(" ms")?
            .parse()
            .ok()
    })
}

fn event_metadata_text(event: &NetworkEvent, groups: &BTreeMap<GroupId, String>) -> String {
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

fn show_totals(ui: &mut Ui, theme: UiTheme, totals: NetworkTotals) {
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

fn total_column(ui: &mut Ui, theme: UiTheme, label: &str, count: u64, bytes: u64, color: Color32) {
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

fn event_group_label(event: &NetworkEvent, groups: &BTreeMap<GroupId, String>) -> String {
    let first = event.group_ids.first().copied().or(event.group_id);
    let label = group_label(first, groups);
    if event.group_ids.len() > 1 {
        format!("{label} +{} more", event.group_ids.len() - 1)
    } else {
        label
    }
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

fn event_icon(event: &NetworkEvent) -> UiIcon {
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

fn status_label(status: &NetworkEventStatus) -> String {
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

fn source_label(event: &NetworkEvent) -> &'static str {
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

fn destination_label(event: &NetworkEvent) -> &'static str {
    match event.direction {
        NetworkDirection::Inbound => "core",
        NetworkDirection::Outbound => "transport",
    }
}

fn format_event_time(timestamp_ms: u64) -> String {
    format_timestamp_local_millis(timestamp_ms)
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

fn format_exact_size(bytes: usize) -> String {
    format!("{} ({} B)", format_bytes(bytes as u64), bytes)
}

fn page_range(total: usize, page: usize) -> (usize, usize, usize) {
    let latest_start = total.saturating_sub(PAGE_SIZE);
    let max_page = latest_start.div_ceil(PAGE_SIZE);
    let page = page.min(max_page);
    let start = latest_start.saturating_sub(page.saturating_mul(PAGE_SIZE));
    (start, (start + PAGE_SIZE).min(total), max_page)
}

#[cfg(test)]
mod tests {
    use super::{format_exact_size, page_range};

    #[test]
    fn monitor_pages_remain_full_when_the_oldest_remainder_is_small() {
        assert_eq!(page_range(139, 0), (19, 139, 1));
        assert_eq!(page_range(139, 1), (0, 120, 1));
        assert_eq!(page_range(240, 0), (120, 240, 1));
        assert_eq!(page_range(240, 1), (0, 120, 1));
    }

    #[test]
    fn monitor_size_label_keeps_the_exact_byte_count() {
        assert_eq!(format_exact_size(2_970), "2.9 KiB (2970 B)");
    }
}
