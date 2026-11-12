//! Delivery of map render events to UI state.

use crate::ui::{
    app::FelraxUi,
    components::{ComponentIcons, UiIcon, UiTheme},
};
use eframe::egui::{Color32, Stroke, Ui, vec2};
use felrax_core::map::{MapObjectInfo, MapObjectPayload, lat_lon_to_web_mercator};
use galileo_types::cartesian::CartesianPoint2d as _;

impl FelraxUi {
    pub(crate) fn paint_internal_feature_markers(&self, ui: &mut Ui) {
        let objects = {
            let state = self.runtime.map_state();
            let state = state.read();
            state
                .object_info
                .read()
                .all()
                .filter(|info| {
                    info.internal
                        && info.groups.is_empty()
                        && info.tak_server_ids.is_empty()
                        && matches!(info.payload, MapObjectPayload::Feature(_))
                })
                .cloned()
                .collect::<Vec<MapObjectInfo>>()
        };
        if objects.is_empty() {
            return;
        }

        let map = self.map_state.map();
        let theme = UiTheme::tactical_dark();
        for info in objects {
            let Some((lat, lon)) = info.focus_position() else {
                continue;
            };
            let Some(point) = map.view().map_to_screen(lat_lon_to_web_mercator(lat, lon)) else {
                continue;
            };
            let center =
                self.map_rect.min + vec2(point.x() as f32, point.y() as f32) + vec2(11.0, -11.0);
            ui.painter()
                .circle_filled(center, 8.0, Color32::from_black_alpha(210));
            ui.painter()
                .circle_stroke(center, 8.0, Stroke::new(1.0, theme.danger));
            ComponentIcons::paint(ui, center, UiIcon::CloudOff, theme.danger, 10.5);
        }
    }
}
