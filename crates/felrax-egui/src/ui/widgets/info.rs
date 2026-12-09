//! Info handling for reusable UI widgets.

use crate::ui::components::{
    ComponentIcons, UiIcon, UiTheme, default_portrait_height_fraction, landscape_panel_width,
};
use crate::ui::platform::margin::safe_insets;
use crate::ui::widget_margin::MapWidget;
use eframe::egui::{
    Align, Align2, Area, Color32, CornerRadius, CursorIcon, Frame, Id, Label, Layout, Margin,
    RichText, Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use felrax_core::ui_profile;
use felrax_core::{
    coordinates::{format_coordinates, format_mgrs},
    platform::location::{
        GpsLocation, GpsOrigin, LocationFixState, LocationProviderKind, LocationStatus,
        MAX_ALTITUDE_METERS, MAX_SPEED_METERS_PER_SECOND, MIN_ALTITUDE_METERS,
        MIN_SPEED_METERS_PER_SECOND, within,
    },
    profile::CoordinateFormat,
};

const GPS_ACQUIRE_TIMEOUT_SECONDS: f64 = 12.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum GpsFix {
    None,
    Acquiring,
    Fix,
    Cached,
    Manual,
}

pub struct Info {
    gps: Option<GpsLocation>,
    location_status: LocationStatus,
    location_enabled: bool,
    callsign: String,
    coordinate_format: CoordinateFormat,
    cached: bool,
    map_credits: Vec<MapCredit>,
}

#[derive(Clone)]
pub(crate) struct MapCredit {
    pub(crate) label: String,
    pub(crate) url: Option<String>,
}

impl MapCredit {
    pub(crate) fn label(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            url: None,
        }
    }

    pub(crate) fn link(label: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            url: Some(url.into()),
        }
    }
}

struct StatusRowState<'a> {
    status: &'a LocationStatus,
    fix: GpsFix,
    source: &'a str,
    source_color: Color32,
    compact: bool,
    clickable: bool,
    manual_location: bool,
}

impl Info {
    pub fn new(
        gps: Option<GpsLocation>,
        location_status: LocationStatus,
        location_enabled: bool,
        callsign: impl Into<String>,
        coordinate_format: CoordinateFormat,
        cached: bool,
    ) -> Self {
        Self {
            gps,
            location_status,
            location_enabled,
            callsign: callsign.into(),
            coordinate_format,
            cached,
            map_credits: Vec::new(),
        }
    }

    pub(crate) fn with_map_credits(mut self, credits: Vec<MapCredit>) -> Self {
        self.map_credits = credits;
        self
    }

    pub fn show(
        self,
        ui: &mut Ui,
        panel_open: bool,
        show_overlay: bool,
        manual_location_active: bool,
    ) -> bool {
        if !show_overlay {
            return false;
        }

        let theme = UiTheme::tactical_dark();
        let (_, bottom, _, right) = safe_insets(ui.ctx().pixels_per_point());
        let margins = MapWidget::Info.margins(ui.ctx());
        let content = ui.ctx().content_rect();
        let portrait = content.height() > content.width();
        let compact = ui_profile::compact_ui();
        let (panel_right, panel_bottom) = if panel_open {
            if portrait {
                (0.0, content.height() * default_portrait_height_fraction())
            } else {
                (
                    right + landscape_panel_width(ui.ctx()) + margins.landscape_panel_gap,
                    0.0,
                )
            }
        } else {
            (0.0, 0.0)
        };
        let bottom_gap = if panel_bottom > 0.0 {
            margins.portrait_panel_gap
        } else {
            margins.bottom
        };
        let bottom_inset = if panel_bottom > 0.0 { 0.0 } else { bottom };
        let right_inset = if panel_right > 0.0 { 0.0 } else { right };
        let location = self.gps.as_ref();
        let location_status = &self.location_status;
        let fix = self.gps_fix(ui, location.is_some(), self.cached, manual_location_active);
        let manual_location = manual_location_active
            || location.is_some_and(|location| location.origin == GpsOrigin::Manual);
        let (source, source_color) = location_source(
            location_status.provider,
            location_status.state,
            self.location_enabled,
            manual_location,
        );
        let can_set_manual = location.is_none_or(|gps| gps.origin == GpsOrigin::Manual);

        Area::new(Id::unique("info_panel"))
            .anchor(
                Align2::RIGHT_BOTTOM,
                [
                    -(margins.right + right_inset + panel_right),
                    -(bottom_gap + bottom_inset + panel_bottom),
                ],
            )
            .interactable(
                can_set_manual || self.map_credits.iter().any(|credit| credit.url.is_some()),
            )
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(theme.toolbar_bg)
                    .stroke(Stroke::new(1.0, theme.toolbar_border))
                    .corner_radius(CornerRadius::same(if compact { 10 } else { 12 }))
                    .inner_margin(Margin::ZERO)
                    .show(ui, |ui| {
                        ui.set_width(if compact { 104.0 } else { 148.0 });
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let status_clicked = self.status_row(
                            ui,
                            theme,
                            StatusRowState {
                                status: location_status,
                                fix,
                                source,
                                source_color,
                                compact,
                                clickable: can_set_manual,
                                manual_location,
                            },
                        );

                        let values = gps_values(location, self.coordinate_format);
                        let coordinate_labels = match self.coordinate_format {
                            CoordinateFormat::DecimalDegrees => ("LAT", "LON"),
                            CoordinateFormat::DegreesMinutes => ("LAT", "LON"),
                            CoordinateFormat::Mgrs => ("GRID", "POS"),
                            CoordinateFormat::Utm => ("UTM", "POS"),
                        };
                        if !compact {
                            ui.add_space(5.0);
                        }
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing.y = if compact { 1.0 } else { 4.0 };
                            self.data_row(ui, theme, "CAL", &self.callsign, compact);
                            self.data_row(ui, theme, coordinate_labels.0, &values.0, compact);
                            self.data_row(ui, theme, coordinate_labels.1, &values.1, compact);
                            self.data_row(ui, theme, "SPD", &values.2, compact);
                            self.data_row(ui, theme, "ALT", &values.3, compact);
                        });
                        self.show_map_credits(ui, theme, compact);
                        if !compact {
                            ui.add_space(5.0);
                        }
                        status_clicked
                    })
                    .inner
            })
            .inner
    }

    fn gps_fix(&self, ui: &Ui, has_fix: bool, cached: bool, manual_active: bool) -> GpsFix {
        let id = Id::unique("gps_acquiring_started_at");
        if manual_active {
            return GpsFix::Manual;
        }
        if cached {
            return GpsFix::Cached;
        }
        if has_fix {
            ui.ctx().data_mut(|data| data.remove::<f64>(id));
            return GpsFix::Fix;
        }

        let now = ui.ctx().input(|input| input.time);
        let started = ui.ctx().data_mut(|data| {
            if let Some(started) = data.get_temp::<f64>(id) {
                started
            } else {
                data.insert_temp(id, now);
                now
            }
        });
        if now - started < GPS_ACQUIRE_TIMEOUT_SECONDS {
            ui.ctx().request_repaint();
            GpsFix::Acquiring
        } else {
            GpsFix::None
        }
    }

    fn status_row(&self, ui: &mut Ui, theme: UiTheme, state: StatusRowState<'_>) -> bool {
        let StatusRowState {
            status,
            fix,
            source,
            source_color,
            compact,
            clickable,
            manual_location,
        } = state;
        let height = if compact { 22.0 } else { 34.0 };
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), height),
            if clickable {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if response.hovered() && clickable {
            ui.painter().rect_filled(rect, 0.0, theme.toolbar_hover_bg);
        }
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            Stroke::new(1.0, theme.toolbar_border),
        );

        let (bg, icon) = match fix {
            GpsFix::Fix => (
                Color32::from_rgba_unmultiplied(74, 222, 128, 35),
                UiIcon::Navigation,
            ),
            GpsFix::Cached => (
                Color32::from_rgba_unmultiplied(251, 191, 36, 35),
                UiIcon::Clock,
            ),
            GpsFix::Acquiring => (
                Color32::from_rgba_unmultiplied(251, 191, 36, 35),
                UiIcon::Refresh,
            ),
            GpsFix::None => (theme.danger_bg, UiIcon::Alert),
            GpsFix::Manual => (theme.primary_soft, UiIcon::MapPin),
        };

        let icon_rect = eframe::egui::Rect::from_center_size(
            pos2(
                rect.left() + if compact { 14.0 } else { 20.0 },
                rect.center().y,
            ),
            vec2(
                if compact { 17.0 } else { 24.0 },
                if compact { 17.0 } else { 24.0 },
            ),
        );
        ui.painter()
            .rect_filled(icon_rect, if compact { 4.0 } else { 6.0 }, bg);
        if fix == GpsFix::Acquiring {
            paint_spinning_acquire(ui, icon_rect.center(), source_color, compact);
        } else {
            ComponentIcons::paint(
                ui,
                icon_rect.center(),
                icon,
                source_color,
                if compact { 9.0 } else { 13.0 },
            );
        }
        ui.painter().text(
            pos2(icon_rect.right() + 7.0, rect.center().y),
            Align2::LEFT_CENTER,
            source,
            eframe::egui::FontId::monospace(if compact { 7.0 } else { 10.0 }),
            source_color,
        );
        if clickable {
            ComponentIcons::paint(
                ui,
                pos2(rect.right() - 10.0, rect.center().y),
                UiIcon::MapPin,
                theme.text_muted,
                if compact { 7.0 } else { 10.0 },
            );
        }
        let details = if manual_location {
            "Manual location".to_owned()
        } else {
            format!("{} · {}", status.provider.label(), status.state.label())
        };
        response.on_hover_text(details).clicked()
    }

    fn data_row(&self, ui: &mut Ui, theme: UiTheme, label: &str, value: &str, compact: bool) {
        ui.horizontal(|ui| {
            ui.add_space(if compact { 6.0 } else { 10.0 });
            ui.label(
                RichText::new(label)
                    .strong()
                    .color(theme.info_label.gamma_multiply(0.55))
                    .size(if compact { 6.0 } else { 9.0 }),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(if compact { 6.0 } else { 9.0 });
                ui.label(
                    RichText::new(value)
                        .monospace()
                        .color(if value == "—" {
                            theme.text_muted.gamma_multiply(0.45)
                        } else {
                            theme.info_value.gamma_multiply(0.85)
                        })
                        .size(if compact { 7.0 } else { 10.0 }),
                );
            });
        });
    }

    fn show_map_credits(&self, ui: &mut Ui, theme: UiTheme, compact: bool) {
        ui.add_space(if compact { 3.0 } else { 5.0 });
        ui.separator();
        ui.add_space(if compact { 2.0 } else { 3.0 });

        let line_height = if compact { 9.0 } else { 13.0 };
        let text_size = if compact { 7.0 } else { 10.0 };
        let left_inset = if compact { 8.0 } else { 10.0 };
        let (footer_rect, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), line_height * 2.0),
            Sense::hover(),
        );
        let text_rect = eframe::egui::Rect::from_min_size(
            pos2(footer_rect.left() + left_inset, footer_rect.top()),
            vec2(
                (footer_rect.width() - left_inset).max(0.0),
                footer_rect.height(),
            ),
        );

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::Min)),
            |credits_ui| {
                credits_ui.set_clip_rect(text_rect);
                for row in 0..2 {
                    let row_rect = eframe::egui::Rect::from_min_size(
                        pos2(text_rect.left(), text_rect.top() + line_height * row as f32),
                        vec2(text_rect.width(), line_height),
                    );
                    credits_ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(row_rect)
                            .layout(Layout::left_to_right(Align::Center)),
                        |row_ui| {
                            row_ui.set_clip_rect(row_rect);
                            row_ui.spacing_mut().item_spacing.x = 3.0;
                            let mut row_count = 0;
                            for (index, credit) in self.map_credits.iter().enumerate() {
                                if (row == 0 && index != 0) || (row == 1 && index == 0) {
                                    continue;
                                }
                                if row_count > 0 {
                                    row_ui.add(
                                        Label::new(
                                            RichText::new("·")
                                                .size(text_size)
                                                .color(theme.text_muted),
                                        )
                                        .truncate(),
                                    );
                                }
                                let label = RichText::new(&credit.label)
                                    .size(text_size)
                                    .color(theme.text_muted);
                                let response = row_ui.add(Label::new(label).truncate().sense(
                                    if credit.url.is_some() {
                                        Sense::click()
                                    } else {
                                        Sense::hover()
                                    },
                                ));
                                if let Some(url) = &credit.url {
                                    if response.hovered() {
                                        row_ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    if response.clicked() {
                                        row_ui.ctx().open_url(eframe::egui::OpenUrl::same_tab(url));
                                    }
                                }
                                let _ = response.on_hover_text(&credit.label);
                                row_count += 1;
                            }
                        },
                    );
                }
            },
        );
    }
}

fn location_source(
    provider: LocationProviderKind,
    state: LocationFixState,
    location_enabled: bool,
    manual_location: bool,
) -> (&'static str, Color32) {
    let source = if manual_location {
        "MANUAL"
    } else if !location_enabled || state == LocationFixState::Disabled {
        "OFF"
    } else {
        match (provider, state) {
            (LocationProviderKind::AndroidGps, _) => "GNSS",
            (LocationProviderKind::AndroidNetwork, _) => "NETWORK",
            (LocationProviderKind::WindowsLocation, _) => "WINDOWS API",
            (LocationProviderKind::LinuxGpsd, _) => "GPSD",
            (LocationProviderKind::LinuxLocationApi | LocationProviderKind::NetworkLocation, _) => {
                "NETWORK"
            }
            (LocationProviderKind::SerialGps, _) => "SERIAL",
            (LocationProviderKind::Nmea, _) => "NMEA",
            (LocationProviderKind::Browser, _) => "WEB",
            (LocationProviderKind::External, _) => "EXTERNAL",
            (LocationProviderKind::Unknown, LocationFixState::Searching) => "WAIT",
            (LocationProviderKind::Unknown, LocationFixState::Unavailable) => "NO FIX",
            (LocationProviderKind::Unknown, _) => "UNKNOWN",
        }
    };
    let color = if manual_location {
        Color32::from_rgb(96, 165, 250)
    } else if !location_enabled || state == LocationFixState::Disabled {
        Color32::from_gray(128)
    } else {
        match provider {
            LocationProviderKind::AndroidGps | LocationProviderKind::LinuxGpsd => {
                Color32::from_rgb(74, 222, 128)
            }
            LocationProviderKind::AndroidNetwork
            | LocationProviderKind::LinuxLocationApi
            | LocationProviderKind::NetworkLocation => Color32::from_rgb(56, 189, 248),
            LocationProviderKind::WindowsLocation => Color32::from_rgb(167, 139, 250),
            LocationProviderKind::SerialGps => Color32::from_rgb(250, 204, 21),
            LocationProviderKind::Nmea => Color32::from_rgb(251, 146, 60),
            LocationProviderKind::Browser => Color32::from_rgb(45, 212, 191),
            LocationProviderKind::External => Color32::from_rgb(192, 132, 252),
            LocationProviderKind::Unknown => match state {
                LocationFixState::Searching => Color32::from_rgb(251, 191, 36),
                LocationFixState::Fix => Color32::from_rgb(74, 222, 128),
                LocationFixState::Unavailable => Color32::from_rgb(255, 132, 140),
                LocationFixState::Disabled => Color32::from_gray(128),
            },
        }
    };
    (source, color)
}

fn gps_values(
    gps: Option<&GpsLocation>,
    coordinate_format: CoordinateFormat,
) -> (String, String, String, String) {
    match gps {
        Some(gps) => {
            let (first, second) = match coordinate_format {
                CoordinateFormat::DecimalDegrees => (
                    format!("{:.6}", gps.latitude),
                    format!("{:.6}", gps.longitude),
                ),
                CoordinateFormat::DegreesMinutes => format_coordinates(
                    CoordinateFormat::DegreesMinutes,
                    gps.latitude,
                    gps.longitude,
                )
                .split_once(", ")
                .map(|(first, second)| (first.to_owned(), second.to_owned()))
                .unwrap_or_else(|| ("—".to_owned(), "—".to_owned())),
                CoordinateFormat::Mgrs => format_mgrs(gps.latitude, gps.longitude)
                    .map(|value| {
                        let groups = value.split_whitespace().collect::<Vec<_>>();
                        if groups.len() == 4 {
                            (
                                format!("{} {}", groups[0], groups[1]),
                                format!("{} {}", groups[2], groups[3]),
                            )
                        } else {
                            (value, String::new())
                        }
                    })
                    .unwrap_or_else(|| {
                        (
                            format_coordinates(
                                CoordinateFormat::DecimalDegrees,
                                gps.latitude,
                                gps.longitude,
                            ),
                            String::new(),
                        )
                    }),
                CoordinateFormat::Utm => {
                    format_coordinates(CoordinateFormat::Utm, gps.latitude, gps.longitude)
                        .split_once(" · ")
                        .map(|(first, second)| (first.to_owned(), second.to_owned()))
                        .unwrap_or_else(|| ("—".to_owned(), "—".to_owned()))
                }
            };
            (
                first,
                second,
                format_bounded(
                    gps.speed,
                    MIN_SPEED_METERS_PER_SECOND,
                    MAX_SPEED_METERS_PER_SECOND,
                    1,
                    "m/s",
                ),
                format_bounded(
                    gps.altitude,
                    MIN_ALTITUDE_METERS,
                    MAX_ALTITUDE_METERS,
                    0,
                    "m",
                ),
            )
        }
        None => (
            "—".to_owned(),
            "—".to_owned(),
            "—".to_owned(),
            "—".to_owned(),
        ),
    }
}

fn format_bounded(value: Option<f64>, min: f64, max: f64, decimals: usize, unit: &str) -> String {
    match value {
        Some(value) if within(value, min, max) => format!("{:.*} {}", decimals, value, unit),
        _ => "—".to_owned(),
    }
}

fn paint_spinning_acquire(ui: &Ui, center: eframe::egui::Pos2, color: Color32, compact: bool) {
    use std::f32::consts::{PI, TAU};

    let time = ui.ctx().input(|input| input.time) as f32;
    let radius = if compact { 5.0 } else { 6.0 };
    let start = time * 4.5;
    let points = (0..=12)
        .map(|index| {
            let angle = start + (index as f32 / 12.0) * PI * 1.45;
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect::<Vec<_>>();
    ui.painter()
        .add(eframe::egui::Shape::line(points, Stroke::new(1.8, color)));
    let tail = start + TAU * 0.72;
    ui.painter()
        .circle_filled(center + vec2(tail.cos(), tail.sin()) * radius, 1.4, color);
    ui.ctx().request_repaint();
}
