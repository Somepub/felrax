use crate::milgraphics::reference::types::{Color, Echelon, RouteDirection};
use crate::milgraphics::{GraphicSidc, entries};

const CONTROL_MEASURES: &str = "25";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolStandard {
    MilStd2525D,
    MilStd2525DChange1,
    MilStd2525E,
    App6EVersion1,
    MilStd2525EChange1,
    App6EVersion2,
}

impl SymbolStandard {
    pub fn version(self) -> &'static str {
        match self {
            Self::MilStd2525D => "10",
            Self::MilStd2525DChange1 => "11",
            Self::MilStd2525E => "13",
            Self::App6EVersion1 => "14",
            Self::MilStd2525EChange1 => "15",
            Self::App6EVersion2 => "16",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeIdentity {
    Pending,
    Unknown,
    AssumedFriend,
    Friend,
    Neutral,
    Suspect,
    Hostile,
}

impl CodeIdentity {
    fn from_digit(digit: u8) -> Option<Self> {
        Some(match digit {
            b'0' => Self::Pending,
            b'1' => Self::Unknown,
            b'2' => Self::AssumedFriend,
            b'3' => Self::Friend,
            b'4' => Self::Neutral,
            b'5' => Self::Suspect,
            b'6' => Self::Hostile,
            _ => return None,
        })
    }

    fn digit(self) -> char {
        match self {
            Self::Pending => '0',
            Self::Unknown => '1',
            Self::AssumedFriend => '2',
            Self::Friend => '3',
            Self::Neutral => '4',
            Self::Suspect => '5',
            Self::Hostile => '6',
        }
    }

    pub(crate) fn is_hostile(self) -> bool {
        self == Self::Hostile
    }

    pub(crate) fn color(self) -> Color {
        match self {
            Self::Pending | Self::Unknown | Self::Suspect => Color::rgb(255, 255, 0),
            Self::AssumedFriend | Self::Friend => Color::rgb(0, 0, 255),
            Self::Neutral => Color::rgb(0, 128, 0),
            Self::Hostile => Color::rgb(255, 0, 0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlMeasureCode {
    pub graphic: GraphicSidc,
    pub identity: Option<CodeIdentity>,
    pub planned: bool,
    pub direction: Option<RouteDirection>,
    pub echelon: Option<Echelon>,
}

impl ControlMeasureCode {
    pub fn parse(code: &str) -> Option<Self> {
        let code = code.trim();
        if !matches!(code.len(), 20 | 30) || !code.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        if &code[4..6] != CONTROL_MEASURES {
            return None;
        }
        Some(Self {
            graphic: GraphicSidc::from_entity(&code[10..16])?,
            identity: CodeIdentity::from_digit(code.as_bytes()[3]),
            planned: code.as_bytes()[6] == b'1',
            direction: route_direction(&code[10..16]).map(|(_, direction)| direction),
            echelon: ECHELONS
                .into_iter()
                .find(|(digits, _)| *digits == &code[8..10])
                .map(|(_, echelon)| echelon),
        })
    }

    pub fn write(self, standard: SymbolStandard) -> Option<String> {
        let identity = self.identity.unwrap_or(CodeIdentity::Friend).digit();
        let status = if self.planned { '1' } else { '0' };
        let route = self.graphic.entity()?;
        let entity = ROUTE_DIRECTIONS
            .into_iter()
            .find(|(_, base, direction)| *base == route && Some(*direction) == self.direction)
            .map_or(route, |(code, _, _)| code);
        let echelon = ECHELONS
            .into_iter()
            .find(|(_, echelon)| Some(*echelon) == self.echelon)
            .map_or("00", |(digits, _)| digits);
        Some(format!(
            "{}0{identity}{CONTROL_MEASURES}{status}0{echelon}{entity}0000",
            standard.version(),
        ))
    }
}

const ECHELONS: [(&str, Echelon); 14] = [
    ("11", Echelon::TeamCrew),
    ("12", Echelon::Squad),
    ("13", Echelon::Section),
    ("14", Echelon::Platoon),
    ("15", Echelon::Company),
    ("16", Echelon::Battalion),
    ("17", Echelon::Regiment),
    ("18", Echelon::Brigade),
    ("21", Echelon::Division),
    ("22", Echelon::Corps),
    ("23", Echelon::Army),
    ("24", Echelon::ArmyGroup),
    ("25", Echelon::Region),
    ("26", Echelon::Command),
];

const ROUTE_DIRECTIONS: [(&str, &str, RouteDirection); 8] = [
    ("330301", "330300", RouteDirection::OneWay),
    ("330302", "330300", RouteDirection::TwoWay),
    ("330303", "330300", RouteDirection::Alternating),
    ("330401", "330400", RouteDirection::OneWay),
    ("330402", "330400", RouteDirection::TwoWay),
    ("330403", "330400", RouteDirection::Alternating),
    ("330501", "330500", RouteDirection::OneWay),
    ("330502", "330500", RouteDirection::Alternating),
];

fn route_direction(entity: &str) -> Option<(&'static str, RouteDirection)> {
    ROUTE_DIRECTIONS
        .into_iter()
        .find(|(code, _, _)| *code == entity)
        .map(|(_, route, direction)| (route, direction))
}

impl GraphicSidc {
    pub fn from_entity(entity: &str) -> Option<Self> {
        let entity = route_direction(entity).map_or(entity, |(route, _)| route);
        entries::entity_index(entity).map(Self::from_entry)
    }

    pub fn entity(self) -> Option<&'static str> {
        self.entry_index()
            .and_then(|index| entries::entry(index).entity.as_deref())
    }
}
