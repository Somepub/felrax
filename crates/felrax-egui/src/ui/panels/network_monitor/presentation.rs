use super::events::{
    PageNavigation, cache_restore_duration, is_cache_restore_event, is_cache_restore_parent,
    is_history_rx, kind_color, paint_card, paint_icon_box, show_event_detail, show_event_row,
    tiny_icon_button, tiny_text_button,
};
use super::labels::{format_bytes, format_event_time};
use super::{
    CACHE_BURST_WINDOW_MS, EventKind, GroupId, HISTORY_BURST_MIN_EVENTS, HISTORY_BURST_WINDOW_MS,
    NetworkEvent, NetworkMonitorPanel, ScrollTarget,
};
use crate::ui::components::tokens::{BTN_ICON, F9, FMONO, FMS, R8, S6, S16, SW};
use crate::ui::components::{ButtonVariant, ComponentIcons, UiIcon, UiTheme};
use eframe::egui::{
    Align, Align2, FontId, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use std::{collections::BTreeMap, sync::Arc};

impl NetworkMonitorPanel {
    pub(super) fn show_page_navigation(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        navigation: PageNavigation,
    ) {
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

    pub(super) fn show_stream(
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
