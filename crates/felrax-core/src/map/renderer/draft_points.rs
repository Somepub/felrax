//! Draft points handling for map renderer.

use crate::map::{
    MapSymbolSize,
    renderer::{
        layers::{DrawLayer, LayerRegistry},
        shape::{ShapeFeature, ShapeStyle},
    },
};
use crate::{felrax_message::Feature, map::feature::ShapeFeatureBuilder};
use galileo::{Color, Map, layer::FeatureId};
use galileo_types::{cartesian::Point2, geometry::Geom, impls::Contour};

#[cfg(feature = "milgraphics")]
use crate::{
    felrax_message::{MilGraphic, Point, feature::Geom as FeatureGeom},
    map::web_mercator_to_lat_lon,
};

#[derive(Default)]
pub struct DraftPointRenderer {
    point_ids: Vec<FeatureId>,
    path_ids: Vec<FeatureId>,
    preview_ids: Vec<FeatureId>,
    graphic_ids: Vec<FeatureId>,
    draw_layer: Option<DrawLayer>,
}

impl DraftPointRenderer {
    pub fn set_points(
        &mut self,
        map: &mut Map,
        layers: &mut LayerRegistry,
        points: Vec<Point2>,
        connect_draft_points: bool,
        _draft_sidc: Option<&str>,
    ) -> bool {
        self.clear(map, layers);

        if points.is_empty() {
            return false;
        }

        let preview_layer = layers.ensure_preview_layer(map);
        let radius_px = MapSymbolSize::DraftPointRadius.render_pixels(map);
        let outline_px = MapSymbolSize::DraftPointOutline.render_pixels(map);

        #[cfg(feature = "milgraphics")]
        let graphic_entry = _draft_sidc.and_then(|sidc| build_draft_milgraphic(map, &points, sidc));
        #[cfg(not(feature = "milgraphics"))]
        let graphic_entry: Option<ShapeFeature> = None;

        {
            let mut layer_write = preview_layer.write();
            if connect_draft_points && points.len() >= 2 {
                let id = layer_write.features_mut().add(ShapeFeature {
                    geom: Geom::Contour(Contour::new(points.clone(), false)),
                    style: ShapeStyle::Line {
                        color: Color::rgba(255, 210, 0, 230),
                        stroke_width_points: 2.0,
                        dasharray: None,
                    },
                });
                self.path_ids.push(id);
            }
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
            for id in &self.path_ids {
                layer_read.update_feature(*id);
            }
            for id in &self.point_ids {
                layer_read.update_feature(*id);
            }
        }

        if let Some(graphic) = graphic_entry {
            let draw_layer = layers.ensure_draw_layer(map);
            let id = draw_layer.write().features_mut().add(graphic);
            draw_layer.read().update_feature(id);
            self.graphic_ids.push(id);
            self.draw_layer = Some(draw_layer);
        }

        map.redraw();
        true
    }

    pub fn set_preview(
        &mut self,
        map: &mut Map,
        layers: &mut LayerRegistry,
        feature: Option<Feature>,
    ) -> bool {
        let cleared = self.clear_preview(map, layers);
        let Some(feature) = feature else {
            return cleared;
        };
        let Ok(preview) = ShapeFeatureBuilder::from_proto(feature, map) else {
            return cleared;
        };

        let preview_layer = layers.ensure_preview_layer(map);
        let id = preview_layer.write().features_mut().add(preview);
        preview_layer.read().update_feature(id);
        self.preview_ids.push(id);
        map.redraw();
        true
    }

    pub fn clear(&mut self, map: &mut Map, layers: &mut LayerRegistry) -> bool {
        let has_points = !self.point_ids.is_empty();
        let has_path = !self.path_ids.is_empty();
        let has_preview = !self.preview_ids.is_empty();
        let has_graphic = !self.graphic_ids.is_empty();
        if !has_points && !has_path && !has_preview && !has_graphic {
            return false;
        }
        if has_points || has_path || has_preview {
            let layer = layers.ensure_preview_layer(map);
            let mut layer_write = layer.write();
            for id in self.point_ids.drain(..) {
                layer_write.features_mut().remove(id);
            }
            for id in self.path_ids.drain(..) {
                layer_write.features_mut().remove(id);
            }
            for id in self.preview_ids.drain(..) {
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

    #[cfg(feature = "milgraphics")]
    pub fn refresh_resolution(&self, resolution: f64, layers: &LayerRegistry) -> bool {
        let refresh = |layer: Option<DrawLayer>, ids: &[FeatureId]| {
            let Some(layer) = layer else {
                return false;
            };
            let layer = layer.read();
            let mut changed = false;
            for &id in ids {
                if let Some(feature) = layer.features().get(id)
                    && let ShapeStyle::MilGraphic { source, .. } = &feature.style
                    && source.follows_resolution()
                    && source.set_resolution(resolution)
                {
                    layer.update_feature(id);
                    changed = true;
                }
            }
            changed
        };
        let graphics = refresh(self.draw_layer.clone(), &self.graphic_ids);
        refresh(layers.get_preview_layer(), &self.preview_ids) || graphics
    }

    fn clear_preview(&mut self, map: &mut Map, layers: &mut LayerRegistry) -> bool {
        if self.preview_ids.is_empty() {
            return false;
        }
        let layer = layers.ensure_preview_layer(map);
        let mut layer_write = layer.write();
        for id in self.preview_ids.drain(..) {
            layer_write.features_mut().remove(id);
        }
        layer_write.update_all_features();
        map.redraw();
        true
    }
}

#[cfg(feature = "milgraphics")]
fn build_draft_milgraphic(map: &Map, points: &[Point2], sidc: &str) -> Option<ShapeFeature> {
    let control_points = points
        .iter()
        .map(|point| {
            let (lat, lon) = web_mercator_to_lat_lon(*point);
            Point { lat, lon }
        })
        .collect::<Vec<_>>();
    let first_point = *control_points.first()?;
    ShapeFeatureBuilder::from_proto(
        Feature {
            pos: Some(first_point),
            geom: Some(FeatureGeom::Milgraphic(MilGraphic {
                route: None,
                sidc: sidc.to_owned(),
                control_points,
            })),
            ..Default::default()
        },
        map,
    )
    .ok()
}

#[cfg(all(test, feature = "milgraphics"))]
mod tests {
    use super::build_draft_milgraphic;
    use crate::map::renderer::ShapeStyle;
    use galileo::MapBuilder;
    use galileo_types::cartesian::Point2;

    #[test]
    fn frontal_attack_draft_stays_with_its_map_control_points() {
        let map = MapBuilder::default().build();
        let map_y = 5_000_000.0;
        let feature = build_draft_milgraphic(
            &map,
            &[
                Point2::new(1_000_000.0, map_y),
                Point2::new(1_002_000.0, map_y + 500.0),
                Point2::new(1_004_000.0, map_y),
            ],
            "TG:FrontalAttack",
        )
        .expect("frontal attack draft geometry");

        let ShapeStyle::MilGraphic { source, .. } = feature.style else {
            panic!("draft did not produce milgraphic geometry");
        };
        let graphic = source.drawn().graphic;
        let rendered_points = graphic
            .paths
            .iter()
            .flat_map(|path| &path.contours)
            .flat_map(|contour| &contour.points)
            .collect::<Vec<_>>();
        let rendered_y = rendered_points.iter().map(|point| -point.1).sum::<f64>()
            / rendered_points.len() as f64;

        assert!(
            (rendered_y - map_y).abs() < 10_000.0,
            "draft rendered at y={rendered_y}, away from controls at y={map_y}"
        );
    }
}
