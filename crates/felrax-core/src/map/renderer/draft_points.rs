//! Draft points handling for map renderer.

use crate::map::{
    MapSymbolSize,
    renderer::{
        DraftGraphic,
        layers::LayerRegistry,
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
}

impl DraftPointRenderer {
    pub fn set_points(
        &mut self,
        map: &mut Map,
        layers: &mut LayerRegistry,
        points: Vec<Point2>,
        connect_draft_points: bool,
        _graphic: Option<&DraftGraphic>,
    ) -> bool {
        self.clear(map, layers);

        if points.is_empty() {
            return false;
        }

        let preview_layer = layers.ensure_preview_layer(map);
        let radius_px = MapSymbolSize::DraftPointRadius.render_pixels(map);
        let outline_px = MapSymbolSize::DraftPointOutline.render_pixels(map);

        #[cfg(feature = "milgraphics")]
        let graphic_entry = _graphic.and_then(|graphic| build_draft_milgraphic(map, graphic));
        #[cfg(not(feature = "milgraphics"))]
        let graphic_entry: Option<ShapeFeature> = None;

        {
            let mut layer_write = preview_layer.write();
            if connect_draft_points
                && points.len() >= 2
                && !graphic_entry.as_ref().is_some_and(has_visible_outline)
            {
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
            if let Some(graphic) = graphic_entry {
                self.graphic_ids
                    .push(layer_write.features_mut().add(graphic));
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
            for id in self.path_ids.iter().chain(&self.graphic_ids) {
                layer_read.update_feature(*id);
            }
            for id in &self.point_ids {
                layer_read.update_feature(*id);
            }
        }

        map.redraw();
        true
    }

    pub fn set_preview(
        &mut self,
        map: &mut Map,
        layers: &mut LayerRegistry,
        feature: Option<Feature>,
        sizes: crate::map::MarkerSizes,
    ) -> bool {
        let cleared = self.clear_preview(map, layers);
        let Some(feature) = feature else {
            return cleared;
        };
        let Ok(preview) = ShapeFeatureBuilder::from_proto(feature, map, sizes) else {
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
        let layer = layers.ensure_preview_layer(map);
        let mut layer_write = layer.write();
        let ids = self
            .point_ids
            .drain(..)
            .chain(self.path_ids.drain(..))
            .chain(self.preview_ids.drain(..))
            .chain(self.graphic_ids.drain(..));
        for id in ids {
            layer_write.features_mut().remove(id);
        }
        layer_write.update_all_features();
        map.redraw();
        true
    }

    #[cfg(feature = "milgraphics")]
    pub fn refresh_resolution(&self, resolution: f64, layers: &LayerRegistry) -> bool {
        let Some(layer) = layers.get_preview_layer() else {
            return false;
        };
        let layer = layer.read();
        let mut changed = false;
        for &id in self.graphic_ids.iter().chain(&self.preview_ids) {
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

fn has_visible_outline(feature: &ShapeFeature) -> bool {
    match &feature.style {
        #[cfg(feature = "milgraphics")]
        ShapeStyle::MilGraphic { source, .. } => source
            .drawn()
            .graphic
            .paths
            .iter()
            .any(|path| path.stroke.is_some() || path.fill.is_some()),
        _ => true,
    }
}

#[cfg(feature = "milgraphics")]
fn build_draft_milgraphic(map: &Map, graphic: &DraftGraphic) -> Option<ShapeFeature> {
    let control_points = graphic
        .control_points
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
                sidc: graphic.sidc.clone(),
                control_points,
                drawing_resolution: graphic.drawing_resolution,
                width: 0.0,
            })),
            ..Default::default()
        },
        map,
        Default::default(),
    )
    .ok()
}

#[cfg(all(test, feature = "milgraphics"))]
mod tests {
    use crate::map::{
        lat_lon_to_web_mercator,
        renderer::{
            DraftGraphic, DraftPointRenderer, ShapeStyle, draft_points::build_draft_milgraphic,
            layers::LayerRegistry,
        },
    };
    use crate::milgraphics::GraphicSidc;
    use galileo::MapBuilder;
    use galileo_types::cartesian::Point2;

    #[test]
    fn frontal_attack_draft_stays_with_its_map_control_points() {
        let map = MapBuilder::default().build();
        let map_y = 5_000_000.0;
        let feature = build_draft_milgraphic(
            &map,
            &DraftGraphic {
                sidc: "TG:FrontalAttack".to_owned(),
                control_points: vec![
                    Point2::new(1_000_000.0, map_y),
                    Point2::new(1_002_000.0, map_y + 500.0),
                    Point2::new(1_004_000.0, map_y),
                ],
                drawing_resolution: 0.0,
            },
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

    #[test]
    fn every_graphic_shows_a_line_once_the_cursor_adds_a_second_point() {
        let mut map = MapBuilder::default()
            .with_latlon(59.4, 24.7)
            .with_resolution(20.0)
            .build();
        let mut layers = LayerRegistry::new();
        let mut draft = DraftPointRenderer::default();
        let points = vec![
            lat_lon_to_web_mercator(59.4, 24.7),
            lat_lon_to_web_mercator(59.42, 24.8),
        ];
        let mut guided = Vec::new();

        for graphic in GraphicSidc::all() {
            draft.set_points(
                &mut map,
                &mut layers,
                points.clone(),
                true,
                Some(&DraftGraphic {
                    sidc: graphic.sidc().to_owned(),
                    control_points: points.clone(),
                    drawing_resolution: 20.0,
                }),
            );
            if !draft.path_ids.is_empty() {
                guided.push(graphic.name());
                continue;
            }
            let layer = layers.get_preview_layer().expect("preview layer");
            let layer = layer.read();
            let feature = layer
                .features()
                .get(draft.graphic_ids[0])
                .expect("draft graphic");
            let ShapeStyle::MilGraphic { source, .. } = &feature.style else {
                panic!("{} is not drawn as a graphic", graphic.name());
            };
            let visible = source.drawn().graphic.paths.iter().any(|path| {
                (path.stroke.is_some() || path.fill.is_some())
                    && path
                        .contours
                        .iter()
                        .flat_map(|contour| contour.points.windows(2))
                        .any(|pair| (pair[0].0 - pair[1].0).hypot(pair[0].1 - pair[1].1) > 1.0)
            });
            assert!(visible, "{} shows no line", graphic.name());
        }

        for name in ["AssemblyArea", "FighterEngagementZone", "Block", "Disrupt"] {
            assert!(guided.contains(&name), "{name} needs a guide line");
        }
        assert!(!guided.contains(&"PhaseLine"));

        draft.clear(&mut map, &mut layers);
        let layer = layers.get_preview_layer().expect("preview layer");
        assert_eq!(layer.read().features().iter().count(), 0);
        assert!(layers.state().read().draw.is_none());
    }
}
