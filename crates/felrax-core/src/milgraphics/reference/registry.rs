use crate::milgraphics::reference::graphics::{
    abatis, additional_mission_tasks, air_corridor, airfield, area_graphic, block, bridge,
    crossed_mission_task, defeat, direction, disrupt, escort_and_demonstration, exploitation,
    explosives_readiness, fields_of_fire, fix, ford, forms_of_maneuver, front_edge_frame,
    maritime_area, mission_task, movement, obstacle_bypass, protection_line, range_fan,
    rectangular_target, retrograde_task, roadblock_complete, safe_distance_zone, search_area,
    security_operation, simple_lines, swept_arc_task, turn,
};
use crate::milgraphics::reference::name::BaseKind;
use crate::milgraphics::reference::name::Name::{self, *};
use crate::milgraphics::reference::symbology::area_label_paints::{
    action_area_label_paint, area_default_label_paint, area_label_stack_paint, base_label_paint,
    below_shape_literal_paint, group_or_series_of_targets_label_paint, human_terrain_label_paint,
    position_area_artillery_label_paint, smoke_obscurant_label_paint, zone_label_paint,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    arc_mission_task_paint, area_fill_paint, area_outline_paint, contain_paint, default_line_paint,
    mission_task_label_paint, obstacle_line_paint, phase_line_paint,
};
use crate::milgraphics::reference::symbology::{
    aegis_target_paints, air_paints, airfield_paints, area_paints, block_paints,
    boundary_break_paints, boundary_paints, cbrn_paints, convoy_paints, corridor_paints,
    echelon_paints, end_glyph_line_paints, escort_and_demonstration_paints, follow_task_paints,
    line_paints, linear_target_paints, maritime_area_paints, maritime_line_paints,
    mid_label_line_paints, mine_paints, mission_task_paints, mobility_paints, movement_paints,
    obstacle_bypass_paints, obstacle_paints, overhead_wire_paints, protection_line_paints,
    psy_ops_paints, retrograde_paints, route_paints, routed_task_paints, scallop_paints,
    search_area_paints, sector_modifier_paints, security_paints, swept_arc_task_paints,
};
use crate::milgraphics::reference::types::{Context, Drawn, Feature, Geom, Options, Paint};

type Generator = fn(Name, &Geom, &Options) -> Drawn;

fn generators(name: Name) -> (Generator, Generator) {
    match name {
        Abatis => (abatis::abatis_graphics, simple_lines::no_labels),
        WireUnspecified
        | WireSingleFence
        | WireDoubleFence
        | WireDoubleApronFence
        | WireLowWireFence
        | WireHighWireFence
        | WireSingleConcertina
        | WireDoubleStrandConcertina
        | WireTripleStrandConcertina
        | AntiTankDitchUnderConstruction
        | AntiTankDitchCompleted
        | AntiTankDitchReinforcedWithMines => {
            (simple_lines::single_run_graphics, simple_lines::no_labels)
        }
        ExplosivesPlannedStateOfReadiness
        | ExplosivesStateOfReadiness1Safe
        | ExplosivesStateOfReadiness2ArmedButPassable => (
            explosives_readiness::explosives_readiness_graphics,
            simple_lines::no_labels,
        ),
        RoadblockCompleteExecuted => (
            roadblock_complete::roadblock_complete_graphics,
            simple_lines::no_labels,
        ),
        AttackHelicopterAxisOfAdvance
        | AviationAxisOfAdvance
        | MainAxisOfAdvance
        | MainAxisOfAdvanceFeint
        | SupportingAxisOfAdvance
        | Counterattack
        | CounterattackByFire
        | AvenueOfApproach => (movement::graphics, movement::labels),
        AirCorridor
        | LowLevelTransitRoute
        | MinimumRiskRoute
        | SafeLane
        | SpecialCorridor
        | StandardUseArmyAircraftFlightRoute
        | TransitCorridor
        | UnmannedAircraftCorridor => (air_corridor::graphics, air_corridor::labels),
        DirectionOfMainAttack
        | DirectionOfSupportingAttack
        | DirectionOfMainAttackFeint
        | AviationDirectionOfAttack => (direction::graphics, direction::labels),
        FieldsOfFire
        | FinalProtectiveFireLeft
        | FinalProtectiveFireRight
        | PrincipalDirectionOfFire
        | SecondaryDirectionOfFire => (
            fields_of_fire::fields_of_fire_graphics,
            fields_of_fire::fields_of_fire_labels,
        ),
        ForwardLineOfOwnTroops => (simple_lines::as_drawn_graphics, simple_lines::no_labels),
        Bridge | Gap | AssaultCrossing => (bridge::graphics, bridge::labels),
        FordEasy | FordDifficult => (ford::graphics, ford::labels),
        FerryCrossing => (
            simple_lines::ferry_crossing_graphics,
            simple_lines::first_point_labels,
        ),
        PassageLane => (
            simple_lines::passage_lane_graphics,
            simple_lines::first_point_labels,
        ),
        SafeLaneOrGap => (
            simple_lines::passage_lane_graphics,
            simple_lines::both_ends_labels,
        ),
        OverheadWire => (
            simple_lines::as_drawn_graphics,
            simple_lines::every_point_labels,
        ),
        TargetAreaRectangular | CuedAcquisitionDoctrine => {
            (rectangular_target::graphics, rectangular_target::labels)
        }
        Control | CordonAndSearch | CordonAndKnock | Locate | Deny | Isolate | Retain | Secure
        | Contain | Occupy | AreaDefense => (mission_task::graphics, mission_task::labels),
        Airfield => (airfield::graphics, airfield::labels),
        SearchArea => (search_area::graphics, search_area::labels),
        LaunchAreaEllipse
        | DefendedAreaEllipse
        | ShipAreaOfInterestEllipse
        | RadarSearchDoctrine => (maritime_area::graphics, maritime_area::labels),
        Mineline
        | MinefieldStaticDepiction
        | MineCluster
        | TripWire
        | RaftSite
        | FortifiedPosition => (protection_line::graphics, protection_line::labels),
        MinimumSafeDistanceZone | MinimumSafeDistanceMultipleStrike => {
            (safe_distance_zone::graphics, safe_distance_zone::labels)
        }
        ObstacleBypassEasy | ObstacleBypassDifficult | ObstacleBypassImpossible => {
            (obstacle_bypass::graphics, obstacle_bypass::labels)
        }
        Escort | Demonstration => (
            escort_and_demonstration::graphics,
            escort_and_demonstration::labels,
        ),
        Capture | Seize | Evacuate | Recover => (swept_arc_task::graphics, swept_arc_task::labels),
        FollowAndAssume | FollowAndSupport => {
            (simple_lines::first_leg_graphics, simple_lines::no_labels)
        }
        Cover | Screen | Guard => (
            security_operation::security_operation_graphics,
            security_operation::security_operation_labels,
        ),
        TacticalBlock | Block => (block::block_graphics, block::block_labels),
        Breach | Bypass | Canalize | Clear => (
            front_edge_frame::front_edge_graphics,
            front_edge_frame::front_edge_labels,
        ),
        Penetration => (
            front_edge_frame::front_edge_graphics,
            simple_lines::first_point_labels,
        ),
        TacticalDisrupt | Disrupt => (disrupt::graphics, disrupt::labels),
        TacticalFix | Fix => (fix::graphics, fix::labels),
        TacticalTurn | Turn => (turn::graphics, turn::labels),
        Exploitation => (
            exploitation::exploitation_graphics,
            exploitation::exploitation_labels,
        ),
        Delay
        | Withdraw
        | WithdrawUnderPressure
        | Disengage
        | Retirement
        | ForwardPassageOfLines
        | RearwardPassageOfLines
        | Exfiltrate
        | Infiltration => (retrograde_task::graphics, retrograde_task::labels),
        MovementToContact | AdvanceToContact | FrontalAttack | TurningMovement | Pursuit
        | Envelopment | MobileDefense | InfiltrationLane | Ambush | ReliefInPlace => {
            (forms_of_maneuver::graphics, forms_of_maneuver::labels)
        }
        WeaponSensorRangeFanCircular | WeaponSensorRangeFanSector => {
            (range_fan::graphics, range_fan::labels)
        }
        AttackByFire | SupportByFire => (
            additional_mission_tasks::fire_position_graphics,
            simple_lines::first_point_labels,
        ),
        Destroy | Interdict | Neutralize | Suppress => {
            (crossed_mission_task::graphics, crossed_mission_task::labels)
        }
        Defeat => (defeat::graphics, defeat::labels),
        _ if name.base_kind() == BaseKind::Point => (mission_task::graphics, mission_task::labels),
        _ if is_area(name) => (area_graphic::graphics, area_graphic::labels),
        _ => (
            simple_lines::as_drawn_graphics,
            simple_lines::both_ends_labels,
        ),
    }
}

fn is_area(name: Name) -> bool {
    name.base_kind() == BaseKind::Polygon
        || crate::milgraphics::reference::core::families::is_rectangular(name)
}

pub fn generate(name: Name, base: &Geom, opts: &Options) -> Drawn<(Geom, Geom)> {
    let (graphics, labels) = generators(name);
    Ok((graphics(name, base, opts)?, labels(name, base, opts)?))
}

pub fn paint_graphic(feature: &Feature, context: &Context) -> Vec<Paint> {
    let name = feature.name;
    let label = name.label();
    let (f, c) = (feature, context);
    match name {
        PhaseLine => phase_line_paint(name, f, c),
        ObstacleLine => obstacle_line_paint(name, f, c),
        AntiTankWall => obstacle_paints::anti_tank_wall_paint(f, c),
        Capture | Seize | Evacuate | Recover => {
            swept_arc_task_paints::swept_arc_task_paint(label, f, c)
        }
        FollowAndAssume => follow_task_paints::follow_task_paint(true, f, c),
        FollowAndSupport => follow_task_paints::follow_task_paint(false, f, c),
        Escort => escort_and_demonstration_paints::escort_paint(label, f, c),
        Demonstration => escort_and_demonstration_paints::demonstration_paint(label, f, c),
        DecisionLine => end_glyph_line_paints::decision_line_paint(f, c),
        MobilityCorridor => end_glyph_line_paints::mobility_corridor_paint(f, c),
        MinimumSafeDistanceZone | MinimumSafeDistanceMultipleStrike => {
            boundary_break_paints::nested_zone_paint(f, c)
        }
        ObstacleBypassEasy | ObstacleBypassDifficult | ObstacleBypassImpossible => {
            obstacle_bypass_paints::obstacle_bypass_paint(name, f, c)
        }
        Mineline => protection_line_paints::mineline_paint(f, c),
        MinefieldStaticDepiction => protection_line_paints::minefield_static_paint(f, c),
        MineCluster => protection_line_paints::mine_cluster_paint(f, c),
        TripWire => protection_line_paints::trip_wire_paint(f, c),
        RaftSite => protection_line_paints::raft_site_paint(f, c),
        FortifiedPosition => protection_line_paints::fortified_position_paint(f, c),
        ProbableLineOfDeployment => default_line_paint(name, true, f, c),
        AreaDefense | Control | CordonAndKnock | CordonAndSearch | Deny | Locate | Isolate
        | Occupy | Retain | Secure => arc_mission_task_paint(name, f, c),
        ObstacleBelt | ObstacleGroup | ObstacleZone => {
            area_paints::obstacle_area_paint(true, false, f, c)
        }
        ObstacleFreeArea => area_paints::obstacle_area_paint(false, false, f, c),
        ObstacleRestrictedArea => area_paints::obstacle_area_paint(false, true, f, c),
        ZoneOfFire => area_paints::zone_of_fire_paint(f, c),
        RestrictedTerrain => area_paints::restricted_terrain_paint(false, f, c),
        SeverelyRestrictedTerrain => area_paints::restricted_terrain_paint(true, f, c),
        FortifiedArea => area_paints::fortified_area_paint(f, c),
        GroupOrSeriesOfTargets => area_paints::group_or_series_of_targets_paint(f, c),
        Encirclement => area_paints::encirclement_paint(f, c),
        LimitedAccessArea => area_paints::limited_access_area_paint(true, f, c),
        NoFireAreaCircular | NoFireAreaIrregular | NoFireAreaRectangular | WeaponsFreeZone => {
            area_paints::limited_access_area_paint(false, f, c)
        }
        BaseCamp | GuerrillaBase => echelon_paints::base_outline_paint(name, f, c),
        WireUnspecified
        | WireSingleFence
        | WireDoubleFence
        | WireDoubleApronFence
        | WireLowWireFence
        | WireHighWireFence
        | WireSingleConcertina
        | WireDoubleStrandConcertina
        | WireTripleStrandConcertina => obstacle_paints::wire_obstacle_paint(name, f, c),
        AntiTankDitchUnderConstruction
        | AntiTankDitchCompleted
        | AntiTankDitchReinforcedWithMines => obstacle_paints::anti_tank_ditch_paint(name, f, c),
        FortifiedLine => obstacle_paints::fortified_line_paint(f, c),
        DirectionOfMainAttack
        | DirectionOfSupportingAttack
        | AviationDirectionOfAttack
        | DirectionOfMainAttackFeint => line_paints::direction_arrow_paint(name, f, c),
        Route | MainSupplyRoute | AlternateSupplyRoute => {
            route_paints::route_control_measure_paint(name, f, c)
        }
        TacticalBlock | Penetration | Block => block_paints::block_paint(label, f, c),
        Bypass | Canalize | Breach => block_paints::breach_paint(label, f, c),
        Clear => block_paints::clear_paint(label, 0.6, &[], f, c),
        TacticalDisrupt => block_paints::clear_paint(label, 0.75, &[], f, c),
        Disrupt => block_paints::clear_paint(label, 0.75, &[1, 3, 5], f, c),
        ArtilleryManeuverArea => boundary_break_paints::cardinal_boundary_paint("AMA", f, c),
        ArtilleryReservedArea => boundary_break_paints::cardinal_boundary_paint("ARA", f, c),
        BiologicalContaminatedArea
        | ChemicalContaminatedArea
        | NuclearContaminatedArea
        | RadiologicalContaminatedArea
        | BiologicalContaminatedAreaToxicIndustrialMaterial
        | ChemicalContaminatedAreaToxicIndustrialMaterial
        | RadiologicalContaminatedAreaToxicIndustrialMaterial => {
            cbrn_paints::cbrn_contaminated_area_paint(f, c)
        }
        Infiltration | Exfiltrate => routed_task_paints::exfiltrate_paint(label, f, c),
        Envelopment => movement_paints::envelopment_graphic_paint(f, c),
        MobileDefense => movement_paints::mobile_defense_graphic_paint(f, c),
        AvenueOfApproach
        | AttackHelicopterAxisOfAdvance
        | MainAxisOfAdvance
        | MainAxisOfAdvanceFeint
        | AviationAxisOfAdvance
        | SupportingAxisOfAdvance
        | Counterattack
        | CounterattackByFire
        | InfiltrationLane
        | Bridge
        | Gap
        | AssaultCrossing
        | FordEasy
        | FordDifficult
        | FrontalAttack
        | TurningMovement => movement_paints::movement_graphic_paint(f, c),
        Destroy | Interdict | Neutralize | Suppress => {
            mission_task_paints::crossed_mission_task_paint(name, f, c)
        }
        Defeat => mission_task_paints::defeat_paint(f, c),
        ExplosivesPlannedStateOfReadiness
        | ExplosivesStateOfReadiness1Safe
        | ExplosivesStateOfReadiness2ArmedButPassable
        | RoadblockCompleteExecuted => mission_task_paints::bar_symbol_paint(name, f, c),
        ArtilleryTargetIntelligenceZoneCircular
        | BlueKillBoxCircular
        | CallForFireZoneCircular
        | TargetBuildUpAreaCircular
        | TargetValueAreaCircular
        | ZoneOfResponsibilityCircular
        | CensorZoneCircular
        | CriticalFriendlyZoneCircular
        | DeadSpaceAreaCircular
        | FireSupportAreaCircular
        | PurpleKillBoxCircular
        | TargetAreaCircular
        | NoAttackZone
        | BaseDefenseZone
        | AttackByFire
        | SupportByFire
        | Ambush
        | Abatis
        | WeaponSensorRangeFanCircular
        | WeaponSensorRangeFanSector => area_paints::plain_outline_paint(f, c),
        FreeFireAreaCircular
        | RestrictiveFireAreaCircular
        | PositionAreaArtilleryCircular
        | AirSpaceCoordinationAreaCircular => area_paints::free_fire_area_circular_paint(f, c),
        LaunchAreaEllipse => maritime_area_paints::launch_area_paint(f, c),
        DefendedAreaEllipse | DefendedAreaRectangle => {
            maritime_area_paints::defended_area_paint(f, c)
        }
        ActiveManeuverArea => maritime_area_paints::active_maneuver_area_paint(f, c),
        CuedAcquisitionDoctrine => maritime_area_paints::cued_acquisition_doctrine_paint(f, c),
        RadarSearchDoctrine => maritime_area_paints::radar_search_doctrine_paint(f, c),
        MovingConvoy | HaltedConvoy => convoy_paints::convoy_paint(name, f, c),
        SearchArea => search_area_paints::search_area_paint(f, c),
        NavigationalLine => maritime_line_paints::navigational_line_paint(f, c),
        CoordinatedFireLine => mid_label_line_paints::coordinated_fire_line_paint(name, f, c),
        EngineerWorkLine => mid_label_line_paints::engineer_work_line_paint(name, f, c),
        MunitionFlightPath => mid_label_line_paints::munition_flight_path_paint(f, c),
        ForwardLineOfOwnTroops => scallop_paints::forward_line_of_own_troops_paint(f, c),
        LineOfContact => scallop_paints::line_of_contact_paint(f, c),
        FieldsOfFire
        | FinalProtectiveFireLeft
        | FinalProtectiveFireRight
        | PrincipalDirectionOfFire
        | SecondaryDirectionOfFire => mobility_paints::fields_of_fire_paint(name, f, c),
        PassageLane => mobility_paints::passage_lane_paint(f, c),
        SafeLaneOrGap => overhead_wire_paints::safe_lane_or_gap_paint(f, c),
        OverheadWire => overhead_wire_paints::overhead_wire_paint(f, c),
        TacticalFix | Fix => scallop_paints::arrowheaded_line_paint(label, true, f, c),
        FerryCrossing => scallop_paints::arrowheaded_line_paint("", false, f, c),
        Pursuit => mission_task_paints::pursuit_paint(name, f, c),
        MovementToContact => mission_task_paints::movement_to_contact_paint(f, c),
        AdvanceToContact => mission_task_paints::advance_to_contact_paint(f, c),
        Exploitation => area_fill_paint(f, c),
        Turn | TacticalTurn => routed_task_paints::turn_paint(label, f, c),
        ReliefInPlace => routed_task_paints::relief_in_place_paint("RIP", f, c),
        Contain => contain_paint(f, c),
        RadiationDoseRateContourLine => boundary_break_paints::contour_line_boundary_paint(f, c),
        PsyOpsZoneIrregular | PsyOpsZoneRectangular | PsyOpsZoneCircular => {
            psy_ops_paints::psy_ops_zone_paint(f, c)
        }
        MinefieldDynamicDepiction => mine_paints::minefield_area_paint(f, c),
        MinedArea => mine_paints::mined_area_paint(f, c),
        MinedAreaFenced => mine_paints::mined_area_fenced_paint(f, c),
        BearingLine
        | BearingLineElectronic
        | BearingLineElectromagneticWarfare
        | BearingLineAcoustic
        | BearingLineAcousticAmbiguous
        | BearingLineTorpedo
        | BearingLineElectroOpticalIntercept
        | BearingLineJammer
        | BearingLineRadioDirectionFinder => maritime_line_paints::bearing_line_paint(name, f, c),
        NavigationalRhumbLine => maritime_line_paints::rhumb_line_paint(f, c),
        Airfield => airfield_paints::airfield_point_paint(f, c),
        BattlePosition => echelon_paints::battle_position_paint(false, f, c),
        BattlePositionPreparedButNotOccupied => echelon_paints::battle_position_paint(true, f, c),
        StrongPoint => echelon_paints::strong_point_paint(f, c),
        UnexplodedExplosiveOrdnanceArea => echelon_paints::unexploded_ordnance_area_paint(f, c),
        Boundary => boundary_paints::boundary_paint(f, c),
        Cover | Guard | Screen => security_paints::security_operation_paint(label, f, c),
        Delay
        | Withdraw
        | WithdrawUnderPressure
        | Disengage
        | Retirement
        | ForwardPassageOfLines
        | RearwardPassageOfLines => retrograde_paints::retrograde_task_paint(label, name, f, c),
        AirCorridor
        | LowLevelTransitRoute
        | MinimumRiskRoute
        | SafeLane
        | SpecialCorridor
        | StandardUseArmyAircraftFlightRoute
        | TransitCorridor
        | UnmannedAircraftCorridor => corridor_paints::air_corridor_paint(f, c),
        LinearTarget => linear_target_paints::linear_target_paint(name, f, c),
        LinearSmokeTarget => linear_target_paints::linear_smoke_target_paint(name, f, c),
        FinalProtectiveFire => linear_target_paints::final_protective_fire_paint(f, c),
        _ if name.base_kind() == BaseKind::Line && !is_area(name) => {
            default_line_paint(name, false, f, c)
        }
        _ => area_outline_paint(f, c),
    }
}

pub fn paint_label(feature: &Feature, context: &Context) -> Vec<Paint> {
    let name = feature.name;
    let (f, c) = (feature, context);
    let area_default = |feature: &Feature, context: &Context| {
        area_default_label_paint(name, true, false, feature, context)
    };
    match name {
        AreaDefense | Control | CordonAndKnock | CordonAndSearch | Deny | Locate | Isolate
        | Occupy | Retain | Secure | Pursuit | MovementToContact | Ambush | Turn | TacticalTurn => {
            mission_task_label_paint(name, f, c)
        }
        RestrictedTerrain | SeverelyRestrictedTerrain => {
            sector_modifier_paints::sector_modifier_label_paint(None, f, c)
        }
        LimitedAccessArea => sector_modifier_paints::sector_modifier_label_paint(Some("LAA"), f, c),
        ArtilleryManeuverArea | ArtilleryReservedArea => {
            let label = if name == ArtilleryManeuverArea {
                "AMA"
            } else {
                "ARA"
            };
            let base = |feature: &Feature, context: &Context| {
                area_default_label_paint(name, false, false, feature, context)
            };
            boundary_break_paints::cardinal_label_paint(label, &base, f, c)
        }
        BiologicalContaminatedArea => cbrn_paints::cbrn_mark_paint("B", false, &area_default, f, c),
        ChemicalContaminatedArea => cbrn_paints::cbrn_mark_paint("C", false, &area_default, f, c),
        NuclearContaminatedArea => cbrn_paints::cbrn_mark_paint("N", false, &area_default, f, c),
        RadiologicalContaminatedArea => {
            cbrn_paints::cbrn_mark_paint("R", false, &area_default, f, c)
        }
        BiologicalContaminatedAreaToxicIndustrialMaterial => {
            cbrn_paints::cbrn_mark_paint("B", true, &area_default, f, c)
        }
        ChemicalContaminatedAreaToxicIndustrialMaterial => {
            cbrn_paints::cbrn_mark_paint("C", true, &area_default, f, c)
        }
        RadiologicalContaminatedAreaToxicIndustrialMaterial => {
            cbrn_paints::cbrn_mark_paint("R", true, &area_default, f, c)
        }
        MainAxisOfAdvance | MainAxisOfAdvanceFeint | SupportingAxisOfAdvance | InfiltrationLane => {
            movement_paints::axis_of_advance_label_paint(name, f, c)
        }
        Envelopment => movement_paints::envelopment_label_paint(f, c),
        MobileDefense => movement_paints::mobile_defense_label_paint(f, c),
        TurningMovement => movement_paints::turning_movement_label_paint(f, c),
        FrontalAttack => movement_paints::frontal_attack_label_paint(f, c),
        AvenueOfApproach => movement_paints::avenue_of_approach_label_paint(f, c),
        Counterattack | CounterattackByFire => movement_paints::counterattack_label_paint(f, c),
        AviationAxisOfAdvance => movement_paints::aviation_axis_label_paint(f, c),
        AttackHelicopterAxisOfAdvance => movement_paints::attack_helicopter_axis_label_paint(f, c),
        FordEasy | FordDifficult => movement_paints::movement_label_paint(f, c),
        Bridge | Gap | AssaultCrossing => movement_paints::bridge_label_paint(f, c),
        AdvanceToContact => movement_paints::advance_to_contact_label_paint(f, c),
        Destroy | Interdict | Neutralize | Suppress | Defeat => {
            mission_task_paints::crossed_mission_task_label_paint(name, f, c)
        }
        BaseDefenseZone => mission_task_paints::base_defense_zone_label_paint(f, c),
        RadiationDoseRateContourLine => boundary_break_paints::contour_line_label_paint(f, c),
        PsyOpsZoneIrregular | PsyOpsZoneRectangular | PsyOpsZoneCircular => {
            psy_ops_paints::psy_ops_mark_paint(f, c)
        }
        MinefieldDynamicDepiction | MinedArea | MinedAreaFenced => {
            mine_paints::mine_fill_paint(f, c)
        }
        Airfield => airfield_paints::airfield_point_label_paint(name, f, c),
        WeaponSensorRangeFanCircular | WeaponSensorRangeFanSector => {
            boundary_paints::range_fan_label_paint(name, f, c)
        }
        AirCorridor
        | LowLevelTransitRoute
        | MinimumRiskRoute
        | SafeLane
        | SpecialCorridor
        | StandardUseArmyAircraftFlightRoute
        | TransitCorridor
        | UnmannedAircraftCorridor => corridor_paints::air_corridor_label_paint(name, f, c),
        FireSupportAreaRectangular
        | FireSupportAreaCircular
        | ArtilleryTargetIntelligenceZoneRectangular
        | ArtilleryTargetIntelligenceZoneCircular
        | CriticalFriendlyZoneRectangular
        | CriticalFriendlyZoneCircular
        | TargetBuildUpAreaRectangular
        | TargetBuildUpAreaCircular
        | TargetValueAreaRectangular
        | TargetValueAreaCircular
        | ZoneOfResponsibilityRectangular
        | ZoneOfResponsibilityCircular
        | CensorZoneRectangular
        | CensorZoneCircular
        | CallForFireZoneRectangular
        | CallForFireZoneCircular
        | DeadSpaceAreaRectangular
        | DeadSpaceAreaCircular
        | BlueKillBoxRectangular
        | BlueKillBoxCircular
        | PurpleKillBoxRectangular
        | PurpleKillBoxCircular => zone_label_paint(name, false, f, c),
        ZoneOfResponsibilityIrregular
        | TargetValueAreaIrregular
        | TargetBuildUpAreaIrregular
        | ArtilleryTargetIntelligenceZoneIrregular
        | CriticalFriendlyZoneIrregular
        | CensorZoneIrregular
        | CallForFireZoneIrregular
        | DeadSpaceAreaIrregular
        | BlueKillBoxIrregular
        | PurpleKillBoxIrregular => zone_label_paint(name, true, f, c),
        NoFireAreaRectangular
        | NoFireAreaCircular
        | NoFireAreaIrregular
        | FireSupportAreaIrregular
        | FreeFireAreaCircular
        | FreeFireAreaIrregular
        | FreeFireAreaRectangular
        | RestrictiveFireAreaCircular
        | RestrictiveFireAreaIrregular
        | RestrictiveFireAreaRectangular
        | ObstacleRestrictedArea => area_label_stack_paint(name, &[], None, true, f, c),
        ObstacleFreeArea => area_label_stack_paint(name, &["FREE"], None, true, f, c),
        BaseCamp | GuerrillaBase => base_label_paint(name, f, c),
        AirheadLine => below_shape_literal_paint("AIRHEAD LINE", f, c),
        CorpsSupportArea => area_default_label_paint(name, true, true, f, c),
        EnemyPrisonerOfWarHoldingArea => {
            area_label_stack_paint(name, &[], Some(&["EPW", "HOLDING AREA"]), true, f, c)
        }
        HumanTerrain => human_terrain_label_paint(f, c),
        LaunchAreaEllipse | DefendedAreaEllipse | TargetAreaRectangular => {
            let base = |feature: &Feature, context: &Context| {
                action_area_label_paint(name, feature, context)
            };
            maritime_area_paints::with_axis_amplifiers(&base, f, c)
        }
        JointTacticalActionArea
        | SubmarineActionArea
        | SubmarineGeneratedActionArea
        | DefendedAreaRectangle
        | AreaGeneric => action_area_label_paint(name, f, c),
        ShipAreaOfInterestEllipse | ShipAreaOfInterestRectangle => {
            below_shape_literal_paint(name.label(), f, c)
        }
        NoAttackZone => area_label_stack_paint(name, &[], Some(&[name.label()]), false, f, c),
        GroupOrSeriesOfTargets => group_or_series_of_targets_label_paint(name, f, c),
        SmokeObscurant => smoke_obscurant_label_paint(f, c),
        HighDensityAirspaceControlZone
        | RestrictedOperationsZone
        | AirToAirRefuelingRestrictedOperationsZone
        | UnmannedAircraftRestrictedOperationsZone
        | WeaponEngagementZone
        | FighterEngagementZone
        | JointEngagementZone
        | MissileEngagementZone
        | LowAltitudeMissileEngagementZone
        | HighAltitudeMissileEngagementZone
        | ShortRangeAirDefenseEngagementZone
        | WeaponsFreeZone => air_paints::air_coordinating_area_label_paint(name, f, c),
        AirSpaceCoordinationAreaRectangular
        | AirSpaceCoordinationAreaIrregular
        | AirSpaceCoordinationAreaCircular => {
            air_paints::airspace_coordination_area_label_paint(name, f, c)
        }
        AirfieldZone => airfield_paints::airfield_paint(&area_default, f, c),
        TargetAreaSingleTargetAegis => aegis_target_paints::aegis_single_target_paint(f, c),
        PositionAreaArtilleryCircular
        | PositionAreaArtilleryIrregular
        | PositionAreaArtilleryRectangular => position_area_artillery_label_paint(name, f, c),
        _ => area_default(f, c),
    }
}
