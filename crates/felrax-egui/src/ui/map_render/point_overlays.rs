use crate::ui::{
    app::FelraxUi,
    components::{UiTheme, paint_named_phosphor_icon},
};
use eframe::egui::{Align2, Color32, FontId, Pos2, Ui, pos2, vec2};
use felrax_core::{
    felrax_message::feature::Geom,
    map::{MapObjectPayload, MapSymbolSize, MarkerLabelSize, lat_lon_to_web_mercator},
};
use galileo_types::cartesian::CartesianPoint2d as _;

impl FelraxUi {
    pub(crate) fn paint_point_overlays(&self, ui: &mut Ui) {
        if !self.map_objects.markers_visible() {
            return;
        }

        let theme = UiTheme::tactical_dark();
        let overlays = {
            let state = self.runtime.map_state();
            let state = state.read();
            let hidden = state.hidden_feature_uids.read();
            let objects = state.object_info.read();
            objects
                .point_overlays()
                .filter(|info| !hidden.contains(&info.object_id))
                .filter_map(|info| {
                    let MapObjectPayload::Feature(feature) = &info.payload else {
                        return None;
                    };
                    let position = feature.pos.as_ref()?;
                    let color = feature
                        .style
                        .as_ref()
                        .and_then(|style| style.rgba.as_ref())
                        .map(|rgba| {
                            Color32::from_rgba_unmultiplied(
                                rgba.r as u8,
                                rgba.g as u8,
                                rgba.b as u8,
                                rgba.a as u8,
                            )
                        })
                        .unwrap_or(theme.text);
                    match feature.geom.as_ref()? {
                        Geom::PhosphorIcon(icon) => Some(PointOverlay::Phosphor {
                            latitude: position.lat,
                            longitude: position.lon,
                            name: icon.name.clone(),
                            label: icon.label.clone(),
                            label_color: icon
                                .label_rgba
                                .as_ref()
                                .map(rgba_color)
                                .unwrap_or(theme.text),
                            label_size: MarkerLabelSize::from_wire_value(icon.label_size),
                            color,
                        }),
                        Geom::Text(text) => Some(PointOverlay::Text {
                            latitude: position.lat,
                            longitude: position.lon,
                            value: text.value.clone(),
                            size: MarkerLabelSize::from_wire_value(text.size),
                            color,
                        }),
                        _ => None,
                    }
                })
                .collect::<Vec<_>>()
        };
        if overlays.is_empty() {
            return;
        }

        let map = self.map_state.map();
        for overlay in overlays {
            let (latitude, longitude) = overlay.position();
            let Some(screen) = map
                .view()
                .map_to_screen(lat_lon_to_web_mercator(latitude, longitude))
            else {
                continue;
            };
            let center = self.map_rect.min + vec2(screen.x() as f32, screen.y() as f32);
            if !self.map_rect.contains(center) {
                continue;
            }
            match overlay {
                PointOverlay::Phosphor {
                    name,
                    label,
                    label_color,
                    label_size,
                    color,
                    ..
                } => {
                    let icon_size = MapSymbolSize::FeatureMilSymbol.points() * 1.25;
                    paint_named_phosphor_icon(ui, center, &name, color, icon_size);
                    if !label.trim().is_empty() {
                        let display = felrax_core::text::ellipsize(
                            &label,
                            felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS,
                        );
                        paint_outlined_text(
                            ui,
                            pos2(center.x, center.y - icon_size * 0.72),
                            &display,
                            label_color,
                            label_size.points(),
                        );
                    }
                }
                PointOverlay::Text {
                    value, color, size, ..
                } if !value.trim().is_empty() => {
                    let display = felrax_core::text::ellipsize(
                        &value,
                        felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS,
                    );
                    paint_outlined_text(ui, center, &display, color, size.points());
                }
                PointOverlay::Text { .. } => {}
            }
        }
    }
}

enum PointOverlay {
    Phosphor {
        latitude: f64,
        longitude: f64,
        name: String,
        label: String,
        label_color: Color32,
        label_size: MarkerLabelSize,
        color: Color32,
    },
    Text {
        latitude: f64,
        longitude: f64,
        value: String,
        size: MarkerLabelSize,
        color: Color32,
    },
}

impl PointOverlay {
    fn position(&self) -> (f64, f64) {
        match self {
            Self::Phosphor {
                latitude,
                longitude,
                ..
            }
            | Self::Text {
                latitude,
                longitude,
                ..
            } => (*latitude, *longitude),
        }
    }
}

fn rgba_color(rgba: &felrax_core::felrax_message::Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba.r as u8, rgba.g as u8, rgba.b as u8, rgba.a as u8)
}

fn paint_outlined_text(ui: &Ui, center: Pos2, text: &str, color: Color32, size: f32) {
    let font = FontId::proportional(size);
    for offset in [
        vec2(-1.0, 0.0),
        vec2(1.0, 0.0),
        vec2(0.0, -1.0),
        vec2(0.0, 1.0),
    ] {
        ui.painter().text(
            center + offset,
            Align2::CENTER_BOTTOM,
            text,
            font.clone(),
            Color32::BLACK,
        );
    }
    ui.painter()
        .text(center, Align2::CENTER_BOTTOM, text, font, color);
}
