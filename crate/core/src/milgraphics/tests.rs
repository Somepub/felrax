use super::*;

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
    assert!(bb.x1.is_finite() && bb.y1.is_finite());
    assert!(bb.x2.is_finite() && bb.y2.is_finite());
    assert!(bb.width() > 0.0);
}

#[test]
fn with_label() {
    let mut opts = MilGraphicOptions::default();
    opts.label = Some("ALPHA".into());
    let g = MilGraphic::with_options("GFGPGLP-------X", two_pts(), opts);
    assert!(g.as_svg().contains("ALPHA"));
}
