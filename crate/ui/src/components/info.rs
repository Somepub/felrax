use eframe::egui::{
    Align, Align2, Area, Color32, CornerRadius, Frame, Id, Layout, Margin, RichText, Ui,
};
use felrax_core::{device::Device, gps::GpsLocation};
use parking_lot::RwLock;

pub struct Info<'a> {
    gps: Option<&'a RwLock<GpsLocation>>,
    device: Device,
}

impl<'a> Info<'a> {
    pub fn new(gps: Option<&'a RwLock<GpsLocation>>, device: Device) -> Self {
        Self { gps, device }
    }

    pub fn show(self, ui: &mut Ui) {
        let (_, bottom, _, right) = super::safe_insets();

        Area::new(Id::new("info_panel"))
            .anchor(Align2::RIGHT_BOTTOM, [-(5.5 + right), -(64.0 + bottom)])
            .interactable(false)
            .show(ui.ctx(), |ui| {
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 160))
                    .corner_radius(CornerRadius::same(6.0 as u8))
                    .inner_margin(Margin::symmetric(5 as i8, 4 as i8))
                    .show(ui, |ui| {
                        ui.set_width(120.0);

                        // TODO:: Maybe no clone or clone with Arc?
                        self.row(ui, "CAL", self.device.callsign.clone());

                        let (lat_s, lon_s, spd_s, alt_s) = match self.gps.as_ref() {
                            Some(gps_lock) => {
                                let gps = gps_lock.read();
                                (
                                    format!("{:.6}", gps.latitude),
                                    format!("{:.6}", gps.longitude),
                                    gps.speed
                                        .map(|v| format!("{:.1} km/h", v * 3.6))
                                        .unwrap_or_else(|| "—".into()),
                                    gps.altitude
                                        .map(|v| format!("{:.0} m", v))
                                        .unwrap_or_else(|| "—".into()),
                                )
                            }
                            None => ("-".into(), "-".into(), "-".into(), "-".into()),
                        };

                        self.row(ui, "LAT", lat_s);
                        self.row(ui, "LON", lon_s);
                        self.row(ui, "SPD", spd_s);
                        self.row(ui, "ALT", alt_s);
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
