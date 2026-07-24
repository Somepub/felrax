#[cfg(any(target_os = "android", feature = "android-preview"))]
use crate::ui::components::DEFAULT_LANDSCAPE_WIDTH_FRACTION;
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use crate::ui::components::DEFAULT_PANEL_W;
use crate::ui::components::tokens::*;
use crate::ui::components::{DEFAULT_PORTRAIT_HEIGHT_FRACTION, UiTheme};
use crate::ui::platform_margin::safe_insets;
use crate::ui::widget_margin::MapWidget;
use eframe::egui::{Align, Align2, Area, CornerRadius, Frame, Id, Layout, Margin, RichText, Ui};
use felrax_core::{platform::gps::GpsStateHandle, profile::Identity};

pub struct Info {
    gps: GpsStateHandle,
    identity: Identity,
}

impl Info {
    pub fn new(gps: GpsStateHandle, identity: Identity) -> Self {
        Self { gps, identity }
    }

    pub fn show(self, ui: &mut Ui, panel_open: bool) {
        let theme = UiTheme::tactical_dark();
        let (_, bottom, _, right) = safe_insets();
        let margins = MapWidget::Info.margins(ui.ctx());
        let content = ui.ctx().content_rect();
        let portrait = content.height() > content.width();
        let compact = cfg!(any(target_os = "android", feature = "android-preview"));
        let (panel_right, panel_bottom) = if panel_open {
            if portrait {
                (0.0, content.height() * DEFAULT_PORTRAIT_HEIGHT_FRACTION)
            } else {
                #[cfg(any(target_os = "android", feature = "android-preview"))]
                let width = content.width() * DEFAULT_LANDSCAPE_WIDTH_FRACTION
                    + margins.landscape_panel_gap;
                #[cfg(not(any(target_os = "android", feature = "android-preview")))]
                let width = DEFAULT_PANEL_W + margins.landscape_panel_gap;
                (width, 0.0)
            }
        } else {
            (0.0, 0.0)
        };
        let bottom_gap = if panel_bottom > 0.0 {
            margins.portrait_panel_gap
        } else {
            margins.bottom
        };
        // The portrait panel already ends above the Android navigation inset.
        // Do not count that inset twice or the widget floats far above the panel.
        let bottom_inset = if panel_bottom > 0.0 { 0.0 } else { bottom };
        let right_inset = if panel_right > 0.0 { 0.0 } else { right };

        Area::new(Id::new("info_panel"))
            .anchor(
                Align2::RIGHT_BOTTOM,
                [
                    -(margins.right + right_inset + panel_right),
                    -(bottom_gap + bottom_inset + panel_bottom),
                ],
            )
            .interactable(false)
            .show(ui.ctx(), |ui| {
                Frame::NONE
                    .fill(theme.info_overlay_bg)
                    .corner_radius(CornerRadius::same(if compact { 4 } else { 6 }))
                    .inner_margin(if compact {
                        Margin::symmetric(3, 2)
                    } else {
                        Margin::symmetric(5, 4)
                    })
                    .show(ui, |ui| {
                        ui.set_width(if compact { 82.0 } else { 120.0 });

                        self.row(ui, theme, "CAL", self.identity.callsign.clone(), compact);

                        let (lat, lon, speed, altitude) = self.gps_values();

                        self.row(ui, theme, "LAT", lat, compact);
                        self.row(ui, theme, "LON", lon, compact);
                        if !compact {
                            self.row(ui, theme, "SPD", speed, false);
                            self.row(ui, theme, "ALT", altitude, false);
                        }
                    });
            });
    }

    fn gps_values(&self) -> (String, String, String, String) {
        let gps = self.gps.read();

        match gps.as_ref() {
            Some(gps) => (
                format!("{:.6}", gps.latitude),
                format!("{:.6}", gps.longitude),
                gps.speed
                    .map(|value| format!("{:.1} km/h", value * 3.6))
                    .unwrap_or_else(|| "—".to_owned()),
                gps.altitude
                    .map(|value| format!("{value:.0} m"))
                    .unwrap_or_else(|| "—".to_owned()),
            ),
            None => (
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
            ),
        }
    }

    fn row(&self, ui: &mut Ui, theme: UiTheme, label: &str, value: String, compact: bool) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(label)
                    .color(theme.info_label)
                    .size(if compact { 8.0 } else { S11 }),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(value)
                        .color(theme.info_value)
                        .size(if compact { 9.0 } else { 13.0 }),
                );
            });
        });
    }
}
