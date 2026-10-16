use super::*;

#[test]
fn friendly_ground() {
    let s = MilSymbol::new("SFGP------*****");
    assert_eq!(s.metadata().affiliation, Affiliation::Friend);
    assert_eq!(s.metadata().dimension, Dimension::Ground);
    assert!(s.as_svg().contains("M25,50 l150,0 0,100 -150,0 z"));
}

#[test]
fn hostile_air() {
    let s = MilSymbol::new("SHAP------*****");
    assert_eq!(s.metadata().affiliation, Affiliation::Hostile);
    assert_eq!(s.metadata().dimension, Dimension::Air);
    assert!(s.as_svg().contains("M 45,150 L45,70 100,20 155,70 155,150"));
}

#[test]
fn neutral_sea() {
    let s = MilSymbol::new("SNSP------*****");
    assert_eq!(s.metadata().affiliation, Affiliation::Neutral);
    assert_eq!(s.metadata().dimension, Dimension::Sea);
}

#[test]
fn unknown_subsurface() {
    let s = MilSymbol::new("SUUP------*****");
    assert_eq!(s.metadata().affiliation, Affiliation::Unknown);
    assert_eq!(s.metadata().dimension, Dimension::Subsurface);
}

#[test]
fn number_sidc_friend() {
    let s = MilSymbol::new("10031000000000000000");
    assert_eq!(s.metadata().affiliation, Affiliation::Friend);
    assert!(s.metadata().number_sidc);
}

#[test]
fn echelon_brigade() {
    let s = MilSymbol::new("SFGP-------H***");
    assert_eq!(s.metadata().echelon, Some(Echelon::Brigade));
    assert!(s.as_svg().contains("l25,-25"));
}

#[test]
fn size_positive() {
    let s = MilSymbol::new("SFGP------*****");
    assert!(s.width() > 0.0);
    assert!(s.height() > 0.0);
}

#[test]
fn svg_valid_wrapper() {
    let s = MilSymbol::new("SFGP------*****");
    assert!(s.as_svg().starts_with("<svg "));
    assert!(s.as_svg().ends_with("</svg>"));
}

#[test]
fn hostile_ground_diamond() {
    let s = MilSymbol::new("SHGP------*****");
    assert!(
        s.as_svg()
            .contains("M 100,28 L172,100 100,172 28,100 100,28 Z")
    );
}

#[test]
fn sea_friend_circle() {
    let s = MilSymbol::new("SFSP------*****");
    assert!(s.as_svg().contains("circle"));
}

#[test]
fn information_operations_icon_is_rendered_for_both_standards() {
    for standard in [DStandard::App6D, DStandard::MilStd2525D] {
        let options = MilSymbolOptions {
            standard,
            ..Default::default()
        };
        let symbol = MilSymbol::with_options("10061000001104000000", options);

        assert!(symbol.as_svg().contains(">IO</text>"));
        assert!(symbol.as_svg().contains("font-family=\"Noto Sans\""));
    }
}

#[test]
fn custom_milsymbol_text_has_a_contrast_outline_by_default() {
    let options = MilSymbolOptions {
        text_fields: TextFields {
            quantity: Some("2".to_owned()),
            ..Default::default()
        },
        ..Default::default()
    };
    let symbol = MilSymbol::with_options("SFGP------*****", options);

    assert!(symbol.as_svg().contains("stroke=\"white\""));
    assert!(symbol.as_svg().contains("stroke-width=\"6\""));
    assert!(symbol.as_svg().contains("paint-order=\"stroke fill\""));
}
