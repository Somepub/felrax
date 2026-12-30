use crate::milgraphics::reference::name::Name::{self, *};

pub const RECTANGULAR: [Name; 20] = [
    FreeFireAreaRectangular,
    NoFireAreaRectangular,
    RestrictiveFireAreaRectangular,
    PositionAreaArtilleryRectangular,
    ArtilleryTargetIntelligenceZoneRectangular,
    CallForFireZoneRectangular,
    TargetBuildUpAreaRectangular,
    TargetValueAreaRectangular,
    ZoneOfResponsibilityRectangular,
    CensorZoneRectangular,
    CriticalFriendlyZoneRectangular,
    DeadSpaceAreaRectangular,
    BlueKillBoxRectangular,
    PurpleKillBoxRectangular,
    FireSupportAreaRectangular,
    AirSpaceCoordinationAreaRectangular,
    PsyOpsZoneRectangular,
    TargetAreaSingleTargetAegis,
    DefendedAreaRectangle,
    ShipAreaOfInterestRectangle,
];

pub const CORRIDORS: [Name; 8] = [
    AirCorridor,
    LowLevelTransitRoute,
    MinimumRiskRoute,
    SafeLane,
    SpecialCorridor,
    StandardUseArmyAircraftFlightRoute,
    TransitCorridor,
    UnmannedAircraftCorridor,
];

pub const FIELDS_OF_FIRE: [Name; 5] = [
    FieldsOfFire,
    FinalProtectiveFireLeft,
    FinalProtectiveFireRight,
    PrincipalDirectionOfFire,
    SecondaryDirectionOfFire,
];

const AXIS_WIDTH_POINT: [Name; 11] = [
    AviationAxisOfAdvance,
    AttackHelicopterAxisOfAdvance,
    MainAxisOfAdvance,
    SupportingAxisOfAdvance,
    MainAxisOfAdvanceFeint,
    AvenueOfApproach,
    FrontalAttack,
    TurningMovement,
    Counterattack,
    CounterattackByFire,
    AdvanceToContact,
];

const MOVEMENT: [Name; 21] = [
    AttackHelicopterAxisOfAdvance,
    MainAxisOfAdvance,
    MainAxisOfAdvanceFeint,
    AviationAxisOfAdvance,
    SupportingAxisOfAdvance,
    Counterattack,
    AvenueOfApproach,
    CounterattackByFire,
    InfiltrationLane,
    Bridge,
    Gap,
    AssaultCrossing,
    FordEasy,
    FordDifficult,
    FrontalAttack,
    AdvanceToContact,
    TurningMovement,
    ExplosivesPlannedStateOfReadiness,
    ExplosivesStateOfReadiness1Safe,
    ExplosivesStateOfReadiness2ArmedButPassable,
    RoadblockCompleteExecuted,
];

const TIP_FIRST: [Name; 35] = [
    AvenueOfApproach,
    MainAxisOfAdvance,
    MainAxisOfAdvanceFeint,
    SupportingAxisOfAdvance,
    AviationAxisOfAdvance,
    AttackHelicopterAxisOfAdvance,
    FollowAndAssume,
    FollowAndSupport,
    Counterattack,
    CounterattackByFire,
    AdvanceToContact,
    FrontalAttack,
    TurningMovement,
    MobileDefense,
    AviationDirectionOfAttack,
    DirectionOfMainAttack,
    DirectionOfSupportingAttack,
    DirectionOfMainAttackFeint,
    Delay,
    Withdraw,
    WithdrawUnderPressure,
    Disengage,
    Retirement,
    ForwardPassageOfLines,
    RearwardPassageOfLines,
    Fix,
    TacticalFix,
    FieldsOfFire,
    FinalProtectiveFireLeft,
    FinalProtectiveFireRight,
    PrincipalDirectionOfFire,
    SecondaryDirectionOfFire,
    SearchArea,
    MovingConvoy,
    HaltedConvoy,
];

const RATIO_LOCKED_TASKS: [Name; 15] = [
    Contain,
    Control,
    Isolate,
    Occupy,
    Retain,
    Secure,
    AreaDefense,
    CordonAndKnock,
    CordonAndSearch,
    Deny,
    Locate,
    Destroy,
    Interdict,
    Neutralize,
    Suppress,
];

pub fn is_rectangular(name: Name) -> bool {
    RECTANGULAR.contains(&name)
}

pub fn is_corridor(name: Name) -> bool {
    CORRIDORS.contains(&name)
}

pub fn is_field_of_fire(name: Name) -> bool {
    FIELDS_OF_FIRE.contains(&name)
}

pub fn is_movement_graphic(name: Name) -> bool {
    MOVEMENT.contains(&name)
}

pub fn is_range_fan(name: Name) -> bool {
    matches!(
        name,
        WeaponSensorRangeFanCircular | WeaponSensorRangeFanSector
    )
}

pub fn carries_width_point_in_base(name: Name) -> bool {
    AXIS_WIDTH_POINT.contains(&name)
}

pub fn draws_tip_first(name: Name) -> bool {
    TIP_FIRST.contains(&name)
}

pub fn uses_drawn_anchors(name: Name) -> bool {
    matches!(name, Envelopment | TacticalTurn | Turn)
}

pub fn is_ratio_locked_task(name: Name) -> bool {
    RATIO_LOCKED_TASKS.contains(&name)
}

pub fn dashed_parts_of(name: Name) -> &'static [usize] {
    match name {
        MainAxisOfAdvanceFeint => &[3],
        DirectionOfMainAttackFeint => &[2],
        Counterattack | CoordinatedFireLine | SecondaryDirectionOfFire => &[0],
        CounterattackByFire => &[0, 1, 2],
        Exploitation => &[2, 3],
        _ => &[],
    }
}

pub fn filled_parts_of(name: Name) -> &'static [usize] {
    match name {
        CounterattackByFire => &[3],
        AdvanceToContact => &[4, 6],
        _ => &[],
    }
}

fn axis_width_ratio(name: Name) -> Option<f64> {
    match name {
        TargetAreaRectangular => Some(0.66),
        LaunchAreaEllipse | DefendedAreaEllipse | ShipAreaOfInterestEllipse => Some(0.536),
        CuedAcquisitionDoctrine => Some(0.593),
        _ => None,
    }
}

pub fn axis_and_width(name: Name, radius: f64) -> Option<(f64, f64)> {
    let ratio = axis_width_ratio(name)?;
    (radius > 0.0).then_some((radius * 2.0, radius * ratio * 2.0))
}

pub fn states_width(name: Name) -> bool {
    is_corridor(name) || axis_width_ratio(name).is_some()
}

pub fn shaped_by_width(name: Name) -> bool {
    is_corridor(name)
        || is_rectangular(name)
        || axis_width_ratio(name).is_some()
        || name == MinimumSafeDistanceMultipleStrike
}

pub fn decoration_px(name: Name) -> Option<f64> {
    Some(match name {
        DirectionOfMainAttack
        | DirectionOfSupportingAttack
        | DirectionOfMainAttackFeint
        | AviationDirectionOfAttack
        | FollowAndAssume
        | FollowAndSupport
        | FieldsOfFire
        | FinalProtectiveFireLeft
        | FinalProtectiveFireRight
        | PrincipalDirectionOfFire
        | SecondaryDirectionOfFire
        | PassageLane
        | SafeLaneOrGap
        | Encirclement => 20.0,
        FerryCrossing | Bridge | Gap | AssaultCrossing => 15.0,
        Abatis | NavigationalLine => 26.0,
        Fix
        | TacticalFix
        | WireUnspecified
        | WireSingleFence
        | WireDoubleFence
        | WireDoubleApronFence
        | WireLowWireFence
        | WireHighWireFence
        | WireSingleConcertina
        | WireDoubleStrandConcertina
        | WireTripleStrandConcertina
        | HaltedConvoy => 14.0,
        MovingConvoy => 13.0,
        _ => return None,
    })
}

pub fn arrowhead_px(name: Name) -> Option<f64> {
    match name {
        Turn | TacticalTurn => Some(26.0),
        Envelopment => Some(22.0),
        _ => None,
    }
}

pub fn drawn_size_px(name: Name) -> Option<f64> {
    matches!(name, TacticalBlock | Block).then_some(60.0)
}
