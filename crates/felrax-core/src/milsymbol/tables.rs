use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DStandard {
    App6D,
    MilStd2525D,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainIconRow {
    pub symbol_set: &'static str,
    pub path: &'static str,
    pub code6: &'static str,
    pub remarks: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModifierTable {
    Modifier1,
    Modifier2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModifierRow {
    pub symbol_set: &'static str,
    pub table: ModifierTable,
    pub label: &'static str,
    pub code2: &'static str,
    pub category: &'static str,
    pub remarks: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/milsymbol_tables.rs"));

pub fn main_icons(std: DStandard) -> &'static [MainIconRow] {
    match std {
        DStandard::App6D => APP6D_MAIN_ICONS,
        DStandard::MilStd2525D => M2525D_MAIN_ICONS,
    }
}

pub fn modifiers(std: DStandard) -> &'static [ModifierRow] {
    match std {
        DStandard::App6D => APP6D_MODIFIERS,
        DStandard::MilStd2525D => M2525D_MODIFIERS,
    }
}
