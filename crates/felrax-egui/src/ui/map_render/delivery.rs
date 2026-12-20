//! Delivery of map render events to UI state.

use crate::ui::{
    app::FelraxUi,
    components::{ComponentIcons, UiIcon, UiTheme},
};
use eframe::egui::{Color32, Id, Stroke, Ui, vec2};
use felrax_core::map::{MapObjectPayload, lat_lon_to_web_mercator};
use galileo_types::cartesian::CartesianPoint2d as _;
use std::sync::Arc;

const INTERNAL_MARKER_POSITIONS_CACHE: &str = "internal_feature_marker_positions";

impl FelraxUi {
    pub(crate) fn paint_internal_feature_markers(
        &self,
        ui: &mut Ui,
        arrow: Option<&[eframe::egui::Pos2; 4]>,
    ) {
        let positions_id = Id::unique(INTERNAL_MARKER_POSITIONS_CACHE);
        let cached_positions = ui
            .ctx()
            .data(|data| data.get_temp::<Arc<Vec<(f64, f64)>>>(positions_id));
        let updated_positions = {
            let state = self.runtime.map_state();
            state
                .try_read()
                .and_then(|state| {
                    state.object_info.try_read().map(|objects| {
                        objects
                            .all()
                            .filter(|info| {
                                info.internal
                                    && info.groups.is_empty()
                                    && info.tak_server_ids.is_empty()
                                    && matches!(info.payload, MapObjectPayload::Feature(_))
                            })
                            .filter_map(|info| info.focus_position())
                            .collect::<Vec<_>>()
                    })
                })
                .map(Arc::new)
        };
        if let Some(positions) = &updated_positions {
            ui.ctx().data_mut(|data| {
                data.insert_temp(positions_id, positions.clone());
            });
        } else {
            ui.ctx().request_repaint();
        }
        let Some(positions) = updated_positions.or(cached_positions) else {
            return;
        };
        let view = self.map_state.last_rendered_view().cloned();
        let Some(view) = view else {
            ui.ctx().request_repaint();
            return;
        };
        let theme = UiTheme::tactical_dark();
        let protected = arrow.map(|points| eframe::egui::Rect::from_points(points).expand(10.));
        for (latitude, longitude) in positions.iter().copied() {
            let Some(point) = view.map_to_screen(lat_lon_to_web_mercator(latitude, longitude))
            else {
                continue;
            };
            let center =
                self.map_rect.min + vec2(point.x() as f32, point.y() as f32) + vec2(11.0, -11.0);
            if protected.is_some_and(|rect| rect.contains(center)) {
                continue;
            }
            ui.painter()
                .circle_filled(center, 8.0, Color32::from_black_alpha(210));
            ui.painter()
                .circle_stroke(center, 8.0, Stroke::new(1.0, theme.danger));
            ComponentIcons::paint(ui, center, UiIcon::CloudOff, theme.danger, 10.5);
        }
    }
}
