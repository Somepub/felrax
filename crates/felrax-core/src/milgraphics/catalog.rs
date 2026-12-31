//! Catalog handling for the military graphics renderer.

use crate::milgraphics::{ControlMeasureCode, Cp, entries};
use std::sync::OnceLock;

const ENTRY_COUNT: u16 = 326;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GraphicSidc(u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GraphicKind {
    Point,
    Line,
    Area,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementKind {
    Path,
    Polygon,
    Rectangle,
    CenterRadius,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementSpec {
    pub kind: PlacementKind,
    pub min_points: usize,
    pub max_points: Option<usize>,
}

impl PlacementSpec {
    pub fn completes_automatically(self, point_count: usize) -> bool {
        self.max_points == Some(point_count)
    }

    pub fn accepts_more_points(self, point_count: usize) -> bool {
        self.max_points.is_none_or(|maximum| point_count < maximum)
    }
}

#[allow(non_upper_case_globals)]
impl GraphicSidc {
    pub const MainAxisOfAdvance: Self = Self(2);
    pub const AxisOfAdvance: Self = Self::MainAxisOfAdvance;
    pub const DirectionOfMainAttack: Self = Self(15);
    pub const DirectionOfAttack: Self = Self::DirectionOfMainAttack;
    pub const PhaseLine: Self = Self(19);
    pub const FinalCoordinationLine: Self = Self(25);
    pub const FinalCoordLine: Self = Self::FinalCoordinationLine;
    pub const LimitOfAdvance: Self = Self(26);
    pub const LineOfDeparture: Self = Self(27);
    pub const Boundary: Self = Self(32);
    pub const ForwardLineOfOwnTroops: Self = Self(44);
    pub const Flot: Self = Self::ForwardLineOfOwnTroops;
    pub const LineOfContact: Self = Self(45);
    pub const AssemblyArea: Self = Self(63);
    pub const EngagementArea: Self = Self(64);
    pub const DropZone: Self = Self(69);
    pub const LandingZone: Self = Self(70);
    pub const PickupZone: Self = Self(72);
    pub const Control: Self = Self(117);
    pub const FortifiedArea: Self = Self(140);
    pub const ObstacleZone: Self = Self(142);

    pub const ExtractionZone: Self = Self(ENTRY_COUNT);
    pub const Target: Self = Self(ENTRY_COUNT + 1);
    pub const PointOfInterest: Self = Self(ENTRY_COUNT + 2);
    pub const CbrnPoint: Self = Self(ENTRY_COUNT + 3);
    pub const SurveyPoint: Self = Self(ENTRY_COUNT + 4);
    pub const DeliveryPoint: Self = Self(ENTRY_COUNT + 5);
    pub const InspectionPoint: Self = Self(ENTRY_COUNT + 6);
    pub const EmergencyPoint: Self = Self(ENTRY_COUNT + 7);

    pub fn all() -> &'static [Self] {
        static ALL: OnceLock<Vec<GraphicSidc>> = OnceLock::new();
        ALL.get_or_init(|| {
            (0..ENTRY_COUNT + 4)
                .map(Self)
                .filter(|graphic| *graphic != Self::ExtractionZone)
                .collect()
        })
    }

    /// Graphics available for task destinations beside the standard's point symbols.
    pub fn task_symbols() -> &'static [Self] {
        static SYMBOLS: OnceLock<Vec<GraphicSidc>> = OnceLock::new();
        SYMBOLS.get_or_init(|| {
            let airfield = Self::all().iter().filter(|graphic| graphic.is_airfield());
            airfield.chain(Self::mission_tasks()).copied().collect()
        })
    }

    pub fn is_task_symbol(self) -> bool {
        self == Self::PointOfInterest || self.is_airfield() || self.is_mission_task()
    }

    fn is_airfield(self) -> bool {
        self.name() == "Airfield"
    }

    pub fn is_mission_task(self) -> bool {
        self.entry_index().is_some_and(|index| {
            let entry = entries::entry(index);
            entry
                .entity
                .as_deref()
                .is_some_and(|entity| entity.starts_with("34"))
                || matches!(
                    entry.name.as_str(),
                    "Ambush"
                        | "AreaDefense"
                        | "AttackByFire"
                        | "Contain"
                        | "FrontalAttack"
                        | "MobileDefense"
                        | "MovementToContact"
                        | "Retain"
                        | "SupportByFire"
                        | "TurningMovement"
                )
        })
    }

    pub fn mission_tasks() -> &'static [Self] {
        static TASKS: OnceLock<Vec<GraphicSidc>> = OnceLock::new();
        TASKS.get_or_init(|| {
            let mut tasks: Vec<_> = Self::all()
                .iter()
                .copied()
                .filter(|graphic| graphic.is_mission_task())
                .collect();
            tasks.sort_by_key(|graphic| graphic.label());
            tasks
        })
    }

    pub fn matches_search(self, query: &str) -> bool {
        let label = self.label().to_lowercase();
        let name = self.name().to_lowercase();
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| label.contains(word) || name.contains(word))
    }

    pub fn all_points() -> &'static [Self] {
        filtered(GraphicKind::Point)
    }

    pub fn all_lines() -> &'static [Self] {
        filtered(GraphicKind::Line)
    }

    pub fn all_areas() -> &'static [Self] {
        filtered(GraphicKind::Area)
    }

    pub fn from_code(code: &str) -> Option<Self> {
        let normalized = code.trim().to_ascii_uppercase().replace('*', "-");
        match normalized.as_str() {
            "FELRAX:SURVEY" => return Some(Self::SurveyPoint),
            "FELRAX:DELIVERY" => return Some(Self::DeliveryPoint),
            "FELRAX:INSPECTION" => return Some(Self::InspectionPoint),
            "FELRAX:EMERGENCY" => return Some(Self::EmergencyPoint),
            _ => {}
        }
        if let Some(code) = ControlMeasureCode::parse(&normalized) {
            return Some(code.graphic);
        }
        let legacy = match normalized.as_str() {
            value if value.starts_with("GFGPGLFC") => Some(Self::FinalCoordinationLine),
            value if value.starts_with("GFGPGLF") => Some(Self::ForwardLineOfOwnTroops),
            value if value.starts_with("GFGPGLC") => Some(Self::LineOfContact),
            value if value.starts_with("GFGPGLP") => Some(Self::PhaseLine),
            value if value.starts_with("GFGPGLLD") => Some(Self::LineOfDeparture),
            value if value.starts_with("GFGPGLL") => Some(Self::LimitOfAdvance),
            value if value.starts_with("GFGPAAA") => Some(Self::MainAxisOfAdvance),
            value if value.starts_with("GFGPDAT") => Some(Self::DirectionOfMainAttack),
            value if value.starts_with("GFGPGLB") => Some(Self::Boundary),
            value if value.starts_with("GFGPGAA") => Some(Self::AssemblyArea),
            value if value.starts_with("GFGPGAE") => Some(Self::EngagementArea),
            value if value.starts_with("GFGPGAF") => Some(Self::FortifiedArea),
            value if value.starts_with("GFGPGAD") => Some(Self::DropZone),
            value if value.starts_with("GFGPGAX") => Some(Self::ExtractionZone),
            value if value.starts_with("GFGPGAL") => Some(Self::LandingZone),
            value if value.starts_with("GFGPGAP") => Some(Self::PickupZone),
            value if value.starts_with("GFGPOAZ") => Some(Self::ObstacleZone),
            value if value.starts_with("GFGPPT") => Some(Self::Target),
            value if value.starts_with("GFGPPOI") => Some(Self::PointOfInterest),
            value if value.starts_with("GFGPNB") => Some(Self::CbrnPoint),
            _ => None,
        };
        if legacy.is_some() {
            return legacy;
        }

        let name = code
            .trim()
            .strip_prefix("TG:")
            .or_else(|| code.trim().strip_prefix("tg:"))
            .unwrap_or(code.trim());
        entries::entry_index(name).map(Self)
    }

    pub fn name(self) -> &'static str {
        match self.0 {
            ENTRY_COUNT => "ExtractionZone",
            value if value == ENTRY_COUNT + 1 => "Target",
            value if value == ENTRY_COUNT + 2 => "PointOfInterest",
            value if value == ENTRY_COUNT + 3 => "CbrnPoint",
            value if value == ENTRY_COUNT + 4 => "SurveyPoint",
            value if value == ENTRY_COUNT + 5 => "DeliveryPoint",
            value if value == ENTRY_COUNT + 6 => "InspectionPoint",
            value if value == ENTRY_COUNT + 7 => "EmergencyPoint",
            index => entries::entry(index).name.as_str(),
        }
    }

    pub fn label(self) -> &'static str {
        match self.0 {
            ENTRY_COUNT => "Extraction Zone",
            value if value == ENTRY_COUNT + 1 => "Target",
            value if value == ENTRY_COUNT + 2 => "Point of Interest",
            value if value == ENTRY_COUNT + 3 => "CBRN Point",
            value if value == ENTRY_COUNT + 4 => "Survey point",
            value if value == ENTRY_COUNT + 5 => "Delivery point",
            value if value == ENTRY_COUNT + 6 => "Inspection point",
            value if value == ENTRY_COUNT + 7 => "Emergency point",
            index => entries::entry(index).display_name.as_str(),
        }
    }

    pub fn sidc(self) -> &'static str {
        match self {
            Self::PhaseLine => "GFGPGLP-------X",
            Self::ForwardLineOfOwnTroops => "GFGPGLF-------X",
            Self::LineOfContact => "GFGPGLC-------X",
            Self::FinalCoordinationLine => "GFGPGLFC------X",
            Self::LimitOfAdvance => "GFGPGLL-------X",
            Self::LineOfDeparture => "GFGPGLLD------X",
            Self::MainAxisOfAdvance => "GFGPAAA-------X",
            Self::DirectionOfMainAttack => "GFGPDAT-------X",
            Self::Boundary => "GFGPGLB-------X",
            Self::AssemblyArea => "GFGPGAA-------X",
            Self::EngagementArea => "GFGPGAE-------X",
            Self::FortifiedArea => "GFGPGAF-------X",
            Self::DropZone => "GFGPGAD-------X",
            Self::ExtractionZone => "GFGPGAX-------X",
            Self::LandingZone => "GFGPGAL-------X",
            Self::PickupZone => "GFGPGAP-------X",
            Self::ObstacleZone => "GFGPOAZ-------X",
            Self::Target => "GFGPPT--------X",
            Self::PointOfInterest => "GFGPPOI-------X",
            Self::CbrnPoint => "GFGPNB--------X",
            Self::SurveyPoint => "FELRAX:SURVEY",
            Self::DeliveryPoint => "FELRAX:DELIVERY",
            Self::InspectionPoint => "FELRAX:INSPECTION",
            Self::EmergencyPoint => "FELRAX:EMERGENCY",
            _ => entries::entry(self.0).code.as_str(),
        }
    }

    pub fn kind(self) -> GraphicKind {
        match self.0 {
            ENTRY_COUNT => GraphicKind::Area,
            value if value > ENTRY_COUNT => GraphicKind::Point,
            index => entries::entry(index).kind(),
        }
    }

    pub fn min_points(self) -> usize {
        self.placement().min_points
    }

    pub fn placement(self) -> PlacementSpec {
        match self.0 {
            ENTRY_COUNT => PlacementSpec {
                kind: PlacementKind::Polygon,
                min_points: 3,
                max_points: None,
            },
            value if value > ENTRY_COUNT => PlacementSpec {
                kind: PlacementKind::CenterRadius,
                min_points: 1,
                max_points: Some(1),
            },
            index => entries::entry(index).placement(),
        }
    }

    pub fn placement_step(self, placed: usize) -> &'static str {
        let named = self
            .entry_index()
            .map_or(&[][..], |index| entries::entry(index).placement_steps());
        if let Some(step) = named.get(placed).or(named.last()) {
            return step;
        }
        match (self.placement().kind, placed) {
            (PlacementKind::Polygon | PlacementKind::Rectangle, 0) => "first corner",
            (PlacementKind::Polygon | PlacementKind::Rectangle, _) => "another corner",
            (PlacementKind::CenterRadius, 0) if self.min_points() < 2 => "position",
            (PlacementKind::CenterRadius, 0) => "centre",
            (PlacementKind::CenterRadius, _) => "outer edge",
            (PlacementKind::Path, 0) => "start of the line",
            (PlacementKind::Path, _) => "point along the line",
        }
    }

    pub fn sample_points(self) -> Vec<Cp> {
        let outline: &[(f64, f64)] = match self.kind() {
            GraphicKind::Point => &[(0.0, 0.0), (100.0, 0.0)],
            GraphicKind::Line => &[(-100.0, 20.0), (0.0, -20.0), (100.0, 20.0)],
            GraphicKind::Area => &[
                (0.0, -100.0),
                (95.0, -31.0),
                (59.0, 81.0),
                (-59.0, 81.0),
                (-95.0, -31.0),
            ],
        };
        let sample = self
            .entry_index()
            .map(|index| entries::entry(index).sample.as_slice())
            .filter(|sample| !sample.is_empty())
            .unwrap_or(outline);
        sample.iter().map(|&(x, y)| Cp::new(x, y)).collect()
    }

    pub fn is_area(self) -> bool {
        self.kind() == GraphicKind::Area
    }

    pub(crate) fn from_entry(index: u16) -> Self {
        Self(index)
    }

    pub(crate) fn entry_index(self) -> Option<u16> {
        (self.0 < ENTRY_COUNT).then_some(self.0)
    }
}

impl Default for GraphicSidc {
    fn default() -> Self {
        Self::PhaseLine
    }
}

fn filtered(kind: GraphicKind) -> &'static [GraphicSidc] {
    static POINTS: OnceLock<Vec<GraphicSidc>> = OnceLock::new();
    static LINES: OnceLock<Vec<GraphicSidc>> = OnceLock::new();
    static AREAS: OnceLock<Vec<GraphicSidc>> = OnceLock::new();
    let storage = match kind {
        GraphicKind::Point => &POINTS,
        GraphicKind::Line => &LINES,
        GraphicKind::Area => &AREAS,
    };
    storage.get_or_init(|| {
        GraphicSidc::all()
            .iter()
            .copied()
            .filter(|graphic| graphic.kind() == kind)
            .collect()
    })
}
