use crate::milgraphics::{
    BBox, Cp, GraphicKind, GraphicSidc, MilGraphic, MilGraphicOptions, PlacementKind,
    PlacementSpec, VectorFillRule, VectorFontStyle, VectorLineCap, VectorLineJoin,
    VectorMilGraphic, VectorPaint, VectorTextAnchor, VectorTextBaseline, upstream,
};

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
fn polygon_outline_uses_input_vertices() {
    let points = vec![
        Cp::new(0.0, 0.0),
        Cp::new(32_000.0, 0.0),
        Cp::new(32_000.0, 20_000.0),
        Cp::new(0.0, 20_000.0),
    ];
    let graphic = MilGraphic::new("GFGPGAA-------X", points.clone());
    let vector = graphic.as_vector().unwrap();
    let outline = &vector.paths[0].contours[0];
    assert!(outline.closed);
    assert_eq!(outline.points.len(), points.len());
    for (actual, expected) in outline.points.iter().zip(points) {
        assert_eq!(*actual, (expected.x, expected.y));
    }
    let label = &vector.labels[0];
    assert!(label.position.0.is_finite() && label.position.1.is_finite());
}

#[test]
fn line_outline_keeps_input_bends() {
    let points = vec![
        Cp::new(0.0, 0.0),
        Cp::new(8_000.0, 14_000.0),
        Cp::new(32_000.0, 0.0),
    ];
    let graphic = MilGraphic::new("GFGPGLP-------X", points.clone());
    let vector = graphic.as_vector().unwrap();
    let outline = &vector.paths[0].contours[0];
    assert!(!outline.closed);
    assert_eq!(outline.points.len(), points.len());
    for (actual, expected) in outline.points.iter().zip(points) {
        assert_eq!(*actual, (expected.x, expected.y));
    }
}

#[test]
fn endpoint_label_styles_preserve_reference_alignment() {
    let graphic = MilGraphic::new("GFGPGLP-------X", two_pts());
    let labels = graphic.as_vector().unwrap().labels;
    assert_eq!(labels[0].anchor, VectorTextAnchor::Start);
    assert_eq!(labels[1].anchor, VectorTextAnchor::End);
    assert!((labels[0].offset.0 + 28.448).abs() < 0.001);
    assert!((labels[1].offset.0 - 28.448).abs() < 0.001);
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
fn control_matches_local_tactical_graphics_reference() {
    // Pinned reference sample, normalized to the local projected origin.
    let graphic = MilGraphic::new("TG:Control", vec![Cp::new(0., 0.), Cp::new(30_600., 0.)]);
    let vector = graphic.as_vector().unwrap();
    let first = vector.paths[0].contours[0].points[0];
    assert!((first.0 - 29619.98774915393).abs() < 0.001);
    assert!((first.1 - 7877.180195852974).abs() < 0.001);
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
fn complete_upstream_catalog_is_available_and_constructible() {
    let upstream = GraphicSidc::all()
        .iter()
        .copied()
        .filter(|graphic| graphic.upstream_index().is_some_and(|index| index < 199))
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

    assert!(path_count > 0);
    assert!(label_count > 0);
    assert!(hatched_graphic_count > 0);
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
fn added_reference_scenes_construct_at_their_sample_geometry() {
    let added: Vec<_> = GraphicSidc::all()
        .iter()
        .copied()
        .filter(|graphic| graphic.upstream_index().is_some_and(|index| index >= 199))
        .collect();
    assert_eq!(added.len(), 127);
    for graphic in added {
        let index = graphic.upstream_index().unwrap();
        let points = upstream::template_control_points(index);
        let rendered = MilGraphic::new(graphic.sidc(), points);
        let vector = rendered
            .as_vector()
            .unwrap_or_else(|| panic!("{} failed", graphic.name()));
        assert!(!vector.paths.is_empty(), "{} has no paths", graphic.name());
        assert_eq!(
            vector.labels.len(),
            upstream::template_label_count(index),
            "{}",
            graphic.name()
        );
        assert!(
            vector
                .paths
                .iter()
                .flat_map(|path| &path.contours)
                .flat_map(|contour| &contour.points)
                .all(|p| p.0.is_finite() && p.1.is_finite()),
            "{} contains nonfinite geometry",
            graphic.name()
        );
        assert_eq!(GraphicSidc::from_code(graphic.sidc()), Some(graphic));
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
    assert_eq!(fields_of_fire.placement().max_points, None);

    let bridge = GraphicSidc::from_code("TG:Bridge").expect("bridge");
    assert_eq!(bridge.placement().max_points, None);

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
