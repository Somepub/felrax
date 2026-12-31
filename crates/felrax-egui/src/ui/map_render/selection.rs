//! Map selection overlay rendering.

use crate::ui::app::FelraxUi;
use crate::ui::components::{
    UiTheme,
    tokens::{
        MAP_POINT_SELECTION_HALO_W, MAP_POINT_SELECTION_STROKE_W, MAP_SELECTION_HALO_W,
        MAP_SELECTION_STROKE_W,
    },
};
use eframe::egui::{Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};
use felrax_core::map::PliSymbolAppearance;
use felrax_core::ui_profile;
use felrax_core::{
    felrax_message::feature::Geom as FeatureGeom,
    map::{MapObjectInfo, MapObjectPayload, MapSymbolSize, lat_lon_to_web_mercator},
    profile::PliSymbolStyle,
};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2, Vector2};
use std::sync::Arc;

#[cfg(feature = "milgraphics")]
use felrax_core::{
    map::{MilGraphicRenderSource, milgraphic_resolution},
    milgraphics::{Cp, MilGraphicOptions},
};

const SELECTION_RENDER_SNAPSHOT_ID: &str = "felrax_selection_render_snapshot";

impl FelraxUi {
    // Resolve once per UI pass so a location update between the highlight and
    // the radial menu cannot move one independently of the other.
    pub(crate) fn selected_pli_point(&self, ui: &Ui, uid: &str) -> Option<Point2> {
        let id = ui.make_persistent_id(("pli_selection_point", uid));
        let pass = ui.ctx().cumulative_pass_nr();
        let cached = ui.ctx().data(|data| data.get_temp::<(u64, Point2)>(id));
        if let Some((previous, point)) = cached
            && previous == pass
        {
            return Some(point);
        }
        let current = self
            .runtime
            .renderer()
            .try_read()
            .ok_or("renderer is busy")
            .and_then(|renderer| renderer.pli.try_selection_point(uid));
        if let Ok(current) = current {
            ui.ctx().data_mut(|data| {
                if let Some(point) = current {
                    data.insert_temp(id, (pass, point));
                } else {
                    data.remove::<(u64, Point2)>(id);
                }
            });
            return current;
        }
        ui.ctx()
            .request_repaint_after(web_time::Duration::from_millis(16));
        cached.map(|(_, point)| point)
    }

    pub(crate) fn self_marker_screen_points(&self, ui: &Ui) -> Option<[Pos2; 4]> {
        if !self.map_objects.pli_visible() {
            return None;
        }
        let id = ui.make_persistent_id("rendered_self_arrow");
        let current = self
            .runtime
            .renderer()
            .try_read()
            .ok_or("renderer is busy")
            .and_then(|renderer| renderer.self_marker.try_selection_geometry());
        let geometry = if let Ok(current) = current {
            ui.ctx().data_mut(|data| {
                if let Some(current) = current {
                    data.insert_temp(id, current);
                } else {
                    data.remove::<(Point2, [(f32, f32); 4])>(id);
                }
            });
            current
        } else {
            ui.ctx()
                .request_repaint_after(web_time::Duration::from_millis(16));
            ui.ctx().data(|data| data.get_temp(id))
        };
        let (point, offsets) = geometry?;
        let screen = self.map_state.last_rendered_view()?.map_to_screen(point)?;
        let center = self.map_rect.min + vec2(screen.x() as f32, screen.y() as f32);
        Some(offsets.map(|(x, y)| {
            center
                + vec2(x, y)
                    * MapSymbolSize::GpsMarker.render_points()
                    * self.marker_sizes.scale(self.marker_sizes.own)
        }))
    }

    pub(crate) fn paint_selection_highlights(
        &self,
        ui: &mut Ui,
        text_bounds: &std::collections::HashMap<String, [f32; 4]>,
        arrow: Option<[Pos2; 4]>,
    ) {
        let snapshot_id = ui.make_persistent_id(SELECTION_RENDER_SNAPSHOT_ID);
        let cached = ui
            .ctx()
            .data(|data| data.get_temp::<SelectionRenderSnapshot>(snapshot_id));
        let pending_hit_test = self
            .selection_ui
            .pending_selection_position
            .try_read()
            .map(|position| *position)
            .unwrap_or_else(|| {
                cached
                    .as_ref()
                    .filter(|snapshot| snapshot.hit_test_pending)
                    .and_then(|snapshot| snapshot.pending_position)
            });
        // Hide the old highlight while the new hit test is pending.
        let info_uid = pending_hit_test
            .is_none()
            .then(|| self.object_info.active_uid().map(str::to_owned))
            .flatten();
        let dpi = self
            .map_state
            .last_rendered_view()
            .map_or(ui.ctx().pixels_per_point(), |view| view.dpi_scale_factor());
        let updated = (|| {
            let mut uids = if pending_hit_test.is_some() {
                Vec::new()
            } else {
                self.selection_ui
                    .selected_features
                    .try_read()
                    .map(|uids| uids.clone())
                    .or_else(|| {
                        cached
                            .as_ref()
                            .map(|snapshot| snapshot.selected_uids.clone())
                    })?
            };
            if let Some(uid) = info_uid
                && !uids.contains(&uid)
            {
                uids.push(uid);
            }
            let selected: Vec<SelectedRenderObject> =
                if let Some(objects) = self.selection_ui.object_info.try_read() {
                    uids.iter()
                        .filter_map(|uid| {
                            let (info, revision) = objects.get_with_revision(uid)?;
                            // Reuse unchanged snapshots to avoid cloning geometry each frame.
                            Some(
                                cached
                                    .as_ref()
                                    .and_then(|snapshot| {
                                        snapshot.selected.iter().find(|previous| {
                                            previous.info.object_id == *uid
                                                && previous.revision == revision
                                                && previous.dpi == dpi
                                                && previous.marker_sizes == self.marker_sizes
                                        })
                                    })
                                    .cloned()
                                    .unwrap_or_else(|| SelectedRenderObject {
                                        revision,
                                        info: Arc::new(info.clone()),
                                        marker_sizes: self.marker_sizes,
                                        symbol_bounds: Default::default(),
                                        #[cfg(feature = "milgraphics")]
                                        graphic: Default::default(),
                                        dpi,
                                    }),
                            )
                        })
                        .collect()
                } else {
                    cached
                        .as_ref()
                        .map(|snapshot| {
                            snapshot
                                .selected
                                .iter()
                                .filter(|previous| uids.contains(&previous.info.object_id))
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default()
                };
            let selection_position = self
                .selection_ui
                .selection_screen_position
                .try_read()
                .map(|position| *position)
                .unwrap_or_else(|| {
                    cached
                        .as_ref()
                        .and_then(|snapshot| snapshot.pending_position)
                });
            let pending_position = pending_hit_test.or_else(|| {
                (selected.len() < uids.len())
                    .then_some(selection_position)
                    .flatten()
            });
            Some(SelectionRenderSnapshot {
                selected_uids: uids,
                selected,
                pending_position,
                hit_test_pending: pending_hit_test.is_some(),
            })
        })();
        let snapshot = if let Some(snapshot) = updated {
            if snapshot.hit_test_pending || snapshot.selected.len() < snapshot.selected_uids.len() {
                ui.ctx()
                    .request_repaint_after(web_time::Duration::from_millis(16));
            }
            ui.ctx().data_mut(|data| {
                data.insert_temp(snapshot_id, snapshot.clone());
            });
            snapshot
        } else {
            ui.ctx()
                .request_repaint_after(web_time::Duration::from_millis(16));
            let Some(cached) = cached else {
                return;
            };
            cached
        };
        let selected = &snapshot.selected;

        if selected.is_empty()
            && snapshot.selected_uids.is_empty()
            && snapshot.pending_position.is_none()
        {
            return;
        }

        let view = self.map_state.last_rendered_view().cloned();
        let Some(view) = view else {
            ui.ctx()
                .request_repaint_after(web_time::Duration::from_millis(16));
            return;
        };
        let theme = UiTheme::tactical_dark();
        let accent = theme.map.selection;
        if (snapshot.hit_test_pending || selected.len() < snapshot.selected_uids.len())
            && let Some(position) = snapshot.pending_position
        {
            let center = self.map_rect.min + vec2(position.x() as f32, position.y() as f32);
            ui.painter().circle_stroke(
                center,
                15.0,
                Stroke::new(MAP_POINT_SELECTION_HALO_W, theme.map.selection_halo),
            );
            ui.painter().circle_stroke(
                center,
                15.0,
                Stroke::new(MAP_POINT_SELECTION_STROKE_W, accent),
            );
        }
        let map_point_to_screen = |point: Point2| {
            view.map_to_screen(point)
                .map(|point| self.map_rect.min + vec2(point.x() as f32, point.y() as f32))
        };
        let lat_lon_to_screen =
            |lat: f64, lon: f64| map_point_to_screen(lat_lon_to_web_mercator(lat, lon));

        let mut self_selected = false;
        for selected in selected {
            let info = &selected.info;
            match &info.payload {
                MapObjectPayload::SelfMarker(_) => self_selected = true,
                MapObjectPayload::Pli(pli) => {
                    if let Some(center) = self
                        .selected_pli_point(ui, &info.object_id)
                        .and_then(map_point_to_screen)
                    {
                        let appearance = PliSymbolAppearance::from_wire(
                            pli.symbol_style,
                            pli.symbol_sidc.clone(),
                            pli.symbol_icon.clone(),
                        );
                        let style = appearance.style;
                        let team_scale = self.marker_sizes.scale(self.marker_sizes.team);
                        match style {
                            PliSymbolStyle::Hexagon => {
                                let size = MapSymbolSize::PliHexagon.display_points() * team_scale;
                                let points = (0..6)
                                    .map(|index| {
                                        let angle = index as f32 * std::f32::consts::TAU / 6.0;
                                        center + vec2(angle.cos(), angle.sin()) * size
                                    })
                                    .collect::<Vec<_>>();
                                paint_selected_marker_polygon(ui, &points, theme);
                            }
                            PliSymbolStyle::Dot => {
                                let radius = MapSymbolSize::PliDot.display_points() * team_scale;
                                ui.painter().circle_stroke(
                                    center,
                                    radius,
                                    Stroke::new(
                                        MAP_POINT_SELECTION_HALO_W,
                                        theme.map.selection_halo,
                                    ),
                                );
                                ui.painter().circle_stroke(
                                    center,
                                    radius,
                                    Stroke::new(MAP_POINT_SELECTION_STROKE_W, accent),
                                );
                            }
                            PliSymbolStyle::Milsymbol => {
                                let bounds = selected.symbol_bounds.get_or_init(|| {
                                    let size = f64::from(
                                        MapSymbolSize::PliMilSymbol.render_points()
                                            * team_scale
                                            * dpi,
                                    );
                                    let symbol = felrax_core::milsymbol::MilSymbol::with_options(
                                        &appearance.milsymbol_sidc,
                                        felrax_core::milsymbol::MilSymbolOptions {
                                            size,
                                            ..Default::default()
                                        },
                                    );
                                    symbol_bounds(&symbol, dpi)
                                });
                                paint_selected_frame(
                                    ui,
                                    bounds
                                        .translate(center.to_vec2())
                                        .expand(MAP_SELECTION_HALO_W),
                                    theme,
                                );
                            }
                            PliSymbolStyle::PhosphorIcon | PliSymbolStyle::VehicleModel => {
                                let size = match style {
                                    PliSymbolStyle::VehicleModel => {
                                        MapSymbolSize::PliVehicleModel.display_points() * team_scale
                                    }
                                    _ => {
                                        MapSymbolSize::PliPhosphorIcon.display_points() * team_scale
                                    }
                                };
                                paint_selected_frame(
                                    ui,
                                    Rect::from_center_size(center, vec2(size, size)),
                                    theme,
                                );
                            }
                        }
                    }
                }
                MapObjectPayload::Feature(feature) => match feature.geom.as_ref() {
                    Some(FeatureGeom::Circle(circle)) => {
                        if let Some(pos) = &feature.pos {
                            let center_map = lat_lon_to_web_mercator(pos.lat, pos.lon);
                            if let (Some(center), Some(edge)) = (
                                map_point_to_screen(center_map),
                                map_point_to_screen(
                                    center_map + Vector2::new(circle.radius_m, 0.0),
                                ),
                            ) {
                                let radius = center.distance(edge).max(0.5);
                                ui.painter().circle_stroke(
                                    center,
                                    radius,
                                    Stroke::new(
                                        MAP_POINT_SELECTION_HALO_W,
                                        theme.map.selection_halo,
                                    ),
                                );
                                ui.painter().circle_stroke(
                                    center,
                                    radius,
                                    Stroke::new(MAP_POINT_SELECTION_STROKE_W, accent),
                                );
                            }
                        }
                    }
                    Some(FeatureGeom::Rectangle(rectangle)) => {
                        if let Some(pos) = &feature.pos {
                            let center = lat_lon_to_web_mercator(pos.lat, pos.lon);
                            let half_w = rectangle.width_m * 0.5;
                            let half_h = rectangle.height_m * 0.5;
                            let corners = [
                                center + Vector2::new(-half_w, -half_h),
                                center + Vector2::new(-half_w, half_h),
                                center + Vector2::new(half_w, half_h),
                                center + Vector2::new(half_w, -half_h),
                            ];
                            let points = corners
                                .iter()
                                .filter_map(|corner| map_point_to_screen(*corner))
                                .collect::<Vec<_>>();
                            paint_selected_polygon(ui, &points, theme);
                        }
                    }
                    Some(FeatureGeom::Drawing(_)) => {
                        if let Some((min, max)) = info.projected_bounds() {
                            let corners = [
                                min,
                                Point2::new(min.x(), max.y()),
                                max,
                                Point2::new(max.x(), min.y()),
                            ];
                            let points = corners
                                .iter()
                                .filter_map(|corner| map_point_to_screen(*corner))
                                .collect::<Vec<_>>();
                            paint_selected_polygon(ui, &points, theme);
                        }
                    }
                    #[cfg(feature = "milgraphics")]
                    Some(FeatureGeom::Milgraphic(graphic)) => {
                        let resolution = milgraphic_resolution(&view);
                        let source = selected.graphic.get_or_init(|| {
                            let control_points = graphic
                                .control_points
                                .iter()
                                .map(|point| {
                                    let projected = lat_lon_to_web_mercator(point.lat, point.lon);
                                    Cp::new(projected.x(), -projected.y())
                                })
                                .collect::<Vec<_>>();
                            if control_points.is_empty() {
                                return None;
                            }
                            MilGraphicRenderSource::new(
                                graphic.sidc.clone(),
                                control_points,
                                MilGraphicOptions {
                                    drawing_resolution: Some(graphic.drawing_resolution),
                                    width: Some(graphic.width),
                                    ..Default::default()
                                },
                                resolution,
                            )
                        });
                        if let Some(source) = source {
                            if source.follows_resolution() {
                                source.set_resolution(resolution);
                            }
                            let points = source
                                .drawn()
                                .corners()
                                .iter()
                                .filter_map(|corner| map_point_to_screen(*corner))
                                .collect::<Vec<_>>();
                            paint_selected_polygon(ui, &points, theme);
                        }
                    }
                    #[cfg(not(feature = "milgraphics"))]
                    Some(FeatureGeom::Milgraphic(_)) => {}
                    Some(FeatureGeom::Dot(_)) => {
                        if let Some(pos) = &feature.pos
                            && let Some(center) = lat_lon_to_screen(pos.lat, pos.lon)
                        {
                            let radius = MapSymbolSize::PliDot.render_points()
                                * self.marker_sizes.scale(self.marker_sizes.dots);
                            ui.painter().circle_stroke(
                                center,
                                radius,
                                Stroke::new(MAP_SELECTION_HALO_W, theme.map.selection_halo),
                            );
                            ui.painter().circle_stroke(
                                center,
                                radius,
                                Stroke::new(MAP_POINT_SELECTION_STROKE_W, accent),
                            );
                        }
                    }
                    Some(FeatureGeom::Milsymbol(ms)) => {
                        if let Some((lat, lon)) = info.position()
                            && let Some(center) = lat_lon_to_screen(lat, lon)
                        {
                            let bounds = selected.symbol_bounds.get_or_init(|| {
                                let size = f64::from(
                                    MapSymbolSize::FeatureMilSymbol.render_points()
                                        * dpi
                                        * self.marker_sizes.symbol_scale(&ms.sidc),
                                );
                                let symbol = felrax_core::map::feature_milsymbol(ms, size);
                                symbol_bounds(&symbol, dpi)
                            });
                            paint_selected_frame(
                                ui,
                                bounds
                                    .translate(center.to_vec2())
                                    .expand(MAP_SELECTION_HALO_W),
                                theme,
                            );
                        }
                    }
                    Some(FeatureGeom::PhosphorIcon(icon)) => {
                        if let Some((lat, lon)) = info.position()
                            && let Some(center) = lat_lon_to_screen(lat, lon)
                        {
                            let size = MapSymbolSize::render_points_at_points(
                                MapSymbolSize::phosphor_icon_points(icon.size_points),
                            ) * self.marker_sizes.icon_scale(&icon.name)
                                * MapSymbolSize::FeatureIconSelectionScale.points();
                            paint_selected_frame(
                                ui,
                                Rect::from_center_size(center, vec2(size, size)),
                                theme,
                            );
                        }
                    }
                    Some(FeatureGeom::Image(image)) => {
                        if image.show_on_map {
                            if let Some((min, max)) = info.projected_bounds() {
                                let corners = [
                                    min,
                                    Point2::new(min.x(), max.y()),
                                    max,
                                    Point2::new(max.x(), min.y()),
                                ];
                                let points = corners
                                    .iter()
                                    .filter_map(|corner| map_point_to_screen(*corner))
                                    .collect::<Vec<_>>();
                                paint_selected_polygon(ui, &points, theme);
                            }
                        } else if let Some((lat, lon)) = info.position()
                            && let Some(center) = lat_lon_to_screen(lat, lon)
                        {
                            let icon_size = MapSymbolSize::FeatureImageIcon.display_points()
                                * self.marker_sizes.scale(self.marker_sizes.photos);
                            paint_selected_frame(
                                ui,
                                Rect::from_center_size(center, vec2(icon_size, icon_size)),
                                theme,
                            );
                        }
                    }
                    Some(FeatureGeom::Text(_)) => {
                        if let Some((lat, lon)) = info.position()
                            && let Some(center) = lat_lon_to_screen(lat, lon)
                            && let Some(&[left, top, right, bottom]) =
                                text_bounds.get(&info.object_id)
                        {
                            paint_selected_frame(
                                ui,
                                Rect::from_min_max(
                                    center + vec2(left, top),
                                    center + vec2(right, bottom),
                                ),
                                theme,
                            );
                        }
                    }
                    None => {
                        if let Some((lat, lon)) = info.position()
                            && let Some(center) = lat_lon_to_screen(lat, lon)
                        {
                            paint_selected_frame(
                                ui,
                                Rect::from_center_size(center, vec2(40.0, 30.0)),
                                theme,
                            );
                        }
                    }
                },
            }
        }
        // Galileo owns the marker fill and normal outline. Only overlay the
        // selection stroke, since Android can present the map a frame behind egui.
        if self_selected && let Some(points) = arrow {
            paint_selected_marker_polygon(ui, &points, theme);
        }
    }
}

#[derive(Clone)]
struct SelectionRenderSnapshot {
    selected_uids: Vec<String>,
    selected: Vec<SelectedRenderObject>,
    pending_position: Option<Point2>,
    hit_test_pending: bool,
}

#[derive(Clone)]
struct SelectedRenderObject {
    revision: u64,
    info: Arc<MapObjectInfo>,
    dpi: f32,
    marker_sizes: felrax_core::map::MarkerSizes,
    symbol_bounds: Arc<std::sync::OnceLock<Rect>>,
    #[cfg(feature = "milgraphics")]
    graphic: Arc<std::sync::OnceLock<Option<MilGraphicRenderSource>>>,
}

fn paint_selected_frame(ui: &Ui, rect: Rect, theme: UiTheme) {
    ui.painter().rect_stroke(
        rect,
        0.0,
        Stroke::new(MAP_SELECTION_HALO_W, theme.map.selection_halo),
        eframe::egui::StrokeKind::Inside,
    );
    ui.painter().rect_stroke(
        rect,
        0.0,
        Stroke::new(MAP_SELECTION_STROKE_W, theme.map.selection),
        eframe::egui::StrokeKind::Inside,
    );
}

fn paint_selected_polygon(ui: &Ui, points: &[eframe::egui::Pos2], theme: UiTheme) {
    if points.len() < 3 {
        return;
    }
    ui.painter().add(Shape::closed_line(
        points.to_vec(),
        Stroke::new(MAP_SELECTION_HALO_W, theme.map.selection_halo),
    ));
    ui.painter().add(Shape::closed_line(
        points.to_vec(),
        Stroke::new(MAP_SELECTION_STROKE_W, theme.map.selection),
    ));
}

fn paint_selected_marker_polygon(ui: &Ui, points: &[eframe::egui::Pos2], theme: UiTheme) {
    if points.len() < 3 {
        return;
    }

    let (halo_width, accent_width) = if ui_profile::compact_ui() {
        (2.0, 1.0)
    } else {
        (5.0, 2.0)
    };

    ui.painter().add(Shape::closed_line(
        points.to_vec(),
        Stroke::new(halo_width, theme.map.selection_halo),
    ));
    ui.painter().add(Shape::closed_line(
        points.to_vec(),
        Stroke::new(accent_width, theme.map.selection),
    ));
}

fn symbol_bounds(symbol: &felrax_core::milsymbol::MilSymbol, dpi: f32) -> Rect {
    let (x, y) = symbol.anchor();
    Rect::from_min_size(
        pos2(-x as f32 / dpi, -y as f32 / dpi),
        vec2(symbol.width().ceil() as f32, symbol.height().ceil() as f32) / dpi,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use felrax_core::milsymbol::{MilSymbol, MilSymbolOptions, TextFields};

    #[test]
    fn military_frame_includes_asymmetric_labels_at_high_dpi() {
        let symbol = MilSymbol::with_options(
            "SFGP------*****",
            MilSymbolOptions {
                size: 64.,
                text_fields: TextFields {
                    unique_designation: Some("BRAVO 123".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        let bounds = symbol_bounds(&symbol, 2.);
        assert!(bounds.width() > 32.);
        assert!(bounds.center().x.abs() > 1.);
        let (x, y) = symbol.anchor();
        assert_eq!(bounds.min, pos2(-x as f32 / 2., -y as f32 / 2.));
        assert_eq!(
            bounds.size(),
            vec2(symbol.width().ceil() as f32, symbol.height().ceil() as f32) / 2.
        );
    }
}
