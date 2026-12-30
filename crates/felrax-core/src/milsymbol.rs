//! Military symbol data and rendering.

// Ported from https://github.com/spatialillusions/milsymbol.
// There are new libraries that weren't available when I started the project. I guess I was just too lazy to publish my own milsymbol crate lol.
// https://github.com/luofang34/milsymbol
// https://codeberg.org/bcow/milsymbol-rs
mod colors;
mod control_points;
mod geo;
mod legacy;
mod meta;
mod modifiers;
mod render;
mod tables;
mod text;
mod text_fields;

#[cfg(test)]
mod tests;

pub use colors::ColorMode;
pub use control_points::{ControlPoint, control_points};
use geo::{base_geom, position_marker_geom};
pub(crate) use legacy::{letter_sidc_to_number, number_sidc_to_letter};
use meta::parse_sidc;
pub use meta::{SymbolMetadata, is_complete_numeric_sidc};
use render::{SymbolBuilder, emit_elem};
use std::fmt::Write as _;
pub use tables::{
    Amplifier, AmplifierRule, ControlMeasureRow, MainIconRow, ModifierRow, ModifierTable,
    SymbolSetRow, TextInputRow, ValueText, amplifier_allowed_in_symbolset, amplifiers,
    control_measures, first_selectable_main_icon, main_icon_is_selectable, main_icons, modifiers,
    selectable_main_icon, symbol_set, symbol_sets, text_field_is_shown, text_inputs, value_table,
};
use tables::{fill_palette, frame_palette};
pub use text_fields::{MilSymbolTextState, TextFields, symbol_name};

pub(crate) const LEGACY_TAK_MILSYMBOL_FIELD: &str = "__felrax_legacy_tak_milsymbol";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
pub enum Affiliation {
    Friend,
    Hostile,
    Neutral,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
pub enum Dimension {
    Air,
    Ground,
    Sea,
    Subsurface,
    LandDismountedIndividual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Reality,
    Exercise,
    Simulation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    FullyCapable,
    Damaged,
    Destroyed,
    FullToCapacity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Echelon {
    TeamCrew,
    Squad,
    Section,
    PlatoonDetachment,
    CompanyBatteryTroop,
    BattalionSquadron,
    RegimentGroup,
    Brigade,
    Division,
    CorpsMef,
    Army,
    ArmyGroupFront,
    RegionTheater,
    Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leadership {
    Leader,
}

impl Echelon {
    pub fn sidc_letter_code(self) -> char {
        match self {
            Self::TeamCrew => 'A',
            Self::Squad => 'B',
            Self::Section => 'C',
            Self::PlatoonDetachment => 'D',
            Self::CompanyBatteryTroop => 'E',
            Self::BattalionSquadron => 'F',
            Self::RegimentGroup => 'G',
            Self::Brigade => 'H',
            Self::Division => 'I',
            Self::CorpsMef => 'J',
            Self::Army => 'K',
            Self::ArmyGroupFront => 'L',
            Self::RegionTheater => 'M',
            Self::Command => 'N',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mobility {
    WheeledLimited,
    WheeledCrossCountry,
    Tracked,
    WheeledAndTracked,
    Towed,
    Rail,
    OverSnow,
    Sled,
    PackAnimals,
    Barge,
    Amphibious,
    ShortTowedArray,
    LongTowedArray,
}

pub(crate) fn lookup_icon(
    number_sidc: bool,
    symbol_set: &str,
    code6: &str,
) -> Option<&'static tables::IconRow> {
    tables::lookup_icon(number_sidc, symbol_set, code6)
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
    pub outside_frame_color: Option<&'static str>,
    pub text_fields: TextFields,
    /// An empty value inherits the outside frame color.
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
            outside_frame_color: None,
            text_fields: TextFields::default(),
            font_color: String::new(),
            text_font_size: 28.0,
            text_outline_color: "white".to_string(),
            text_outline_width: 6.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MainIconThumbKey {
    symbol_set: [u8; 2],
    em: [u8; 2],
    code6: [u8; 6],
    context: char,
    sid: char,
    status: char,
    hq_tf_dummy: char,
}

impl MainIconThumbKey {
    pub fn from_state_and_row(state: &MilSymbolBuilderState, code6: &str) -> Option<Self> {
        let ss = normalize_digits(&state.symbol_set, 2);
        let em = normalize_digits(&state.echelon_mobility, 2);
        let c6s = normalize_digits(code6, 6);

        let ssb = ss.as_bytes();
        let emb = em.as_bytes();
        let c6b = c6s.as_bytes();

        if ssb.len() != 2 || emb.len() != 2 || c6b.len() != 6 {
            return None;
        }

        Some(Self {
            symbol_set: [ssb[0], ssb[1]],
            em: [emb[0], emb[1]],
            code6: [c6b[0], c6b[1], c6b[2], c6b[3], c6b[4], c6b[5]],
            context: state.context,
            sid: state.sid,
            status: state.status,
            hq_tf_dummy: state.hq_tf_dummy,
        })
    }

    pub fn texture_name(self) -> String {
        format!(
            "ms_icon:{}{}:{}{}{}{}:{}{}:{}{}{}{}{}{}",
            self.symbol_set[0] as char,
            self.symbol_set[1] as char,
            self.context,
            self.sid,
            self.status,
            self.hq_tf_dummy,
            self.em[0] as char,
            self.em[1] as char,
            self.code6[0] as char,
            self.code6[1] as char,
            self.code6[2] as char,
            self.code6[3] as char,
            self.code6[4] as char,
            self.code6[5] as char,
        )
    }

    pub fn sidc(self) -> String {
        let mut s = String::with_capacity(30);
        s.push_str("14");
        s.push(self.context);
        s.push(self.sid);
        s.push(self.symbol_set[0] as char);
        s.push(self.symbol_set[1] as char);
        s.push(self.status);
        s.push(self.hq_tf_dummy);
        s.push(self.em[0] as char);
        s.push(self.em[1] as char);
        s.push(self.code6[0] as char);
        s.push(self.code6[1] as char);
        s.push(self.code6[2] as char);
        s.push(self.code6[3] as char);
        s.push(self.code6[4] as char);
        s.push(self.code6[5] as char);
        s.push_str("0000");
        s.push_str("0000000000");
        s
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct MilSymbolBuilderState {
    pub context: char,
    pub sid: char,
    pub symbol_set: String,
    pub status: char,
    pub hq_tf_dummy: char,
    pub echelon_mobility: String,
    #[serde(skip)]
    pub main_icon_search: String,
    pub main_icon_code6: String,

    #[serde(default)]
    pub outline: Option<bool>,
    pub text: MilSymbolTextState,
}

impl Default for MilSymbolBuilderState {
    fn default() -> Self {
        Self {
            context: '0',
            sid: '3',
            symbol_set: "10".to_string(),
            status: '0',
            hq_tf_dummy: '0',
            echelon_mobility: "00".to_string(),

            main_icon_search: String::new(),
            main_icon_code6: tables::first_selectable_main_icon("10")
                .map(|row| row.code6.clone())
                .unwrap_or_default(),

            outline: None,
            text: MilSymbolTextState::default(),
        }
    }
}

pub fn symbol_outline(symbol_set: &str, outline: Option<bool>) -> bool {
    outline.unwrap_or(symbol_set == "25")
}

impl MilSymbolBuilderState {
    pub fn to_sidc(&self) -> String {
        let version = "14";

        let symbol_set = normalize_digits(&self.symbol_set, 2);
        let em = normalize_digits(&self.echelon_mobility, 2);
        let code6 = normalize_digits(&self.main_icon_code6, 6);
        let func10 = format!("{code6}0000");

        format!(
            "{version}{ctx}{sid}{ss}{status}{hq}{em}{func10}0000000000",
            ctx = self.context,
            sid = self.sid,
            ss = symbol_set,
            status = self.status,
            hq = self.hq_tf_dummy,
            em = em,
        )
    }
}

pub fn normalize_digits(input: &str, width: usize) -> String {
    let mut s: String = input.chars().filter(|c| c.is_ascii_digit()).collect();
    while s.len() < width {
        s.push('0');
    }
    s.truncate(width);
    s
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
        let source = sidc.replace(' ', "");
        let mut clean = source.replace('*', "-");

        let bytes = clean.as_bytes();
        let is_num = bytes.len() >= 2 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit();
        if is_num {
            clean = clean.replace('-', "");
        }

        let metadata_sidc = if is_num {
            clean.clone()
        } else {
            letter_sidc_to_number(&source).unwrap_or_else(|| clean.clone())
        };
        let meta = parse_sidc(&metadata_sidc, &opts);
        let mut output_sidc = Self {
            sidc: clean,
            options: opts,
            metadata: meta,
            svg: String::new(),
            width: 0.0,
            height: 0.0,
            anchor_x: 0.0,
            anchor_y: 0.0,
        };
        output_sidc.build();
        output_sidc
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
        let mut geom = if !self.options.frame && !self.options.icon {
            position_marker_geom()
        } else {
            base_geom(self.metadata.dimension, self.metadata.affiliation)
        };
        let control_measure = self.options.icon && self.metadata.symbol_set == "25";
        if control_measure
            && let Some([x1, y1, x2, y2]) = self.metadata.main_icon().and_then(|icon| icon.bbox)
        {
            geom.bbox = crate::bbox::BBox::new(x1, y1, x2, y2);
        }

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
                frame_palette().get_civilian(aff, civ)
            }
        } else if control_measure && aff == Affiliation::Hostile {
            "rgb(255,0,0)"
        } else if control_measure {
            self.options.outside_frame_color.unwrap_or("black")
        } else if !self.options.icon {
            "black"
        } else {
            ""
        };

        let sw = if self.options.size >= 10.0 {
            self.options.stroke_width
        } else {
            10.0
        };

        let mut builder = SymbolBuilder::new(
            &self.metadata,
            &self.options,
            &geom,
            fill_col,
            frame_col,
            sw,
        );
        builder
            .outline()
            .frame()
            .icon()
            .dimension_decorators()
            .not_present_overlay()
            .dimension_unknown()
            .context_letter()
            .hq_staff()
            .leadership()
            .task_force()
            .installation()
            .feint_dummy()
            .modifiers()
            .text_fields();

        let bbox = builder.bbox;
        let elems = builder.elems;

        let sw2 = self.options.stroke_width * 2.0;
        let ow2 = self.options.outline_width * 2.0;
        let base_w = bbox.width() + sw2 + ow2;
        let base_h = bbox.height() + sw2 + ow2;
        self.width = base_w * self.options.size / 100.0;
        self.height = base_h * self.options.size / 100.0;

        let anchor = if self.metadata.headquarters {
            (
                geom.bbox.x1(),
                geom.bbox.y2() + self.options.hq_staff_length,
            )
        } else {
            (100.0, 100.0)
        };
        let margin = self.options.stroke_width + self.options.outline_width;
        self.anchor_x = (anchor.0 - bbox.x1() + margin) * self.options.size / 100.0;
        self.anchor_y = (anchor.1 - bbox.y1() + margin) * self.options.size / 100.0;

        let vb_x = bbox.x1() - margin;
        let vb_y = bbox.y1() - margin;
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
