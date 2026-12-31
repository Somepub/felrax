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

fn find_points(query: &str) -> Vec<&'static str> {
    crate::milsymbol::control_points()
        .iter()
        .filter(|point| point.matches_search(query))
        .map(|point| point.code6())
        .collect()
}

#[test]
fn every_point_symbol_of_the_standard_is_listed_once() {
    use crate::milgraphics::GraphicSidc;
    use std::collections::HashSet;

    let listed: HashSet<_> = crate::milsymbol::control_points()
        .iter()
        .map(|point| point.code6())
        .collect();
    assert_eq!(listed.len(), crate::milsymbol::control_points().len());
    assert_eq!(listed.len(), 250);
    let elsewhere: Vec<_> = crate::milsymbol::control_measures()
        .iter()
        .filter(|row| row.geometry == "Point" && !listed.contains(row.code6.as_str()))
        .map(|row| row.code6.as_str())
        .collect();
    assert_eq!(elsewhere, ["131900", "212900", "340900", "341600"]);
    for code6 in ["131900", "340900", "341600"] {
        let sidc = format!("1403250000{code6}00000000000000");
        let graphic = GraphicSidc::from_code(&sidc).unwrap();
        assert!(GraphicSidc::all().contains(&graphic));
    }
}

#[test]
fn point_symbols_are_found_by_name_code_and_drawn_text() {
    assert_eq!(find_points("FTP NRM"), ["131003"]);
    assert_eq!(find_points("fly to point normal"), ["131003"]);
    assert_eq!(find_points("131003"), ["131003"]);
    assert_eq!(find_points("ftp"), ["131001", "131002", "131003"]);
    assert_eq!(find_points("240601"), ["240601"]);
    assert_eq!(find_points("single target"), ["240601"]);
    assert!(find_points("TGT 04").contains(&"240601"));
    assert_eq!(find_points("TGT 04"), find_points("tgt"));
    assert_eq!(find_points("MEDEVAC"), ["321100"]);
    assert!(find_points("no such symbol").is_empty());
}

#[test]
fn point_symbols_have_distinct_names() {
    use std::collections::HashSet;

    let points = crate::milsymbol::control_points();
    let paths: HashSet<_> = points.iter().map(|point| point.path()).collect();
    assert!(points.len() - paths.len() <= 1);
    let label = |code6: &str| {
        points
            .iter()
            .find(|point| point.code6() == code6)
            .unwrap()
            .label()
    };
    assert_eq!(label("131003"), "Fly-To-Point: Normal");
    assert_eq!(label("240601"), "Point Targets: Point or Single Target");
    assert_eq!(
        label("281803"),
        "Troop (General Decontamination Point/Site)"
    );
}

#[test]
fn listed_point_symbols_survive_the_code_round_trip() {
    use crate::milsymbol::ControlPoint;

    for point in crate::milsymbol::control_points() {
        assert_eq!(ControlPoint::from_sidc(&point.sidc()), Some(point));
        assert!(
            MilSymbol::new(&point.sidc())
                .metadata()
                .main_icon()
                .is_some()
        );
    }
    for sidc in [
        "",
        "14032500é0131003",
        "SFGPUCI---*****",
        "140310000012110000",
    ] {
        assert_eq!(ControlPoint::from_sidc(sidc), None);
    }
}

#[test]
fn target_number_is_drawn_on_the_targets_that_have_one() {
    let draw = |code6: &str| {
        let options = MilSymbolOptions {
            text_fields: TextFields {
                target_number: Some("TGT 04".to_owned()),
                ..Default::default()
            },
            ..Default::default()
        };
        MilSymbol::with_options(&format!("1403250000{code6}0000"), options)
    };
    for code6 in ["240601", "240602"] {
        let symbol = draw(code6);
        assert!(symbol.as_svg().contains(">TGT 04</text>"), "{code6}");
        assert!(symbol.width() > control_point("14", '3', code6).width());
    }
    assert!(!draw("131003").as_svg().contains("TGT 04"));
}

#[test]
fn text_inputs_follow_what_the_point_symbol_can_draw() {
    use crate::milsymbol::{amplifiers, text_field_is_shown, text_inputs};

    let shown = |set: &str, code6: &str| {
        text_inputs()
            .iter()
            .filter(|row| text_field_is_shown(set, code6, &row.field))
            .map(|row| row.key.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        shown("25", "240601"),
        ["additional_information", "altitude_depth", "target_number"]
    );
    assert_eq!(shown("25", "240602"), ["target_number"]);
    assert!(shown("25", "131003").contains(&"unique_designation"));
    assert!(!shown("25", "131003").contains(&"target_number"));
    assert!(shown("10", "121100").contains(&"unique_designation"));
    assert!(!shown("10", "121100").contains(&"target_number"));
    assert!(amplifiers().iter().any(|row| row.field == "AP"));
}

#[test]
fn target_number_is_saved_and_older_saved_text_still_loads() {
    use crate::milsymbol::{MilSymbolTextState, symbol_name};

    let mut text = MilSymbolTextState::default();
    *text.value_mut("target_number").unwrap() = "TGT 04".to_owned();
    let fields = text.to_map();
    assert_eq!(MilSymbolTextState::from_map(&fields), text);
    let target = "130325000024060100000000000000";
    assert_eq!(symbol_name(target, &fields), Some("TGT 04"));

    let mut both = fields.clone();
    both.insert("unique_designation".to_owned(), "ALPHA".to_owned());
    assert_eq!(symbol_name(target, &both), Some("TGT 04"));
    let action_point = "130325000013010000000000000000";
    assert_eq!(symbol_name(action_point, &both), Some("ALPHA"));
    assert_eq!(symbol_name("SFGPUCI--------", &both), Some("ALPHA"));

    let mut saved = serde_json::to_value(&text).unwrap();
    saved.as_object_mut().unwrap().remove("target_number");
    let loaded: MilSymbolTextState = serde_json::from_value(saved).unwrap();
    assert_eq!(loaded, MilSymbolTextState::default());
}

#[test]
fn point_symbols_can_be_drawn_light_for_dark_panels() {
    let draw = |sidc: &str| {
        let options = MilSymbolOptions {
            outside_frame_color: Some("white"),
            ..Default::default()
        };
        MilSymbol::with_options(sidc, options).into_svg()
    };
    let friendly = draw("14032500001310030000");
    assert!(friendly.contains("stroke=\"white\""));
    assert!(!friendly.contains("\"black\""));
    assert!(draw("14062500001310030000").contains("rgb(255,0,0)"));
}
