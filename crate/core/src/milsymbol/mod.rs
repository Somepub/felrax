// Ported from https://github.com/spatialillusions/milsymbol (JS → Rust) by Claude.
// Take with a grain of salt - most of this is AI-generated
// TODO:: Review code and make changes

mod bbox;
mod colors;
mod geo;
mod meta;
mod modifiers;
mod render;
mod text;
mod types;

pub use bbox::BBox;
pub use colors::ColorMode;
pub use meta::SymbolMetadata;
pub use types::*;

use std::fmt::Write as _;

use colors::*;
use geo::*;
use meta::*;
use modifiers::*;
use render::*;

use crate::milsymbol::text::build_text_fields;

#[derive(Debug, Clone)]
pub struct TextFields {
    pub quantity: Option<String>,
    pub reinforced_reduced: Option<String>,
    pub staff_comments: Option<String>,
    pub additional_information: Option<String>,
    pub evaluation_rating: Option<String>,
    pub combat_effectiveness: Option<String>,
    pub signature_equipment: Option<String>,
    pub higher_formation: Option<String>,
    pub hostile: Option<String>,
    pub iff_sif: Option<String>,
    pub sigint: Option<String>,
    pub unique_designation: Option<String>,
    pub type_: Option<String>,
    pub dtg: Option<String>,
    pub altitude_depth: Option<String>,
    pub location: Option<String>,
    pub speed: Option<String>,
    pub special_headquarters: Option<String>,
    pub platform_type: Option<String>,
    pub equipment_teardown_time: Option<String>,
    pub common_identifier: Option<String>,
    pub auxiliary_equipment_indicator: Option<String>,
    pub headquarters_element: Option<String>,
    pub installation_composition: Option<String>,
    pub guarded_unit: Option<String>,
    pub special_designator: Option<String>,
}

impl Default for TextFields {
    fn default() -> Self {
        Self {
            quantity: None,
            reinforced_reduced: None,
            staff_comments: None,
            additional_information: None,
            evaluation_rating: None,
            combat_effectiveness: None,
            signature_equipment: None,
            higher_formation: None,
            hostile: None,
            iff_sif: None,
            sigint: None,
            unique_designation: None,
            type_: None,
            dtg: None,
            altitude_depth: None,
            location: None,
            speed: None,
            special_headquarters: None,
            platform_type: None,
            equipment_teardown_time: None,
            common_identifier: None,
            auxiliary_equipment_indicator: None,
            headquarters_element: None,
            installation_composition: None,
            guarded_unit: None,
            special_designator: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MilSymbolOptions {
    pub size: f64,
    pub fill: bool,
    pub frame: bool,
    pub icon: bool,
    pub color_mode: ColorMode,
    pub stroke_width: f64,
    pub outline_width: f64,
    pub outline_color: &'static str,
    pub fill_opacity: f64,
    pub mono_color: bool,
    pub civilian_color: bool,
    pub hq_staff_length: f64,
    pub text_fields: TextFields,
    pub font_color: String,
    pub text_font_size: f64,
    pub text_outline_color: String,
    pub text_outline_width: f64,
}

impl Default for MilSymbolOptions {
    fn default() -> Self {
        Self {
            size: 100.0,
            fill: true,
            frame: true,
            icon: true,
            color_mode: ColorMode::Light,
            stroke_width: 4.0,
            outline_width: 0.0,
            outline_color: "rgb(239,239,239)",
            fill_opacity: 1.0,
            mono_color: false,
            civilian_color: true,
            hq_staff_length: 100.0,
            text_fields: TextFields::default(),
            font_color: "black".to_string(),
            text_font_size: 28.0,
            text_outline_color: String::new(),
            text_outline_width: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MilSymbol {
    sidc: String,
    options: MilSymbolOptions,
    metadata: SymbolMetadata,
    svg: String,
    width: f64,
    height: f64,
    anchor_x: f64,
    anchor_y: f64,
}

impl MilSymbol {
    pub fn new(sidc: &str) -> Self {
        Self::with_options(sidc, MilSymbolOptions::default())
    }

    pub fn with_options(sidc: &str, opts: MilSymbolOptions) -> Self {
        let clean = sidc.replace('*', "-").replace(' ', "");
        let meta = parse_sidc(&clean, &opts);
        let mut s = Self {
            sidc: clean,
            options: opts,
            metadata: meta,
            svg: String::new(),
            width: 0.0,
            height: 0.0,
            anchor_x: 0.0,
            anchor_y: 0.0,
        };
        s.build();
        s
    }

    pub fn sidc(&self) -> &str {
        &self.sidc
    }

    pub fn metadata(&self) -> &SymbolMetadata {
        &self.metadata
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn height(&self) -> f64 {
        self.height
    }

    pub fn anchor(&self) -> (f64, f64) {
        (self.anchor_x, self.anchor_y)
    }

    pub fn as_svg(&self) -> &str {
        &self.svg
    }

    pub fn into_svg(self) -> String {
        self.svg
    }

    fn build(&mut self) {
        let geom = if !self.options.frame && !self.options.icon {
            position_marker_geom()
        } else {
            base_geom(self.metadata.dimension, self.metadata.affiliation)
        };

        let aff = self.metadata.affiliation;
        let civ = self.options.civilian_color && self.metadata.civilian;
        let fp = fill_palette(self.options.color_mode);

        let fill_col: &str = if self.metadata.fill {
            fp.get_civilian(aff, civ)
        } else {
            ""
        };

        let frame_col: &str = if self.metadata.frame {
            if self.metadata.fill && !self.options.mono_color {
                "black"
            } else {
                FRAME_COLOR.get_civilian(aff, civ)
            }
        } else if !self.options.icon {
            "black"
        } else {
            ""
        };

        let mut elems: Vec<Elem> = Vec::with_capacity(16);
        let mut bbox = geom.bbox;
        let sw = if self.options.size >= 10.0 {
            self.options.stroke_width
        } else {
            10.0
        };

        build_outline(&self.options, &geom, frame_col, sw, &mut elems);
        build_frame(
            &self.metadata,
            &self.options,
            &geom,
            fill_col,
            frame_col,
            sw,
            &mut elems,
        );
        build_dimension_decorators(&self.metadata, frame_col, &mut elems);
        build_not_present_overlay(&self.metadata, &self.options, &geom, &mut elems);
        build_dimension_unknown(&self.metadata, frame_col, &mut elems);
        build_context_letter(&self.metadata, &geom, frame_col, &mut elems, &mut bbox);
        build_hq_staff(
            &self.metadata,
            &self.options,
            &geom,
            frame_col,
            &mut elems,
            &mut bbox,
        );
        build_task_force(
            &self.metadata,
            &geom,
            frame_col,
            &self.options,
            &mut elems,
            &mut bbox,
        );
        build_installation(
            &self.metadata,
            &self.options,
            &geom,
            frame_col,
            aff,
            &mut elems,
            &mut bbox,
        );
        build_feint_dummy(
            &self.metadata,
            &self.options,
            &geom,
            frame_col,
            &mut elems,
            &mut bbox,
        );

        if let Some(ech) = self.metadata.echelon {
            let ip = if self.metadata.installation {
                15.0
            } else {
                0.0
            };
            push_echelon(&mut elems, &mut bbox, ech, &geom.bbox, frame_col, sw, ip);
        }
        if let Some(mob) = self.metadata.mobility {
            push_mobility(&mut elems, &mut bbox, mob, &geom.bbox, frame_col, sw);
        }
        if let Some(cond) = self.metadata.condition {
            push_condition(
                &mut elems,
                &mut bbox,
                cond,
                &geom.bbox,
                frame_col,
                self.options.stroke_width,
                self.metadata.fill,
                !self.options.mono_color,
                self.metadata.mobility.is_some(),
            );
        }

        build_text_fields(&self.options, &geom.bbox, frame_col, &mut elems, &mut bbox);

        let sw2 = self.options.stroke_width * 2.0;
        let ow2 = self.options.outline_width * 2.0;
        let base_w = bbox.width() + sw2 + ow2;
        let base_h = bbox.height() + sw2 + ow2;
        self.width = base_w * self.options.size / 100.0;
        self.height = base_h * self.options.size / 100.0;

        let anchor = if self.metadata.headquarters {
            (geom.bbox.x1, geom.bbox.y2 + self.options.hq_staff_length)
        } else {
            (100.0, 100.0)
        };
        let margin = self.options.stroke_width + self.options.outline_width;
        self.anchor_x = (anchor.0 - bbox.x1 + margin) * self.options.size / 100.0;
        self.anchor_y = (anchor.1 - bbox.y1 + margin) * self.options.size / 100.0;

        let vb_x = bbox.x1 - margin;
        let vb_y = bbox.y1 - margin;
        let mut svg = String::with_capacity(2048);
        let _ = write!(
            svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.2\" \
             baseProfile=\"tiny\" width=\"{w}\" height=\"{h}\" \
             viewBox=\"{vx} {vy} {vw} {vh}\">",
            w = self.width,
            h = self.height,
            vx = vb_x,
            vy = vb_y,
            vw = base_w,
            vh = base_h,
        );
        for e in &elems {
            emit_elem(&mut svg, e, self.options.stroke_width);
        }
        svg.push_str("</svg>");
        self.svg = svg;
    }
}

#[cfg(test)]
mod tests;
