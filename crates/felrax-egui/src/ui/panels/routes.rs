use crate::ui::{
    components::{
        ButtonContent, ButtonVariant, ComponentButtons, PanelShell, UiIcon, UiTheme, tokens::*,
    },
    state::{Panel, UiStateHandle},
};
use eframe::egui::{
    Align, Color32, Layout, RichText, ScrollArea, Sense, Shape, Stroke, Ui, pos2, vec2,
};
use felrax_core::{
    map::{MapStateHandle, RendererHandle, RoutePoint, RouteTrack, lat_lon_to_web_mercator},
    profile::ProfileStoreHandle,
    time::format_timestamp_local,
};
use galileo::Map;
use galileo_types::cartesian::CartesianPoint2d as _;

pub struct RoutesPanel {
    menu_state: UiStateHandle,
    map_state: MapStateHandle,
    renderer: RendererHandle,
    profile_store: ProfileStoreHandle,
    selected_uid: Option<String>,
    cursor_at: Option<u64>,
    playback_marker_uid: Option<String>,
}

impl RoutesPanel {
    pub fn new(
        menu_state: UiStateHandle,
        map_state: MapStateHandle,
        renderer: RendererHandle,
        profile_store: ProfileStoreHandle,
    ) -> Self {
        Self {
            menu_state,
            map_state,
            renderer,
            profile_store,
            selected_uid: None,
            cursor_at: None,
            playback_marker_uid: None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().is_open(Panel::Routes) {
            return;
        }

        let tracks = self.tracks();
        if self
            .selected_uid
            .as_ref()
            .is_none_or(|uid| !tracks.iter().any(|track| &track.uid == uid))
        {
            self.selected_uid = tracks.first().map(|track| track.uid.clone());
            self.cursor_at = None;
        }

        let subtitle = if tracks.is_empty() {
            "No tracks".to_owned()
        } else {
            format!("{} {}", tracks.len(), if tracks.len() == 1 { "track" } else { "tracks" })
        };
        let response = PanelShell::new("routes_panel")
            .title("Routes")
            .subtitle(subtitle)
            .icon(UiIcon::Navigation)
            .show(ui, |ui, theme| self.show_body(ui, theme, &tracks));

        if response.close_clicked {
            self.menu_state.write().close_panel(Panel::Routes);
        }
    }

    pub fn paint_overlay(&mut self, ui: &mut Ui, map: &Map, map_rect: eframe::egui::Rect) {
        if !self.menu_state.read().is_open(Panel::Routes) {
            if self.clear_playback_marker() {
                ui.ctx().request_repaint();
            }
            return;
        }
        let Some(uid) = self.selected_uid.as_deref() else {
            return;
        };
        let track = {
            let state = self.map_state.read();
            let routes = state.routes.read();
            routes.get(uid).cloned()
        };
        let Some(track) = track else {
            return;
        };
        let cursor = self.cursor_at.or_else(|| track.end_time());
        let points = visible_points(&track, cursor);
        if points.is_empty() {
            return;
        }
        let playback_point = self.cursor_at.and_then(|cursor| {
            track
                .points()
                .iter()
                .rev()
                .find(|point| point.timestamp <= cursor)
                .copied()
        });
        if let Some(point) = playback_point {
            if self.apply_playback_marker(&track.uid, point) {
                map.redraw();
                ui.ctx().request_repaint();
            }
        } else {
            if self.clear_playback_marker() {
                map.redraw();
                ui.ctx().request_repaint();
            }
        }
        let mut screen_points = Vec::with_capacity(points.len());
        for point in points {
            let Some(screen) = map
                .view()
                .map_to_screen(lat_lon_to_web_mercator(point.latitude, point.longitude))
            else {
                continue;
            };
            screen_points.push(map_rect.min + vec2(screen.x() as f32, screen.y() as f32));
        }
        if screen_points.len() >= 2 {
            ui.painter().with_clip_rect(map_rect).add(Shape::line(
                screen_points.clone(),
                Stroke::new(2.5, Color32::from_rgb(65, 210, 125)),
            ));
        }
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
        log::debug!(
            "Route playback marker uid={} lat={:.7} lon={:.7} moved={} track_changed={}",
            uid,
            point.latitude,
            point.longitude,
            moved,
            track_changed
        );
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
            return renderer
                .pli
                .clear_position_override(&uid, pli.lat, pli.lon);
        }
        true
    }

    fn tracks(&self) -> Vec<RouteTrack> {
        let state = self.map_state.read();
        let routes = state.routes.read();
        let mut tracks = routes.tracks().cloned().collect::<Vec<_>>();
        tracks.sort_by(|left, right| {
            left.callsign
                .to_lowercase()
                .cmp(&right.callsign.to_lowercase())
                .then_with(|| left.uid.cmp(&right.uid))
        });
        tracks
    }

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme, tracks: &[RouteTrack]) {
        if tracks.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(20.0);
                ui.label(RichText::new("No PLI route history yet").color(theme.text_muted));
                ui.label(
                    RichText::new("Accepted location fixes will appear here.")
                        .size(FS)
                        .color(theme.text_muted),
                );
            });
            return;
        }

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for track in tracks {
                let selected = self.selected_uid.as_deref() == Some(track.uid.as_str());
                let label = if track.callsign.trim().is_empty() {
                    track.uid.chars().take(8).collect::<String>()
                } else {
                    track.callsign.clone()
                };
                let detail = format!(
                    "{} points · {} · {:.1} km",
                    track.points().len(),
                    format_duration(track.duration_seconds()),
                    track.distance_meters() / 1000.0
                );
                let text = format!("{label}\n{detail}");
                let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 48.0));
                if ComponentButtons::button(
                    ui,
                    rect,
                    theme,
                    &text,
                    ui.id().with(("route_track", track.uid.as_str())),
                    if selected {
                        ButtonVariant::Selected
                    } else {
                        ButtonVariant::Secondary
                    },
                    ButtonContent::Text,
                    true,
                ) {
                    self.selected_uid = Some(track.uid.clone());
                    self.cursor_at = None;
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
                        now_rect,
                        theme,
                        "Now",
                        ui.id().with("routes_now"),
                        ButtonVariant::Secondary,
                        ButtonContent::Text,
                        true,
                    ) {
                        cursor = end;
                        go_live = true;
                    }
                });
            });
            if go_live {
                self.cursor_at = None;
            } else if start < end && timeline_slider(ui, &mut cursor, start, end, theme) {
                self.cursor_at = Some(cursor);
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
        });
    }
}

fn timeline_slider(ui: &mut Ui, cursor: &mut u64, start: u64, end: u64, theme: UiTheme) -> bool {
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 38.0),
        Sense::click_and_drag(),
    );
    let track = rect.shrink2(vec2(12.0, 0.0));
    let y = track.center().y;
    let fraction = (*cursor).saturating_sub(start) as f32 / (end - start) as f32;
    let knob_x = track.left() + track.width() * fraction.clamp(0.0, 1.0);
    let painter = ui.painter();

    painter.rect_filled(rect, 8.0, theme.secondary);
    painter.line_segment(
        [pos2(track.left(), y), pos2(track.right(), y)],
        Stroke::new(5.0, theme.border),
    );
    painter.line_segment(
        [pos2(track.left(), y), pos2(knob_x, y)],
        Stroke::new(5.0, theme.accent_green),
    );
    for index in 0..=4 {
        let x = track.left() + track.width() * index as f32 / 4.0;
        painter.line_segment(
            [pos2(x, y - 7.0), pos2(x, y + 7.0)],
            Stroke::new(1.0, theme.border_active),
        );
    }
    painter.circle_filled(pos2(knob_x, y), 8.0, theme.accent_green);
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

fn visible_points(track: &RouteTrack, cursor: Option<u64>) -> Vec<RoutePoint> {
    const MAX_RENDER_POINTS: usize = 2_000;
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

fn decimate(points: &[RoutePoint], max_points: usize) -> Vec<RoutePoint> {
    if points.len() <= max_points || max_points < 2 {
        return points.to_vec();
    }
    let stride = points.len().div_ceil(max_points - 1);
    let mut result = points.iter().step_by(stride).copied().collect::<Vec<_>>();
    if result.last() != points.last() {
        if let Some(last) = points.last().copied() {
            result.push(last);
        }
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
