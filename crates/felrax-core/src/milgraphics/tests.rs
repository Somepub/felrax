use super::{
    Cp, GraphicKind, GraphicSidc, MilGraphic, MilGraphicOptions, PlacementKind, PlacementSpec,
    VectorMilGraphic, upstream,
};

#[test]
fn control_matches_local_tactical_graphics_reference() {
    // TypeScript Control renderer at [0, 0], radius 30,600 m, in EPSG:3857.
    let graphic = MilGraphic::new("TG:Control", vec![Cp::new(0., 0.), Cp::new(30_600., 0.)]);
    let vector = graphic.as_vector().unwrap();
    let first = vector.paths[0].contours[0].points[0];
    assert!((first.0 - 29590.415730780616).abs() < 0.001);
    assert!((first.1 - 7928.697514310639).abs() < 0.001);
    assert!(vector.labels.iter().any(|label| label.text == "C"));
}

#[test]
fn task_point_symbols_round_trip_and_render() {
    for symbol in [
        GraphicSidc::SurveyPoint,
        GraphicSidc::DeliveryPoint,
        GraphicSidc::InspectionPoint,
        GraphicSidc::EmergencyPoint,
    ] {
        assert_eq!(GraphicSidc::from_code(symbol.sidc()), Some(symbol));
        assert_eq!(symbol.kind(), GraphicKind::Point);
        let graphic = MilGraphic::new(symbol.sidc(), two_pts());
        assert!(graphic.as_vector().is_some_and(|v| !v.paths.is_empty()));
    }
}
fn two_pts() -> Vec<Cp> {
    vec![Cp::new(0.0, 0.0), Cp::new(100.0, 0.0)]
}

fn tri_pts() -> Vec<Cp> {
    vec![
        Cp::new(0.0, 100.0),
        Cp::new(50.0, 0.0),
        Cp::new(100.0, 100.0),
    ]
}

#[test]
fn phase_line_svg() {
    let g = MilGraphic::new("GFGPGLP-------X", two_pts());
    assert!(g.as_svg().starts_with("<svg "));
    assert!(g.as_svg().ends_with("</svg>"));
    assert!(g.as_svg().contains("<path"));
}

#[test]
fn assembly_area_svg() {
    let g = MilGraphic::new("GFGPGAA-------X", tri_pts());
    assert!(g.as_svg().contains("AA"));
    assert!(g.as_svg().contains('Z'));
}

#[test]
fn target_svg() {
    let g = MilGraphic::new("GFGPPT--------X", vec![Cp::new(50.0, 50.0)]);
    assert!(g.as_svg().contains("circle"));
}

#[test]
fn unknown_sidc_fallback() {
    let g = MilGraphic::new("GFGPZZZ-------X", two_pts());
    assert!(g.as_svg().starts_with("<svg "));
}

#[test]
fn bbox_is_finite() {
    let g = MilGraphic::new("GFGPGLP-------X", two_pts());
    let bb = g.bbox();
    assert!(bb.x1().is_finite() && bb.y1().is_finite());
    assert!(bb.x2().is_finite() && bb.y2().is_finite());
    assert!(bb.width() > 0.0);
}

#[test]
fn with_label() {
    let opts = MilGraphicOptions {
        label: Some("ALPHA".into()),
        ..Default::default()
    };
    let g = MilGraphic::with_options("GFGPGLP-------X", two_pts(), opts);
    assert!(g.as_svg().contains("ALPHA"));
}

#[test]
fn phase_line_has_vector_paths_and_labels() {
    let graphic = MilGraphic::new("GFGPGLP-------X", two_pts());
    let vector = graphic.as_vector().expect("phase line should vectorize");

    assert!(!vector.paths.is_empty());
    assert_eq!(vector.labels.len(), 2);
    assert!(vector.labels.iter().all(|label| label.text == "PL"));
}

#[test]
fn area_vector_keeps_fill_and_outline() {
    let options = MilGraphicOptions {
        fill: "#00AEEF".into(),
        ..Default::default()
    };
    let graphic = MilGraphic::with_options("GFGPGAA-------X", tri_pts(), options);
    let vector = graphic.as_vector().expect("area should vectorize");

    assert!(vector.paths.iter().any(|path| path.fill.is_some()));
    assert!(vector.paths.iter().any(|path| path.stroke.is_some()));
}

#[test]
fn flot_uses_a_curved_wave() {
    let graphic = MilGraphic::new("GFGPGLF-------X", two_pts());
    let vector = graphic.as_vector().expect("FLOT should vectorize");
    let point_count = vector
        .paths
        .iter()
        .flat_map(|path| &path.contours)
        .map(|contour| contour.points.len())
        .sum::<usize>();

    assert!(point_count > 20);
    assert!(vector.labels.is_empty());
}

#[test]
fn line_of_contact_has_two_opposed_waves() {
    let graphic = MilGraphic::new("GFGPGLC-------X", two_pts());
    let vector = graphic
        .as_vector()
        .expect("line of contact should vectorize");

    assert_eq!(vector.paths.len(), 2);
    assert!(vector.paths.iter().all(|path| !path.contours.is_empty()));
}

#[test]
fn complete_upstream_catalog_is_available_and_constructible() {
    let upstream = GraphicSidc::all()
        .iter()
        .copied()
        .filter(|graphic| graphic.upstream_index().is_some())
        .collect::<Vec<_>>();
    assert_eq!(upstream.len(), 199);

    let mut path_count = 0;
    let mut label_count = 0;
    let mut hatched_graphic_count = 0;
    for graphic in upstream {
        assert_eq!(GraphicSidc::from_code(graphic.sidc()), Some(graphic));
        let points = match graphic.kind() {
            GraphicKind::Point => vec![Cp::new(0.0, 0.0), Cp::new(1_000.0, 0.0)],
            GraphicKind::Line => vec![
                Cp::new(0.0, 0.0),
                Cp::new(1_000.0, -200.0),
                Cp::new(2_000.0, 0.0),
            ],
            GraphicKind::Area => vec![
                Cp::new(0.0, -1_000.0),
                Cp::new(1_000.0, 1_000.0),
                Cp::new(-1_000.0, 1_000.0),
            ],
        };
        let expected_labels =
            upstream::template_label_count(graphic.upstream_index().expect("upstream graphic"));
        let direct_labels = upstream::instantiate(
            graphic.upstream_index().expect("upstream graphic"),
            &points,
            &MilGraphicOptions::default(),
        )
        .unwrap_or_else(|| panic!("{} failed direct upstream scene", graphic.name()))
        .0
        .labels
        .len();
        assert_eq!(direct_labels, expected_labels);
        let rendered = MilGraphic::new(graphic.sidc(), points);
        let vector = rendered
            .as_vector()
            .unwrap_or_else(|| panic!("{} produced no vector scene", graphic.name()));
        assert_eq!(
            vector.labels.len(),
            expected_labels,
            "{} lost upstream labels through its public code {}",
            graphic.name(),
            graphic.sidc()
        );
        assert!(
            !vector.paths.is_empty(),
            "{} produced no paths",
            graphic.name()
        );
        assert!(
            VectorMilGraphic::from_svg(rendered.as_svg(), 4.0, 16.0).is_some(),
            "{} produced an invalid SVG preview",
            graphic.name()
        );
        path_count += vector.paths.len();
        label_count += vector.labels.len();
        hatched_graphic_count += usize::from(vector.paths.iter().any(|path| path.hatch));
        let bounds = rendered.bbox();
        assert!(
            bounds.x1().is_finite()
                && bounds.y1().is_finite()
                && bounds.x2().is_finite()
                && bounds.y2().is_finite()
                && bounds.width() > 0.0
                && bounds.height() > 0.0,
            "{} produced invalid bounds: {bounds:?}",
            graphic.name()
        );
    }

    assert_eq!(path_count, 433);
    assert_eq!(label_count, 214);
    assert_eq!(hatched_graphic_count, 6);
}

#[test]
fn upstream_catalog_partitions_without_duplicates() {
    let total = GraphicSidc::all_points().len()
        + GraphicSidc::all_lines().len()
        + GraphicSidc::all_areas().len();
    assert_eq!(total, GraphicSidc::all().len());

    let mut unique = std::collections::HashSet::new();
    for graphic in GraphicSidc::all_points()
        .iter()
        .chain(GraphicSidc::all_lines())
        .chain(GraphicSidc::all_areas())
    {
        assert!(
            unique.insert(*graphic),
            "duplicate catalog item {}",
            graphic.name()
        );
    }
}

#[test]
fn upstream_placement_rules_are_not_forced_to_two_or_three_points() {
    let frontal = GraphicSidc::from_code("TG:FrontalAttack").expect("frontal attack");
    assert_eq!(
        frontal.placement(),
        PlacementSpec {
            kind: PlacementKind::Path,
            min_points: 2,
            max_points: None,
        }
    );

    let fields_of_fire = GraphicSidc::from_code("TG:FieldsOfFire").expect("fields of fire");
    assert_eq!(fields_of_fire.placement().max_points, Some(3));

    let bridge = GraphicSidc::from_code("TG:Bridge").expect("bridge");
    assert_eq!(bridge.placement().max_points, Some(2));

    let assembly = GraphicSidc::from_code("TG:AssemblyArea").expect("assembly area");
    assert_eq!(assembly.placement().kind, PlacementKind::Polygon);
    assert_eq!(assembly.placement().max_points, None);

    let base_defense = GraphicSidc::from_code("TG:BaseDefenseZone").expect("base defense");
    assert_eq!(base_defense.placement().kind, PlacementKind::CenterRadius);
    assert_eq!(base_defense.placement().max_points, Some(2));
}

#[test]
fn frontal_attack_keeps_route_bends_and_builds_the_upstream_head() {
    let points = vec![
        Cp::new(0.0, 0.0),
        Cp::new(1_000.0, 0.0),
        Cp::new(1_000.0, 1_000.0),
        Cp::new(2_000.0, 1_500.0),
        Cp::new(3_000.0, 1_500.0),
    ];
    let graphic = MilGraphic::new("TG:FrontalAttack", points.clone());
    let vector = graphic.as_vector().expect("frontal attack vector");
    let contours = &vector.paths[0].contours;

    assert_eq!(contours.len(), 4, "left rail, head, right rail, crossbar");
    assert!(
        contours[0].points.len() >= points.len(),
        "the route's intermediate vertices must survive"
    );
    assert_eq!(contours[1].points.len(), 5, "solid arrowhead");
    assert_eq!(contours[3].points.len(), 2, "frontal crossbar");
    let tip = contours[1].points[2];
    assert!((tip.0 - points.last().unwrap().x).abs() < 1e-6);
    assert!((tip.1 - points.last().unwrap().y).abs() < 1e-6);
    assert_eq!(vector.labels.len(), 1);
    assert_eq!(vector.labels[0].text, "A");
}
