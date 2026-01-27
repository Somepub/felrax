use eframe::egui::{Align2, Area, Color32, Frame, Id, RichText, Ui};
use galileo::{Color, Map};

pub struct ScaleBar;

impl ScaleBar {
    pub fn show(ui: &mut Ui, map: &Map) {
        let res_m_per_px = map.view().resolution();
        let base_px = 120.0f64;
        let meters = res_m_per_px * base_px;
        let km = meters / 1000.0;

        let mut z_level: Option<u32> = None;
        for layer in map.layers().iter() {
            if let Some(schema) = layer.tile_schema() {
                let mut best_z: Option<u32> = None;
                let mut best_diff = f64::INFINITY;
                for z in 0u32..64 {
                    if let Some(lod_res) = schema.lod_resolution(z) {
                        let diff = (lod_res - res_m_per_px).abs();
                        if diff < best_diff {
                            best_diff = diff;
                            best_z = Some(z);
                        }
                    } else {
                        break;
                    }
                }
                if best_z.is_some() {
                    z_level = best_z;
                    break;
                }
            }
        }

        let z = if let Some(z) = z_level {
            z as i32
        } else {
            const TOP_RES: f64 = 156543.03392800014;
            let zoom = (TOP_RES / (res_m_per_px + f64::EPSILON)).log2();
            zoom.round().clamp(0.0, 30.0) as i32
        };

        let text = format!("{:.2} km z{}", km, z);

        Area::new(Id::new("scale_bar_area"))
            .anchor(Align2::LEFT_BOTTOM, [8.0, 8.0])
            .show(ui.ctx(), |ui| {
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 160))
                    .show(ui, |ui| {
                        ui.set_width(90.0);

                        ui.label(RichText::from(&text).color(Color32::WHITE));
                    });
            });
    }
}
