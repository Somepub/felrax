//! Military symbol data and rendering.

// Ported from https://github.com/spatialillusions/milsymbol.
// There are new libraries that weren't available when I started the project. I guess I was just too lazy to publish my own milsymbol crate lol.
// https://github.com/luofang34/milsymbol
// https://codeberg.org/bcow/milsymbol-rs
mod colors;
mod geo;
mod meta;
mod modifiers;
mod render;
mod tables;
mod text;

pub use colors::ColorMode;
pub use meta::SymbolMetadata;
pub use tables::*;

use std::fmt::Write as _;

use colors::*;
use geo::*;
use meta::*;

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
) -> Option<&'static str> {
    tables::lookup_icon(number_sidc, symbol_set, code6)
}
use render::*;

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
    pub iff_sif: Option<String>,
    pub sigint_mobility: Option<String>,
    pub unique_designation: Option<String>,
    pub type_: Option<String>,
    pub dtg: Option<String>,
    pub dtg_period: Option<String>,
    pub altitude_depth: Option<String>,
    pub location: Option<String>,
    pub speed: Option<String>,
    pub special_headquarters: Option<String>,
    pub engagement_bar_text: Option<String>,
    pub unlisted_point_information: Option<String>,
    pub boundary_unique_identifier: Option<String>,
    pub controlling_headquarters: Option<String>,
    pub platform_type: Option<String>,
    pub equipment_teardown_time: Option<String>,
    pub common_identifier: Option<String>,
    pub installation_capacity: Option<String>,
    pub network_identifier: Option<String>,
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
            iff_sif: None,
            sigint_mobility: None,
            unique_designation: None,
            type_: None,
            dtg: None,
            dtg_period: None,
            altitude_depth: None,
            location: None,
            speed: None,
            special_headquarters: None,
            engagement_bar_text: None,
            unlisted_point_information: None,
            boundary_unique_identifier: None,
            controlling_headquarters: None,
            platform_type: None,
            equipment_teardown_time: None,
            common_identifier: None,
            installation_capacity: None,
            network_identifier: None,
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
    pub outside_frame_color: Option<&'static str>,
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
            outside_frame_color: None,
            text_fields: TextFields::default(),
            font_color: "black".to_string(),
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
pub struct MilSymbolTextState {
    pub quantity: String,
    pub reinforced_reduced: String,
    pub staff_comments: String,
    pub additional_information: String,
    pub evaluation_rating: String,
    pub combat_effectiveness: String,
    pub signature_equipment: String,
    pub higher_formation: String,
    pub iff_sif: String,
    pub sigint_mobility: String,
    pub unique_designation: String,
    pub type_: String,
    pub dtg: String,
    pub dtg_period: String,
    pub altitude_depth: String,
    pub location: String,
    pub speed: String,
    pub special_headquarters: String,
    pub engagement_bar_text: String,
    pub unlisted_point_information: String,
    pub boundary_unique_identifier: String,
    pub controlling_headquarters: String,
    pub platform_type: String,
    pub equipment_teardown_time: String,
    pub common_identifier: String,
    pub installation_capacity: String,
    pub network_identifier: String,
    pub headquarters_element: String,
    pub installation_composition: String,
    pub guarded_unit: String,
    pub special_designator: String,
}

impl Default for MilSymbolTextState {
    fn default() -> Self {
        Self {
            quantity: String::new(),
            reinforced_reduced: String::new(),
            staff_comments: String::new(),
            additional_information: String::new(),
            evaluation_rating: String::new(),
            combat_effectiveness: String::new(),
            signature_equipment: String::new(),
            higher_formation: String::new(),
            iff_sif: String::new(),
            sigint_mobility: String::new(),
            unique_designation: String::new(),
            type_: String::new(),
            dtg: String::new(),
            dtg_period: String::new(),
            altitude_depth: String::new(),
            location: String::new(),
            speed: String::new(),
            special_headquarters: String::new(),
            engagement_bar_text: String::new(),
            unlisted_point_information: String::new(),
            boundary_unique_identifier: String::new(),
            controlling_headquarters: String::new(),
            platform_type: String::new(),
            equipment_teardown_time: String::new(),
            common_identifier: String::new(),
            installation_capacity: String::new(),
            network_identifier: String::new(),
            headquarters_element: String::new(),
            installation_composition: String::new(),
            guarded_unit: String::new(),
            special_designator: String::new(),
        }
    }
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

impl From<&MilSymbolTextState> for TextFields {
    fn from(text_state: &MilSymbolTextState) -> Self {
        Self {
            quantity: non_empty(&text_state.quantity),
            reinforced_reduced: non_empty(&text_state.reinforced_reduced),
            staff_comments: non_empty(&text_state.staff_comments),
            additional_information: non_empty(&text_state.additional_information),
            evaluation_rating: non_empty(&text_state.evaluation_rating),
            combat_effectiveness: non_empty(&text_state.combat_effectiveness),
            signature_equipment: non_empty(&text_state.signature_equipment),
            higher_formation: non_empty(&text_state.higher_formation),
            iff_sif: non_empty(&text_state.iff_sif),
            sigint_mobility: non_empty(&text_state.sigint_mobility),
            unique_designation: non_empty(&text_state.unique_designation),
            type_: non_empty(&text_state.type_),
            dtg: non_empty(&text_state.dtg),
            dtg_period: non_empty(&text_state.dtg_period),
            altitude_depth: non_empty(&text_state.altitude_depth),
            location: non_empty(&text_state.location),
            speed: non_empty(&text_state.speed),
            special_headquarters: non_empty(&text_state.special_headquarters),
            engagement_bar_text: non_empty(&text_state.engagement_bar_text),
            unlisted_point_information: non_empty(&text_state.unlisted_point_information),
            boundary_unique_identifier: non_empty(&text_state.boundary_unique_identifier),
            controlling_headquarters: non_empty(&text_state.controlling_headquarters),
            platform_type: non_empty(&text_state.platform_type),
            equipment_teardown_time: non_empty(&text_state.equipment_teardown_time),
            common_identifier: non_empty(&text_state.common_identifier),
            installation_capacity: non_empty(&text_state.installation_capacity),
            network_identifier: non_empty(&text_state.network_identifier),
            headquarters_element: non_empty(&text_state.headquarters_element),
            installation_composition: non_empty(&text_state.installation_composition),
            guarded_unit: non_empty(&text_state.guarded_unit),
            special_designator: non_empty(&text_state.special_designator),
        }
    }
}

impl MilSymbolTextState {
    pub fn to_map(&self) -> std::collections::HashMap<String, String> {
        let mut fields = std::collections::HashMap::new();

        macro_rules! insert {
            ($($name:ident),* $(,)?) => {
                $(if !self.$name.is_empty() {
                    fields.insert(stringify!($name).to_string(), self.$name.clone());
                })*
            };
        }

        insert!(
            quantity,
            reinforced_reduced,
            staff_comments,
            additional_information,
            evaluation_rating,
            combat_effectiveness,
            signature_equipment,
            higher_formation,
            iff_sif,
            sigint_mobility,
            unique_designation,
            type_,
            dtg,
            dtg_period,
            altitude_depth,
            location,
            speed,
            special_headquarters,
            engagement_bar_text,
            unlisted_point_information,
            boundary_unique_identifier,
            controlling_headquarters,
            platform_type,
            equipment_teardown_time,
            common_identifier,
            installation_capacity,
            network_identifier,
            headquarters_element,
            installation_composition,
            guarded_unit,
            special_designator,
        );

        fields
    }

    pub fn from_map(fields: &std::collections::HashMap<String, String>) -> Self {
        let mut state = Self::default();

        macro_rules! assign {
            ($($name:ident),* $(,)?) => {
                $(if let Some(value) = fields.get(stringify!($name)) {
                    state.$name = value.clone();
                })*
            };
        }

        assign!(
            quantity,
            reinforced_reduced,
            staff_comments,
            additional_information,
            evaluation_rating,
            combat_effectiveness,
            signature_equipment,
            higher_formation,
            iff_sif,
            sigint_mobility,
            unique_designation,
            type_,
            dtg,
            dtg_period,
            altitude_depth,
            location,
            speed,
            special_headquarters,
            engagement_bar_text,
            unlisted_point_information,
            boundary_unique_identifier,
            controlling_headquarters,
            platform_type,
            equipment_teardown_time,
            common_identifier,
            installation_capacity,
            network_identifier,
            headquarters_element,
            installation_composition,
            guarded_unit,
            special_designator,
        );

        state
    }

    pub fn value_mut(&mut self, key: &str) -> Option<&mut String> {
        match key {
            "quantity" => Some(&mut self.quantity),
            "reinforced_reduced" => Some(&mut self.reinforced_reduced),
            "staff_comments" => Some(&mut self.staff_comments),
            "additional_information" => Some(&mut self.additional_information),
            "evaluation_rating" => Some(&mut self.evaluation_rating),
            "combat_effectiveness" => Some(&mut self.combat_effectiveness),
            "signature_equipment" => Some(&mut self.signature_equipment),
            "higher_formation" => Some(&mut self.higher_formation),
            "iff_sif" => Some(&mut self.iff_sif),
            "sigint_mobility" => Some(&mut self.sigint_mobility),
            "unique_designation" => Some(&mut self.unique_designation),
            "type_" => Some(&mut self.type_),
            "dtg" => Some(&mut self.dtg),
            "dtg_period" => Some(&mut self.dtg_period),
            "altitude_depth" => Some(&mut self.altitude_depth),
            "location" => Some(&mut self.location),
            "speed" => Some(&mut self.speed),
            "special_headquarters" => Some(&mut self.special_headquarters),
            "engagement_bar_text" => Some(&mut self.engagement_bar_text),
            "unlisted_point_information" => Some(&mut self.unlisted_point_information),
            "boundary_unique_identifier" => Some(&mut self.boundary_unique_identifier),
            "controlling_headquarters" => Some(&mut self.controlling_headquarters),
            "platform_type" => Some(&mut self.platform_type),
            "equipment_teardown_time" => Some(&mut self.equipment_teardown_time),
            "common_identifier" => Some(&mut self.common_identifier),
            "installation_capacity" => Some(&mut self.installation_capacity),
            "network_identifier" => Some(&mut self.network_identifier),
            "headquarters_element" => Some(&mut self.headquarters_element),
            "installation_composition" => Some(&mut self.installation_composition),
            "guarded_unit" => Some(&mut self.guarded_unit),
            "special_designator" => Some(&mut self.special_designator),
            _ => None,
        }
    }
}

impl TextFields {
    pub fn from_map(fields: &std::collections::HashMap<String, String>) -> Self {
        let get = |name: &str| fields.get(name).filter(|value| !value.is_empty()).cloned();

        Self {
            quantity: get("quantity"),
            reinforced_reduced: get("reinforced_reduced"),
            staff_comments: get("staff_comments"),
            additional_information: get("additional_information"),
            evaluation_rating: get("evaluation_rating"),
            combat_effectiveness: get("combat_effectiveness"),
            signature_equipment: get("signature_equipment"),
            higher_formation: get("higher_formation"),
            iff_sif: get("iff_sif"),
            sigint_mobility: get("sigint_mobility"),
            unique_designation: get("unique_designation"),
            type_: get("type_"),
            dtg: get("dtg"),
            dtg_period: get("dtg_period"),
            altitude_depth: get("altitude_depth"),
            location: get("location"),
            speed: get("speed"),
            special_headquarters: get("special_headquarters"),
            engagement_bar_text: get("engagement_bar_text"),
            unlisted_point_information: get("unlisted_point_information"),
            boundary_unique_identifier: get("boundary_unique_identifier"),
            controlling_headquarters: get("controlling_headquarters"),
            platform_type: get("platform_type"),
            equipment_teardown_time: get("equipment_teardown_time"),
            common_identifier: get("common_identifier"),
            installation_capacity: get("installation_capacity"),
            network_identifier: get("network_identifier"),
            headquarters_element: get("headquarters_element"),
            installation_composition: get("installation_composition"),
            guarded_unit: get("guarded_unit"),
            special_designator: get("special_designator"),
        }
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

            text: MilSymbolTextState::default(),
        }
    }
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
        let mut clean = sidc.replace('*', "-").replace(' ', "");

        let bytes = clean.as_bytes();
        let is_num = bytes.len() >= 2 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit();
        if is_num {
            clean = clean.replace('-', "");
        }

        let meta = parse_sidc(&clean, &opts);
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
                frame_palette().get_civilian(aff, civ)
            }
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

#[cfg(test)]
mod tests;
