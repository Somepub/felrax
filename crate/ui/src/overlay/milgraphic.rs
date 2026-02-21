use std::sync::Arc;

use felrax_core::milgraphics::{Cp, MilGraphic, MilGraphicOptions};
use galileo::control::{EventPropagation, MouseButton, UserEvent, UserEventHandler};
use galileo::layer::FeatureId;
use galileo::{Color, Map};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2, Size, Vector2};
use galileo_types::geometry::Geom;
use log::warn;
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
        let UserEvent::Click(button, event) = ev else {
            return EventPropagation::Propagate;
        };
        if *button != MouseButton::Left {
            return EventPropagation::Propagate;
        }

        {
            let meta = graphic_meta.read();
            if meta.mode == GraphicMode::None {
                return EventPropagation::Propagate;
            }
        }

        // Convert to map coords like drawing.rs and marker.rs both do
        let Some(map_pos) = map.view().screen_to_map(event.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        // Preview dot on draw layer, same as drawing.rs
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

        // Enough points: commit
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

        // Build SVG using SCREEN coords of clicked map points at this zoom level.
        // Exactly like marker.rs: one-shot rasterize, place at map point.
        // This is stable because the map point (geom) is what Galileo reprojects,
        // and the screen image size stays constant in pixels, same as MilSymbol markers.
        let mut pts_screen: Vec<Cp> = Vec::with_capacity(pts_map.len());
        for &pm in &pts_map {
            let Some(ps) = map.view().screen_to_map(pm).map(|_| pm).and_then(|_| {
                // Use the inverse: we need screen coords of our map points.
                // screen_to_map goes screen->map. We need map->screen.
                // Since we stored map coords from the original click, we use
                // the original screen position. But we only have map coords now.
                // So we must call map_to_screen. Tell me the actual method name
                // if this doesn't compile.
                map.view().map_to_screen(pm)
            }) else {
                map.redraw();
                return EventPropagation::Stop;
            };
            pts_screen.push(Cp::new(ps.x(), ps.y()));
        }

        let first_screen = pts_screen[0];

        let opts = MilGraphicOptions {
            stroke: state.stroke.clone(),
            fill: state.fill.clone(),
            fill_opacity: 0.3,
            stroke_width: state.stroke_width as f64,
            dasharray: String::new(),
            label: if state.label.is_empty() {
                None
            } else {
                Some(state.label.clone())
            },
            font_size: 16.0,
        };

        let g_tmp =
            MilGraphic::with_options(state.graphic.sidc(), pts_screen.clone(), opts.clone());
        let bb = g_tmp.bbox();

        if !bb.x1.is_finite() || bb.width() <= 0.0 || bb.height() <= 0.0 {
            warn!("Invalid bbox for SIDC: {}", state.graphic.sidc());
            map.redraw();
            return EventPropagation::Stop;
        }

        let local_pts: Vec<Cp> = pts_screen
            .iter()
            .map(|p| Cp::new(p.x - bb.x1, p.y - bb.y1))
            .collect();

        let g = MilGraphic::with_options(state.graphic.sidc(), local_pts, opts);
        let px_w = bb.width().ceil() as u32;
        let px_h = bb.height().ceil() as u32;

        let Some(image) = rasterize_svg(g.as_svg(), px_w, px_h) else {
            warn!("Failed to rasterize graphic SVG");
            map.redraw();
            return EventPropagation::Stop;
        };

        // Anchor: fraction into image where first control point lands.
        // Stable in local image space — does not depend on zoom.
        let anchor_x = ((first_screen.x - bb.x1) / bb.width()) as f32;
        let anchor_y = ((first_screen.y - bb.y1) / bb.height()) as f32;

        // Place at first control point map position — same pattern as marker.rs
        let first_map = pts_map[0];

        Overlay::add_shape(
            &layer_manager,
            map,
            LayerType::Marker,
            ShapeFeature {
                geom: Geom::Point(first_map),
                style: ShapeStyle::ScreenImage {
                    image,
                    anchor: Vector2::new(anchor_x, anchor_y),
                    size: Size::new(px_w, px_h),
                },
            },
        );

        map.redraw();
        EventPropagation::Stop
    }
}
