//! Catalog handling for the military graphics renderer.

use crate::milgraphics::upstream;
use std::sync::OnceLock;

const UPSTREAM_COUNT: u16 = 326;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GraphicSidc(u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

    pub const ExtractionZone: Self = Self(UPSTREAM_COUNT);
    pub const Target: Self = Self(UPSTREAM_COUNT + 1);
    pub const PointOfInterest: Self = Self(UPSTREAM_COUNT + 2);
    pub const CbrnPoint: Self = Self(UPSTREAM_COUNT + 3);
    pub const SurveyPoint: Self = Self(UPSTREAM_COUNT + 4);
    pub const DeliveryPoint: Self = Self(UPSTREAM_COUNT + 5);
    pub const InspectionPoint: Self = Self(UPSTREAM_COUNT + 6);
    pub const EmergencyPoint: Self = Self(UPSTREAM_COUNT + 7);

    pub fn all() -> &'static [Self] {
        static ALL: OnceLock<Vec<GraphicSidc>> = OnceLock::new();
        ALL.get_or_init(|| (0..UPSTREAM_COUNT + 4).map(Self).collect())
    }

    /// Graphics available for task destinations, including the native point of interest.
    pub fn task_points() -> &'static [Self] {
        static POINTS: OnceLock<Vec<GraphicSidc>> = OnceLock::new();
        POINTS.get_or_init(|| {
            Self::all_points()
                .iter()
                .copied()
                .filter(|point| point.is_task_point())
                .collect()
        })
    }

    pub fn is_task_point(self) -> bool {
        self == Self::PointOfInterest
            || self.upstream_index().is_some()
                && matches!(
                    self.name(),
                    "Control"
                        | "CordonAndSearch"
                        | "Isolate"
                        | "Retain"
                        | "Secure"
                        | "Contain"
                        | "Occupy"
                )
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
        upstream::scene_index(name).map(Self)
    }

    pub fn name(self) -> &'static str {
        match self.0 {
            UPSTREAM_COUNT => "ExtractionZone",
            value if value == UPSTREAM_COUNT + 1 => "Target",
            value if value == UPSTREAM_COUNT + 2 => "PointOfInterest",
            value if value == UPSTREAM_COUNT + 3 => "CbrnPoint",
            value if value == UPSTREAM_COUNT + 4 => "SurveyPoint",
            value if value == UPSTREAM_COUNT + 5 => "DeliveryPoint",
            value if value == UPSTREAM_COUNT + 6 => "InspectionPoint",
            value if value == UPSTREAM_COUNT + 7 => "EmergencyPoint",
            index => upstream::scene(index).name.as_str(),
        }
    }

    pub fn label(self) -> &'static str {
        match self.0 {
            UPSTREAM_COUNT => "Extraction Zone",
            value if value == UPSTREAM_COUNT + 1 => "Target",
            value if value == UPSTREAM_COUNT + 2 => "Point of Interest",
            value if value == UPSTREAM_COUNT + 3 => "CBRN Point",
            value if value == UPSTREAM_COUNT + 4 => "Survey point",
            value if value == UPSTREAM_COUNT + 5 => "Delivery point",
            value if value == UPSTREAM_COUNT + 6 => "Inspection point",
            value if value == UPSTREAM_COUNT + 7 => "Emergency point",
            index => upstream::scene(index).display_name.as_str(),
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
            _ => upstream::scene(self.0).code.as_str(),
        }
    }

    pub fn kind(self) -> GraphicKind {
        match self.0 {
            UPSTREAM_COUNT => GraphicKind::Area,
            value if value > UPSTREAM_COUNT => GraphicKind::Point,
            index => upstream::scene(index).kind(),
        }
    }

    pub fn min_points(self) -> usize {
        self.placement().min_points
    }

    pub fn placement(self) -> PlacementSpec {
        match self.0 {
            UPSTREAM_COUNT => PlacementSpec {
                kind: PlacementKind::Polygon,
                min_points: 3,
                max_points: None,
            },
            value if value > UPSTREAM_COUNT => PlacementSpec {
                kind: PlacementKind::CenterRadius,
                min_points: 1,
                max_points: Some(1),
            },
            index => upstream::scene(index).placement(),
        }
    }

    pub fn is_area(self) -> bool {
        self.kind() == GraphicKind::Area
    }

    pub(crate) fn upstream_index(self) -> Option<u16> {
        (self.0 < UPSTREAM_COUNT).then_some(self.0)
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
