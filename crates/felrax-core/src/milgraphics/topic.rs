use crate::milgraphics::GraphicSidc;
use crate::milgraphics::entries;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GraphicTopic {
    MissionTasks,
    CommandAndControl,
    Maneuver,
    Airspace,
    Maritime,
    Fires,
    Protection,
    Intelligence,
    Sustainment,
}

impl GraphicTopic {
    pub const ALL: [Self; 9] = [
        Self::MissionTasks,
        Self::CommandAndControl,
        Self::Maneuver,
        Self::Airspace,
        Self::Maritime,
        Self::Fires,
        Self::Protection,
        Self::Intelligence,
        Self::Sustainment,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MissionTasks => "Mission Tasks",
            Self::CommandAndControl => "Command and Control",
            Self::Maneuver => "Maneuver",
            Self::Airspace => "Airspace Control",
            Self::Maritime => "Maritime Control",
            Self::Fires => "Fires",
            Self::Protection => "Protection",
            Self::Intelligence => "Intelligence",
            Self::Sustainment => "Sustainment",
        }
    }

    pub fn from_entity(entity: &str) -> Option<Self> {
        Some(match entity.get(..2)? {
            "11" | "12" | "13" => Self::CommandAndControl,
            "14" | "15" | "16" => Self::Maneuver,
            "17" | "18" | "19" => Self::Airspace,
            "20" | "21" | "22" => Self::Maritime,
            "24" | "25" | "26" => Self::Fires,
            "27" | "28" | "29" => Self::Protection,
            "30" | "37" => Self::Intelligence,
            "31" | "32" | "33" => Self::Sustainment,
            "34" => Self::MissionTasks,
            _ => return None,
        })
    }
}

impl GraphicSidc {
    pub fn topic(self) -> GraphicTopic {
        if self.is_mission_task() {
            return GraphicTopic::MissionTasks;
        }
        self.entry_index()
            .and_then(|index| entries::entry(index).entity.as_deref())
            .and_then(GraphicTopic::from_entity)
            .unwrap_or_else(|| match self.name() {
                "UnmannedAircraftCorridor" => GraphicTopic::Airspace,
                "CommonSensorBoundary" | "Target" => GraphicTopic::Fires,
                "Gap" | "ObstacleGroup" | "FightingPosition" | "CbrnPoint" => {
                    GraphicTopic::Protection
                }
                "PointOfInterest" => GraphicTopic::CommandAndControl,
                _ => GraphicTopic::Maneuver,
            })
    }
}
