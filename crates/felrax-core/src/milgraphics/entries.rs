use crate::milgraphics::reference::name::Name;
use crate::milgraphics::{
    BBox, Cp, GraphicKind, MilGraphicOptions, PlacementKind, PlacementSpec, VectorMilGraphic,
    render, saved_scenes,
};
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};

const CATALOG_JSON: &str = include_str!("../../assets/milgraphics/catalog.json");

#[derive(Debug, Deserialize)]
struct Catalog {
    graphics: Vec<CatalogEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CatalogEntry {
    pub name: String,
    pub display_name: String,
    #[serde(rename = "type")]
    graphic_type: String,
    placement: CatalogPlacement,
    #[serde(default)]
    pub sample: Vec<(f64, f64)>,
    pub entity: Option<String>,
    #[serde(skip)]
    pub code: String,
    #[serde(skip)]
    reference: Option<Name>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogPlacement {
    kind: String,
    min_points: usize,
    #[serde(default)]
    max_points: Option<usize>,
    #[serde(default)]
    steps: Vec<String>,
}

impl CatalogEntry {
    pub fn kind(&self) -> GraphicKind {
        graphic_kind(&self.graphic_type)
    }

    pub fn placement(&self) -> PlacementSpec {
        PlacementSpec {
            kind: match self.placement.kind.as_str() {
                "polygon" => PlacementKind::Polygon,
                "rectangle" => PlacementKind::Rectangle,
                "centerRadius" => PlacementKind::CenterRadius,
                _ => PlacementKind::Path,
            },
            min_points: self.placement.min_points,
            max_points: self.placement.max_points,
        }
    }

    pub fn placement_steps(&self) -> &[String] {
        &self.placement.steps
    }
}

pub(super) fn graphic_kind(graphic_type: &str) -> GraphicKind {
    match graphic_type {
        "Polygon" => GraphicKind::Area,
        "Point" => GraphicKind::Point,
        _ => GraphicKind::Line,
    }
}

fn catalog() -> &'static [CatalogEntry] {
    static CATALOG: OnceLock<Vec<CatalogEntry>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut catalog: Catalog =
            serde_json::from_str(CATALOG_JSON).expect("valid tactical graphic catalog");
        for entry in &mut catalog.graphics {
            entry.code = format!("TG:{}", entry.name);
            entry.reference = Name::from_name(&entry.name);
        }
        catalog.graphics
    })
}

pub(crate) fn entry(index: u16) -> &'static CatalogEntry {
    &catalog()[index as usize]
}

pub(crate) fn reference_name(index: u16) -> Option<Name> {
    entry(index).reference
}

#[cfg(feature = "milgraphics")]
pub(crate) fn is_ported(index: u16) -> bool {
    entry(index).reference.is_some()
}

pub(crate) fn entity_index(entity: &str) -> Option<u16> {
    static INDEX: OnceLock<HashMap<&str, u16>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            catalog()
                .iter()
                .zip(0..)
                .filter_map(|(entry, index)| Some((entry.entity.as_deref()?, index)))
                .collect()
        })
        .get(entity)
        .copied()
}

pub(crate) fn entry_index(name: &str) -> Option<u16> {
    static INDEX: OnceLock<HashMap<String, u16>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            catalog()
                .iter()
                .enumerate()
                .map(|(index, entry)| (entry.name.to_ascii_lowercase(), index as u16))
                .collect()
        })
        .get(&name.to_ascii_lowercase())
        .copied()
}

pub(crate) fn instantiate(
    index: u16,
    control_points: &[Cp],
    options: &MilGraphicOptions,
    resolution: Option<f64>,
) -> Option<(VectorMilGraphic, BBox)> {
    let entry = entry(index);
    if let Some(result) = entry
        .reference
        .and_then(|name| render::instantiate(name, control_points, options, resolution))
    {
        return Some(result);
    }
    let (mut graphic, bounds) = if entry.reference == Some(Name::FrontalAttack) {
        saved_scenes::instantiate_frontal_attack(control_points, options)?
    } else {
        saved_scenes::instantiate(&entry.name, control_points, options)?
    };
    saved_scenes::adjust_labels(&mut graphic);
    Some((graphic, bounds))
}
