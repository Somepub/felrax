//! Track history display and controls for application panels.

use crate::ui::components::ButtonSpec;
use crate::ui::{
    components::{
        ButtonContent, ButtonVariant, ComponentButtons, PanelShell, UiIcon, UiTheme, tokens::*,
    },
    state::{Panel, UiStateHandle},
    widgets::{Confirmation, ConfirmationResult},
};
use eframe::egui::{
    Align, Area, Color32, CornerRadius, Frame, Id, Layout, Margin, Order, ProgressBar, RichText,
    ScrollArea, Sense, Spinner, Stroke, Ui, pos2, vec2,
};
use felrax_core::{
    map::{
        MapStateHandle, RendererHandle, RoutePoint, RoutePointSource, RoutePointStatus, RouteTrack,
        lat_lon_to_web_mercator, route_points_connect, route_points_uncertain,
    },
    network::bus::NetworkBus,
    profile::ProfileStoreHandle,
    time::{format_timestamp_local, now_ts},
};
use galileo::MapView;
use galileo_types::cartesian::CartesianPoint2d as _;
use std::{collections::HashSet, sync::Arc, time::Duration};

const MAX_ROUTE_HISTORY_ITEMS: usize = 10_000;

pub struct TrackHistoryPanel {
    menu_state: UiStateHandle,
    map_state: MapStateHandle,
    renderer: RendererHandle,
    profile_store: ProfileStoreHandle,
    network: Arc<NetworkBus>,
    selected_uid: Option<String>,
    cursor_at: Option<u64>,
    playback_marker_uid: Option<String>,
    selected_point: Option<(u64, u64)>,
    time_filter: RouteTimeFilter,
    confirm_all_history: bool,
    all_history_confirmed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RouteTimeFilter {
    All,
    Month,
    Week,
    Day,
    TwelveHours,
    FourHours,
    OneHour,
    ThirtyMinutes,
}

impl RouteTimeFilter {
    const ALL: [Self; 8] = [
        Self::All,
        Self::Month,
        Self::Week,
        Self::Day,
        Self::TwelveHours,
        Self::FourHours,
        Self::OneHour,
        Self::ThirtyMinutes,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Month => "Month",
            Self::Week => "Week",
            Self::Day => "Day",
            Self::TwelveHours => "12h",
            Self::FourHours => "4h",
            Self::OneHour => "1h",
            Self::ThirtyMinutes => "30m",
        }
    }

    const fn seconds(self) -> Option<u64> {
        match self {
            Self::All => None,
            Self::Month => Some(30 * 24 * 60 * 60),
            Self::Week => Some(7 * 24 * 60 * 60),
            Self::Day => Some(24 * 60 * 60),
            Self::TwelveHours => Some(12 * 60 * 60),
            Self::FourHours => Some(4 * 60 * 60),
            Self::OneHour => Some(60 * 60),
            Self::ThirtyMinutes => Some(30 * 60),
        }
    }

    fn cutoff(self) -> Option<u64> {
        self.seconds()
            .map(|seconds| (now_ts().seconds.max(0) as u64).saturating_sub(seconds))
    }
}

impl TrackHistoryPanel {
    pub fn new(
        menu_state: UiStateHandle,
        map_state: MapStateHandle,
        renderer: RendererHandle,
        profile_store: ProfileStoreHandle,
        network: Arc<NetworkBus>,
    ) -> Self {
        Self {
            menu_state,
            map_state,
            renderer,
            profile_store,
            network,
            selected_uid: None,
            cursor_at: None,
            playback_marker_uid: None,
            selected_point: None,
            time_filter: RouteTimeFilter::OneHour,
            confirm_all_history: false,
            all_history_confirmed: false,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().is_open(Panel::Routes) {
            return;
        }
        self.network.request_route_history();
        ui.ctx().request_repaint_after(Duration::from_millis(250));

        let tracks = self.tracks();
        if self
            .selected_uid
            .as_ref()
            .is_none_or(|uid| !tracks.iter().any(|track| &track.uid == uid))
        {
            self.selected_uid = tracks.first().map(|track| track.uid.clone());
            self.cursor_at = None;
            self.selected_point = None;
        }

        let subtitle = if tracks.is_empty() {
            "No tracks".to_owned()
        } else {
            format!(
                "{} {}",
                tracks.len(),
                if tracks.len() == 1 { "track" } else { "tracks" }
            )
        };
        let response = PanelShell::new("routes_panel")
            .title("Track History")
            .subtitle(subtitle)
            .icon(UiIcon::Navigation)
            .show(ui, |ui, theme| self.show_body(ui, theme, &tracks));

        if response.close_clicked {
            self.menu_state.write().close_panel(Panel::Routes);
        }

        if self.confirm_all_history {
            match (Confirmation {
                id: "track_history_all_confirmation",
                title: "Load all track history?",
                message: "This can load up to 10,000 fixes and may take time and memory.",
                confirm_label: "Load all",
                destructive: false,
            })
            .show(ui.ctx())
            {
                Some(ConfirmationResult::Confirmed) => {
                    self.confirm_all_history = false;
                    self.all_history_confirmed = true;
                    self.time_filter = RouteTimeFilter::All;
                    self.cursor_at = None;
                    self.selected_point = None;
                    if self.clear_playback_marker() {
                        ui.ctx().request_repaint();
                    }
                }
                Some(ConfirmationResult::Cancelled) => {
                    self.confirm_all_history = false;
                }
                None => {}
            }
        }
    }

    pub fn paint_overlay(
        &mut self,
        ui: &mut Ui,
        view: &MapView,
        map_rect: eframe::egui::Rect,
    ) -> bool {
        if !self.menu_state.read().is_open(Panel::Routes) {
            let changed = self.clear_playback_marker();
            if changed {
                ui.ctx().request_repaint();
            }
            return changed;
        }
        let Some(uid) = self.selected_uid.as_deref() else {
            return false;
        };
        let track = {
            let Some(state) = self.map_state.try_read() else {
                ui.ctx().request_repaint();
                return false;
            };
            let Some(routes) = state.routes.try_read() else {
                ui.ctx().request_repaint();
                return false;
            };
            routes
                .get(uid)
                .and_then(|track| track.filtered_since(self.time_filter.cutoff()))
        };
        let Some(track) = track else {
            return false;
        };
        let cursor = self.cursor_at.or_else(|| track.end_time());
        let points = visible_points(&track, cursor);
        if points.is_empty() {
            return false;
        }
        let playback_point = self.cursor_at.and_then(|cursor| {
            track
                .points()
                .iter()
                .rev()
                .find(|point| point.timestamp <= cursor)
                .copied()
        });
        let map_changed = if let Some(point) = playback_point {
            if self.apply_playback_marker(&track.uid, point) {
                ui.ctx().request_repaint();
                true
            } else {
                false
            }
        } else {
            if self.clear_playback_marker() {
                ui.ctx().request_repaint();
                true
            } else {
                false
            }
        };
        let (color_start, color_end) = route_color_window(&track);
        let mut screen_points = Vec::with_capacity(points.len());
        for point in &points {
            let Some(screen) =
                view.map_to_screen(lat_lon_to_web_mercator(point.latitude, point.longitude))
            else {
                continue;
            };
            screen_points.push((
                *point,
                map_rect.min + vec2(screen.x() as f32, screen.y() as f32),
            ));
        }
        let simplified_points = simplify_screen_points(&screen_points, 1.75);
        if simplified_points.len() >= 2 {
            let painter = ui.painter().with_clip_rect(map_rect);
            for segment in simplified_points.windows(2) {
                if !route_points_connect(segment[0].0, segment[1].0) {
                    continue;
                }
                let uncertain = route_points_uncertain(segment[0].0, segment[1].0);
                let timestamp = segment[0].0.timestamp.saturating_add(
                    segment[1]
                        .0
                        .timestamp
                        .saturating_sub(segment[0].0.timestamp)
                        / 2,
                );
                painter.line_segment(
                    [segment[0].1, segment[1].1],
                    Stroke::new(
                        5.0,
                        with_alpha(Color32::BLACK, if uncertain { 70 } else { 105 }),
                    ),
                );
                painter.line_segment(
                    [segment[0].1, segment[1].1],
                    Stroke::new(
                        3.0,
                        with_alpha(
                            time_band_color(timestamp, color_start, color_end, self.time_filter),
                            if uncertain { 95 } else { 215 },
                        ),
                    ),
                );
            }
        }
        let marker_spacing = if map_rect.width() < 620.0 { 18.0 } else { 14.0 };
        let markers = marker_points(&simplified_points, marker_spacing);
        let painter = ui.painter().with_clip_rect(map_rect);
        let mut hit_cells = HashSet::with_capacity(markers.len());
        for (point, position) in markers {
            let status = track.point_status(point);
            let selected = self.selected_point == Some((point.timestamp, point.received_at));
            let radius: f32 = if selected {
                if map_rect.width() < 620.0 { 7.0 } else { 6.0 }
            } else if map_rect.width() < 620.0 {
                4.5
            } else {
                4.0
            };
            let hit_radius = (radius + 10.0).max(14.0);
            let hit_rect = eframe::egui::Rect::from_center_size(
                position,
                vec2(hit_radius * 2.0, hit_radius * 2.0),
            )
            .intersect(map_rect);
            let point_id = (
                (position.x / 8.0).floor() as i32,
                (position.y / 8.0).floor() as i32,
            );
            let response = hit_cells.insert(point_id).then(|| {
                ui.interact(
                    hit_rect,
                    Id::unique(("track_history_route_point", point_id)),
                    Sense::click(),
                )
            });
            if response.as_ref().is_some_and(|response| response.clicked()) {
                self.selected_point = Some((point.timestamp, point.received_at));
                self.cursor_at = Some(point.timestamp);
                ui.ctx().request_repaint();
            }
            let color = route_point_color(
                status,
                point.timestamp,
                color_start,
                color_end,
                self.time_filter,
            );
            if response.as_ref().is_some_and(|response| response.hovered()) || selected {
                painter.circle_stroke(
                    position,
                    radius + 4.0,
                    Stroke::new(1.5, with_alpha(Color32::WHITE, 220)),
                );
            }
            painter.circle_stroke(
                position,
                radius + 1.5,
                Stroke::new(1.25, with_alpha(Color32::BLACK, 220)),
            );
            painter.circle_filled(position, radius, with_alpha(color, 230));
        }
        paint_segment_endpoints(&painter, &simplified_points);
        paint_map_time_legend(
            ui,
            map_rect,
            self.time_filter,
            color_start,
            color_end,
            cursor,
        );
        map_changed
    }

    fn apply_playback_marker(&mut self, uid: &str, point: RoutePoint) -> bool {
        let self_uid = self.profile_store.profile().read().identity.uid.clone();
        let mut renderer = self.renderer.write();
        let moved = if uid == self_uid {
            renderer
                .self_marker
                .set_position_if_present(point.latitude, point.longitude)
        } else {
            renderer
                .pli
                .set_position(uid, point.latitude, point.longitude)
        };
        let track_changed = self.playback_marker_uid.as_deref() != Some(uid);
        self.playback_marker_uid = Some(uid.to_owned());
        moved || track_changed
    }

    fn clear_playback_marker(&mut self) -> bool {
        let Some(uid) = self.playback_marker_uid.take() else {
            return false;
        };
        let self_uid = self.profile_store.profile().read().identity.uid.clone();
        let live_gps = {
            let state = self.map_state.read();
            state.current_gps.read().clone()
        };
        let live_pli = {
            let state = self.map_state.read();
            state.pli.read().get(&uid).cloned()
        };
        let mut renderer = self.renderer.write();
        if uid == self_uid {
            if let Some(gps) = live_gps {
                return renderer
                    .self_marker
                    .clear_position_override(gps.latitude, gps.longitude);
            }
        } else if let Some(pli) = live_pli {
            return renderer.pli.clear_position_override(&uid, pli.lat, pli.lon);
        }
        true
    }

    fn tracks(&self) -> Vec<RouteTrack> {
        let state = self.map_state.read();
        let routes = state.routes.read();
        let cutoff = self.time_filter.cutoff();
        let mut tracks = routes
            .tracks()
            .filter_map(|track| track.filtered_since(cutoff))
            .collect::<Vec<_>>();
        tracks.sort_by(|left, right| {
            left.callsign
                .to_lowercase()
                .cmp(&right.callsign.to_lowercase())
                .then_with(|| left.uid.cmp(&right.uid))
        });
        let mut remaining = MAX_ROUTE_HISTORY_ITEMS;
        tracks
            .into_iter()
            .filter_map(|track| {
                if remaining == 0 {
                    return None;
                }
                let keep = track.points().len().min(remaining);
                remaining = remaining.saturating_sub(keep);
                Some(track.limited_to_latest_points(keep))
            })
            .collect()
    }

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme, tracks: &[RouteTrack]) {
        self.show_time_filter(ui, theme);
        let history = self.network.route_history_status();
        if history.requested && !history.completed {
            ui.add_space(S8);
            ui.horizontal(|ui| {
                if history.active {
                    ui.add(Spinner::new().size(FS));
                }
                let text = if history.failed {
                    format!(
                        "History fetch retrying · attempt {}",
                        history.attempts.max(1)
                    )
                } else if history.total > 0 {
                    format!(
                        "Loading track history · {} / {} scanned",
                        history.scanned, history.total
                    )
                } else if history.active {
                    "Loading track history…".to_owned()
                } else {
                    "Waiting for a connected server…".to_owned()
                };
                ui.label(RichText::new(text).color(theme.text_muted));
            });
            if let Some(error) = history.last_error.as_deref() {
                ui.label(
                    RichText::new(format!("Last attempt: {error}"))
                        .size(FS)
                        .color(theme.text_muted),
                );
            }
            if history.total > 0 {
                let progress = (history.scanned.min(history.total) as f32
                    / history.total.max(1) as f32)
                    .clamp(0.0, 1.0);
                ui.add(
                    ProgressBar::new(progress)
                        .animate(history.scanned < history.total)
                        .desired_width(ui.available_width())
                        .text(format!("{} / {} scanned", history.scanned, history.total)),
                );
            }
        }
        ui.add_space(S8);
        if tracks.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(20.0);
                let message = if self.time_filter == RouteTimeFilter::All {
                    "No PLI route history yet"
                } else {
                    "No PLI route history in this period"
                };
                ui.label(RichText::new(message).color(theme.text_muted));
                ui.label(
                    RichText::new("Accepted location fixes will appear here.")
                        .size(FS)
                        .color(theme.text_muted),
                );
            });
            return;
        }

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for track in tracks {
                    let selected = self.selected_uid.as_deref() == Some(track.uid.as_str());
                    let label = if track.callsign.trim().is_empty() {
                        track.uid.chars().take(8).collect::<String>()
                    } else {
                        track.callsign.clone()
                    };
                    let detail = format!(
                        "{} shown · {} fixes · {} · {:.1} km",
                        track.points().len(),
                        track.observation_count(),
                        format_duration(track.duration_seconds()),
                        track.distance_meters() / 1000.0
                    );
                    let text = format!("{label}\n{detail}");
                    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 48.0));
                    if ComponentButtons::button(
                        ui,
                        ButtonSpec {
                            rect,
                            theme,
                            label: &text,
                            id: ui.scope_id().with(("route_track", track.uid.as_str())),
                            variant: if selected {
                                ButtonVariant::Selected
                            } else {
                                ButtonVariant::Secondary
                            },
                            content: ButtonContent::Text,
                            enabled: true,
                        },
                    ) {
                        self.selected_uid = Some(track.uid.clone());
                        self.cursor_at = None;
                        self.selected_point = None;
                    }
                    ui.add_space(S6);
                }

                let Some(selected) = tracks
                    .iter()
                    .find(|track| self.selected_uid.as_deref() == Some(track.uid.as_str()))
                else {
                    return;
                };
                let (Some(start), Some(end)) = (selected.start_time(), selected.end_time()) else {
                    return;
                };
                let mut cursor = self.cursor_at.unwrap_or(end).clamp(start, end);
                ui.add_space(S8);
                ui.label(RichText::new("Timeline").strong().color(theme.text));
                let mut go_live = false;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format_timestamp_local(cursor))
                            .size(FS)
                            .color(theme.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (_, now_rect) = ui.allocate_space(vec2(48.0, 28.0));
                        if ComponentButtons::button(
                            ui,
                            ButtonSpec {
                                rect: now_rect,
                                theme,
                                label: "Now",
                                id: ui.scope_id().with("routes_now"),
                                variant: ButtonVariant::Secondary,
                                content: ButtonContent::Text,
                                enabled: true,
                            },
                        ) {
                            cursor = end;
                            go_live = true;
                            self.selected_point = selected
                                .points()
                                .last()
                                .map(|point| (point.timestamp, point.received_at));
                        }
                    });
                });
                if go_live {
                    self.cursor_at = None;
                } else if start < end {
                    let changed =
                        timeline_slider(ui, &mut cursor, start, end, theme, self.time_filter);
                    if changed {
                        self.cursor_at = Some(cursor);
                        self.selected_point = selected
                            .points()
                            .iter()
                            .rev()
                            .find(|point| point.timestamp <= cursor)
                            .map(|point| (point.timestamp, point.received_at));
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format_timestamp_local(start))
                            .size(FS)
                            .color(theme.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format_timestamp_local(end))
                                .size(FS)
                                .color(theme.text_muted),
                        );
                    });
                });
                show_time_legend(ui, theme, start, end, Some(cursor));
                if let Some(point) = self.selected_point_for(selected) {
                    self.show_point_details(ui, theme, selected, point);
                }
                show_point_quality_legend(ui, theme);
            });
    }

    fn show_time_filter(&mut self, ui: &mut Ui, theme: UiTheme) {
        ui.label(RichText::new("Time range").strong().color(theme.text));
        ui.horizontal_wrapped(|ui| {
            for filter in RouteTimeFilter::ALL {
                let (_, rect) = ui.allocate_space(vec2(52.0, 28.0));
                let variant = if self.time_filter == filter {
                    ButtonVariant::Selected
                } else {
                    ButtonVariant::Secondary
                };
                if ComponentButtons::button(
                    ui,
                    ButtonSpec {
                        rect,
                        theme,
                        label: filter.label(),
                        id: ui.scope_id().with(("route_time_filter", filter.label())),
                        variant,
                        content: ButtonContent::Text,
                        enabled: true,
                    },
                ) && self.time_filter != filter
                {
                    if filter == RouteTimeFilter::All && !self.all_history_confirmed {
                        self.confirm_all_history = true;
                    } else {
                        self.time_filter = filter;
                        self.cursor_at = None;
                        self.selected_point = None;
                        if self.clear_playback_marker() {
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }
        });
    }

    fn selected_point_for(&self, track: &RouteTrack) -> Option<RoutePoint> {
        let (timestamp, received_at) = self.selected_point?;
        track
            .points()
            .iter()
            .copied()
            .find(|point| point.timestamp == timestamp && point.received_at == received_at)
    }

    fn show_point_details(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        track: &RouteTrack,
        point: RoutePoint,
    ) {
        ui.add_space(S8);
        Frame::new()
            .fill(theme.secondary)
            .stroke(Stroke::new(1.0, theme.border_active))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Selected fix").strong().color(theme.text));
                    ui.label(
                        RichText::new(track.point_status(point).label())
                            .size(FS)
                            .color(route_point_status_color(track.point_status(point))),
                    );
                });
                ui.label(
                    RichText::new(format_timestamp_local(point.timestamp))
                        .size(FS)
                        .color(theme.text_muted),
                );
                ui.label(
                    RichText::new(format!("{:.6}, {:.6}", point.latitude, point.longitude))
                        .size(FS)
                        .color(theme.text),
                );
                ui.horizontal_wrapped(|ui| {
                    let accuracy = point
                        .accuracy
                        .map_or_else(|| "n/a".to_owned(), |value| format!("{value:.0} m"));
                    let speed = point
                        .speed_mps
                        .map_or_else(|| "n/a".to_owned(), |value| format!("{value:.1} m/s"));
                    ui.label(
                        RichText::new(format!("Accuracy {accuracy}"))
                            .size(FS)
                            .color(theme.text_muted),
                    );
                    ui.label(
                        RichText::new(format!("Speed {speed}"))
                            .size(FS)
                            .color(theme.text_muted),
                    );
                    ui.label(
                        RichText::new(point.provider.label())
                            .size(FS)
                            .color(theme.text_muted),
                    );
                    ui.label(
                        RichText::new(format!("Source {}", route_source_label(point.source)))
                            .size(FS)
                            .color(theme.text_muted),
                    );
                });
            });
    }
}

fn timeline_slider(
    ui: &mut Ui,
    cursor: &mut u64,
    start: u64,
    end: u64,
    theme: UiTheme,
    filter: RouteTimeFilter,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click_and_drag());
    let track = rect.shrink2(vec2(12.0, 0.0));
    let y = track.center().y;
    let fraction = (*cursor).saturating_sub(start) as f32 / (end - start) as f32;
    let knob_x = track.left() + track.width() * fraction.clamp(0.0, 1.0);
    let painter = ui.painter();

    painter.rect_filled(rect, 8.0, theme.secondary);
    for index in 0..5 {
        let left = track.left() + track.width() * index as f32 / 5.0;
        let right = track.left() + track.width() * (index + 1) as f32 / 5.0;
        let band_start = start + (end - start) * index as u64 / 5;
        painter.line_segment(
            [pos2(left, y), pos2(right, y)],
            Stroke::new(
                5.0,
                with_alpha(time_band_color(band_start, start, end, filter), 190),
            ),
        );
    }
    for index in 0..=4 {
        let x = track.left() + track.width() * index as f32 / 4.0;
        painter.line_segment(
            [pos2(x, y - 7.0), pos2(x, y + 7.0)],
            Stroke::new(1.0, theme.border_active),
        );
    }
    painter.circle_filled(
        pos2(knob_x, y),
        8.0,
        time_band_color(*cursor, start, end, filter),
    );
    painter.circle_stroke(pos2(knob_x, y), 9.5, Stroke::new(2.0, theme.text));

    let Some(pointer) = response
        .interact_pointer_pos()
        .or_else(|| ui.input(|input| input.pointer.latest_pos()))
    else {
        return false;
    };
    if !response.dragged() && !response.clicked() && !response.is_pointer_button_down_on() {
        return false;
    }
    let fraction = ((pointer.x - track.left()) / track.width()).clamp(0.0, 1.0);
    let next = start + ((end - start) as f32 * fraction).round() as u64;
    let changed = *cursor != next;
    *cursor = next;
    if response.dragged() {
        ui.ctx().request_repaint();
    }
    changed
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn time_band_color(timestamp: u64, start: u64, end: u64, _filter: RouteTimeFilter) -> Color32 {
    let span = end.saturating_sub(start).max(1);
    let bucket = (((timestamp.saturating_sub(start).min(span) * 5) / span).min(4)) as usize;
    let palette = [
        Color32::from_rgb(65, 210, 125),
        Color32::from_rgb(92, 156, 235),
        Color32::from_rgb(166, 116, 232),
        Color32::from_rgb(64, 190, 205),
        Color32::from_rgb(235, 166, 78),
    ];
    palette[bucket]
}

fn route_color_window(track: &RouteTrack) -> (u64, u64) {
    let start = track
        .start_time()
        .unwrap_or_else(|| now_ts().seconds.max(0) as u64);
    let end = track
        .end_time()
        .unwrap_or(start)
        .max(start.saturating_add(1));
    (start, end)
}

fn route_point_color(
    status: RoutePointStatus,
    timestamp: u64,
    start: u64,
    end: u64,
    filter: RouteTimeFilter,
) -> Color32 {
    match status {
        RoutePointStatus::UncertainAccuracy => Color32::from_rgb(245, 176, 65),
        RoutePointStatus::IsolatedJump => Color32::from_rgb(244, 105, 105),
        RoutePointStatus::GapBoundary => Color32::from_rgb(225, 225, 230),
        RoutePointStatus::Normal => time_band_color(timestamp, start, end, filter),
    }
}

fn route_point_status_color(status: RoutePointStatus) -> Color32 {
    match status {
        RoutePointStatus::Normal => Color32::from_rgb(100, 220, 145),
        RoutePointStatus::UncertainAccuracy => Color32::from_rgb(245, 176, 65),
        RoutePointStatus::IsolatedJump => Color32::from_rgb(244, 105, 105),
        RoutePointStatus::GapBoundary => Color32::from_rgb(190, 190, 200),
    }
}

fn route_source_label(source: RoutePointSource) -> &'static str {
    match source {
        RoutePointSource::Local => "local",
        RoutePointSource::Live => "live",
        RoutePointSource::History => "history",
        RoutePointSource::Cache => "cache",
    }
}

fn visible_points(track: &RouteTrack, cursor: Option<u64>) -> Vec<RoutePoint> {
    const MAX_RENDER_POINTS: usize = 4_000;
    let Some(cursor) = cursor else {
        return decimate(track.points(), MAX_RENDER_POINTS);
    };
    let points = track
        .points()
        .iter()
        .copied()
        .take_while(|point| point.timestamp <= cursor)
        .collect::<Vec<_>>();
    decimate(&points, MAX_RENDER_POINTS)
}

fn simplify_screen_points(
    points: &[(RoutePoint, eframe::egui::Pos2)],
    tolerance: f32,
) -> Vec<(RoutePoint, eframe::egui::Pos2)> {
    if points.len() <= 2 {
        return points.to_vec();
    }

    let mut result = Vec::with_capacity(points.len());
    let mut segment_start = 0;
    for index in 1..=points.len() {
        let is_end = index == points.len();
        let connected = !is_end && route_points_connect(points[index - 1].0, points[index].0);
        if !is_end && connected {
            continue;
        }

        result.extend(simplify_contiguous(
            &points[segment_start..index],
            tolerance,
        ));
        segment_start = index;
    }
    result
}

fn simplify_contiguous(
    points: &[(RoutePoint, eframe::egui::Pos2)],
    tolerance: f32,
) -> Vec<(RoutePoint, eframe::egui::Pos2)> {
    if points.len() <= 2 {
        return points.to_vec();
    }

    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let tolerance_sq = tolerance * tolerance;
    let mut pending = vec![(0usize, points.len() - 1)];

    while let Some((start, end)) = pending.pop() {
        if end <= start + 1 {
            continue;
        }
        let mut farthest = None;
        let mut maximum = tolerance_sq;
        for index in (start + 1)..end {
            let distance =
                point_segment_distance_sq(points[index].1, points[start].1, points[end].1);
            if distance > maximum {
                maximum = distance;
                farthest = Some(index);
            }
        }
        let Some(index) = farthest else {
            continue;
        };
        keep[index] = true;
        pending.push((start, index));
        pending.push((index, end));
    }

    points
        .iter()
        .copied()
        .enumerate()
        .filter_map(|(index, point)| keep[index].then_some(point))
        .collect()
}

fn point_segment_distance_sq(
    point: eframe::egui::Pos2,
    start: eframe::egui::Pos2,
    end: eframe::egui::Pos2,
) -> f32 {
    let direction = end - start;
    let length_sq = direction.length_sq();
    if length_sq <= f32::EPSILON {
        return point.distance_sq(start);
    }
    let projection = ((point - start).dot(direction) / length_sq).clamp(0.0, 1.0);
    point.distance_sq(start + direction * projection)
}

fn marker_points(
    points: &[(RoutePoint, eframe::egui::Pos2)],
    minimum_spacing: f32,
) -> Vec<(RoutePoint, eframe::egui::Pos2)> {
    let mut result = Vec::new();
    let mut segment_start = 0;
    for index in 1..=points.len() {
        let is_end = index == points.len();
        let connected = !is_end && route_points_connect(points[index - 1].0, points[index].0);
        if !is_end && connected {
            continue;
        }

        if segment_start < index {
            let segment = &points[segment_start..index];
            result.push(segment[0]);
            let spacing_sq = minimum_spacing * minimum_spacing;
            let mut last_position = segment[0].1;
            for point in segment.iter().skip(1).take(segment.len().saturating_sub(2)) {
                if point.1.distance_sq(last_position) >= spacing_sq {
                    result.push(*point);
                    last_position = point.1;
                }
            }
            if let Some(last) = segment.last().copied()
                && last.1.distance_sq(last_position) >= spacing_sq
            {
                result.push(last);
            }
        }
        segment_start = index;
    }
    result
}

fn paint_segment_endpoints(
    painter: &eframe::egui::Painter,
    points: &[(RoutePoint, eframe::egui::Pos2)],
) {
    let mut segment_start = 0;
    for index in 1..=points.len() {
        let is_end = index == points.len();
        let connected = !is_end && route_points_connect(points[index - 1].0, points[index].0);
        if !is_end && connected {
            continue;
        }
        if segment_start < index {
            let first = points[segment_start];
            let last = points[index - 1];
            painter.circle_stroke(
                first.1,
                5.0,
                Stroke::new(1.5, with_alpha(Color32::WHITE, 205)),
            );
            if last.1 != first.1 {
                painter.circle_stroke(
                    last.1,
                    5.0,
                    Stroke::new(1.5, with_alpha(Color32::WHITE, 205)),
                );
            }
        }
        segment_start = index;
    }
}

fn show_time_legend(ui: &mut Ui, theme: UiTheme, start: u64, end: u64, cursor: Option<u64>) {
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Route age")
                    .size(FS)
                    .strong()
                    .color(theme.text),
            );
            ui.label(
                RichText::new(format!(
                    "{} window",
                    format_duration(end.saturating_sub(start))
                ))
                .size(FS)
                .color(theme.text_muted),
            );
        });
        show_time_band_row(ui, theme, start, end, cursor, true);
    });
}

fn show_point_quality_legend(ui: &mut Ui, theme: UiTheme) {
    ui.add_space(S6);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Point quality")
                .size(FS)
                .strong()
                .color(theme.text),
        );
        for (label, color) in [
            ("low accuracy", Color32::from_rgb(245, 176, 65)),
            ("possible outlier", Color32::from_rgb(244, 105, 105)),
            ("segment boundary", Color32::from_rgb(225, 225, 230)),
        ] {
            ui.label(RichText::new(format!("● {label}")).size(FS).color(color));
        }
    });
}

fn paint_map_time_legend(
    ui: &mut Ui,
    map_rect: eframe::egui::Rect,
    filter: RouteTimeFilter,
    start: u64,
    end: u64,
    cursor: Option<u64>,
) {
    let theme = UiTheme::tactical_dark();
    let width = 196.0;
    let height = 67.0;
    let x = (map_rect.right() - width - 12.0).max(map_rect.left() + 8.0);
    let y = (map_rect.top() + 70.0).min(map_rect.bottom() - height - 8.0);
    Area::new(Id::unique("route_map_time_legend"))
        .order(Order::Foreground)
        .fixed_pos(pos2(x, y))
        .interactable(false)
        .show(ui.ctx(), |ui| {
            Frame::new()
                .fill(theme.info_overlay_bg)
                .stroke(Stroke::new(1.0, theme.toolbar_border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(9, 7))
                .show(ui, |ui| {
                    ui.set_min_width(width - 18.0);
                    ui.set_max_width(width - 18.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Route time")
                                .size(FS)
                                .strong()
                                .color(theme.text),
                        );
                        ui.label(
                            RichText::new(filter.label())
                                .size(FS)
                                .color(theme.text_muted),
                        );
                    });
                    show_time_band_row(ui, theme, start, end, cursor, false);
                });
        });
}

fn show_time_band_row(
    ui: &mut Ui,
    theme: UiTheme,
    start: u64,
    end: u64,
    cursor: Option<u64>,
    compact: bool,
) {
    let height = if compact { 16.0 } else { 15.0 };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Older").size(FS).color(theme.text_muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new("Newer").size(FS).color(theme.text_muted));
        });
    });
    let width = ui.available_width().max(48.0);
    let swatch_width = width / 5.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter();
    for index in 0..5 {
        let left = rect.left() + swatch_width * index as f32;
        let right = if index == 4 {
            rect.right()
        } else {
            left + swatch_width
        };
        let color_start = start + (end.saturating_sub(start) * index as u64 / 5);
        painter.rect_filled(
            eframe::egui::Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom())),
            if compact { 2.0 } else { 3.0 },
            with_alpha(
                time_band_color(color_start, start, end, RouteTimeFilter::All),
                220,
            ),
        );
    }
    if let Some(cursor) = cursor {
        let fraction =
            cursor.saturating_sub(start) as f32 / end.saturating_sub(start).max(1) as f32;
        let marker_x = rect.left() + rect.width() * fraction.clamp(0.0, 1.0);
        painter.line_segment(
            [
                pos2(marker_x, rect.top() - 2.0),
                pos2(marker_x, rect.bottom() + 2.0),
            ],
            Stroke::new(1.5, theme.text),
        );
    }
}

fn decimate(points: &[RoutePoint], max_points: usize) -> Vec<RoutePoint> {
    if points.len() <= max_points || max_points < 2 {
        return points.to_vec();
    }
    let stride = points.len().div_ceil(max_points - 1);
    let mut result = points.iter().step_by(stride).copied().collect::<Vec<_>>();
    if result.last() != points.last()
        && let Some(last) = points.last().copied()
    {
        result.push(last);
    }
    result
}

fn format_duration(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}
