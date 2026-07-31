use crate::map::{
    MapSymbolSize,
    renderer::{
        layers::{DrawLayer, LayerRegistry},
        shape::{ShapeFeature, ShapeStyle},
    },
};
use crate::milgraphics::{Cp, MilGraphic, MilGraphicOptions};
use galileo::{Map, layer::FeatureId};
use galileo_types::{cartesian::Point2, geometry::Geom};
use galileo_types::cartesian::CartesianPoint2d;

#[derive(Default)]
pub struct DraftPointRenderer {
    point_ids: Vec<FeatureId>,
    graphic_ids: Vec<FeatureId>,
    draw_layer: Option<DrawLayer>,
}

impl DraftPointRenderer {
    pub fn set_points(
        &mut self,
        map: &mut Map,
        layers: &mut LayerRegistry,
        points: Vec<Point2>,
        draft_sidc: Option<&str>,
        draft_label: Option<&str>,
        draft_stroke: Option<&str>,
        draft_fill: Option<&str>,
        _draft_stroke_width: Option<f32>,
    ) -> bool {
        self.clear(map, layers);

        if points.is_empty() {
            return false;
        }

        let preview_layer = layers.ensure_preview_layer(map);
        let radius_px = MapSymbolSize::DraftPointRadius.physical_pixels(map);
        let outline_px = MapSymbolSize::DraftPointOutline.physical_pixels(map);

        let graphic_entry = draft_sidc.and_then(|sidc| {
            let pts: Vec<Cp> = points.iter().map(|p| Cp::new(p.x(), p.y())).collect();
            let span = pts.windows(2).map(|w| w[0].dist(&w[1])).sum::<f64>().max(1.0);
            let world_sw = (span * 0.0125).clamp(4.0, 25_000.0);
            let mg = MilGraphic::with_options(
                sidc,
                pts,
                MilGraphicOptions {
                    stroke: draft_stroke.unwrap_or("#FF1744").into(),
                    fill: draft_fill.unwrap_or("#FF1744").into(),
                    stroke_width: world_sw,
                    font_size: world_sw * 4.0,
                    label: draft_label.map(|l| l.to_owned()),
                    fill_opacity: 0.18,
                    ..Default::default()
                },
            );
            let bb = mg.bbox();
            if bb.width() <= 0.0 || bb.height() <= 0.0 {
                return None;
            }
            let vector = mg.as_vector().filter(|v| !v.paths.is_empty())?;
            let corners = [
                Point2::new(bb.x1, -bb.y2),
                Point2::new(bb.x2, -bb.y2),
                Point2::new(bb.x2, -bb.y1),
                Point2::new(bb.x1, -bb.y1),
            ];
            let stroke_w = (bb.width().hypot(bb.height()) * 0.002).clamp(2.0, 12.0);
            Some((vector, corners, stroke_w))
        });

        {
            let mut layer_write = preview_layer.write();
            for point in &points {
                let id = layer_write.features_mut().add(ShapeFeature {
                    geom: Geom::Point(*point),
                    style: ShapeStyle::ScreenCircle {
                        fill_rgba: [255, 210, 0, 230],
                        radius_px,
                        outline: Some((outline_px, [0, 0, 0, 255])),
                        hide_on_overlay: false,
                    },
                });
                self.point_ids.push(id);
            }
        }
        {
            let layer_read = preview_layer.read();
            for id in &self.point_ids {
                layer_read.update_feature(*id);
            }
        }

        if let Some((vector, corners, stroke_w)) = graphic_entry {
            let draw_layer = layers.ensure_draw_layer(map);
            let cx = points.iter().map(|p| p.x()).sum::<f64>() / points.len() as f64;
            let cy = points.iter().map(|p| p.y()).sum::<f64>() / points.len() as f64;
            let id = draw_layer.write().features_mut().add(ShapeFeature {
                geom: Geom::Point(Point2::new(cx, cy)),
                style: ShapeStyle::MilGraphic {
                    graphic: std::sync::Arc::new(vector),
                    stroke_width_points: stroke_w,
                    label_size_px: 16.0,
                    corners,
                },
            });
            draw_layer.read().update_feature(id);
            self.graphic_ids.push(id);
            self.draw_layer = Some(draw_layer);
        }

        map.redraw();
        true
    }

    pub fn clear(&mut self, map: &mut Map, layers: &mut LayerRegistry) -> bool {
        let has_points = !self.point_ids.is_empty();
        let has_graphic = !self.graphic_ids.is_empty();
        if !has_points && !has_graphic {
            return false;
        }
        if has_points {
            let layer = layers.ensure_preview_layer(map);
            let mut layer_write = layer.write();
            for id in self.point_ids.drain(..) {
                layer_write.features_mut().remove(id);
            }
            layer_write.update_all_features();
        }
        if has_graphic {
            if let Some(ref draw_layer) = self.draw_layer {
                let mut layer_write = draw_layer.write();
                for id in self.graphic_ids.drain(..) {
                    layer_write.features_mut().remove(id);
                }
                layer_write.update_all_features();
            }
            self.draw_layer = None;
        }
        map.redraw();
        true
    }
}
