use crate::ui::components::{
    UiTheme,
    tokens::{FS, S6},
};
use eframe::egui::{Align, Color32, Layout, RichText, Sense, Stroke, Ui, pos2, vec2};
use felrax_core::map::{
    RoutePoint, RoutePointSource, RoutePointStatus, RouteTrack, route_points_connect,
};
use felrax_core::time::now_ts;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RouteTimeFilter {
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
    pub(super) const ALL: [Self; 8] = [
        Self::All,
        Self::Month,
        Self::Week,
        Self::Day,
        Self::TwelveHours,
        Self::FourHours,
        Self::OneHour,
        Self::ThirtyMinutes,
    ];

    pub(super) const fn label(self) -> &'static str {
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

    pub(super) fn cutoff(self) -> Option<u64> {
        self.seconds()
            .map(|seconds| (now_ts().seconds.max(0) as u64).saturating_sub(seconds))
    }
}

pub(super) fn timeline_slider(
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

pub(super) fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

pub(super) fn time_band_color(
    timestamp: u64,
    start: u64,
    end: u64,
    _filter: RouteTimeFilter,
) -> Color32 {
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

pub(super) fn route_color_window(track: &RouteTrack) -> (u64, u64) {
    let start = track
        .start_time()
        .unwrap_or_else(|| now_ts().seconds.max(0) as u64);
    let end = track
        .end_time()
        .unwrap_or(start)
        .max(start.saturating_add(1));
    (start, end)
}

pub(super) fn route_point_color(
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

pub(super) fn route_point_status_color(status: RoutePointStatus) -> Color32 {
    match status {
        RoutePointStatus::Normal => Color32::from_rgb(100, 220, 145),
        RoutePointStatus::UncertainAccuracy => Color32::from_rgb(245, 176, 65),
        RoutePointStatus::IsolatedJump => Color32::from_rgb(244, 105, 105),
        RoutePointStatus::GapBoundary => Color32::from_rgb(190, 190, 200),
    }
}

pub(super) fn route_source_label(source: RoutePointSource) -> &'static str {
    match source {
        RoutePointSource::Local => "local",
        RoutePointSource::Live => "live",
        RoutePointSource::History => "history",
        RoutePointSource::Cache => "cache",
    }
}

pub(super) fn visible_points(track: &RouteTrack, cursor: Option<u64>) -> Vec<RoutePoint> {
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

pub(super) fn simplify_screen_points(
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

pub(super) fn marker_points(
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

pub(super) fn paint_segment_endpoints(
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

pub(super) fn show_time_legend(
    ui: &mut Ui,
    theme: UiTheme,
    start: u64,
    end: u64,
    cursor: Option<u64>,
) {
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
        show_time_band_row(ui, theme, start, end, cursor);
    });
}

pub(super) fn show_point_quality_legend(ui: &mut Ui, theme: UiTheme) {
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
            ui.horizontal(|ui| {
                let (indicator, _) = ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
                ui.painter().circle_filled(indicator.center(), 3.0, color);
                ui.label(RichText::new(label).size(FS).color(color));
            });
        }
    });
}

fn show_time_band_row(ui: &mut Ui, theme: UiTheme, start: u64, end: u64, cursor: Option<u64>) {
    let height = 16.0;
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
            2.0,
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

pub(super) fn format_duration(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}
