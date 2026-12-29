use super::{Affiliation, Dimension, Echelon, MilSymbol, MilSymbolOptions, TextFields};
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
    let s = MilSymbol::new("140310000000000000000000000000");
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
fn information_operations_icon_is_rendered() {
    let symbol = MilSymbol::new("140610000011040000000000000000");

    assert!(symbol.as_svg().contains(">IO</text>"));
    assert!(symbol.as_svg().contains("font-family=\"Noto Sans\""));
}

#[test]
fn legacy_armored_variant_renders_its_catalog_main_icon() {
    let armored = MilSymbol::new("SFGPUCIZ--*****");
    let infantry = MilSymbol::new("SFGPUCI---*****");

    assert!(armored.metadata().number_sidc);
    assert_eq!(armored.metadata().symbol_set, "10");
    assert_eq!(&armored.metadata().function_id[..6], "121102");
    assert_ne!(armored.as_svg(), infantry.as_svg());
}

#[test]
fn legacy_wildcard_status_resolves_a_catalog_main_icon() {
    let symbol = MilSymbol::new("SNG*UCI---******");

    assert!(symbol.metadata().number_sidc);
    assert_eq!(symbol.metadata().symbol_set, "10");
    assert_eq!(&symbol.metadata().function_id[..6], "121100");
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

#[test]
fn numeric_sidc_retains_modifiers_and_extension_digits() {
    let sidc = "140301000012030009041234567890";
    let symbol = MilSymbol::new(sidc);
    assert_eq!(symbol.sidc(), sidc);
    assert_eq!(symbol.metadata().sidc, sidc);
    assert_eq!(symbol.metadata().function_id, "120300");
    assert_eq!(symbol.metadata().modifier_1(), Some("09"));
    assert_eq!(symbol.metadata().modifier_2(), Some("04"));
}

#[test]
fn unknown_modifiers_leave_the_base_icon_visible() {
    let base = MilSymbol::new("140301000012030000000000000000");
    let modified = MilSymbol::new("140301000012030099990000000000");
    assert_eq!(base.as_svg(), modified.as_svg());
    assert_eq!(modified.metadata().modifier_1(), Some("99"));
    assert_eq!(modified.metadata().modifier_2(), Some("99"));
}

#[test]
fn malformed_unicode_does_not_panic_in_symbol_parser() {
    for sidc in ["14é", "1403010000ééé", "SFGPééé", ""] {
        let symbol = MilSymbol::new(sidc);
        assert!(symbol.width() > 0.0);
    }
}

#[test]
fn complete_numeric_sidc_checks_bytes_and_length() {
    use super::is_complete_numeric_sidc;

    assert!(is_complete_numeric_sidc("140301000012030009041234567890"));
    for sidc in [
        "",
        "140301",
        "14030100001203000904123456789é",
        "14030100001203000904123456789X",
    ] {
        assert!(!is_complete_numeric_sidc(sidc));
    }
}

fn control_point(version: &str, identity: char, entity: &str) -> MilSymbol {
    MilSymbol::new(&format!("{version}0{identity}250000{entity}0000"))
}

#[test]
fn every_control_point_draws_its_own_symbol_in_both_editions() {
    let points: Vec<_> = crate::milsymbol::control_measures()
        .iter()
        .filter(|row| row.geometry == "Point")
        .collect();
    assert_eq!(points.len(), 254);
    for row in points {
        let symbol = control_point("13", '3', &row.code6);
        let drawn = symbol.as_svg();
        assert!(symbol.metadata().main_icon().is_some(), "{}", row.code6);
        assert_eq!(control_point("10", '3', &row.code6).as_svg(), drawn);
        assert!(symbol.width() > 0.0 && symbol.height() > 0.0);
        let options = Default::default();
        let tree = resvg::usvg::Tree::from_str(drawn, &options).unwrap();
        assert!(tree.root().has_children(), "{} is blank", row.code6);
        let (x, y) = symbol.anchor();
        assert!(x.is_finite() && y.is_finite());
    }
}

#[test]
fn control_points_are_black_and_red_when_hostile() {
    let friendly = control_point("13", '3', "130100");
    let hostile = control_point("13", '6', "130100");
    assert!(friendly.as_svg().contains("stroke=\"black\""));
    assert!(!hostile.as_svg().contains("stroke=\"black\""));
    assert!(hostile.as_svg().contains("rgb(255,0,0)"));
}

#[test]
fn control_point_text_uses_the_slots_of_its_symbol() {
    let draw = |designation: Option<&str>| {
        let options = MilSymbolOptions {
            text_fields: TextFields {
                unique_designation: designation.map(str::to_owned),
                dtg: designation.map(|_| "290800Z".to_owned()),
                ..Default::default()
            },
            ..Default::default()
        };
        MilSymbol::with_options("13032500001301000000", options)
    };
    let named = draw(Some("ALPHA"));
    assert!(named.as_svg().contains(">ALPHA</text>"));
    assert!(!draw(None).as_svg().contains("<text"));
}

#[test]
fn control_points_can_be_chosen_in_the_symbol_builder() {
    let set = crate::milsymbol::symbol_set("25").unwrap();
    assert!(set.main_icon_selectable);
    let first = crate::milsymbol::first_selectable_main_icon("25").unwrap();
    let selectable = crate::milsymbol::main_icons()
        .iter()
        .filter(|row| row.symbol_set == "25" && crate::milsymbol::main_icon_is_selectable(row))
        .count();
    assert_eq!(selectable, 253);
    assert!(
        control_point("14", '3', &first.code6)
            .metadata()
            .main_icon()
            .is_some()
    );
}

#[test]
fn identity_coloured_control_points_follow_the_code() {
    for (digit, color) in [
        ("1", "rgb(255,255,128)"),
        ("3", "rgb(128,224,255)"),
        ("4", "rgb(170,255,170)"),
        ("6", "rgb(255,0,0)"),
    ] {
        let symbol = MilSymbol::new(&format!("130{digit}2500002101000000"));
        let svg = symbol.as_svg();
        assert!(svg.contains(&format!("stroke=\"{color}\"")), "{digit}");
        assert!(!svg.contains("identity"), "{digit}");
    }
}
