use crate::ui::components::tokens::*;
use crate::ui::platform_margin::safe_insets;
use eframe::egui::{
    Align, Align2, Area, Color32, CornerRadius, Frame, Id, Layout, Margin, RichText, Ui,
};
use felrax_core::{platform::gps::GpsStateHandle, profile::Identity};

pub struct Info {
    gps: GpsStateHandle,
    identity: Identity,
}

impl Info {
    pub fn new(gps: GpsStateHandle, identity: Identity) -> Self {
        Self { gps, identity }
    }

    pub fn show(self, ui: &mut Ui) {
        let (_, bottom, _, right) = safe_insets();

        Area::new(Id::new("info_panel"))
            .anchor(Align2::RIGHT_BOTTOM, [-(5.5 + right), -(64.0 + bottom)])
            .interactable(false)
            .show(ui.ctx(), |ui| {
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 160))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(5, 4))
                    .show(ui, |ui| {
                        ui.set_width(120.0);

                        self.row(ui, "CAL", self.identity.callsign.clone());

                        let (lat, lon, speed, altitude) = self.gps_values();

                        self.row(ui, "LAT", lat);
                        self.row(ui, "LON", lon);
                        self.row(ui, "SPD", speed);
                        self.row(ui, "ALT", altitude);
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

    fn row(&self, ui: &mut Ui, label: &str, value: String) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(label)
                    .color(Color32::from_gray(160))
                    .size(11.0),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(value).color(Color32::WHITE).size(13.0));
            });
        });
    }
}
