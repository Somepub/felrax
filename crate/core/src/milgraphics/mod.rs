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
