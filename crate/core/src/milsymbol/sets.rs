// https://github.com/kjellmf/sidc-picker/blob/master/src/symbology/values.js
// https://github.com/kjellmf/sidc-picker/blob/master/src/symbology/amplifiers.js

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolSet {
    Air,
    Missile,
    Space,
    Unit,
    Civilian,
    Equipment,
    Installation,
    ControlMeasure,
    Dismounted,
    Surface,
    Subsurface,
    Mine,
    Activity,
}

impl SymbolSet {
    pub fn code(self) -> &'static str {
        match self {
            SymbolSet::Air => AIR_SYMBOLSET_VALUE,
            SymbolSet::Missile => MISSILE_SYMBOLSET_VALUE,
            SymbolSet::Space => SPACE_SYMBOLSET_VALUE,
            SymbolSet::Unit => UNIT_SYMBOLSET_VALUE,
            SymbolSet::Civilian => CIVILIAN_SYMBOLSET_VALUE,
            SymbolSet::Equipment => EQUIPMENT_SYMBOLSET_VALUE,
            SymbolSet::Installation => INSTALLATION_SYMBOLSET_VALUE,
            SymbolSet::ControlMeasure => CONTROLMEASURE_SYMBOLSET_VALUE,
            SymbolSet::Dismounted => DISMOUNTED_SYMBOLSET_VALUE,
            SymbolSet::Surface => SURFACE_SYMBOLSET_VALUE,
            SymbolSet::Subsurface => SUBSURFACE_SYMBOLSET_VALUE,
            SymbolSet::Mine => MINE_SYMBOLSET_VALUE,
            SymbolSet::Activity => ACTIVITY_SYMBOLSET_VALUE,
        }
    }

    pub const ALL: &'static [SymbolSet] = &[
        SymbolSet::Air,
        SymbolSet::Missile,
        SymbolSet::Space,
        SymbolSet::Unit,
        SymbolSet::Civilian,
        SymbolSet::Equipment,
        SymbolSet::Installation,
        SymbolSet::ControlMeasure,
        SymbolSet::Dismounted,
        SymbolSet::Surface,
        SymbolSet::Subsurface,
        SymbolSet::Mine,
        SymbolSet::Activity,
    ];
}

pub const AIR_SYMBOLSET_VALUE: &str = "01";
pub const MISSILE_SYMBOLSET_VALUE: &str = "02";
pub const SPACE_SYMBOLSET_VALUE: &str = "05";
pub const UNIT_SYMBOLSET_VALUE: &str = "10";
pub const CIVILIAN_SYMBOLSET_VALUE: &str = "11";
pub const EQUIPMENT_SYMBOLSET_VALUE: &str = "15";
pub const INSTALLATION_SYMBOLSET_VALUE: &str = "20";
pub const CONTROLMEASURE_SYMBOLSET_VALUE: &str = "25";
pub const DISMOUNTED_SYMBOLSET_VALUE: &str = "27";
pub const SURFACE_SYMBOLSET_VALUE: &str = "30";
pub const SUBSURFACE_SYMBOLSET_VALUE: &str = "35";
pub const MINE_SYMBOLSET_VALUE: &str = "36";
pub const ACTIVITY_SYMBOLSET_VALUE: &str = "40";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueText {
    pub value: &'static str,
    pub text: &'static str,
}

pub const CONTEXT_VALUES: &[ValueText] = &[
    ValueText {
        value: "0",
        text: "Reality",
    },
    ValueText {
        value: "1",
        text: "Exercise",
    },
    ValueText {
        value: "2",
        text: "Simulation",
    },
];

pub const SID_VALUES: &[ValueText] = &[
    ValueText {
        value: "0",
        text: "Pending",
    },
    ValueText {
        value: "1",
        text: "Unknown",
    },
    ValueText {
        value: "2",
        text: "Assumed Friend",
    },
    ValueText {
        value: "3",
        text: "Friend",
    },
    ValueText {
        value: "4",
        text: "Neutral",
    },
    ValueText {
        value: "5",
        text: "Suspect/Joker",
    },
    ValueText {
        value: "6",
        text: "Hostile/Faker",
    },
];

pub const HQ_TF_DUMMY_VALUES: &[ValueText] = &[
    ValueText {
        value: "0",
        text: "Not Applicable",
    },
    ValueText {
        value: "1",
        text: "Feint/Dummy",
    },
    ValueText {
        value: "2",
        text: "Headquarters",
    },
    ValueText {
        value: "3",
        text: "Feint/Dummy Headquarters",
    },
    ValueText {
        value: "4",
        text: "Task Force",
    },
    ValueText {
        value: "5",
        text: "Feint/Dummy Task Force",
    },
    ValueText {
        value: "6",
        text: "Task Force Headquarters",
    },
    ValueText {
        value: "7",
        text: "Feint/Dummy Task Force Headquarters",
    },
];

pub const STATUS_VALUES: &[ValueText] = &[
    ValueText {
        value: "0",
        text: "Present",
    },
    ValueText {
        value: "1",
        text: "Planned/Anticipated/Suspect",
    },
    ValueText {
        value: "2",
        text: "Present/Fully capable",
    },
    ValueText {
        value: "3",
        text: "Present/Damaged",
    },
    ValueText {
        value: "4",
        text: "Present/Destroyed",
    },
    ValueText {
        value: "5",
        text: "Present/Full to capacity",
    },
];

pub const ECHELON_VALUES: &[ValueText] = &[
    ValueText {
        value: "00",
        text: "Unspecified",
    },
    ValueText {
        value: "11",
        text: "Team/Crew",
    },
    ValueText {
        value: "12",
        text: "Squad",
    },
    ValueText {
        value: "13",
        text: "Section",
    },
    ValueText {
        value: "14",
        text: "Platoon/Detachment",
    },
    ValueText {
        value: "15",
        text: "Company/Battery/Troop",
    },
    ValueText {
        value: "16",
        text: "Battalion/Squadron",
    },
    ValueText {
        value: "17",
        text: "Regiment/Group",
    },
    ValueText {
        value: "18",
        text: "Brigade",
    },
    ValueText {
        value: "21",
        text: "Division",
    },
    ValueText {
        value: "22",
        text: "Corps/MEF",
    },
    ValueText {
        value: "23",
        text: "Army",
    },
    ValueText {
        value: "24",
        text: "Army Group/Front",
    },
    ValueText {
        value: "25",
        text: "Region/Theater",
    },
    ValueText {
        value: "26",
        text: "Command",
    },
];

pub const MOBILITY_VALUES: &[ValueText] = &[
    ValueText {
        value: "00",
        text: "Unspecified",
    },
    ValueText {
        value: "31",
        text: "Wheeled limited cross country",
    },
    ValueText {
        value: "32",
        text: "Wheeled cross country",
    },
    ValueText {
        value: "33",
        text: "Tracked",
    },
    ValueText {
        value: "34",
        text: "Wheeled and tracked combination",
    },
    ValueText {
        value: "35",
        text: "Towed",
    },
    ValueText {
        value: "36",
        text: "Railway",
    },
    ValueText {
        value: "37",
        text: "Pack animals",
    },
    ValueText {
        value: "41",
        text: "Over snow (prime mover)",
    },
    ValueText {
        value: "42",
        text: "Sled",
    },
    ValueText {
        value: "51",
        text: "Barge",
    },
    ValueText {
        value: "52",
        text: "Amphibious",
    },
];

pub const LEADERSHIP_VALUES: &[ValueText] = &[
    ValueText {
        value: "00",
        text: "Unspecified",
    },
    ValueText {
        value: "71",
        text: "Leader",
    },
];

pub const TOWED_ARRAY_VALUES: &[ValueText] = &[
    ValueText {
        value: "00",
        text: "Unspecified",
    },
    ValueText {
        value: "61",
        text: "Short towed array",
    },
    ValueText {
        value: "62",
        text: "Long towed array",
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Amplifier {
    pub amplifier_id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub field: &'static str,
    pub max_length: Option<u32>,
}

pub const AMPLIFIERS: &[Amplifier] = &[
    Amplifier {
        amplifier_id: "additionalInformation",
        label: "Additional Information",
        description: "A text modifier for units, equipment, and installations; content is implementation specific.",
        field: "H",
        max_length: Some(20),
    },
    Amplifier {
        amplifier_id: "altitudeDepth",
        label: "Altitude/depth",
        description: "A text modifier for units, equipment, and installations, that displays either altitude flight level, depth for submerged objects; or height of equipment or structures on the ground.",
        field: "X",
        max_length: Some(14),
    },
    Amplifier {
        amplifier_id: "combatEffectiveness",
        label: "Combat Effectiveness",
        description: "A text modifier for units and installations that indicates unit effectiveness or installation capability",
        field: "K",
        max_length: Some(5),
    },
    Amplifier {
        amplifier_id: "commonIdentifier",
        label: "Common Identifier",
        description: "Example: \"Hawk\" for Hawk SAM system.",
        field: "AF",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "direction",
        label: "Direction of Movement",
        description: "A graphic amplifier that identifies the direction of movement or intended movement of an object",
        field: "Q",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "dtg",
        label: "Date-Time Group",
        description: "A text modifier for units, equipment, and installations that displays DTG format: DDHHMMSSZMONYYYY or \"O/O\" for on order",
        field: "W",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "equipmentTeardownTime",
        label: "Equipment Teardown Time ",
        description: "Equipment teardown time in minutes",
        field: "AE",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "evaluationRating",
        label: "Evaluation Rating",
        description: "A text amplifier for units, equipment and installations that consists of a single-letter reliability rating and a single digit  credibility rating",
        field: "J",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "headquartersElement",
        label: "Headquarters Element",
        description: "Indicates what type of element of a headquarters is being represented, such as TOC, MAIN",
        field: "AH",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "higherFormation",
        label: "Higher Formation",
        description: "A text amplifier for units that indicates number or title of higher echelon command",
        field: "M",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "hostile",
        label: "Hostile",
        description: "A text modifier for equipment; letters \"ENY\" denote hostile symbols",
        field: "N",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "iffSif",
        label: "IFF/SIF",
        description: "A text amplifier displaying one or more IFF/SIF Identification modes and codes",
        field: "P",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "location",
        label: "Location",
        description: "A text amplifier for units, equipment and installations that displays a symbol’s location in degrees, minutes and seconds (or in UTM or other applicable display format)",
        field: "Y",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "platformType",
        label: "Platform Type",
        description: "Electronic intelligence notation (ELNOT) or communications intelligence notation (CENOT)",
        field: "AD",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "quantity",
        label: "Quantity",
        description: "A text modifier in an equipment symbol that identifies the number of items present",
        field: "C",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "reinforcedReduced",
        label: "Reinforced or Reduced",
        description: "A text amplifier in a unit symbol that displays (+) for reinforced, (-) for reduced, (±) reinforced and reduced.",
        field: "F",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "signatureEquipment",
        label: "Signature Equipment",
        description: "Identifies a detectable electronic signature \"!\" for hostile equipment",
        field: "L",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "specialHeadquarters",
        label: "Special Headquarters",
        description: " A named command such as SHAPE, PACOM, and joint, multinational, or coalition commands such as CJTF, JTF, MJTF",
        field: "AA",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "speed",
        label: "Speed",
        description: "A text amplifier for units and equipment that displays velocity in nautical miles per hour or kilometres per hour",
        field: "Z",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "staffComments",
        label: "Staff Comments",
        description: "A text amplifier for units, equipment and installations; content is implementation specific",
        field: "G",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "type",
        label: "Type",
        description: "A text modifier for equipment that indicates types of equipment",
        field: "V",
        max_length: None,
    },
    Amplifier {
        amplifier_id: "uniqueDesignation",
        label: "Unique Designation",
        description: "A text amplifier for units, equipment and installations that uniquely identifies a particular symbol or track number",
        field: "T",
        max_length: None,
    },
];

pub fn amplifier_allowed_in_symbolset(symbolset_code: &str, field_code: &str) -> bool {
    match symbolset_code {
        AIR_SYMBOLSET_VALUE | MISSILE_SYMBOLSET_VALUE => matches!(
            field_code,
            "AL" | "AO" | "A" | "G" | "H" | "P" | "Q" | "T" | "V" | "X" | "Z"
        ),

        SPACE_SYMBOLSET_VALUE => matches!(
            field_code,
            "AL" | "AO" | "A" | "G" | "H" | "T" | "V" | "X" | "Z"
        ),

        UNIT_SYMBOLSET_VALUE
        | CIVILIAN_SYMBOLSET_VALUE
        | EQUIPMENT_SYMBOLSET_VALUE
        | INSTALLATION_SYMBOLSET_VALUE => matches!(
            field_code,
            "AA" | "AB"
                | "AC"
                | "AD"
                | "AE"
                | "AF"
                | "AL"
                | "AO"
                | "AR"
                | "A"
                | "B"
                | "C"
                | "D"
                | "F"
                | "G"
                | "H"
                | "J"
                | "K"
                | "L"
                | "M"
                | "N"
                | "P"
                | "Q"
                | "R"
                | "S"
                | "T"
                | "V"
                | "W"
                | "X"
                | "Y"
                | "Z"
        ),

        DISMOUNTED_SYMBOLSET_VALUE => matches!(
            field_code,
            "AB" | "AC"
                | "AF"
                | "A"
                | "D"
                | "G"
                | "H"
                | "J"
                | "K"
                | "M"
                | "P"
                | "Q"
                | "R"
                | "T"
                | "V"
                | "W"
                | "X"
                | "Y"
                | "Z"
        ),

        SURFACE_SYMBOLSET_VALUE | SUBSURFACE_SYMBOLSET_VALUE | MINE_SYMBOLSET_VALUE => matches!(
            field_code,
            "AL" | "AO" | "AQ" | "AR" | "G" | "H" | "Q" | "T" | "V" | "X"
        ),

        ACTIVITY_SYMBOLSET_VALUE => matches!(field_code, "AS" | "G" | "H" | "J" | "S" | "W" | "Y"),

        CONTROLMEASURE_SYMBOLSET_VALUE => matches!(
            field_code,
            "AM" | "AN"
                | "AP"
                | "AS"
                | "A"
                | "B"
                | "C"
                | "H"
                | "N"
                | "Q"
                | "S"
                | "T"
                | "V"
                | "W"
                | "X"
                | "Y"
                | "Z"
        ),

        _ => false,
    }
}
