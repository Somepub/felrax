mod bbox;
mod draw;
mod graphics;
mod registry;
mod types;

pub use bbox::BBox;
pub use types::*;

use registry::lookup;
use std::fmt::Write as _;

#[derive(Debug, Clone)]
pub struct MilGraphicOptions {
    pub stroke: String,
    pub fill: String,
    pub fill_opacity: f64,
    pub stroke_width: f64,
    pub dasharray: String,
    pub label: Option<String>,
    pub font_size: f64,
}

impl Default for MilGraphicOptions {
    fn default() -> Self {
        Self {
            stroke: "black".into(),
            fill: String::new(),
            fill_opacity: 0.3,
            stroke_width: 4.0,
            dasharray: String::new(),
            label: None,
            font_size: 16.0,
        }
    }
}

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

#[derive(Debug, Clone)]
pub struct MilGraphic {
    sidc: String,
    options: MilGraphicOptions,
    points: Vec<Cp>,
    svg: String,
    bbox: BBox,
}

impl MilGraphic {
    pub fn new(sidc: &str, points: Vec<Cp>) -> Self {
        Self::with_options(sidc, points, MilGraphicOptions::default())
    }

    pub fn with_options(sidc: &str, points: Vec<Cp>, opts: MilGraphicOptions) -> Self {
        let mut g = Self {
            sidc: sidc.to_ascii_uppercase().replace('*', "-").replace(' ', ""),
            options: opts,
            points,
            svg: String::new(),
            bbox: BBox::empty(),
        };
        g.build();
        g
    }

    pub fn sidc(&self) -> &str {
        &self.sidc
    }
    pub fn as_svg(&self) -> &str {
        &self.svg
    }
    pub fn bbox(&self) -> BBox {
        self.bbox
    }

    fn build(&mut self) {
        let mut body = String::with_capacity(512);
        let mut bbox = BBox::empty();

        match lookup(&self.sidc) {
            Some(draw_fn) => draw_fn(&self.points, &self.options, &mut body, &mut bbox),
            None => draw::polyline(&self.points, &self.options, &mut body, &mut bbox),
        }

        let pad = self.options.stroke_width * 2.0;
        bbox.pad(pad);
        self.bbox = bbox;

        let mut svg = String::with_capacity(body.len() + 128);
        let _ = write!(
            svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.2\" baseProfile=\"tiny\" \
             viewBox=\"{} {} {} {}\">",
            bbox.x1,
            bbox.y1,
            bbox.width(),
            bbox.height()
        );
        svg.push_str(&body);
        svg.push_str("</svg>");
        self.svg = svg;
    }
}

#[cfg(test)]
mod tests;
