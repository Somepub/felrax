use std::sync::Arc;

use felrax_core::milgraphics::{Cp, MilGraphic, MilGraphicOptions};
use galileo::control::{EventPropagation, MouseButton, UserEvent, UserEventHandler};
use galileo::layer::FeatureId;
use galileo::{Color, Map};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2, Size, Vector2};
use galileo_types::geometry::Geom;
use log::{debug, warn};
use parking_lot::RwLock;

use crate::components::milgraphic_builder::MilGraphicBuilderState;
use crate::overlay::layer::LayerManager;
use crate::overlay::marker::rasterize_svg;
use crate::overlay::{
    LayerType, Overlay, ShapeFeature, ShapeStyle, screen_points_to_symbol_diameter_px,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphicMode {
    #[default]
    None,
    Placing,
}

pub struct GraphicMeta {
    pub mode: GraphicMode,
    pub state: MilGraphicBuilderState,
    pub pending: Vec<Point2>,
    pub temp_dot_ids: Vec<FeatureId>,
}

pub type GraphicMetaHandle = Arc<RwLock<GraphicMeta>>;

impl GraphicMeta {
    pub fn new() -> Self {
        Self {
            mode: GraphicMode::None,
            state: MilGraphicBuilderState::default(),
            pending: Vec::new(),
            temp_dot_ids: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.pending.clear();
        self.temp_dot_ids.clear();
    }

    fn is_ready(&self) -> bool {
        self.pending.len() >= self.state.graphic.min_points()
    }
}

pub fn create_graphic_handler(
    graphic_meta: GraphicMetaHandle,
    layer_manager: LayerManager,
) -> impl UserEventHandler {
    move |ev: &UserEvent, map: &mut Map| {
        let UserEvent::Click(_, event) = ev else {
            return EventPropagation::Propagate;
        };

        {
            let meta = graphic_meta.read();
            if meta.mode == GraphicMode::None {
                return EventPropagation::Propagate;
            }
        }

        let Some(map_pos) = map.view().screen_to_map(event.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        // Preview dot
        let draw_layer = layer_manager.set_draw_layer(map);
        let marker_diameter_px = screen_points_to_symbol_diameter_px(map, 7.0);
        let marker_radius_px = marker_diameter_px * 0.5;
        let marker_color = Color::rgba(255, 255, 255, 220);

        let dot_id = {
            let mut l = draw_layer.write();
            l.features_mut().add(ShapeFeature {
                geom: Geom::Point(map_pos),
                style: ShapeStyle::ScreenCircle {
                    fill_rgba: [
                        marker_color.r(),
                        marker_color.g(),
                        marker_color.b(),
                        marker_color.a(),
                    ],
                    radius_px: marker_radius_px,
                    outline: None,
                    hide_on_overlay: false,
                },
            })
        };
        draw_layer.read().update_feature(dot_id);

        let mut meta = graphic_meta.write();
        if meta.mode == GraphicMode::None {
            let mut l = draw_layer.write();
            l.update_feature(dot_id);
            l.features_mut().remove(dot_id);
            return EventPropagation::Propagate;
        }

        meta.pending.push(map_pos);
        meta.temp_dot_ids.push(dot_id);

        if !meta.is_ready() {
            map.redraw();
            return EventPropagation::Stop;
        }

        // Enough points — commit
        let state = meta.state.clone();
        let pts_map = meta.pending.clone();

        // Remove preview dots
        {
            let mut l = draw_layer.write();
            for id in meta.temp_dot_ids.drain(..) {
                l.update_feature(id);
                l.features_mut().remove(id);
            }
        }

        meta.reset();
        meta.mode = GraphicMode::None;
        drop(meta);

        // Work entirely in map coordinates — no map_to_screen, no screen space.
        // Same pattern as drawing.rs: only screen_to_map, then pure map coords.
        let map_cps: Vec<Cp> = pts_map.iter().map(|p| Cp::new(p.x(), -p.y())).collect();

        // Derive stroke width proportional to the distance between points.
        // This makes the graphic look right regardless of zoom or DPI.
        let span = if map_cps.len() >= 2 {
            map_cps[0].dist(&map_cps[map_cps.len() - 1])
        } else {
            1000.0
        };
        let stroke_w = (span * 0.02).max(state.stroke_width as f64);
        let font_sz = (span * 0.08).max(16.0);

        let opts = MilGraphicOptions {
            stroke: state.stroke.clone(),
            fill: state.fill.clone(),
            fill_opacity: 0.3,
            stroke_width: stroke_w,
            dasharray: String::new(),
            label: if state.label.is_empty() {
                None
            } else {
                Some(state.label.clone())
            },
            font_size: font_sz,
        };

        let g_tmp = MilGraphic::with_options(state.graphic.sidc(), map_cps.clone(), opts.clone());
        let bb = g_tmp.bbox();

        if !bb.x1.is_finite() || bb.width() <= 0.0 || bb.height() <= 0.0 {
            warn!("Invalid bbox for SIDC: {}", state.graphic.sidc());
            map.redraw();
            return EventPropagation::Stop;
        }

        // Rebuild with points local to bbox origin for SVG rendering
        let local_pts: Vec<Cp> = map_cps
            .iter()
            .map(|p| Cp::new(p.x - bb.x1, p.y - bb.y1))
            .collect();

        let g = MilGraphic::with_options(state.graphic.sidc(), local_pts, opts);

        // Rasterize: convert map-metre bbox to pixels using current resolution
        let resolution = map.view().resolution();
        let dpi = map.view().dpi_scale_factor() as f64;
        let supersample = 4.0;
        let px_w = ((bb.width() / resolution) * dpi * supersample)
            .ceil()
            .max(1.0) as u32;
        let px_h = ((bb.height() / resolution) * dpi * supersample)
            .ceil()
            .max(1.0) as u32;

        let px_w = px_w.min(4096);
        let px_h = px_h.min(4096);

        let Some(image) = rasterize_svg(g.as_svg(), px_w, px_h) else {
            warn!("Failed to rasterize graphic SVG");
            map.redraw();
            return EventPropagation::Stop;
        };

        // Corners directly from the map-space bbox.
        // SVG Y goes down, map Y goes up, so bb.y1 is map-bottom, bb.y2 is map-top.
        // Wait — in map coords Y goes up, and our points are in map coords,
        // so bb.y1 < bb.y2 means y1=south, y2=north. But SVG rendered top-down
        // means the image top row = bb.y2 (north) and bottom row = bb.y1 (south).
        // add_image vertex order: [bottom-left, top-left, top-right, bottom-right]
        let map_bl = Point2::new(bb.x1, -bb.y2);
        let map_tl = Point2::new(bb.x1, -bb.y1);
        let map_tr = Point2::new(bb.x2, -bb.y1);
        let map_br = Point2::new(bb.x2, -bb.y2);

        let corners = [map_bl, map_tl, map_tr, map_br];

        Overlay::add_shape(
            &layer_manager,
            map,
            LayerType::Draw,
            ShapeFeature {
                geom: Geom::Point(pts_map[0]),
                style: ShapeStyle::WorldImage { image, corners },
            },
        );

        map.redraw();
        EventPropagation::Stop
    }
}
