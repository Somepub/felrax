use crate::milgraphics::reference::core::mercator::{lon_lat_to_mercator, mercator_to_lon_lat};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::types::P;
use crate::milgraphics::{
    Cp, GraphicSidc, MilGraphic, MilGraphicOptions, PlacementKind, VectorMilGraphic,
};
use flate2::read::GzDecoder;
use serde::Deserialize;

const CASES: &[u8] = include_bytes!("../../../assets/milgraphics/placement_cases.json.gz");
const RESOLUTION: f64 = 20.0;

#[derive(Deserialize)]
struct Cases {
    resolution: f64,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    #[serde(default)]
    rectangle: bool,
    clicks: Vec<P>,
    stored: Vec<P>,
}

fn graphic(name: &str) -> GraphicSidc {
    GraphicSidc::from_code(&format!("TG:{name}")).unwrap_or_else(|| panic!("{name}"))
}

fn on_map(point: P) -> Cp {
    let [x, y] = lon_lat_to_mercator(point);
    Cp::new(x, -y)
}

fn geographic(point: &Cp) -> P {
    mercator_to_lon_lat([point.x, -point.y])
}

fn clicks(offsets: &[(f64, f64)]) -> Vec<Cp> {
    let origin = on_map([24.7, 59.4]);
    offsets
        .iter()
        .map(|&(x, y)| Cp::new(origin.x + x, origin.y - y))
        .collect()
}

fn draw(graphic: GraphicSidc, points: &[Cp]) -> VectorMilGraphic {
    let options = MilGraphicOptions {
        stroke: String::new(),
        ..Default::default()
    };
    MilGraphic::vector_at_resolution(graphic.sidc(), points, &options, RESOLUTION)
        .unwrap_or_else(|| {
            panic!(
                "{} is not drawn from {} points",
                graphic.name(),
                points.len()
            )
        })
        .0
}

fn drawn_points(graphic: &VectorMilGraphic) -> Vec<(f64, f64)> {
    graphic
        .paths
        .iter()
        .flat_map(|path| &path.contours)
        .flat_map(|contour| contour.points.iter().copied())
        .collect()
}

fn nearest(points: &[(f64, f64)], target: &Cp) -> f64 {
    points
        .iter()
        .map(|&(x, y)| (x - target.x).hypot(y - target.y))
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn clicks_store_the_same_points_as_the_reference() {
    let cases: Cases = serde_json::from_reader(GzDecoder::new(CASES)).unwrap();
    let mut wrong = Vec::new();
    for case in &cases.cases {
        let mut clicked: Vec<_> = case.clicks.iter().copied().map(on_map).collect();
        let mut expected = case.stored.clone();
        if case.name == "Escort" {
            if clicked.len() < 3 {
                continue;
            }
            clicked.remove(0);
        }
        if case.rectangle {
            expected.pop();
        }
        let stored = graphic(&case.name).control_points(&clicked, cases.resolution);
        let off = stored
            .iter()
            .zip(&expected)
            .map(|(point, &expected)| turf::distance(geographic(point), expected))
            .fold(0.0, f64::max);
        if stored.len() != expected.len() || off > 0.05 {
            wrong.push(format!(
                "{} from {} clicks: {} points for {}, {off:.3} m off",
                case.name,
                clicked.len(),
                stored.len(),
                expected.len()
            ));
        }
    }
    assert!(cases.cases.len() > 1_200);
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn every_graphic_draws_at_each_number_of_clicks_it_can_finish_on() {
    let offsets = [
        (0.0, 0.0),
        (6_000.0, 1_500.0),
        (9_000.0, -2_500.0),
        (2_500.0, -4_000.0),
        (1_000.0, -3_000.0),
    ];
    for &graphic in GraphicSidc::all() {
        if graphic.entry_index().is_none() {
            continue;
        }
        let placement = graphic.placement();
        let most = placement.max_points.unwrap_or(5).min(5);
        assert!(placement.min_points <= most, "{}", graphic.name());
        for count in placement.min_points..=most {
            let stored = graphic.control_points(&clicks(&offsets[..count]), RESOLUTION);
            let drawn = draw(graphic, &stored);
            assert!(
                !drawn.paths.is_empty() || !drawn.labels.is_empty(),
                "{} from {count} clicks",
                graphic.name()
            );
        }
    }
}

#[test]
fn only_free_lines_and_areas_accept_any_number_of_points() {
    let mut open = 0;
    for &graphic in GraphicSidc::all() {
        let placement = graphic.placement();
        match placement.kind {
            PlacementKind::Rectangle => assert_eq!(placement.max_points, Some(3)),
            PlacementKind::CenterRadius => assert!(placement.max_points.is_some()),
            PlacementKind::Polygon => assert_eq!(placement.min_points, 3),
            PlacementKind::Path => open += usize::from(placement.max_points.is_none()),
        }
    }
    assert_eq!(open, 82);
    for (name, count) in [
        ("Bridge", 3),
        ("Block", 3),
        ("Breach", 3),
        ("Ambush", 3),
        ("Delay", 3),
        ("Turn", 3),
        ("AttackByFire", 3),
        ("SupportByFire", 4),
        ("Seize", 4),
        ("Screen", 4),
        ("Escort", 2),
    ] {
        assert_eq!(graphic(name).placement().max_points, Some(count), "{name}");
    }
}

#[test]
fn every_click_of_a_fixed_graphic_has_its_own_name() {
    for &graphic in GraphicSidc::all() {
        let Some(count) = graphic.placement().max_points.filter(|&count| count <= 4) else {
            continue;
        };
        let mut steps: Vec<_> = (0..count).map(|i| graphic.placement_step(i)).collect();
        steps.sort_unstable();
        steps.dedup();
        assert_eq!(steps.len(), count, "{}", graphic.name());
    }
}

#[test]
fn axis_arrows_follow_every_click_and_get_their_width_added() {
    for name in [
        "AttackHelicopterAxisOfAdvance",
        "AviationAxisOfAdvance",
        "MainAxisOfAdvance",
        "MainAxisOfAdvanceFeint",
        "SupportingAxisOfAdvance",
        "Counterattack",
        "CounterattackByFire",
        "FrontalAttack",
        "TurningMovement",
        "AdvanceToContact",
        "AvenueOfApproach",
    ] {
        let graphic = graphic(name);
        for route in [
            vec![(0.0, 0.0), (9_000.0, 0.0)],
            vec![(0.0, 0.0), (6_000.0, 2_000.0), (12_000.0, 0.0)],
            vec![
                (0.0, 0.0),
                (6_000.0, 2_000.0),
                (12_000.0, 0.0),
                (15_000.0, 6_000.0),
            ],
        ] {
            let clicked = clicks(&route);
            let stored = graphic.control_points(&clicked, RESOLUTION);
            assert_eq!(stored.len(), clicked.len() + 1, "{name}");
            for (point, click) in stored.iter().zip(&clicked) {
                assert!(point.dist(click) < 0.01, "{name} moved a click");
            }
            let drawn = drawn_points(&draw(graphic, &stored));
            let rear = nearest(&drawn, clicked.last().unwrap());
            assert!(
                rear < 60.0 * RESOLUTION,
                "{name} ends {rear} m from the rear"
            );
            let head = nearest(&drawn, &clicked[0]);
            assert!(
                head < 100.0 * RESOLUTION,
                "{name} starts {head} m from its head"
            );
        }
    }
}

#[test]
fn axis_width_does_not_depend_on_the_route() {
    let graphic = graphic("AttackHelicopterAxisOfAdvance");
    let width = |route: &[(f64, f64)]| {
        let stored = graphic.control_points(&clicks(route), RESOLUTION);
        let [.., width] = stored[..] else {
            panic!("no points");
        };
        let next = stored[1];
        let along = stored[0].angle_to(&next);
        let to_width = stored[0].angle_to(&width);
        (stored[0].dist(&width) * (to_width - along).sin()).abs()
    };
    let short = width(&[(0.0, 0.0), (5_000.0, 0.0)]);
    let bent = width(&[(0.0, 0.0), (5_000.0, 0.0), (9_000.0, 7_000.0)]);
    assert!((short / bent - 1.0).abs() < 0.01, "{short} and {bent}");
    assert!(
        (short / (2.0 * 20.0 * RESOLUTION) - 1.0).abs() < 0.05,
        "{short}"
    );
}

#[test]
fn third_click_sets_the_width_of_a_rectangle() {
    let graphic = graphic("FreeFireAreaRectangular");
    let clicked = clicks(&[(0.0, 0.0), (8_000.0, 0.0), (5_000.0, 3_000.0)]);
    let corners = graphic.control_points(&clicked, RESOLUTION);
    assert_eq!(corners.len(), 4);
    let heights: Vec<_> = corners.iter().map(|point| point.y - clicked[0].y).collect();
    for height in heights {
        assert!((height.abs() - 3_000.0).abs() < 15.0, "{height}");
    }
}

#[test]
fn contain_draws_its_arrow_only_with_the_third_click() {
    let graphic = graphic("Contain");
    let offsets = [(0.0, 0.0), (0.0, 6_000.0), (-9_000.0, 3_000.0)];
    let drawn = |count: usize| {
        let stored = graphic.control_points(&clicks(&offsets[..count]), RESOLUTION);
        let drawn = drawn_points(&draw(graphic, &stored));
        nearest(&drawn, &clicks(&offsets)[2])
    };
    assert!(drawn(2) > 3_000.0);
    assert!(drawn(3) < 100.0);
}

#[test]
fn radar_search_uses_both_clicked_ranges() {
    let graphic = graphic("RadarSearchDoctrine");
    let clicked = clicks(&[(0.0, 0.0), (4_000.0, 0.0), (10_000.0, 0.0)]);
    let stored = graphic.control_points(&clicked, RESOLUTION);
    let drawn = drawn_points(&draw(graphic, &stored));
    assert!(nearest(&drawn, &clicked[1]) < 60.0);
    assert!(nearest(&drawn, &clicked[2]) < 60.0);
}
