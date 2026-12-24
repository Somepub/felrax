//! Network monitor panel for application panels.

mod events;
mod labels;
mod presentation;
mod summary;

#[cfg(test)]
mod tests {
    use super::labels::{format_exact_size, page_range};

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

use crate::ui::{
    components::{
        ComponentInputs, ComponentPanelControls, PanelShell, TextInputSpec, UiIcon, UiTheme,
        tokens::{BTN_ICON, F8, F9, F10, FM, S4, S6},
    },
    state::UiStateHandle,
};
use eframe::egui::{Align, Align2, FontId, ScrollArea, Ui, vec2};
use events::{PageNavigation, event_visible, filter_button, kind_button, source_button};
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
use labels::page_range;
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use summary::{group_names, show_load_summary, show_totals, visible_totals};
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
}
