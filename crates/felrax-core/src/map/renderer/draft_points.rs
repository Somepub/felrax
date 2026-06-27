use crate::map::renderer::{
    layers::LayerRegistry,
    shape::{ShapeFeature, ShapeStyle},
};
use galileo::{Map, layer::FeatureId};
use galileo_types::{cartesian::Point2, geometry::Geom};

#[derive(Default)]
pub struct DraftPointRenderer {
    ids: Vec<FeatureId>,
}

impl DraftPointRenderer {
    pub fn set_points(
        &mut self,
        map: &mut Map,
        layers: &mut LayerRegistry,
        points: Vec<Point2>,
    ) -> bool {
        let mut changed = self.clear(map, layers);

        if points.is_empty() {
            return changed;
        }

        let layer = layers.ensure_preview_layer(map);

        {
            let mut layer_write = layer.write();

            for point in points {
                let id = layer_write.features_mut().add(ShapeFeature {
                    geom: Geom::Point(point),
                    style: ShapeStyle::ScreenCircle {
                        fill_rgba: [255, 210, 0, 230],
                        radius_px: 5.0,
                        outline: Some((2.0, [0, 0, 0, 255])),
                        hide_on_overlay: false,
                    },
                });

                self.ids.push(id);
            }
        }

        {
            let layer_read = layer.read();

            for id in &self.ids {
                layer_read.update_feature(*id);
            }
        }

        map.redraw();

        changed = true;
        changed
    }

    pub fn clear(&mut self, map: &mut Map, layers: &mut LayerRegistry) -> bool {
        if self.ids.is_empty() {
            return false;
        }

        let layer = layers.ensure_preview_layer(map);

        {
            let mut layer_write = layer.write();

            for id in self.ids.drain(..) {
                layer_write.features_mut().remove(id);
            }

            layer_write.update_all_features();
        }

        map.redraw();

        true
    }
}
