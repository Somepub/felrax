//! Map selection overlay rendering.

use felrax_core::text::ellipsize;

use felrax_core::map::PliSymbolAppearance;
use felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS;

use crate::ui::app::FelraxUi;
use crate::ui::components::{UiTheme, tokens::*};
use eframe::egui::{FontId, Rect, Shape, Stroke, Ui, pos2, vec2};
#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::{Cp, MilGraphic as RenderMilGraphic};
use felrax_core::ui_profile;
use felrax_core::{
    felrax_message::feature::Geom as FeatureGeom,
    map::{
        MapObjectInfo, MapObjectPayload, MapSymbolSize, MarkerLabelSize, lat_lon_to_web_mercator,
    },
    profile::PliSymbolStyle,
};
use galileo_types::cartesian::CartesianPoint2d as _;
#[cfg(feature = "milgraphics")]
use galileo_types::cartesian::Point2;
use std::sync::Arc;

const SELECTION_RENDER_SNAPSHOT_ID: &str = "felrax_selection_render_snapshot";

impl FelraxUi {
    pub(crate) fn paint_selection_highlights(&self, ui: &mut Ui) {
        let info_uid = self.object_info.active_uid().map(str::to_owned);
        let snapshot_id = ui.make_persistent_id(SELECTION_RENDER_SNAPSHOT_ID);
        let cached = ui
            .ctx()
            .data(|data| data.get_temp::<SelectionRenderSnapshot>(snapshot_id));
        let updated = {
            let state = self.runtime.map_state();
            state.try_read().and_then(|state| {
                let objects = state.object_info.try_read()?;
                let mut uids = state.selected_features.try_read()?.clone();
                if let Some(uid) = info_uid
                    && !uids.contains(&uid)
                {
                    uids.push(uid);
                }
                let selected = uids
                    .iter()
                    .filter_map(|uid| {
                        let (info, revision) = objects.get_with_revision(uid)?;
                        Some(
                            cached
                                .as_ref()
                                .and_then(|snapshot| {
                                    snapshot.selected.iter().find(|previous| {
                                        previous.info.object_id == *uid
                                            && previous.revision == revision
                                    })
                                })
                                .cloned()
                                .unwrap_or_else(|| SelectedRenderObject {
                                    revision,
                                    info: Arc::new(info.clone()),
                                }),
                        )
                    })
                    .collect::<Vec<_>>();
                let heading = state
                    .current_gps
                    .try_read()?
                    .as_ref()
                    .and_then(|gps| gps.heading_deg)
                    .unwrap_or(0.0)
                    .to_radians();
                Some(SelectionRenderSnapshot {
                    selected_uids: uids,
                    selected,
                    self_heading_rad: heading,
                })
            })
        };
        let snapshot = if let Some(snapshot) = updated {
            if snapshot.selected.len() < snapshot.selected_uids.len() {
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
        let self_heading_rad = snapshot.self_heading_rad;
        if selected.is_empty() {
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
        let map_point_to_screen = |point: galileo_types::cartesian::Point2| {
            view.map_to_screen(point)
                .map(|point| self.map_rect.min + vec2(point.x() as f32, point.y() as f32))
        };
        let lat_lon_to_screen =
            |lat: f64, lon: f64| map_point_to_screen(lat_lon_to_web_mercator(lat, lon));

        for selected in selected {
            let info = &selected.info;
            match &info.payload {
                MapObjectPayload::SelfMarker(pli) => {
                    if let Some(pos) = &pli.pos
                        && let Some(center) = lat_lon_to_screen(pos.lat, pos.lon)
                    {
                        let size = MapSymbolSize::GpsMarker.render_points();
                        let step = std::f64::consts::TAU / 256.0;
                        let angle = (self_heading_rad.rem_euclid(std::f64::consts::TAU) / step)
                            .round()
                            * step;
                        let (sin, cos) = (angle as f32).sin_cos();
                        let points = [
                            vec2(0.0, -size * 1.55),
                            vec2(size * 1.05, size * 1.35),
                            vec2(0.0, size * 1.05),
                            vec2(-size * 1.05, size * 1.35),
                        ]
                        .map(|point| {
                            let rotated =
                                vec2(point.x * cos - point.y * sin, point.x * sin + point.y * cos);
                            center + vec2(rotated.x, -rotated.y)
                        });
                        paint_selected_marker_polygon(ui, &points, theme);
                    }
                }
                MapObjectPayload::Pli(pli) => {
                    if let Some(pos) = &pli.pos
                        && let Some(center) = lat_lon_to_screen(pos.lat, pos.lon)
                    {
                        let style = PliSymbolAppearance::from_wire(
                            pli.symbol_style,
                            pli.symbol_sidc.clone(),
                            pli.symbol_icon.clone(),
                        )
                        .style;
                        match style {
                            PliSymbolStyle::Hexagon => {
                                let size = MapSymbolSize::PliHexagon.display_points();
                                let points = (0..6)
                                    .map(|index| {
                                        let angle = index as f32 * std::f32::consts::TAU / 6.0;
                                        center + vec2(angle.cos(), angle.sin()) * size
                                    })
                                    .collect::<Vec<_>>();
                                paint_selected_marker_polygon(ui, &points, theme);
                            }
                            PliSymbolStyle::Dot => {
                                let radius = MapSymbolSize::PliDot.display_points();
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
                                let size = MapSymbolSize::PliMilSymbol.display_points();
                                paint_selected_frame(
                                    ui,
                                    Rect::from_center_size(center, vec2(size, size)),
                                    theme,
                                );
                            }
                            PliSymbolStyle::PhosphorIcon | PliSymbolStyle::VehicleModel => {
                                let size = match style {
                                    PliSymbolStyle::VehicleModel => {
                                        MapSymbolSize::PliVehicleModel.display_points()
                                    }
                                    _ => MapSymbolSize::PliPhosphorIcon.display_points(),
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
                                    center_map
                                        + galileo_types::cartesian::Vector2::new(
                                            circle.radius_m,
                                            0.0,
                                        ),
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
                                center + galileo_types::cartesian::Vector2::new(-half_w, -half_h),
                                center + galileo_types::cartesian::Vector2::new(-half_w, half_h),
                                center + galileo_types::cartesian::Vector2::new(half_w, half_h),
                                center + galileo_types::cartesian::Vector2::new(half_w, -half_h),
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
                                galileo_types::cartesian::Point2::new(min.x(), max.y()),
                                max,
                                galileo_types::cartesian::Point2::new(max.x(), min.y()),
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
                        let control_points = graphic
                            .control_points
                            .iter()
                            .map(|point| {
                                let projected = lat_lon_to_web_mercator(point.lat, point.lon);
                                Cp::new(projected.x(), -projected.y())
                            })
                            .collect::<Vec<_>>();
                        if !control_points.is_empty() {
                            let bounds =
                                RenderMilGraphic::new(&graphic.sidc, control_points).bbox();
                            let corners = [
                                Point2::new(bounds.x1(), -bounds.y2()),
                                Point2::new(bounds.x1(), -bounds.y1()),
                                Point2::new(bounds.x2(), -bounds.y1()),
                                Point2::new(bounds.x2(), -bounds.y2()),
                            ];
                            let points = corners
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
                            let radius = MapSymbolSize::FeatureDot.points() * 0.5;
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
                    Some(FeatureGeom::Milsymbol(_)) => {
                        if let Some((lat, lon)) = info.position()
                            && let Some(center) = lat_lon_to_screen(lat, lon)
                        {
                            let size = MapSymbolSize::FeatureMilSymbol.display_points();
                            paint_selected_frame(
                                ui,
                                Rect::from_center_size(center, vec2(size, size)),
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
                            ) * MapSymbolSize::FeatureIconSelectionScale.points();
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
                                    galileo_types::cartesian::Point2::new(min.x(), max.y()),
                                    max,
                                    galileo_types::cartesian::Point2::new(max.x(), min.y()),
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
                            let icon_size = MapSymbolSize::FeatureImageIcon.display_points();
                            paint_selected_frame(
                                ui,
                                Rect::from_center_size(center, vec2(icon_size, icon_size)),
                                theme,
                            );
                        }
                    }
                    Some(FeatureGeom::Text(text)) => {
                        if let Some((lat, lon)) = info.position()
                            && let Some(center) = lat_lon_to_screen(lat, lon)
                        {
                            let display = ellipsize(&text.value, MAP_TEXT_DISPLAY_MAX_CHARS);
                            let galley = ui.painter().layout_no_wrap(
                                display,
                                FontId::proportional(
                                    MarkerLabelSize::from_wire_value(text.size).points(),
                                ),
                                theme.text,
                            );
                            let size = galley.size().max(vec2(8.0, 8.0));
                            let text_rect = Rect::from_min_size(
                                pos2(center.x - size.x * 0.5, center.y - size.y),
                                size,
                            )
                            .expand(3.0);
                            paint_selected_frame(ui, text_rect, theme);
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
    }
}

#[derive(Clone)]
struct SelectionRenderSnapshot {
    selected_uids: Vec<String>,
    selected: Vec<SelectedRenderObject>,
    self_heading_rad: f64,
}

#[derive(Clone)]
struct SelectedRenderObject {
    revision: u64,
    info: Arc<MapObjectInfo>,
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
