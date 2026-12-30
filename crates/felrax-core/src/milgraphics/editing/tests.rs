use crate::milgraphics::editing::Role;
use crate::milgraphics::reference::core::mercator::lon_lat_to_mercator;
use crate::milgraphics::{
    BBox, Cp, EditableGraphic, GraphicSidc, MilGraphic, MilGraphicOptions, PlacementKind,
    VectorMilGraphic,
};

const RESOLUTION: f64 = 20.0;
const CLICKS: [(f64, f64); 5] = [
    (0.0, 0.0),
    (6_000.0, 1_500.0),
    (9_000.0, -2_500.0),
    (2_500.0, -4_000.0),
    (1_000.0, -3_000.0),
];

fn origin() -> Cp {
    let [x, y] = lon_lat_to_mercator([24.7, 59.4]);
    Cp::new(x, -y)
}

fn placed(graphic: GraphicSidc, count: usize) -> EditableGraphic {
    let origin = origin();
    let clicks: Vec<_> = CLICKS[..count]
        .iter()
        .map(|&(x, y)| Cp::new(origin.x + x, origin.y - y))
        .collect();
    let points = graphic.control_points(&clicks, RESOLUTION);
    EditableGraphic::new(graphic, &points, RESOLUTION, 0.0)
        .unwrap_or_else(|| panic!("{} cannot be edited", graphic.name()))
}

fn named(name: &str, count: usize) -> EditableGraphic {
    let graphic = GraphicSidc::from_code(&format!("TG:{name}")).unwrap_or_else(|| panic!("{name}"));
    placed(graphic, count)
}

fn every_placement() -> Vec<EditableGraphic> {
    let mut all = Vec::new();
    for &graphic in GraphicSidc::all() {
        if graphic.entry_index().is_none() {
            continue;
        }
        let placement = graphic.placement();
        let most = placement.max_points.unwrap_or(5).min(5);
        all.extend((placement.min_points..=most).map(|count| placed(graphic, count)));
    }
    assert!(all.len() > 600);
    all
}

fn drawn_at(edited: &EditableGraphic, resolution: f64) -> Option<(VectorMilGraphic, BBox)> {
    let options = MilGraphicOptions {
        drawing_resolution: Some(edited.drawing_resolution()),
        width: Some(edited.width()),
        ..Default::default()
    };
    let points = edited.control_points();
    MilGraphic::vector_at_resolution(edited.graphic.sidc(), &points, &options, resolution).or_else(
        || {
            let graphic = MilGraphic::with_options(edited.graphic.sidc(), points, options);
            Some((graphic.as_vector()?, graphic.bbox()))
        },
    )
}

fn drawn(edited: &EditableGraphic) -> (VectorMilGraphic, BBox) {
    drawn_at(edited, RESOLUTION).unwrap_or_else(|| panic!("{} is not drawn", edited.graphic.name()))
}

fn corners(bounds: BBox) -> [f64; 4] {
    [bounds.x1(), bounds.y1(), bounds.x2(), bounds.y2()]
}

fn furthest(a: [f64; 4], b: [f64; 4]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max)
}

fn spread(a: &EditableGraphic, b: &EditableGraphic) -> f64 {
    assert_eq!(a.points.len(), b.points.len(), "{}", a.graphic.name());
    a.control_points()
        .iter()
        .zip(&b.control_points())
        .map(|(a, b)| a.dist(b))
        .fold(0.0, f64::max)
}

fn reach_to_lines(graphic: &VectorMilGraphic, at: Cp) -> f64 {
    graphic
        .paths
        .iter()
        .flat_map(|path| &path.contours)
        .flat_map(|contour| {
            let closing = contour
                .closed
                .then(|| [contour.points[contour.points.len() - 1], contour.points[0]]);
            contour
                .points
                .windows(2)
                .map(|edge| [edge[0], edge[1]])
                .chain(closing)
                .collect::<Vec<_>>()
        })
        .map(|[start, end]| {
            let (start, end) = (Cp::new(start.0, start.1), Cp::new(end.0, end.1));
            let length = start.dist(&end).max(f64::MIN_POSITIVE);
            let along = ((at.x - start.x) * (end.x - start.x)
                + (at.y - start.y) * (end.y - start.y))
                / (length * length);
            at.dist(&start.lerp(&end, along.clamp(0.0, 1.0)))
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn opening_the_editor_changes_nothing() {
    let mut wrong = Vec::new();
    for edited in every_placement() {
        let again = EditableGraphic::new(edited.graphic, &edited.control_points(), RESOLUTION, 0.0)
            .unwrap();
        let off = furthest(corners(drawn(&edited).1), corners(drawn(&again).1));
        if spread(&edited, &again) > 0.5 || off > 1.0 {
            wrong.push(format!("{} {off}", edited.graphic.name()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn moving_carries_the_whole_graphic() {
    let mut wrong = Vec::new();
    let from = origin();
    let to = Cp::new(from.x + 5_000.0, from.y);
    let north = Cp::new(from.x + 5_000.0, from.y - 60_000.0);
    for edited in every_placement() {
        let before = corners(drawn(&edited).1);
        let after = corners(drawn(&edited.translated(from, to)).1);
        let expected = [
            before[0] + 5_000.0,
            before[1],
            before[2] + 5_000.0,
            before[3],
        ];
        let away = edited.translated(from, north);
        let back = away.translated(north, from);
        let span = (before[2] - before[0]).max(before[3] - before[1]);
        if furthest(after, expected) > span * 2e-3
            || drawn_at(&away, RESOLUTION).is_none()
            || spread(&edited, &back) > span * 1e-3
        {
            wrong.push(format!(
                "{} {:.1} {:.1}",
                edited.graphic.name(),
                furthest(after, expected),
                spread(&edited, &back)
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn resizing_draws_the_same_shape_larger() {
    let mut wrong = Vec::new();
    for edited in every_placement() {
        let [x, y] = edited.anchor();
        let anchor = Cp::new(x, -y);
        let from = Cp::new(x + 7_000.0, -y);
        let to = Cp::new(x + 10_500.0, -y);
        let larger = edited.resized(from, to);
        if !edited.can_resize() {
            assert_eq!(larger, edited);
            continue;
        }
        let before = corners(drawn(&edited).1);
        let after = corners(drawn_at(&larger, RESOLUTION * 1.5).unwrap().1);
        let grown = [0, 1, 2, 3].map(|side| {
            let center = if side % 2 == 0 { anchor.x } else { anchor.y };
            center + (before[side] - center) * 1.5
        });
        let span = (grown[2] - grown[0]).max(grown[3] - grown[1]);
        let off = furthest(after, grown) / span;
        if off > 0.02 {
            wrong.push(format!(
                "{} from {} points: {off:.3}",
                edited.graphic.name(),
                edited.points.len()
            ));
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

#[test]
fn rotating_there_and_back_restores_the_graphic() {
    let mut wrong = Vec::new();
    for edited in every_placement() {
        let [x, y] = match edited.name {
            Some(name) if edited.shape == crate::milgraphics::editing::Shape::Line => {
                crate::milgraphics::reference::core::handles::line_pivot(name, &edited.points)
            }
            _ => edited.anchor(),
        };
        let from = Cp::new(x + 9_000.0, -y);
        let to = Cp::new(x, -y - 9_000.0);
        let turned = edited.rotated(from, to);
        if !edited.can_rotate() {
            assert_eq!(turned, edited);
            continue;
        }
        let back = turned.rotated(to, from);
        let off = spread(&edited, &back);
        if drawn_at(&turned, RESOLUTION).is_none() || off > 30.0 {
            wrong.push(format!("{} {off:.1}", edited.graphic.name()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_grip_can_be_dragged() {
    let mut wrong = Vec::new();
    for edited in every_placement() {
        let grips = edited.grips();
        assert!(grips.iter().any(|grip| !grip.is_fixed()));
        for (index, grip) in grips.iter().enumerate() {
            for (dx, dy) in [(700.0, 300.0), (-500.0, 900.0), (300.0, -1_200.0)] {
                let to = Cp::new(grip.at.x + dx, grip.at.y + dy);
                let next = edited.with_grip_moved(index, grip.at, to, RESOLUTION);
                if grip.is_fixed() {
                    assert_eq!(next, edited);
                    continue;
                }
                let label = format!("{} {:?}", edited.graphic.name(), grip.role);
                if drawn_at(&next, RESOLUTION).is_none() {
                    wrong.push(format!("{label} is not drawn"));
                    continue;
                }
                let landed = next.grips()[index].at.dist(&to);
                let follows = matches!(grip.role, Role::Vertex(_) | Role::Reach | Role::Extend);
                let short = matches!(
                    edited.graphic.name(),
                    "Fix" | "TacticalFix" | "AviationDirectionOfAttack"
                );
                if follows && !short && landed > 25.0 {
                    wrong.push(format!("{label} lands {landed:.1} m off"));
                }
                if grip.role != Role::Bend && next == edited {
                    wrong.push(format!("{label} does nothing"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

#[test]
fn points_can_be_added_and_taken_away() {
    let mut open = 0;
    for edited in every_placement() {
        let grips = edited.grips();
        let halfway = grips[0].at.midpoint(&grips[grips.len().min(2) - 1].at);
        let Some((index, at)) = edited.insertion_at(halfway, 200.0, RESOLUTION) else {
            continue;
        };
        open += 1;
        let more = edited.with_point_inserted(index, at);
        assert_eq!(more.points.len(), edited.points.len() + 1);
        assert!(more.can_remove(index), "{}", edited.graphic.name());
        drawn(&more);
        let bent = more.with_grip_moved(index, at, Cp::new(at.x, at.y + 800.0), RESOLUTION);
        drawn(&bent);
        assert!(spread(&more.with_point_removed(index), &edited) < 5.0);
    }
    assert!(open > 300, "{open}");
    for name in ["Block", "BearingLine", "Turn", "CallForFireZoneRectangular"] {
        let edited = named(name, 2);
        let grips = edited.grips();
        let halfway = edited.control_points()[0].midpoint(&edited.control_points()[1]);
        assert!(edited.insertion_at(halfway, 1e9, RESOLUTION).is_none());
        assert!((0..grips.len()).all(|grip| !edited.can_remove(grip)));
    }
    let area = named("AssemblyArea", 3);
    assert!(!area.can_remove(0));
    let points = area.control_points();
    let closing = points[2].midpoint(&points[0]);
    assert_eq!(area.insertion_at(closing, 10.0, RESOLUTION).unwrap().0, 3);
    assert!(
        area.insertion_at(points[0].midpoint(&points[1]), 10.0, RESOLUTION)
            .is_some()
    );
    assert!(
        area.insertion_at(Cp::new(points[0].x - 900.0, points[0].y), 10.0, RESOLUTION)
            .is_none()
    );
}

#[test]
fn an_axis_arrow_keeps_its_width_while_its_points_move() {
    for name in [
        "MainAxisOfAdvance",
        "AttackHelicopterAxisOfAdvance",
        "FrontalAttack",
    ] {
        let edited = named(name, 3);
        let half = edited.half_width().unwrap();
        for index in 0..3 {
            let grip = edited.grips()[index].at;
            let to = Cp::new(grip.x + 900.0, grip.y - 1_100.0);
            let next = edited.with_grip_moved(index, grip, to, RESOLUTION);
            assert!(
                (next.half_width().unwrap() / half - 1.0).abs() < 1e-3,
                "{name}"
            );
        }
        let width = edited.grips()[3];
        assert_eq!(width.role, Role::Width);
        let tip = edited.grips()[0].at;
        let away = tip.lerp(&width.at, 1.5);
        let wider = edited.with_grip_moved(3, width.at, away, RESOLUTION);
        assert!(wider.half_width().unwrap() > half * 1.2, "{name}");
        assert_eq!(wider.axis(), edited.axis());
    }
}

#[test]
fn a_corridor_is_widened_from_its_edge() {
    let edited = named("AirCorridor", 3);
    let edge = *edited.grips().last().unwrap();
    assert_eq!(edge.role, Role::Width);
    assert!(reach_to_lines(&drawn(&edited).0, edge.at) < 10.0);
    let points = edited.control_points();
    let center = points[0].midpoint(&points[1]);
    let to = center.lerp(&edge.at, 2.0);
    let grip = edited.grips().len() - 1;
    let wider = edited.with_grip_moved(grip, edge.at, to, RESOLUTION);
    assert!((wider.width() / edited.width() - 2.0).abs() < 0.02);
    let moved = wider.grips()[grip];
    assert!(moved.at.dist(&to) < 10.0);
    assert!(reach_to_lines(&drawn(&wider).0, moved.at) < 10.0);
    assert_eq!(wider.points, edited.points);

    let far = Cp::new(points[0].x - 90_000.0, points[0].y);
    let longer = edited.with_grip_moved(0, points[0], far, RESOLUTION);
    assert_eq!(longer.width(), edited.width());
}

#[test]
fn a_target_area_is_widened_from_its_side() {
    for name in [
        "TargetAreaRectangular",
        "LaunchAreaEllipse",
        "DefendedAreaEllipse",
        "ShipAreaOfInterestEllipse",
        "CuedAcquisitionDoctrine",
    ] {
        let edited = named(name, 2);
        let side = edited.grips()[2].at;
        let near = reach_to_lines(&drawn(&edited).0, side);
        assert!(near < 150.0, "{name} {near}");
        let to = edited.control_points()[0].lerp(&side, 1.5);
        let wider = edited.with_grip_moved(2, side, to, RESOLUTION);
        assert!(
            (wider.width() / edited.width() - 1.5).abs() < 0.02,
            "{name}"
        );
        assert_ne!(corners(drawn(&wider).1), corners(drawn(&edited).1));
    }
}

#[test]
fn a_symbol_with_one_point_is_only_moved() {
    let at = origin();
    let icon = EditableGraphic::new(
        GraphicSidc::from_code("TG:Destroy").unwrap(),
        &[at],
        0.0,
        0.0,
    )
    .unwrap();
    assert!(icon.is_icon() && !icon.can_rotate() && !icon.can_resize());
    let to = Cp::new(at.x + 500.0, at.y - 500.0);
    let moved = icon.with_grip_moved(0, at, to, RESOLUTION);
    assert_eq!(moved, icon.translated(at, to));
    assert_eq!(moved.control_points().len(), 1);
}

#[test]
fn a_rectangle_stays_a_rectangle() {
    for &graphic in GraphicSidc::all_areas()
        .iter()
        .chain(GraphicSidc::all_lines())
    {
        if graphic.placement().kind != PlacementKind::Rectangle {
            continue;
        }
        let edited = placed(graphic, 2);
        assert_eq!(edited.points.len(), 4, "{}", graphic.name());
        for (index, grip) in edited.grips().iter().enumerate() {
            let to = Cp::new(grip.at.x + 1_400.0, grip.at.y - 600.0);
            let next = edited.with_grip_moved(index, grip.at, to, RESOLUTION);
            let points = next.control_points();
            let diagonals = [points[0].dist(&points[2]), points[1].dist(&points[3])];
            assert!(
                (diagonals[0] / diagonals[1] - 1.0).abs() < 5e-3,
                "{}",
                graphic.name()
            );
        }
        let ends = [edited.grips()[0].at, edited.grips()[1].at];
        let collapsed = edited.with_grip_moved(1, ends[1], ends[0], RESOLUTION);
        assert!(
            EditableGraphic::new(graphic, &collapsed.control_points(), RESOLUTION, 0.0).is_some()
        );
    }
}

#[test]
fn a_turn_and_an_envelopment_keep_their_curve() {
    for (name, bend) in [("Turn", 2), ("TacticalTurn", 2), ("Envelopment", 2)] {
        let edited = named(name, 2);
        let grip = edited.grips()[bend];
        let points = edited.control_points();
        let center = points[0].midpoint(&points[1]);
        let flipped = Cp::new(2.0 * center.x - grip.at.x, 2.0 * center.y - grip.at.y);
        let to = if name == "Envelopment" {
            let away = points[1].lerp(&grip.at, 1.6);
            assert!(away.dist(&grip.at) > 100.0);
            away
        } else {
            flipped
        };
        let next = edited.with_grip_moved(bend, grip.at, to, RESOLUTION);
        assert_ne!(next, edited, "{name}");
        assert!(next.control_points()[0].dist(&points[0]) < 20.0, "{name}");
        assert!(next.control_points()[1].dist(&points[1]) < 20.0, "{name}");
    }
}

#[test]
fn a_radar_keeps_its_ranges_in_order() {
    let edited = named("RadarSearchDoctrine", 3);
    let grips = edited.grips();
    let past = grips[0].at.lerp(&grips[2].at, 3.0);
    let pushed = edited.with_grip_moved(1, grips[1].at, past, RESOLUTION);
    let (near, far) = pushed.ranges();
    assert!(near < far);
    assert!((far / edited.ranges().1 - 1.0).abs() < 1e-3);
    let single = named("RadarSearchDoctrine", 2);
    let (near, far) = single.ranges();
    assert!((near / far - 0.4).abs() < 1e-6);
    let next = single.with_grip_moved(
        2,
        single.grips()[2].at,
        single.grips()[0].at.lerp(&single.grips()[2].at, 2.0),
        RESOLUTION,
    );
    assert_eq!(next.points.len(), 3);
    assert!((next.ranges().1 / far - 2.0).abs() < 0.02);
}

#[test]
fn a_bare_opening_does_not_grow_an_arrow() {
    let edited = named("Contain", 2);
    let grip = edited.grips()[0].at;
    let to = Cp::new(grip.x - 2_000.0, grip.y - 3_000.0);
    assert!(edited.is_bare_opening());
    assert!(
        edited
            .with_grip_moved(0, grip, to, RESOLUTION)
            .is_bare_opening()
    );
    assert!(
        edited
            .translated(grip, Cp::new(grip.x, grip.y - 400_000.0))
            .is_bare_opening()
    );
    let tail = edited.grips()[2].at;
    let pulled = edited.with_grip_moved(2, tail, Cp::new(tail.x, tail.y + 2_000.0), RESOLUTION);
    assert!(!pulled.is_bare_opening());
}

#[test]
fn unusable_points_are_refused() {
    let area = GraphicSidc::AssemblyArea;
    let line = GraphicSidc::PhaseLine;
    assert!(EditableGraphic::new(area, &[], RESOLUTION, 0.0).is_none());
    assert!(EditableGraphic::new(area, &[Cp::new(0.0, 0.0); 3], RESOLUTION, 0.0).is_none());
    assert!(EditableGraphic::new(line, &[Cp::new(f64::NAN, 0.0); 2], RESOLUTION, 0.0).is_none());
    let grip = named("AssemblyArea", 3).grips()[1].at;
    let same = named("AssemblyArea", 3).with_grip_moved(9, grip, grip, RESOLUTION);
    assert_eq!(same, named("AssemblyArea", 3));
}

fn stored(name: &str, points: &[(f64, f64)], resolution: f64, width: f64) -> [EditableGraphic; 2] {
    let graphic = GraphicSidc::from_code(&format!("TG:{name}")).unwrap();
    let origin = origin();
    let points: Vec<_> = points
        .iter()
        .map(|&(x, y)| Cp::new(origin.x + x, origin.y - y))
        .collect();
    let opened = EditableGraphic::new(graphic, &points, resolution, width).unwrap();
    let mut before = opened.clone();
    before.points = points.iter().map(|point| [point.x, -point.y]).collect();
    before.width = Some(width);
    [before, opened]
}

#[test]
fn a_bend_keeps_an_axis_that_was_stored_without_its_width() {
    for name in [
        "MainAxisOfAdvance",
        "SupportingAxisOfAdvance",
        "AviationAxisOfAdvance",
        "AttackHelicopterAxisOfAdvance",
        "TurningMovement",
        "Counterattack",
        "FrontalAttack",
    ] {
        for resolution in [0.0, RESOLUTION] {
            let ends = [(0.0, 0.0), (6_000.0, 1_500.0)];
            let [before, opened] = stored(name, &ends, resolution, 0.0);
            let origin = origin();
            let bent = opened.with_point_inserted(1, Cp::new(origin.x + 3_000.0, origin.y - 750.0));
            assert_eq!(bent.axis().len(), 3, "{name}");
            let (before, after) = (corners(drawn(&before).1), corners(drawn(&bent).1));
            let off = furthest(before, after);
            assert!(off < 300.0, "{name} at {resolution} moves by {off}");
            let half = bent.half_width().unwrap();
            assert!((half - 20.0).abs() < 0.1, "{name} is {half} wide");
        }
    }
}

#[test]
fn opening_a_target_area_stored_as_two_points_does_not_change_it() {
    for resolution in [0.0, RESOLUTION] {
        for name in ["TargetAreaRectangular", "FreeFireAreaRectangular"] {
            let ends = [(0.0, 0.0), (6_000.0, 1_500.0)];
            let [before, opened] = stored(name, &ends, resolution, 0.0);
            let off = furthest(corners(drawn(&before).1), corners(drawn(&opened).1));
            assert!(off < 20.0, "{name} at {resolution} moves by {off}");
        }
    }
}
