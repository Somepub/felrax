use std::sync::Arc;

use galileo::control::{EventPropagation, UserEvent, UserEventHandler};
use galileo::layer::FeatureId;
use galileo::{Color, Map as GalileoMap};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use galileo_types::geometry::Geom;
use log::warn;
use parking_lot::RwLock;

use crate::map::handler::marker::rasterize_svg;
use crate::map::layer::LayerManager;
use crate::map::{LayerType, Map, ShapeFeature, ShapeStyle, screen_points_to_symbol_diameter_px};
use crate::milgraphics::{Cp, MilGraphic, MilGraphicOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicSidc {
    PhaseLine,
    Flot,
    LineOfContact,
    FinalCoordLine,
    LimitOfAdvance,
    LineOfDeparture,
    AxisOfAdvance,
    DirectionOfAttack,
    Boundary,
    AssemblyArea,
    EngagementArea,
    FortifiedArea,
    DropZone,
    ExtractionZone,
    LandingZone,
    PickupZone,
    ObstacleZone,
    Target,
    PointOfInterest,
    CbrnPoint,
}

impl GraphicSidc {
    pub const ALL_LINES: &'static [GraphicSidc] = &[
        GraphicSidc::PhaseLine,
        GraphicSidc::Flot,
        GraphicSidc::LineOfContact,
        GraphicSidc::FinalCoordLine,
        GraphicSidc::LimitOfAdvance,
        GraphicSidc::LineOfDeparture,
        GraphicSidc::AxisOfAdvance,
        GraphicSidc::DirectionOfAttack,
        GraphicSidc::Boundary,
    ];

    pub const ALL_AREAS: &'static [GraphicSidc] = &[
        GraphicSidc::AssemblyArea,
        GraphicSidc::EngagementArea,
        GraphicSidc::FortifiedArea,
        GraphicSidc::DropZone,
        GraphicSidc::ExtractionZone,
        GraphicSidc::LandingZone,
        GraphicSidc::PickupZone,
        GraphicSidc::ObstacleZone,
    ];

    pub const ALL_POINTS: &'static [GraphicSidc] = &[
        GraphicSidc::Target,
        GraphicSidc::PointOfInterest,
        GraphicSidc::CbrnPoint,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            GraphicSidc::PhaseLine => "Phase Line",
            GraphicSidc::Flot => "FLOT",
            GraphicSidc::LineOfContact => "Line of Contact",
            GraphicSidc::FinalCoordLine => "Final Coord Line",
            GraphicSidc::LimitOfAdvance => "Limit of Advance",
            GraphicSidc::LineOfDeparture => "Line of Departure",
            GraphicSidc::AxisOfAdvance => "Axis of Advance",
            GraphicSidc::DirectionOfAttack => "Direction of Attack",
            GraphicSidc::Boundary => "Boundary",
            GraphicSidc::AssemblyArea => "Assembly Area",
            GraphicSidc::EngagementArea => "Engagement Area",
            GraphicSidc::FortifiedArea => "Fortified Area",
            GraphicSidc::DropZone => "Drop Zone",
            GraphicSidc::ExtractionZone => "Extraction Zone",
            GraphicSidc::LandingZone => "Landing Zone",
            GraphicSidc::PickupZone => "Pickup Zone",
            GraphicSidc::ObstacleZone => "Obstacle Zone",
            GraphicSidc::Target => "Target",
            GraphicSidc::PointOfInterest => "Point of Interest",
            GraphicSidc::CbrnPoint => "CBRN Point",
        }
    }

    pub fn sidc(&self) -> &'static str {
        match self {
            GraphicSidc::PhaseLine => "GFGPGLP-------X",
            GraphicSidc::Flot => "GFGPGLF-------X",
            GraphicSidc::LineOfContact => "GFGPGLC-------X",
            GraphicSidc::FinalCoordLine => "GFGPGLFC------X",
            GraphicSidc::LimitOfAdvance => "GFGPGLL-------X",
            GraphicSidc::LineOfDeparture => "GFGPGLLD------X",
            GraphicSidc::AxisOfAdvance => "GFGPAAA-------X",
            GraphicSidc::DirectionOfAttack => "GFGPDAT-------X",
            GraphicSidc::Boundary => "GFGPGLB-------X",
            GraphicSidc::AssemblyArea => "GFGPGAA-------X",
            GraphicSidc::EngagementArea => "GFGPGAE-------X",
            GraphicSidc::FortifiedArea => "GFGPGAF-------X",
            GraphicSidc::DropZone => "GFGPGAD-------X",
            GraphicSidc::ExtractionZone => "GFGPGAX-------X",
            GraphicSidc::LandingZone => "GFGPGAL-------X",
            GraphicSidc::PickupZone => "GFGPGAP-------X",
            GraphicSidc::ObstacleZone => "GFGPOAZ-------X",
            GraphicSidc::Target => "GFGPPT--------X",
            GraphicSidc::PointOfInterest => "GFGPPOI-------X",
            GraphicSidc::CbrnPoint => "GFGPNB--------X",
        }
    }

    pub fn min_points(&self) -> usize {
        match self {
            GraphicSidc::Target | GraphicSidc::PointOfInterest | GraphicSidc::CbrnPoint => 1,
            GraphicSidc::AssemblyArea
            | GraphicSidc::EngagementArea
            | GraphicSidc::FortifiedArea
            | GraphicSidc::DropZone
            | GraphicSidc::ExtractionZone
            | GraphicSidc::LandingZone
            | GraphicSidc::PickupZone
            | GraphicSidc::ObstacleZone => 3,
            _ => 2,
        }
    }

    pub fn is_area(&self) -> bool {
        matches!(
            self,
            GraphicSidc::AssemblyArea
                | GraphicSidc::EngagementArea
                | GraphicSidc::FortifiedArea
                | GraphicSidc::DropZone
                | GraphicSidc::ExtractionZone
                | GraphicSidc::LandingZone
                | GraphicSidc::PickupZone
                | GraphicSidc::ObstacleZone
        )
    }
}

#[derive(Debug, Clone)]
pub struct MilGraphicBuilderState {
    pub graphic: GraphicSidc,
    pub label: String,
    pub stroke: String,
    pub fill: String,
    pub stroke_width: f32,
}

impl Default for MilGraphicBuilderState {
    fn default() -> Self {
        Self {
            graphic: GraphicSidc::PhaseLine,
            label: String::new(),
            stroke: "black".into(),
            fill: String::new(),
            stroke_width: 4.0,
        }
    }
}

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
    move |ev: &UserEvent, map: &mut GalileoMap| {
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

        let state = meta.state.clone();
        let pts_map = meta.pending.clone();

        {
            let mut l = draw_layer.write();
            for id in meta.temp_dot_ids.drain(..) {
                l.update_feature(id);
                l.features_mut().remove(id);
            }
        }

        meta.reset();
        meta.mode = GraphicMode::None;

        let map_cps: Vec<Cp> = pts_map.iter().map(|p| Cp::new(p.x(), -p.y())).collect();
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

        let local_pts: Vec<Cp> = map_cps
            .iter()
            .map(|p| Cp::new(p.x - bb.x1, p.y - bb.y1))
            .collect();

        let g = MilGraphic::with_options(state.graphic.sidc(), local_pts, opts);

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

        let map_bl = Point2::new(bb.x1, -bb.y2);
        let map_tl = Point2::new(bb.x1, -bb.y1);
        let map_tr = Point2::new(bb.x2, -bb.y1);
        let map_br = Point2::new(bb.x2, -bb.y2);

        let corners = [map_bl, map_tl, map_tr, map_br];

        Map::add_shape(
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
