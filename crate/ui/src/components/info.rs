use eframe::egui::{
    Align, Align2, Area, Color32, CornerRadius, Frame, Id, Layout, Margin, RichText, Ui,
};
use felrax_core::{device::Device, gps::GpsLocation};

pub struct Info<'a> {
    gps: &'a GpsLocation,
    device: Device,
}

impl<'a> Info<'a> {
    pub fn new(gps: &'a GpsLocation, device: Device) -> Self {
        Self { gps, device }
    }

    pub fn show(self, ui: &mut Ui) {
        Area::new(Id::new("info_panel"))
            .anchor(Align2::RIGHT_BOTTOM, [-5.5, -64.00])
            .interactable(false)
            .show(ui.ctx(), |ui| {
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 160))
                    .corner_radius(CornerRadius::same(6.0 as u8))
                    .inner_margin(Margin::symmetric(5 as i8, 4 as i8))
                    .show(ui, |ui| {
                        ui.set_width(120.0);

                        // TODO:: Maybe no clone or clone with Arc?
                        self.row(ui, "Callsign", self.device.callsign.clone());

                        self.row(ui, "LAT", format!("{:.6}", self.gps.latitude));
                        self.row(ui, "LON", format!("{:.6}", self.gps.longitude));

                        self.row(
                            ui,
                            "SPD",
                            self.gps
                                .speed
                                .map(|v| format!("{:.1} km/h", v * 3.6))
                                .unwrap_or_else(|| "—".into()),
                        );

                        self.row(
                            ui,
                            "ALT",
                            self.gps
                                .altitude
                                .map(|v| format!("{:.0} m", v))
                                .unwrap_or_else(|| "—".into()),
                        );
                    });
            });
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
