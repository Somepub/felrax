use crate::felrax_message::MapTask;
use crate::milgraphics::{GraphicSidc, GraphicTopic};
use crate::milsymbol::{ControlPoint, control_points, is_complete_numeric_sidc};
use std::sync::OnceLock;

const POINT_OF_INTEREST: &str = "131300";
const OLDER_MISSION_TASKS: [&str; 32] = [
    "Ambush",
    "AreaDefense",
    "AttackByFire",
    "Breach",
    "Bypass",
    "Canalize",
    "Clear",
    "Contain",
    "Control",
    "CordonAndSearch",
    "Cover",
    "Destroy",
    "Exploitation",
    "FollowAndAssume",
    "FollowAndSupport",
    "Guard",
    "Interdict",
    "Isolate",
    "MovementToContact",
    "Neutralize",
    "Occupy",
    "Penetration",
    "Pursuit",
    "Retain",
    "Screen",
    "Secure",
    "SupportByFire",
    "Suppress",
    "TacticalBlock",
    "TacticalDisrupt",
    "TacticalFix",
    "TacticalTurn",
];

pub(super) fn is_known_to_older_versions(code: &str) -> bool {
    if is_complete_numeric_sidc(code) {
        return false;
    }
    match TaskSymbol::from_code(code) {
        Some(TaskSymbol::Graphic(graphic)) => OLDER_MISSION_TASKS.contains(&graphic.name()),
        _ => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskSymbol {
    Point(&'static ControlPoint),
    Graphic(GraphicSidc),
}

impl Default for TaskSymbol {
    fn default() -> Self {
        Self::point(POINT_OF_INTEREST).unwrap_or(Self::Graphic(GraphicSidc::PointOfInterest))
    }
}

impl TaskSymbol {
    pub fn all() -> &'static [Self] {
        static ALL: OnceLock<Vec<TaskSymbol>> = OnceLock::new();
        ALL.get_or_init(|| {
            let points = control_points().iter().map(Self::Point);
            let graphics = GraphicSidc::task_symbols()
                .iter()
                .copied()
                .map(Self::Graphic);
            let mut symbols: Vec<_> = points.chain(graphics).collect();
            symbols.sort_by_key(|symbol| symbol.group());
            symbols
        })
    }

    pub fn from_code(code: &str) -> Option<Self> {
        if is_complete_numeric_sidc(code)
            && let Some(point) = ControlPoint::from_sidc(code)
        {
            return Some(Self::Point(point));
        }
        match GraphicSidc::from_code(code)? {
            GraphicSidc::PointOfInterest => Some(Self::default()),
            graphic => graphic.is_task_symbol().then_some(Self::Graphic(graphic)),
        }
    }

    pub fn for_kind(kind: &str) -> Self {
        let code6 = match kind {
            "Delivery" => "320900",
            "Inspection" => "130300",
            "Emergency" => "130800",
            _ => POINT_OF_INTEREST,
        };
        Self::point(code6).unwrap_or_default()
    }

    pub fn for_task(task: &MapTask) -> Self {
        Self::chosen_in(task).unwrap_or_else(|| Self::for_kind(&task.kind))
    }

    pub fn chosen_in(task: &MapTask) -> Option<Self> {
        Self::from_code(&task.destination_symbol)
            .filter(|_| task.destination_symbol != GraphicSidc::PointOfInterest.sidc())
    }

    fn point(code6: &str) -> Option<Self> {
        control_points()
            .iter()
            .find(|point| point.code6() == code6)
            .map(Self::Point)
    }

    pub fn code(self) -> String {
        match self {
            Self::Point(point) => point.sidc(),
            Self::Graphic(graphic) => graphic.sidc().to_owned(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Point(point) => point.label(),
            Self::Graphic(graphic) => graphic.label(),
        }
    }

    pub fn topic(self) -> GraphicTopic {
        match self {
            Self::Point(point) => point.topic(),
            Self::Graphic(graphic) => graphic.topic(),
        }
    }

    pub fn matches_search(self, query: &str) -> bool {
        match self {
            Self::Point(point) => point.matches_search(query),
            Self::Graphic(graphic) => graphic.matches_search(query),
        }
    }

    fn group(self) -> usize {
        let topic = self.topic();
        if topic == GraphicTopic::MissionTasks {
            return GraphicTopic::ALL.len();
        }
        GraphicTopic::ALL
            .iter()
            .position(|other| *other == topic)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use crate::felrax_message::MapTask;
    use crate::milgraphics::{GraphicSidc, GraphicTopic};
    use crate::milsymbol::control_points;
    use crate::tasks::TaskSymbol;

    #[test]
    fn every_symbol_survives_being_stored() {
        let symbols = TaskSymbol::all();
        assert_eq!(
            symbols.len(),
            control_points().len() + GraphicSidc::task_symbols().len()
        );
        for &symbol in symbols {
            assert_eq!(TaskSymbol::from_code(&symbol.code()), Some(symbol));
        }
    }

    #[test]
    fn destinations_offer_the_points_of_the_standard() {
        for (code6, label) in [
            ("130100", "Action Point (General)"),
            ("131003", "Fly-To-Point: Normal"),
            ("131800", "Waypoint"),
            ("240601", "Point Targets: Point or Single Target"),
        ] {
            let code = format!("1303250000{code6}00000000000000");
            let symbol = TaskSymbol::from_code(&code).unwrap();
            assert_eq!(symbol.label(), label);
            assert!(TaskSymbol::all().contains(&symbol));
        }
        assert!(TaskSymbol::all().contains(&TaskSymbol::Graphic(GraphicSidc::Control)));
        assert!(
            TaskSymbol::from_code("130325000013190000000000000000")
                .is_some_and(|symbol| TaskSymbol::all().contains(&symbol))
        );
    }

    fn task(kind: &str, code: &str) -> MapTask {
        MapTask {
            kind: kind.into(),
            destination_symbol: code.into(),
            ..Default::default()
        }
    }

    #[test]
    fn every_task_type_has_its_own_symbol() {
        let labels = ["Survey", "Delivery", "Inspection", "Emergency"]
            .map(|kind| TaskSymbol::for_kind(kind).label());
        assert_eq!(
            labels,
            [
                "Point of Interest",
                "Logistics Release Point (LRP)",
                "Checkpoint",
                "Distress Call"
            ]
        );
        assert_eq!(TaskSymbol::for_kind("Other"), TaskSymbol::default());
    }

    #[test]
    fn tasks_without_a_chosen_symbol_follow_their_type() {
        for code in ["", "GFGPPOI-------X", "FELRAX:SURVEY", "unknown"] {
            let task = task("Emergency", code);
            assert_eq!(TaskSymbol::chosen_in(&task), None, "{code}");
            assert_eq!(TaskSymbol::for_task(&task).label(), "Distress Call");
        }
    }

    #[test]
    fn a_chosen_symbol_wins_over_the_type() {
        for (code, label) in [
            ("130325000013130000000000000000", "Point of Interest"),
            ("130325000013100300000000000000", "Fly-To-Point: Normal"),
        ] {
            let task = task("Emergency", code);
            assert_eq!(TaskSymbol::for_task(&task).label(), label);
        }
    }

    #[test]
    fn units_lines_and_nonsense_are_refused() {
        for code in [
            "",
            "unknown",
            "TG:PhaseLine",
            "FELRAX:SURVEY",
            "130310000012110000000000000000",
            "1303250000130100",
        ] {
            assert_eq!(TaskSymbol::from_code(code), None, "{code}");
        }
    }

    #[test]
    fn mission_tasks_are_listed_after_the_points() {
        let symbols = TaskSymbol::all();
        assert_eq!(symbols[0].topic(), GraphicTopic::CommandAndControl);
        let first = symbols
            .iter()
            .position(|symbol| symbol.topic() == GraphicTopic::MissionTasks)
            .unwrap();
        assert!(
            symbols[first..]
                .iter()
                .all(|symbol| symbol.topic() == GraphicTopic::MissionTasks)
        );
    }
}
