#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Affiliation {
    Friend,
    Hostile,
    Neutral,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
