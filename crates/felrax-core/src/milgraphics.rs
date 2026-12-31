//! Military graphic data, conversion, and rendering.

mod catalog;
mod draw;
mod editing;
mod entries;
mod graphics;
mod placement;
mod reference;
mod registry;
mod render;
mod saved_geometry;
mod saved_scenes;
mod symbol_code;
mod topic;
mod vector;

#[cfg(test)]
mod tests;

pub use crate::bbox::BBox;
pub use catalog::{GraphicKind, GraphicSidc, PlacementKind, PlacementSpec};
pub use editing::{EditableGraphic, GraphicGrip};
pub use reference::types::{Echelon, RouteDirection};
use registry::lookup;
use std::fmt::Write as _;
pub use symbol_code::{CodeIdentity, ControlMeasureCode, SymbolStandard};
pub use topic::GraphicTopic;
pub use vector::diagonal_hatch_segments;
pub use vector::{
    VectorContour, VectorFillRule, VectorFontStyle, VectorHatch, VectorLabel, VectorLineCap,
    VectorLineJoin, VectorMilGraphic, VectorPaint, VectorPath, VectorRgba, VectorTextAnchor,
    VectorTextBaseline, VectorTextOutline, VectorTextStyle,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cp {
    pub x: f64,
    pub y: f64,
}

impl Cp {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn lerp(&self, other: &Cp, t: f64) -> Cp {
        Cp {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
        }
    }

    pub fn dist(&self, other: &Cp) -> f64 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }

    pub fn angle_to(&self, other: &Cp) -> f64 {
        (other.y - self.y).atan2(other.x - self.x)
    }

    pub fn offset(&self, angle: f64, dist: f64) -> Cp {
        Cp {
            x: self.x + angle.cos() * dist,
            y: self.y + angle.sin() * dist,
        }
    }

    pub fn midpoint(&self, other: &Cp) -> Cp {
        self.lerp(other, 0.5)
    }
}

#[derive(Debug, Clone)]
pub struct MilGraphicOptions {
    pub stroke: String,
    pub fill: String,
    pub fill_opacity: f64,
    pub stroke_width: f64,
    pub dasharray: String,
    pub label: Option<String>,
    pub font_size: f64,
    pub identity: Option<CodeIdentity>,
    pub planned: bool,
    pub direction: Option<RouteDirection>,
    pub echelon: Option<Echelon>,
    pub drawing_resolution: Option<f64>,
    pub width: Option<f64>,
}

impl MilGraphicOptions {
    fn for_code(&self, sidc: &str) -> Self {
        let mut options = self.clone();
        if let Some(code) = ControlMeasureCode::parse(sidc) {
            options.identity = options.identity.or(code.identity);
            options.planned |= code.planned;
            options.direction = options.direction.or(code.direction);
            options.echelon = options.echelon.or(code.echelon);
        }
        options
    }
}

impl Default for MilGraphicOptions {
    fn default() -> Self {
        Self {
            stroke: "#FF1744".into(),
            fill: "#FF1744".into(),
            fill_opacity: 0.18,
            stroke_width: 3.0,
            dasharray: String::new(),
            label: None,
            font_size: 16.0,
            identity: None,
            planned: false,
            direction: None,
            echelon: None,
            drawing_resolution: None,
            width: None,
        }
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
    vector: Option<VectorMilGraphic>,
    screen_resolution: Option<f64>,
}

impl MilGraphic {
    pub fn new(sidc: &str, points: Vec<Cp>) -> Self {
        Self::with_options(sidc, points, MilGraphicOptions::default())
    }

    pub fn with_options(sidc: &str, points: Vec<Cp>, opts: MilGraphicOptions) -> Self {
        Self::with_resolution(sidc, points, opts, None)
    }

    /// Render using projected units per screen pixel for resolution-dependent marks.
    pub fn with_options_at_resolution(
        sidc: &str,
        points: Vec<Cp>,
        opts: MilGraphicOptions,
        resolution: f64,
    ) -> Self {
        Self::with_resolution(sidc, points, opts, Some(resolution))
    }

    fn with_resolution(
        sidc: &str,
        points: Vec<Cp>,
        opts: MilGraphicOptions,
        screen_resolution: Option<f64>,
    ) -> Self {
        let mut g = Self {
            sidc: sidc.to_ascii_uppercase().replace('*', "-").replace(' ', ""),
            options: opts.for_code(sidc),
            points,
            svg: String::new(),
            bbox: BBox::empty(),
            vector: None,
            screen_resolution,
        };
        g.build();
        g
    }

    #[cfg(feature = "milgraphics")]
    pub(crate) fn vector_at_resolution(
        sidc: &str,
        points: &[Cp],
        options: &MilGraphicOptions,
        resolution: f64,
    ) -> Option<(VectorMilGraphic, BBox)> {
        let index = GraphicSidc::from_code(sidc)?.entry_index()?;
        entries::instantiate(index, points, &options.for_code(sidc), Some(resolution))
    }

    #[cfg(feature = "milgraphics")]
    pub(crate) fn has_resolution_dependent_geometry(sidc: &str) -> bool {
        GraphicSidc::from_code(sidc)
            .and_then(GraphicSidc::entry_index)
            .is_some_and(entries::is_ported)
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

    pub fn as_vector(&self) -> Option<VectorMilGraphic> {
        self.vector.clone().or_else(|| {
            VectorMilGraphic::from_svg(&self.svg, self.options.stroke_width, self.options.font_size)
        })
    }

    fn build(&mut self) {
        if let Some(graphic) = GraphicSidc::from_code(&self.sidc)
            && let Some(index) = graphic.entry_index()
            && let Some((vector, bbox)) =
                entries::instantiate(index, &self.points, &self.options, self.screen_resolution)
        {
            self.svg = vector.to_svg(bbox);
            self.vector = Some(vector);
            self.bbox = bbox;
            return;
        }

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
            bbox.x1(),
            bbox.y1(),
            bbox.width(),
            bbox.height()
        );
        svg.push_str(&body);
        svg.push_str("</svg>");
        self.svg = svg;
        self.vector = VectorMilGraphic::from_svg(
            &self.svg,
            self.options.stroke_width,
            self.options.font_size,
        );
        // usvg applies the viewBox translation. Map layers need the original coordinates.
        if let Some(vector) = &mut self.vector {
            saved_scenes::adjust_labels(vector);
            for path in &mut vector.paths {
                for contour in &mut path.contours {
                    for (x, y) in &mut contour.points {
                        *x += bbox.x1();
                        *y += bbox.y1();
                    }
                }
            }
            for label in &mut vector.labels {
                label.position.0 += bbox.x1();
                label.position.1 += bbox.y1();
            }
        }
    }
}
