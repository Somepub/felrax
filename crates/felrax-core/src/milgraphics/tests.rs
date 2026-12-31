use crate::milgraphics::reference::core::families::is_rectangular;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::{
    BBox, CodeIdentity, ControlMeasureCode, Cp, GraphicKind, GraphicSidc, MilGraphic,
    MilGraphicOptions, PlacementKind, PlacementSpec, SymbolStandard, VectorFillRule,
    VectorFontStyle, VectorHatch, VectorLineCap, VectorLineJoin, VectorMilGraphic, VectorPaint,
    VectorRgba, VectorTextAnchor, VectorTextBaseline,
};
use crate::milsymbol::control_measures;

#[test]
fn compound_paths_preserve_holes_in_svg() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
        <path d="M 10 10 H 90 V 90 H 10 Z M 30 30 H 70 V 70 H 30 Z"
              fill="black" fill-rule="evenodd"/>
    </svg>"#;
    let graphic = VectorMilGraphic::from_svg(source, 1.0, 12.0).unwrap();
    assert_eq!(graphic.paths[0].fill_rule, VectorFillRule::EvenOdd);
    assert_eq!(graphic.paths[0].contours.len(), 2);
    let mut bounds = BBox::empty();
    bounds.expand(0.0, 0.0);
    bounds.expand(100.0, 100.0);
    let svg = graphic.to_svg(bounds);
    assert!(svg.contains("fill-rule=\"evenodd\""));
    let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).unwrap();
    let mut pixmap = tiny_skia::Pixmap::new(100, 100).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert_ne!(pixmap.pixel(20, 20).unwrap().alpha(), 0);
    assert_eq!(pixmap.pixel(50, 50).unwrap().alpha(), 0);
}

#[test]
fn polygon_grouping_respects_fill_rule_and_nested_islands() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
        <path d="M 30 30 H 70 V 70 H 30 Z M 40 40 H 60 V 60 H 40 Z
                 M 10 10 H 90 V 90 H 10 Z" fill="black" fill-rule="evenodd"/>
    </svg>"#;
    let mut path = VectorMilGraphic::from_svg(source, 1.0, 12.0)
        .unwrap()
        .paths
        .remove(0);
    assert_eq!(path.fill_polygons(), vec![(1, vec![]), (2, vec![0])]);
    path.fill_rule = VectorFillRule::NonZero;
    assert_eq!(path.fill_polygons(), vec![(2, vec![])]);
    path.contours[0].points.reverse();
    assert_eq!(path.fill_polygons(), vec![(1, vec![]), (2, vec![0])]);
}

#[test]
fn svg_text_anchors_and_offsets_are_preserved() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
        <text x="20" y="30" text-anchor="end">A</text>
        <text x="70" y="80" text-anchor="start">B</text>
    </svg>"#;
    let mut graphic = VectorMilGraphic::from_svg(source, 1.0, 16.0).unwrap();
    assert_eq!(graphic.labels[0].anchor, VectorTextAnchor::End);
    assert_eq!(graphic.labels[1].anchor, VectorTextAnchor::Start);
    graphic.labels[0].offset = (4.0, -2.0);
    let svg = graphic.to_svg_with_style(BBox::new(0., 0., 100., 100.), 1., 16.);
    assert!(svg.contains("x=\"24\" y=\"28\" transform=\"rotate(0 24 28)\" text-anchor=\"end\""));
    assert!(svg.contains("text-anchor=\"start\""));
}

#[test]
fn svg_text_rotation_is_preserved() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
        <text x="20" y="30" transform="rotate(30 20 30)">A</text>
    </svg>"#;
    let graphic = VectorMilGraphic::from_svg(source, 1.0, 16.0).unwrap();
    assert!((graphic.labels[0].rotation - 30.0_f32.to_radians()).abs() < 1e-5);
    let svg = graphic.to_svg_with_style(BBox::new(0., 0., 100., 100.), 1., 16.);
    let round_trip = VectorMilGraphic::from_svg(&svg, 1.0, 16.0).unwrap();
    assert!((round_trip.labels[0].rotation - graphic.labels[0].rotation).abs() < 1e-5);
}

#[test]
fn svg_exports_multiline_labels_as_separate_lines() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
        <text x="20" y="30">A</text>
    </svg>"#;
    let mut graphic = VectorMilGraphic::from_svg(source, 1.0, 16.0).unwrap();
    graphic.labels[0].text = "A\nB".into();
    graphic.labels[0].baseline = VectorTextBaseline::Central;
    let svg = graphic.to_svg_with_style(BBox::new(0., 0., 100., 100.), 1., 16.);
    assert_eq!(svg.matches("<text ").count(), 2);
    assert!(svg.contains(">A</text>") && svg.contains(">B</text>"));
}

#[test]
fn svg_text_font_style_is_preserved() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
        <text x="20" y="30" font-family="Noto Sans" font-weight="400" font-style="italic">A</text>
    </svg>"#;
    let graphic = VectorMilGraphic::from_svg(source, 1.0, 16.0).unwrap();
    let style = &graphic.labels[0].style;
    assert_eq!(style.family, "Noto Sans");
    assert_eq!(style.weight, 400);
    assert_eq!(style.style, VectorFontStyle::Italic);
    let svg = graphic.to_svg_with_style(BBox::new(0., 0., 100., 100.), 1., 16.);
    assert!(svg.contains("font-weight=\"400\" font-style=\"italic\""));
}

#[test]
fn svg_text_outline_is_preserved() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
        <text x="20" y="30" fill="black" stroke="white" stroke-width="4" paint-order="stroke"
              dominant-baseline="hanging">A</text>
    </svg>"#;
    let graphic = VectorMilGraphic::from_svg(source, 1.0, 16.0).unwrap();
    let outline = graphic.labels[0].outline.unwrap();
    assert_eq!(outline.width_ratio, 0.25);
    assert_eq!(outline.color.r, 255);
    assert!(outline.behind_fill);
    assert_eq!(graphic.labels[0].baseline, VectorTextBaseline::Hanging);
    let svg = graphic.to_svg_with_style(BBox::new(0., 0., 100., 100.), 1., 16.);
    assert!(svg.contains("stroke-width=\"4\" paint-order=\"stroke\""));
    assert!(svg.contains("dominant-baseline=\"hanging\""));
}

#[test]
fn svg_uniform_transform_scales_strokes_and_text() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
        <g transform="translate(5 10) scale(2)">
          <path d="M 0 0 L 10 0" fill="none" stroke="black" stroke-width="2"/>
          <text x="10" y="20" font-size="12" stroke="white" stroke-width="2">A</text>
        </g>
    </svg>"#;
    let graphic = VectorMilGraphic::from_svg(source, 2.0, 12.0).unwrap();
    assert_eq!(graphic.paths[0].stroke_width_ratio, 2.0);
    assert_eq!(graphic.labels[0].size_ratio, 2.0);
    assert!((graphic.labels[0].outline.unwrap().width_ratio - 1.0 / 3.0).abs() < 1e-6);
    assert_eq!(graphic.labels[0].position, (25.0, 50.0));
}

#[test]
fn svg_preserves_interleaved_paint_order() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
        <path d="M 0 0 L 10 0" stroke="black"/>
        <g><text x="20" y="30">A</text><path d="M 0 5 L 10 5" stroke="black"/></g>
        <text x="40" y="50">B</text>
    </svg>"#;
    let mut graphic = VectorMilGraphic::from_svg(source, 1.0, 16.0).unwrap();
    assert_eq!(
        graphic.ordered_paints().collect::<Vec<_>>(),
        vec![
            VectorPaint::Path(0),
            VectorPaint::Label(0),
            VectorPaint::Path(1),
            VectorPaint::Label(1)
        ]
    );
    let svg = graphic.to_svg_with_style(BBox::new(0., 0., 100., 100.), 1., 16.);
    assert!(svg.find("<path").unwrap() < svg.find(">A</text>").unwrap());
    assert!(svg.find(">A</text>").unwrap() < svg.rfind("<path").unwrap());
    assert!(svg.rfind("<path").unwrap() < svg.find(">B</text>").unwrap());
    graphic
        .paint_order
        .extend([VectorPaint::Path(0), VectorPaint::Label(99)]);
    graphic.labels.pop();
    assert_eq!(
        graphic.ordered_paints().collect::<Vec<_>>(),
        vec![
            VectorPaint::Path(0),
            VectorPaint::Label(0),
            VectorPaint::Path(1)
        ]
    );
}

#[test]
fn svg_stroke_styles_are_preserved() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
        <path d="M 10 10 L 50 80 L 90 10" fill="none" stroke="black"
              stroke-width="4" stroke-linecap="square" stroke-linejoin="bevel" stroke-dasharray="4 2"/>
    </svg>"#;
    let graphic = VectorMilGraphic::from_svg(source, 2.0, 16.0).unwrap();
    assert_eq!(graphic.paths[0].line_cap, VectorLineCap::Square);
    assert_eq!(graphic.paths[0].line_join, VectorLineJoin::Bevel);
    let svg = graphic.to_svg_with_style(BBox::new(0., 0., 100., 100.), 2., 16.);
    assert!(svg.contains("stroke-linecap=\"square\" stroke-linejoin=\"bevel\""));
    assert!(svg.contains("stroke-dasharray=\"4,2\""));
}

#[test]
fn svg_curves_preserve_endpoints_and_turns() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200">
        <path d="M 0 0 C 0 100 100 100 100 0" fill="none" stroke="black"/>
        <path d="M 0 0 C 200 0 -100 0 100 0" fill="none" stroke="black"/>
        <path d="M 0 0 Q 50 0 100 0" fill="none" stroke="black"/>
    </svg>"#;
    let graphic = VectorMilGraphic::from_svg(source, 1.0, 16.0).unwrap();
    let curve = &graphic.paths[0].contours[0].points;
    assert_eq!(curve.first(), Some(&(0.0, 0.0)));
    assert_eq!(curve.last(), Some(&(100.0, 0.0)));
    assert!(
        curve
            .iter()
            .any(|&(x, y)| (x - 50.0).abs() < 0.01 && (y - 75.0).abs() < 0.01)
    );
    assert!(graphic.paths[1].contours[0].points.len() > 2);
    assert_eq!(graphic.paths[2].contours[0].points.len(), 2);
}

#[test]
fn open_template_contours_do_not_receive_polygon_fill() {
    let graphic = MilGraphic::new("TG:Control", vec![Cp::new(0.0, 0.0)]);
    let vector = graphic.as_vector().unwrap();
    assert!(!vector.paths.is_empty());
    for path in vector.paths {
        if path.contours.iter().all(|contour| !contour.closed) {
            assert!(path.fill.is_none());
        }
    }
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

#[test]
fn mission_tasks_can_be_found_and_used_as_task_destinations() {
    let tasks = GraphicSidc::mission_tasks();
    assert_eq!(tasks.len(), 59);
    for name in [
        "Breach",
        "Contain",
        "Seize",
        "TacticalBlock",
        "SupportByFire",
    ] {
        assert!(tasks.iter().any(|task| task.name() == name), "{name}");
    }

    let symbols = GraphicSidc::task_symbols();
    assert_eq!(symbols[0].name(), "Airfield");
    assert!(GraphicSidc::PointOfInterest.is_task_symbol());
    assert_eq!(&symbols[1..], tasks);
    for symbol in symbols {
        assert!(symbol.is_task_symbol());
        assert_eq!(GraphicSidc::from_code(symbol.sidc()), Some(*symbol));
        let graphic = MilGraphic::new(symbol.sidc(), symbol.sample_points());
        assert!(graphic.as_vector().is_some_and(|v| !v.paths.is_empty()));
    }
}

#[test]
fn search_finds_graphics_by_any_words_in_their_name() {
    let found = |query: &str| -> Vec<_> {
        GraphicSidc::all()
            .iter()
            .filter(|graphic| graphic.matches_search(query))
            .map(|graphic| graphic.name())
            .collect()
    };
    assert!(found("Fire support by").contains(&"SupportByFire"));
    assert!(found("TacticalBlock").contains(&"TacticalBlock"));
    assert!(found("block").contains(&"TacticalBlock"));
    assert!(found("no such graphic").is_empty());
    assert_eq!(found("").len(), GraphicSidc::all().len());

    let labels: std::collections::HashSet<_> = GraphicSidc::all()
        .iter()
        .map(|graphic| graphic.label())
        .collect();
    assert_eq!(labels.len(), GraphicSidc::all().len());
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
    assert!(vector.labels.iter().all(|label| label.text == "FLOT"));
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
fn catalog_partitions_without_duplicates() {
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
fn catalog_placement_rules_are_not_forced_to_two_or_three_points() {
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
    assert_eq!(bridge.placement().max_points, Some(3));

    let assembly = GraphicSidc::from_code("TG:AssemblyArea").expect("assembly area");
    assert_eq!(assembly.placement().kind, PlacementKind::Polygon);
    assert_eq!(assembly.placement().max_points, None);

    let base_defense = GraphicSidc::from_code("TG:BaseDefenseZone").expect("base defense");
    assert_eq!(base_defense.placement().kind, PlacementKind::CenterRadius);
    assert_eq!(base_defense.placement().max_points, Some(2));
}

#[test]
fn frontal_attack_keeps_route_bends_and_builds_the_arrow_head() {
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

fn assert_passes_through(actual: &[(f64, f64)], expected: &[Cp]) {
    assert_eq!(actual.len(), expected.len());
    for (actual, expected) in actual.iter().zip(expected) {
        assert!(
            (actual.0 - expected.x).hypot(actual.1 - expected.y) < 1e-6,
            "{actual:?} should be {expected:?}"
        );
    }
}

fn area_points() -> Vec<Cp> {
    vec![
        Cp::new(0.0, 0.0),
        Cp::new(32_000.0, 0.0),
        Cp::new(32_000.0, 20_000.0),
        Cp::new(0.0, 20_000.0),
    ]
}

fn at_reference_colors(sidc: &str, points: Vec<Cp>, label: Option<&str>) -> VectorMilGraphic {
    let options = MilGraphicOptions {
        stroke: String::new(),
        fill: String::new(),
        label: label.map(str::to_owned),
        ..Default::default()
    };
    MilGraphic::with_options(sidc, points, options)
        .as_vector()
        .unwrap_or_else(|| panic!("{sidc} did not draw"))
}

#[test]
fn polygon_outline_uses_input_vertices() {
    let vector = at_reference_colors("GFGPGAA-------X", area_points(), None);
    let outline = &vector.paths[0].contours[0];
    assert!(outline.closed);
    assert_passes_through(&outline.points, &area_points());
    assert!(vector.labels.iter().any(|label| label.text == "AA"));
}

#[test]
fn line_outline_keeps_input_bends() {
    let points = vec![
        Cp::new(0.0, 0.0),
        Cp::new(8_000.0, 14_000.0),
        Cp::new(32_000.0, 0.0),
    ];
    let vector = at_reference_colors("GFGPGLP-------X", points.clone(), None);
    let outline = &vector.paths[0].contours[0];
    assert!(!outline.closed);
    assert_passes_through(&outline.points, &points);
}

#[test]
fn phase_line_names_both_ends_outside_the_line() {
    let vector = at_reference_colors("GFGPGLP-------X", two_pts(), None);
    assert_eq!(vector.labels.len(), 2);
    assert!(vector.labels.iter().all(|label| label.text == "PL"));
    let [left, right] = [&vector.labels[0], &vector.labels[1]];
    assert_eq!(left.anchor, VectorTextAnchor::Start);
    assert_eq!(right.anchor, VectorTextAnchor::End);
    assert!((left.offset.0 + 28.448).abs() < 0.001);
    assert!((right.offset.0 - 28.448).abs() < 0.001);
}

#[test]
fn designation_is_shown_only_where_the_reference_shows_one() {
    let named = |sidc, points| {
        at_reference_colors(sidc, points, Some("ALPHA"))
            .labels
            .iter()
            .any(|label| label.text.contains("ALPHA"))
    };
    assert!(named("TG:AssemblyArea", area_points()));
    assert!(!named("TG:SafeLaneOrGap", two_pts()));
}

#[test]
fn control_ring_keeps_the_radius_set_by_its_edge_point() {
    let points = vec![Cp::new(0.0, 0.0), Cp::new(30_600.0, 0.0)];
    let vector = at_reference_colors("TG:Control", points, None);
    for contour in vector.paths.iter().flat_map(|path| &path.contours).take(1) {
        for &(x, y) in &contour.points {
            assert!((x.hypot(y) / 30_600.0 - 1.0).abs() < 0.01, "({x}, {y})");
        }
    }
    assert!(vector.labels.iter().any(|label| label.text == "C"));
}

#[test]
fn whole_catalog_draws_its_sample_in_one_piece() {
    let listed: Vec<_> = GraphicSidc::all()
        .iter()
        .copied()
        .filter(|graphic| graphic.entry_index().is_some())
        .collect();
    assert_eq!(listed.len(), 326);
    let mut hatched = 0;
    for graphic in listed {
        let name = graphic.name();
        assert_eq!(GraphicSidc::from_code(graphic.sidc()), Some(graphic));
        let rendered = MilGraphic::new(graphic.sidc(), graphic.sample_points());
        let vector = rendered.as_vector().unwrap_or_else(|| panic!("{name}"));
        assert!(!vector.paths.is_empty(), "{name} has no paths");
        assert!(
            VectorMilGraphic::from_svg(rendered.as_svg(), 4.0, 16.0).is_some(),
            "{name} has an invalid SVG"
        );
        let bounds = rendered.bbox();
        assert!(bounds.width() > 0.0 && bounds.height() > 0.0, "{name}");
        for &(x, y) in vector
            .paths
            .iter()
            .flat_map(|path| &path.contours)
            .flat_map(|contour| &contour.points)
        {
            assert!(
                x >= bounds.x1() && x <= bounds.x2() && y >= bounds.y1() && y <= bounds.y2(),
                "{name} draws ({x}, {y}) outside {bounds:?}"
            );
        }
        hatched += usize::from(vector.paths.iter().any(|path| path.hatch));
    }
    assert!(hatched > 0);
}

#[test]
fn rectangles_saved_by_their_corners_keep_those_corners() {
    let corners = vec![
        Cp::new(-9_000.0, -4_000.0),
        Cp::new(8_000.0, -6_000.0),
        Cp::new(9_500.0, 5_000.0),
        Cp::new(-7_000.0, 6_500.0),
    ];
    let mut checked = 0;
    for name in Name::ALL {
        if !is_rectangular(name) {
            continue;
        }
        let code = format!("TG:{}", name.as_str());
        let vector = at_reference_colors(&code, corners.clone(), None);
        let outline = vector
            .paths
            .iter()
            .filter(|path| path.stroke.is_some())
            .flat_map(|path| &path.contours)
            .find(|contour| contour.closed)
            .unwrap_or_else(|| panic!("{code} lost its outline"));
        assert_passes_through(&outline.points, &corners);
        checked += 1;
    }
    assert!(checked >= 19, "only {checked} rectangles");
}

#[test]
fn placements_the_reference_cannot_describe_still_draw() {
    for (code, count) in [
        ("TG:Ambush", 2),
        ("TG:Contain", 2),
        ("TG:Cover", 2),
        ("TG:Guard", 2),
        ("TG:Pursuit", 2),
        ("TG:Screen", 2),
        ("TG:FrontalAttack", 2),
        ("TG:FrontalAttack", 5),
        ("TG:Airfield", 4),
        ("TG:TargetAreaRectangular", 4),
        ("TG:AxisOfAttack", 3),
        ("TG:FightingPosition", 3),
    ] {
        let points = (0..count)
            .map(|i| {
                Cp::new(
                    f64::from(i) * 4_000.0,
                    f64::from(i * (count - 1 - i)) * 900.0,
                )
            })
            .collect();
        let vector = at_reference_colors(code, points, None);
        assert!(!vector.paths.is_empty(), "{code} with {count} points");
    }
}

#[test]
fn every_catalog_name_draws_with_its_smallest_placement() {
    for graphic in GraphicSidc::all() {
        let count = graphic.min_points().max(1);
        let points = (0..count)
            .map(|i| {
                let turn = i as f64 / count as f64 * std::f64::consts::TAU;
                Cp::new(turn.cos() * 5_000.0, turn.sin() * 3_000.0)
            })
            .collect();
        let vector = at_reference_colors(graphic.sidc(), points, None);
        assert!(
            !vector.paths.is_empty() || !vector.labels.is_empty(),
            "{} with {count} points",
            graphic.name()
        );
    }
}

#[test]
fn chosen_color_replaces_lines_but_not_contamination_marks() {
    let options = MilGraphicOptions {
        stroke: "#112233".into(),
        fill: "none".into(),
        ..Default::default()
    };
    let draw = |code: &str| {
        MilGraphic::with_options(code, area_points(), options.clone())
            .as_vector()
            .unwrap()
    };
    let area = draw("TG:AssemblyArea");
    let stroke = area.paths[0].stroke.unwrap();
    assert_eq!((stroke.r, stroke.g, stroke.b), (0x11, 0x22, 0x33));
    assert!(area.paths.iter().all(|path| path.fill.is_none()));
    let contaminated = draw("TG:ChemicalContaminatedArea");
    assert!(contaminated.paths.iter().any(|path| {
        path.hatch_style
            .is_some_and(|style| (style.color.r, style.color.g, style.color.b) == (255, 235, 0))
            || path
                .fill
                .is_some_and(|fill| (fill.r, fill.g, fill.b) == (255, 235, 0))
    }));
}

#[test]
fn zooming_changes_marks_but_not_the_drawn_line() {
    let points = vec![Cp::new(0.0, 0.0), Cp::new(60_000.0, 0.0)];
    let draw = |resolution| {
        MilGraphic::vector_at_resolution(
            "TG:ForwardLineOfOwnTroops",
            &points,
            &MilGraphicOptions::default(),
            resolution,
        )
        .unwrap()
    };
    let (far, near) = (draw(100.0), draw(25.0));
    let count = |graphic: &VectorMilGraphic| {
        graphic
            .paths
            .iter()
            .flat_map(|path| &path.contours)
            .map(|contour| contour.points.len())
            .sum::<usize>()
    };
    assert!(count(&near.0) > count(&far.0) * 3);
    assert!((near.1.width() - far.1.width()).abs() < 5_000.0);
}

fn code(version: &str, identity: char, status: char, entity: &str) -> String {
    format!("{version}0{identity}25{status}000{entity}0000")
}

#[test]
fn every_line_and_area_control_measure_code_finds_its_graphic() {
    let without_graphic = ["200100", "200400", "242300", "270500"];
    let mut found = 0;
    for row in control_measures() {
        if matches!(row.geometry.as_str(), "" | "Point")
            || row.label.contains("{Disused}")
            || without_graphic.contains(&&*row.code6)
        {
            continue;
        }
        for standard in [SymbolStandard::MilStd2525D, SymbolStandard::MilStd2525E] {
            let code = code(standard.version(), '3', '0', &row.code6);
            assert!(
                GraphicSidc::from_code(&code).is_some(),
                "{} {}",
                row.code6,
                row.label
            );
        }
        found += 1;
    }
    assert_eq!(found, 296);
}

#[test]
fn graphic_codes_round_trip_in_every_edition() {
    let standards = [
        SymbolStandard::MilStd2525D,
        SymbolStandard::MilStd2525DChange1,
        SymbolStandard::MilStd2525E,
        SymbolStandard::App6EVersion1,
        SymbolStandard::MilStd2525EChange1,
        SymbolStandard::App6EVersion2,
    ];
    let mut coded = 0;
    for &graphic in GraphicSidc::all() {
        let Some(entity) = graphic.entity() else {
            continue;
        };
        coded += 1;
        for standard in standards {
            let own = ControlMeasureCode {
                graphic,
                identity: Some(CodeIdentity::Hostile),
                planned: true,
                direction: None,
                echelon: None,
            };
            let written = own.write(standard).unwrap();
            assert_eq!(written, code(standard.version(), '6', '1', entity));
            assert_eq!(ControlMeasureCode::parse(&written), Some(own));
            assert_eq!(
                ControlMeasureCode::parse(&format!("{written}0000000000")),
                Some(own)
            );
        }
    }
    assert_eq!(coded, 317);
}

#[test]
fn numeric_codes_that_name_no_graphic_are_refused() {
    let valid = code("13", '3', '0', "140100");
    assert_eq!(
        GraphicSidc::from_code(&valid),
        GraphicSidc::from_code("TG:ForwardLineOfOwnTroops")
    );
    for bad in [
        valid.replacen("25", "10", 1),
        valid[..19].to_owned(),
        format!("{valid}0"),
        code("13", '3', '0', "999999"),
        code("13", '3', '0', "130100"),
        format!("{}é{}", &valid[..4], &valid[6..]),
        "é".repeat(10),
    ] {
        assert_eq!(ControlMeasureCode::parse(&bad), None, "{bad}");
    }
}

#[test]
fn route_direction_codes_draw_their_route() {
    for (entity, name, marks) in [
        ("330300", "MainSupplyRoute", 0),
        ("330301", "MainSupplyRoute", 2),
        ("330302", "MainSupplyRoute", 4),
        ("330303", "MainSupplyRoute", 4),
        ("330402", "AlternateSupplyRoute", 4),
        ("330501", "Route", 2),
        ("330502", "Route", 4),
    ] {
        let graphic = GraphicSidc::from_entity(entity).unwrap();
        assert_eq!(graphic.sidc(), format!("TG:{name}"));
        let text = code("13", '3', '0', entity);
        let parsed = ControlMeasureCode::parse(&text).unwrap();
        assert_eq!(
            parsed.write(SymbolStandard::MilStd2525E),
            Some(text.clone())
        );
        let drawn = MilGraphic::new(&text, two_pts()).as_vector().unwrap();
        assert_eq!(drawn.paths.len(), marks + 1, "{entity}");
    }
}

#[test]
fn numeric_code_carries_identity_and_status_into_the_drawing() {
    let entity = GraphicSidc::from_code("TG:PhaseLine")
        .and_then(GraphicSidc::entity)
        .unwrap();
    let draw = |identity, status| {
        MilGraphic::with_options(
            &code("13", identity, status, entity),
            two_pts(),
            MilGraphicOptions {
                stroke: String::new(),
                ..Default::default()
            },
        )
        .as_vector()
        .unwrap()
    };
    let color = |identity| {
        let stroke = draw(identity, '0').paths[0].stroke.unwrap();
        (stroke.r, stroke.g, stroke.b)
    };
    assert_eq!(color('3'), (0, 0, 255));
    assert_eq!(color('2'), (0, 0, 255));
    assert_eq!(color('4'), (0, 128, 0));
    assert_eq!(color('5'), (255, 255, 0));
    assert_eq!(color('6'), (255, 0, 0));
    let enemy = |identity| {
        draw(identity, '0')
            .labels
            .iter()
            .filter(|label| label.text.contains("ENY"))
            .count()
    };
    assert_eq!((enemy('6'), enemy('5'), enemy('3')), (2, 0, 0));

    let area = GraphicSidc::from_code("TG:AssemblyArea")
        .and_then(GraphicSidc::entity)
        .unwrap();
    let dashed = |status| {
        MilGraphic::with_options(
            &code("10", '3', status, area),
            area_points(),
            MilGraphicOptions::default(),
        )
        .as_vector()
        .unwrap()
        .paths
        .iter()
        .any(|path| path.dasharray.is_some())
    };
    assert!(dashed('1'));
    assert!(!dashed('0'));
}

#[test]
fn boundary_code_draws_its_echelon() {
    let entity = GraphicSidc::from_code("TG:Boundary")
        .and_then(GraphicSidc::entity)
        .unwrap();
    let marks = |digits: &str| {
        let text = format!("13032500{digits}{entity}0000");
        let parsed = ControlMeasureCode::parse(&text).unwrap();
        assert_eq!(
            parsed.write(SymbolStandard::MilStd2525E),
            Some(text.clone())
        );
        let points = [Cp::new(0.0, 0.0), Cp::new(60_000.0, 0.0)];
        MilGraphic::vector_at_resolution(&text, &points, &MilGraphicOptions::default(), 50.0)
            .unwrap()
            .0
            .paths
            .len()
    };
    let whole = marks("00");
    for (digits, strokes) in [("15", 1), ("16", 3), ("18", 3), ("21", 5), ("22", 7)] {
        assert_eq!(marks(digits), whole + strokes, "{digits}");
    }
}

#[test]
fn unstable_axis_corners_never_throw_the_arrow_across_the_map() {
    let points: Vec<Cp> = [
        (-8_570_722.0, 4_712_159.0),
        (-8_569_586.0, 4_708_082.0),
        (-8_571_267.0, 4_705_680.0),
        (-8_575_052.0, 4_704_980.0),
    ]
    .map(|(x, y): (f64, f64)| Cp::new(x, -y))
    .to_vec();
    for name in [
        "MainAxisOfAdvance",
        "MainAxisOfAdvanceFeint",
        "SupportingAxisOfAdvance",
        "AviationAxisOfAdvance",
        "AttackHelicopterAxisOfAdvance",
        "AdvanceToContact",
        "FrontalAttack",
    ] {
        for step in 0..40 {
            let resolution = 2.0 + f64::from(step) * 1.7;
            let Some((_, bounds)) = MilGraphic::vector_at_resolution(
                &format!("TG:{name}"),
                &points,
                &MilGraphicOptions::default(),
                resolution,
            ) else {
                continue;
            };
            let size = 5_500.0_f64.max(resolution * 100.0);
            assert!(bounds.width() < size * 9.0, "{name} at {resolution}");
            assert!(bounds.height() < size * 9.0, "{name} at {resolution}");
        }
    }
}

#[test]
fn untouched_bearing_is_not_written_on_the_symbol() {
    let texts = |end: Cp| -> Vec<String> {
        MilGraphic::new("TG:DefendedAreaEllipse", vec![Cp::new(0.0, 0.0), end])
            .as_vector()
            .unwrap()
            .labels
            .into_iter()
            .map(|label| label.text)
            .collect()
    };
    let stated = |labels: Vec<String>| labels.iter().any(|text| text.contains("AN ="));
    assert!(!stated(texts(Cp::new(30_000.0, 0.0))));
    assert!(stated(texts(Cp::new(30_000.0, -10_000.0))));
}

#[test]
fn hatching_rises_to_the_right_at_the_tile_spacing() {
    let square = vec![vec![(0.0, 0.0), (90.0, 0.0), (90.0, 90.0), (0.0, 90.0)]];
    let mut style = VectorHatch {
        color: VectorRgba::BLACK,
        size: 16.0,
        width: 2.0,
        cross: false,
    };
    let rising = |lines: &[crate::milgraphics::vector::HatchLine]| {
        lines
            .iter()
            .filter(|(from, to)| (to.0 - from.0).abs() > 1e-6)
            .partition::<Vec<_>, _>(|(from, to)| (to.0 - from.0) * (to.1 - from.1) < 0.0)
    };
    let (up, down) = rising(&style.segments(&square, 0.5));
    assert!(down.is_empty());
    let mut sums: Vec<f64> = up.iter().map(|(from, _)| from.0 + from.1).collect();
    sums.sort_by(f64::total_cmp);
    assert!(sums.len() > 10);
    assert!(
        sums.windows(2)
            .all(|pair| (pair[1] - pair[0] - 8.0).abs() < 1e-6)
    );
    style.cross = true;
    let (up, down) = rising(&style.segments(&square, 0.5));
    assert!(!up.is_empty() && !down.is_empty());
}

#[test]
fn stacked_label_lines_follow_the_baseline() {
    let mut graphic = MilGraphic::with_options(
        "TG:RefugeeHoldingArea",
        area_points(),
        MilGraphicOptions::default(),
    )
    .as_vector()
    .unwrap();
    let label = graphic
        .labels
        .iter_mut()
        .find(|label| label.text.contains('\n'))
        .unwrap();
    label.baseline = VectorTextBaseline::Central;
    let lines: Vec<_> = label.lines().collect();
    assert_eq!(lines[0].0, "REFUGEE");
    assert_eq!((lines[0].1, lines[1].1), (-0.575, 0.575));
    label.baseline = VectorTextBaseline::Alphabetic;
    let drops: Vec<_> = label.lines().map(|(_, drop)| drop).collect();
    assert_eq!(drops, [-1.15, 0.0]);
    label.baseline = VectorTextBaseline::Hanging;
    let drops: Vec<_> = label.lines().map(|(_, drop)| drop).collect();
    assert_eq!(drops, [0.0, 1.15]);
}

#[test]
fn topics_match_the_chapters_of_the_standard() {
    use crate::milgraphics::GraphicTopic;
    use crate::milsymbol::{control_measures, control_points};

    for row in control_measures() {
        let chapter = row.label.split(" / ").next().unwrap();
        let Some(topic) = GraphicTopic::from_entity(&row.code6) else {
            assert_eq!(chapter, "Deception", "{}", row.code6);
            continue;
        };
        let first_word = topic.label().split(' ').next().unwrap();
        let expected = if chapter.starts_with("Fire") {
            "Fires"
        } else {
            chapter.split(' ').next().unwrap()
        };
        assert_eq!(first_word, expected, "{} {chapter}", row.code6);
    }
    for topic in GraphicTopic::ALL {
        let graphics = GraphicSidc::all()
            .iter()
            .any(|graphic| graphic.topic() == topic);
        let points = control_points().iter().any(|point| point.topic() == topic);
        assert!(graphics || points, "{} is empty", topic.label());
    }
}

#[test]
fn graphics_without_a_code_still_get_a_topic_that_fits() {
    use crate::milgraphics::GraphicTopic;

    let topic = |name: &str| {
        GraphicSidc::all()
            .iter()
            .find(|graphic| graphic.name() == name)
            .unwrap()
            .topic()
    };
    assert_eq!(topic("UnmannedAircraftCorridor"), GraphicTopic::Airspace);
    assert_eq!(topic("CommonSensorBoundary"), GraphicTopic::Fires);
    assert_eq!(topic("Target"), GraphicTopic::Fires);
    assert_eq!(topic("Gap"), GraphicTopic::Protection);
    assert_eq!(topic("ObstacleGroup"), GraphicTopic::Protection);
    assert_eq!(topic("DelayLine"), GraphicTopic::Maneuver);
    assert_eq!(topic("MovementToContact"), GraphicTopic::MissionTasks);
}

#[test]
fn mission_tasks_cover_the_whole_chapter_of_the_standard() {
    use crate::milsymbol::control_measures;

    let tasks = GraphicSidc::mission_tasks();
    let standard: Vec<_> = control_measures()
        .iter()
        .filter(|row| row.code6.starts_with("34") && !row.geometry.is_empty())
        .collect();
    assert_eq!(standard.len(), 49);
    for row in standard {
        let graphic = GraphicSidc::from_code(&format!("1403250000{}00000000000000", row.code6))
            .unwrap_or_else(|| panic!("{} is missing", row.label));
        assert!(tasks.contains(&graphic), "{}", row.label);
    }
    assert_eq!(tasks.len(), 59);
}

#[test]
fn extraction_zone_is_listed_once_and_old_maps_still_open() {
    let listed: Vec<_> = GraphicSidc::all()
        .iter()
        .filter(|graphic| graphic.name() == "ExtractionZone")
        .collect();
    assert_eq!(listed.len(), 1);
    assert!(!listed.contains(&&GraphicSidc::ExtractionZone));

    let saved = GraphicSidc::from_code("GFGPGAX-------X").unwrap();
    assert_eq!(saved, GraphicSidc::ExtractionZone);
    let graphic = MilGraphic::new(saved.sidc(), area_points());
    assert!(graphic.as_vector().is_some_and(|v| !v.paths.is_empty()));
}

fn drawn_at(
    name: &str,
    points: &[Cp],
    drawing_resolution: Option<f64>,
    resolution: f64,
) -> VectorMilGraphic {
    let options = MilGraphicOptions {
        drawing_resolution,
        ..Default::default()
    };
    MilGraphic::vector_at_resolution(&format!("TG:{name}"), points, &options, resolution)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
        .0
}

fn outline(graphic: &VectorMilGraphic) -> Vec<(f64, f64)> {
    graphic
        .paths
        .iter()
        .flat_map(|path| &path.contours)
        .flat_map(|contour| contour.points.iter().copied())
        .collect()
}

#[test]
fn arrows_keep_their_size_on_the_ground_when_zooming() {
    let line = [Cp::new(0.0, 0.0), Cp::new(9_000.0, -2_000.0)];
    for name in [
        "DirectionOfMainAttack",
        "DirectionOfSupportingAttack",
        "DirectionOfMainAttackFeint",
        "FollowAndAssume",
        "Bridge",
    ] {
        for drawing_resolution in [Some(20.0), None] {
            let shown = outline(&drawn_at(name, &line, drawing_resolution, 20.0));
            for resolution in [0.5, 5.0, 19.0, 80.0, 600.0] {
                let zoomed = outline(&drawn_at(name, &line, drawing_resolution, resolution));
                assert_eq!(shown.len(), zoomed.len(), "{name} at {resolution}");
                assert!(
                    shown
                        .iter()
                        .zip(&zoomed)
                        .all(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1) < 1e-6),
                    "{name} changed size at {resolution}"
                );
            }
        }
    }
}

#[test]
fn arrows_drawn_further_out_have_larger_heads() {
    let line = [Cp::new(0.0, 0.0), Cp::new(9_000.0, 0.0)];
    let height = |drawn| {
        outline(&drawn_at("DirectionOfMainAttack", &line, Some(drawn), 20.0))
            .iter()
            .map(|point| point.1.abs())
            .fold(0.0, f64::max)
    };
    let ratio = height(40.0) / height(20.0);
    assert!((ratio - 2.0).abs() < 0.05, "{ratio}");
}

#[test]
fn absurd_drawing_resolutions_stay_harmless() {
    let line = [Cp::new(0.0, 0.0), Cp::new(9_000.0, -2_000.0)];
    for graphic in GraphicSidc::all() {
        for drawing_resolution in [1e-300, 1e-6, 1e12, 1e300, f64::NAN, f64::INFINITY, -4.0] {
            let options = MilGraphicOptions {
                drawing_resolution: Some(drawing_resolution),
                ..Default::default()
            };
            let Some((drawn, _)) =
                MilGraphic::vector_at_resolution(graphic.sidc(), &line, &options, 20.0)
            else {
                continue;
            };
            let points = outline(&drawn);
            assert!(
                points.len() < 200_000,
                "{} {}",
                graphic.name(),
                points.len()
            );
            assert!(
                points.iter().all(|(x, y)| x.is_finite() && y.is_finite()),
                "{}",
                graphic.name()
            );
        }
    }
}

#[test]
fn every_arrowhead_keeps_its_size_on_the_ground_when_zooming() {
    let line = [
        Cp::new(0.0, 0.0),
        Cp::new(9_000.0, -2_000.0),
        Cp::new(5_000.0, -6_000.0),
    ];
    let short = |graphic: &VectorMilGraphic| -> Vec<Vec<(f64, f64)>> {
        graphic
            .paths
            .iter()
            .filter(|path| !path.hatch)
            .flat_map(|path| &path.contours)
            .filter(|contour| contour.points.len() <= 4)
            .map(|contour| contour.points.clone())
            .collect()
    };
    for (name, points, heads) in [
        ("ObstacleBypassEasy", 3, 2),
        ("ObstacleBypassDifficult", 3, 2),
        ("ObstacleBypassImpossible", 3, 2),
        ("FerryCrossing", 2, 2),
        ("SearchArea", 3, 2),
        ("Turn", 2, 1),
        ("TacticalTurn", 2, 1),
        ("Fix", 2, 1),
        ("TacticalFix", 2, 1),
        ("RaftSite", 2, 4),
        ("Demonstration", 3, 2),
    ] {
        let drawn = short(&drawn_at(name, &line[..points], Some(20.0), 20.0));
        for resolution in [2.0, 10.0, 19.0, 40.0, 100.0] {
            let zoomed = short(&drawn_at(name, &line[..points], Some(20.0), resolution));
            let kept = drawn.iter().filter(|part| zoomed.contains(part)).count();
            assert!(kept >= heads, "{name} at {resolution}: {kept} kept");
        }
        let further = short(&drawn_at(name, &line[..points], Some(40.0), 20.0));
        assert_ne!(drawn, further, "{name}");
    }
}
