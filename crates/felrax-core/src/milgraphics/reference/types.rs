use crate::milgraphics::reference::name::Name;
use std::borrow::Cow;

pub type P = [f64; 2];
pub type Line = Vec<P>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CannotDraw;

pub type Drawn<T = Geom> = Result<T, CannotDraw>;

#[derive(Debug, Clone, PartialEq)]
pub enum Geom {
    Point(P),
    MultiPoint(Vec<P>),
    LineString(Line),
    MultiLineString(Vec<Line>),
    Polygon(Vec<Line>),
    MultiPolygon(Vec<Vec<Line>>),
    Collection(Vec<Geom>),
}

impl Geom {
    pub fn members(&self) -> &[Geom] {
        match self {
            Geom::Collection(members) => members,
            other => std::slice::from_ref(other),
        }
    }

    pub fn line_work(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        for member in self.members() {
            match member {
                Geom::LineString(line) => lines.push(line.clone()),
                Geom::MultiLineString(parts) => lines.extend(parts.iter().cloned()),
                _ => {}
            }
        }
        lines
    }

    pub fn filled_rings(&self) -> Vec<Vec<Line>> {
        let mut rings = Vec::new();
        for member in self.members() {
            match member {
                Geom::Polygon(polygon) => rings.push(polygon.clone()),
                Geom::MultiPolygon(polygons) => rings.extend(polygons.iter().cloned()),
                _ => {}
            }
        }
        rings
    }

    pub fn each(&self, visit: &mut dyn FnMut(P)) {
        match self {
            Geom::Point(point) => visit(*point),
            Geom::MultiPoint(points) | Geom::LineString(points) => {
                points.iter().copied().for_each(visit)
            }
            Geom::MultiLineString(parts) | Geom::Polygon(parts) => {
                parts.iter().flatten().copied().for_each(visit)
            }
            Geom::MultiPolygon(polygons) => {
                polygons.iter().flatten().flatten().copied().for_each(visit)
            }
            Geom::Collection(members) => members.iter().for_each(|member| member.each(visit)),
        }
    }

    pub fn positions(&self) -> Vec<P> {
        let mut out = Vec::new();
        self.each(&mut |point| out.push(point));
        out
    }

    pub fn map(&self, f: &dyn Fn(P) -> P) -> Geom {
        let line = |points: &Line| points.iter().map(|&point| f(point)).collect::<Line>();
        match self {
            Geom::Point(point) => Geom::Point(f(*point)),
            Geom::MultiPoint(points) => Geom::MultiPoint(line(points)),
            Geom::LineString(points) => Geom::LineString(line(points)),
            Geom::MultiLineString(parts) => Geom::MultiLineString(parts.iter().map(line).collect()),
            Geom::Polygon(rings) => Geom::Polygon(rings.iter().map(line).collect()),
            Geom::MultiPolygon(polygons) => Geom::MultiPolygon(
                polygons
                    .iter()
                    .map(|rings| rings.iter().map(line).collect())
                    .collect(),
            ),
            Geom::Collection(members) => {
                Geom::Collection(members.iter().map(|member| member.map(f)).collect())
            }
        }
    }

    pub fn as_line(&self) -> Option<&Line> {
        match self {
            Geom::LineString(line) => Some(line),
            _ => None,
        }
    }

    pub fn as_lines(&self) -> Option<&Vec<Line>> {
        match self {
            Geom::MultiLineString(lines) => Some(lines),
            _ => None,
        }
    }

    pub fn as_point(&self) -> Option<P> {
        match self {
            Geom::Point(point) => Some(*point),
            _ => None,
        }
    }

    pub fn as_points(&self) -> Option<&Vec<P>> {
        match self {
            Geom::MultiPoint(points) => Some(points),
            _ => None,
        }
    }

    pub fn as_polygon(&self) -> Option<&Vec<Line>> {
        match self {
            Geom::Polygon(rings) => Some(rings),
            _ => None,
        }
    }

    pub fn is_finite(&self) -> bool {
        let mut finite = true;
        self.each(&mut |point| finite &= point[0].is_finite() && point[1].is_finite());
        finite
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f64,
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);
    pub const OBSTACLE: Color = Color::rgb(0, 0xAC, 0);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: f64) -> Self {
        Self { r, g, b, a }
    }

    pub const fn with_opacity(self, a: f64) -> Self {
        Self { a, ..self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cap {
    Butt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Join {
    Round,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub color: Color,
    pub width_px: f64,
    pub dash_px: Option<Vec<f64>>,
    pub dash_sized: bool,
    pub always_solid: bool,
    pub cap: Option<Cap>,
    pub join: Option<Join>,
}

impl Stroke {
    pub fn new(color: Color, width_px: f64) -> Self {
        Self {
            color,
            width_px,
            dash_px: None,
            dash_sized: false,
            always_solid: false,
            cap: None,
            join: None,
        }
    }

    pub fn dashed(mut self, dash_px: &[f64]) -> Self {
        self.dash_px = Some(dash_px.to_vec());
        self
    }

    pub fn cap(mut self, cap: Cap) -> Self {
        self.cap = Some(cap);
        self
    }

    pub fn join(mut self, join: Join) -> Self {
        self.join = Some(join);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hatch {
    pub cross: bool,
    pub color: Color,
    pub size_px: f64,
    pub line_width_px: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    pub color: Color,
    pub pattern: Option<Hatch>,
}

impl Fill {
    pub const fn new(color: Color) -> Self {
        Self {
            color,
            pattern: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Font {
    pub bold: bool,
    pub px: f64,
}

impl Font {
    pub const fn bold(px: f64) -> Self {
        Self { bold: true, px }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Baseline {
    Top,
    Middle,
    Bottom,
    Alphabetic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Doctrinal,
    Amplifier,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Halo {
    pub color: Color,
    pub width_px: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub text: Cow<'static, str>,
    pub kind: Option<TextKind>,
    pub font: Font,
    pub fill: Color,
    pub halo: Option<Halo>,
    pub scale: Option<f64>,
    pub rotation: Option<f64>,
    pub align: Option<Align>,
    pub justify: Option<Align>,
    pub baseline: Option<Baseline>,
    pub offset_x_px: Option<f64>,
    pub offset_y_px: Option<f64>,
    pub line_placement: bool,
    pub glyph: bool,
}

impl Text {
    pub fn new(text: impl Into<Cow<'static, str>>, font: Font, fill: Color) -> Self {
        Self {
            text: text.into(),
            kind: None,
            font,
            fill,
            halo: None,
            scale: None,
            rotation: None,
            align: None,
            justify: None,
            baseline: None,
            offset_x_px: None,
            offset_y_px: None,
            line_placement: false,
            glyph: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Circle {
    pub radius_px: f64,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Paint {
    pub geometry: Geom,
    pub stroke: Option<Stroke>,
    pub fill: Option<Fill>,
    pub text: Option<Text>,
    pub circle: Option<Circle>,
    pub z_index: Option<f64>,
}

impl Paint {
    pub fn new(geometry: Geom) -> Self {
        Self {
            geometry,
            stroke: None,
            fill: None,
            text: None,
            circle: None,
            z_index: None,
        }
    }

    pub fn stroke(geometry: Geom, stroke: Stroke) -> Self {
        Self {
            stroke: Some(stroke),
            ..Self::new(geometry)
        }
    }

    pub fn fill(geometry: Geom, fill: Fill) -> Self {
        Self {
            fill: Some(fill),
            ..Self::new(geometry)
        }
    }

    pub fn fill_stroke(geometry: Geom, fill: Fill, stroke: Stroke) -> Self {
        Self {
            fill: Some(fill),
            stroke: Some(stroke),
            ..Self::new(geometry)
        }
    }

    pub fn text(at: P, text: Text) -> Self {
        Self {
            text: Some(text),
            ..Self::new(Geom::Point(at))
        }
    }

    pub fn is_amplifier(&self) -> bool {
        self.text
            .as_ref()
            .is_some_and(|text| text.kind == Some(TextKind::Amplifier))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl Bounds {
    pub fn of(geometry: &Geom) -> Option<Self> {
        let mut bounds = Self {
            min_x: f64::INFINITY,
            min_y: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            max_y: f64::NEG_INFINITY,
        };
        let mut any = false;
        geometry.each(&mut |[x, y]| {
            any = true;
            bounds.min_x = bounds.min_x.min(x);
            bounds.min_y = bounds.min_y.min(y);
            bounds.max_x = bounds.max_x.max(x);
            bounds.max_y = bounds.max_y.max(y);
        });
        any.then_some(bounds)
    }

    pub fn width(&self) -> f64 {
        self.max_x - self.min_x
    }

    pub fn height(&self) -> f64 {
        self.max_y - self.min_y
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteDirection {
    OneWay,
    TwoWay,
    Alternating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Echelon {
    TeamCrew,
    Squad,
    Section,
    Platoon,
    Company,
    Battalion,
    Regiment,
    Brigade,
    Division,
    Corps,
    Army,
    ArmyGroup,
    Region,
    Command,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Props {
    pub echelon: Option<Echelon>,
    pub direction: Option<RouteDirection>,
    pub identity: Option<Color>,
    pub planned: bool,
    pub hostile: bool,
    pub designation: Option<String>,
    pub width: Option<f64>,
    pub length: Option<f64>,
    pub radius: Option<f64>,
    pub rotation: Option<f64>,
    pub mirrored: Option<bool>,
    pub bend: Option<f64>,
    pub label_gap_degrees: Option<f64>,
    pub label_gap: Option<f64>,
    pub decoration_size: Option<f64>,
    pub start_range: Option<f64>,
    pub stop_range: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    pub hostile: bool,
    pub size: Option<f64>,
    pub head_size: Option<f64>,
    pub radius: Option<f64>,
    pub length: Option<f64>,
    pub rotation: f64,
    pub mirrored: Option<bool>,
    pub bend: Option<f64>,
    pub label_gap_degrees: Option<f64>,
    pub label_gap: Option<f64>,
    pub start_range: Option<f64>,
    pub stop_range: Option<f64>,
}

impl Options {
    pub fn from_props(props: &Props) -> Self {
        Self {
            hostile: props.hostile,
            size: props.radius.or(props.decoration_size),
            head_size: props.decoration_size,
            radius: props.width.map(|width| width / 2.0),
            length: props.length,
            rotation: props.rotation.unwrap_or(0.0),
            mirrored: props.mirrored,
            bend: props.bend,
            label_gap_degrees: props.label_gap_degrees,
            label_gap: props.label_gap,
            start_range: props.start_range,
            stop_range: props.stop_range,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RangeBand {
    pub range: f64,
    pub label: Option<String>,
    pub altitude: Option<f64>,
    pub left_azimuth: Option<f64>,
    pub right_azimuth: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    pub name: Name,
    pub geometry: Geom,
    pub props: Props,
    pub graphic_size: Option<f64>,
    pub drawing_resolution: Option<f64>,
    pub graphic_center: Option<P>,
    pub graphic_label_point: Option<P>,
    pub bounds: Option<Bounds>,
    pub ring: Option<Line>,
    pub label_segment: Option<[P; 2]>,
    pub range_fan_sector: bool,
    pub range_fan_bands: Vec<RangeBand>,
}

impl Feature {
    pub fn with_geometry(&self, geometry: Geom) -> Self {
        Self {
            geometry,
            ..self.clone()
        }
    }

    pub fn designation(&self) -> &str {
        self.props.designation.as_deref().unwrap_or("")
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Context {
    pub resolution: f64,
    pub arrowhead_resolution: f64,
}

pub type Painter<'a> = &'a dyn Fn(&Feature, &Context) -> Vec<Paint>;
