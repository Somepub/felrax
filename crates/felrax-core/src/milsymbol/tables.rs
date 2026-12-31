//! Tables handling for the military symbol renderer.

use super::{Affiliation, Dimension};
use flate2::read::GzDecoder;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::{io::Read, sync::OnceLock};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MainIconRow {
    pub symbol_set: String,
    pub path: String,
    pub code6: String,
    pub remarks: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum ModifierTable {
    Modifier1,
    Modifier2,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ModifierRow {
    pub symbol_set: String,
    pub table: ModifierTable,
    pub label: String,
    pub code: String,
    pub category: String,
    pub remarks: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ValueText {
    pub value: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SymbolSetRow {
    pub code: String,
    pub label: String,
    pub dimension: Dimension,
    pub main_icon_selectable: bool,
    pub modifier_table: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Amplifier {
    pub amplifier_id: String,
    pub label: String,
    pub description: String,
    pub field: String,
    pub max_length: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AmplifierRule {
    pub symbol_set: String,
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TextInputRow {
    pub key: String,
    pub label: String,
    pub field: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ControlMeasureRow {
    pub label: String,
    pub code6: String,
    pub geometry: String,
    pub remarks: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct FrameGeometry {
    pub dimension: Dimension,
    pub affiliation: Affiliation,
    pub shape: String,
    pub bbox: [f64; 4],
    pub path: Option<String>,
    pub circle: Option<[f64; 3]>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct PositionMarkerGeometry {
    pub shape: String,
    pub circle: [f64; 3],
    pub bbox: [f64; 4],
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct Palette {
    pub friend: String,
    pub hostile: String,
    pub neutral: String,
    pub unknown: String,
    pub civilian: String,
}

impl Palette {
    pub fn get(&self, affiliation: Affiliation) -> &str {
        match affiliation {
            Affiliation::Friend => &self.friend,
            Affiliation::Hostile => &self.hostile,
            Affiliation::Neutral => &self.neutral,
            Affiliation::Unknown => &self.unknown,
        }
    }

    pub fn get_civilian(&self, affiliation: Affiliation, civilian: bool) -> &str {
        if civilian {
            &self.civilian
        } else {
            self.get(affiliation)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct FillPalettes {
    light: Palette,
    medium: Palette,
    dark: Palette,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Palettes {
    fill: FillPalettes,
    frame: Palette,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Geometry {
    frames: Vec<FrameGeometry>,
    position_marker: PositionMarkerGeometry,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct IconRow {
    symbol_set: String,
    code6: String,
    pub svg: String,
    pub bbox: Option<[f64; 4]>,
    #[serde(default)]
    pub labels: BTreeMap<String, LabelSlot>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct LabelSlot(pub f64, pub f64, pub LabelAnchor, pub f64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LabelAnchor {
    Start,
    Middle,
    End,
}

impl LabelAnchor {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Middle => "middle",
            Self::End => "end",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Tables {
    standard: String,
    symbol_sets: Vec<SymbolSetRow>,
    value_tables: ValueTables,
    amplifiers: Vec<Amplifier>,
    amplifier_rules: Vec<AmplifierRule>,
    text_inputs: Vec<TextInputRow>,
    main_icons: Vec<MainIconRow>,
    control_measures: Vec<ControlMeasureRow>,
    modifiers: Vec<ModifierRow>,
    icons: Vec<IconRow>,
    geometry: Geometry,
    palettes: Palettes,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct ValueTables {
    context: Vec<ValueText>,
    standard_identity: Vec<ValueText>,
    status: Vec<ValueText>,
    hq_tf_dummy: Vec<ValueText>,
    echelon: Vec<ValueText>,
    mobility: Vec<ValueText>,
    leadership: Vec<ValueText>,
    towed_array: Vec<ValueText>,
}

static TABLES: OnceLock<Tables> = OnceLock::new();

fn load_tables() -> Tables {
    let compressed = include_bytes!("../../assets/milsymbol/milsymbol.json.gz");
    let mut decoder = GzDecoder::new(compressed.as_slice());
    let mut json = Vec::new();
    decoder
        .read_to_end(&mut json)
        .expect("embedded milsymbol table asset must decompress");
    let tables: Tables =
        serde_json::from_slice(&json).expect("embedded milsymbol table asset must be valid JSON");
    assert_eq!(tables.standard, "APP-06(E)(1)");
    tables
}

fn tables() -> &'static Tables {
    TABLES.get_or_init(load_tables)
}

pub fn symbol_sets() -> &'static [SymbolSetRow] {
    &tables().symbol_sets
}

pub fn symbol_set(code: &str) -> Option<&'static SymbolSetRow> {
    tables().symbol_sets.iter().find(|row| row.code == code)
}

pub fn main_icons() -> &'static [MainIconRow] {
    &tables().main_icons
}

pub fn main_icon_is_selectable(row: &MainIconRow) -> bool {
    !row.remarks.to_ascii_lowercase().contains("reserved") && !row.path.contains("{Disused}")
}

pub fn first_selectable_main_icon(symbol_set: &str) -> Option<&'static MainIconRow> {
    tables()
        .main_icons
        .iter()
        .find(|row| row.symbol_set == symbol_set && main_icon_is_selectable(row))
}

pub fn selectable_main_icon(symbol_set: &str, code6: &str) -> Option<&'static MainIconRow> {
    tables().main_icons.iter().find(|row| {
        row.symbol_set == symbol_set && row.code6 == code6 && main_icon_is_selectable(row)
    })
}

pub fn control_measures() -> &'static [ControlMeasureRow] {
    &tables().control_measures
}

pub fn modifiers() -> &'static [ModifierRow] {
    &tables().modifiers
}

pub fn amplifiers() -> &'static [Amplifier] {
    &tables().amplifiers
}

pub fn text_inputs() -> &'static [TextInputRow] {
    &tables().text_inputs
}

pub fn amplifier_allowed_in_symbolset(symbol_set: &str, field: &str) -> bool {
    tables()
        .amplifier_rules
        .iter()
        .find(|row| row.symbol_set == symbol_set)
        .is_some_and(|row| row.fields.iter().any(|item| item == field))
}

pub fn text_field_is_shown(symbol_set: &str, code6: &str, field: &str) -> bool {
    match lookup_icon(symbol_set == "25", symbol_set, code6) {
        Some(icon) if !icon.labels.is_empty() => icon.labels.contains_key(field),
        _ => amplifier_allowed_in_symbolset(symbol_set, field),
    }
}

pub fn value_table(name: &str) -> &'static [ValueText] {
    let values = &tables().value_tables;
    match name {
        "context" => &values.context,
        "standard_identity" => &values.standard_identity,
        "status" => &values.status,
        "hq_tf_dummy" => &values.hq_tf_dummy,
        "echelon" => &values.echelon,
        "mobility" => &values.mobility,
        "leadership" => &values.leadership,
        "towed_array" => &values.towed_array,
        _ => &[],
    }
}

pub(crate) fn frame_geometry(
    dimension: Dimension,
    affiliation: Affiliation,
) -> &'static FrameGeometry {
    tables()
        .geometry
        .frames
        .iter()
        .find(|row| row.dimension == dimension && row.affiliation == affiliation)
        .expect("embedded milsymbol asset must define every frame geometry")
}

pub(crate) fn position_marker_geometry() -> &'static PositionMarkerGeometry {
    &tables().geometry.position_marker
}

pub(crate) fn fill_palette(mode: super::ColorMode) -> &'static Palette {
    match mode {
        super::ColorMode::Light => &tables().palettes.fill.light,
        super::ColorMode::Medium => &tables().palettes.fill.medium,
        super::ColorMode::Dark => &tables().palettes.fill.dark,
    }
}

pub(crate) fn frame_palette() -> &'static Palette {
    &tables().palettes.frame
}

pub(crate) fn lookup_icon(
    number_sidc: bool,
    symbol_set: &str,
    code6: &str,
) -> Option<&'static IconRow> {
    if !number_sidc || symbol_set.is_empty() || code6.len() < 6 {
        return None;
    }
    let icons = &tables().icons;
    icons
        .binary_search_by(|row| {
            row.symbol_set
                .as_str()
                .cmp(symbol_set)
                .then_with(|| row.code6.as_str().cmp(code6))
        })
        .ok()
        .map(|index| &icons[index])
}
