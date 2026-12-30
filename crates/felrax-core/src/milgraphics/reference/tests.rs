use crate::milgraphics::reference::engine::{render, render_built};
use crate::milgraphics::reference::name::{BaseKind, Name};
use crate::milgraphics::reference::types::{
    Color, Context, Echelon, Fill, Geom, Line, P, Paint, Props, RouteDirection, Stroke,
};
use flate2::read::GzDecoder;
use serde_json::Value;
use std::collections::BTreeMap;
use std::f64::consts::TAU;

const CASES: &[u8] = include_bytes!("../../../assets/milgraphics/reference_cases.json.gz");
const ZOOM_CASES: &[u8] = include_bytes!("../../../assets/milgraphics/zoom_cases.json.gz");
const POSITION_TOLERANCE_PX: f64 = 0.005;
const VALUE_TOLERANCE: f64 = 1e-4;

fn point(value: &Value) -> P {
    [value[0].as_f64().unwrap(), value[1].as_f64().unwrap()]
}

fn line(value: &Value) -> Line {
    value.as_array().unwrap().iter().map(point).collect()
}

fn lines(value: &Value) -> Vec<Line> {
    value.as_array().unwrap().iter().map(line).collect()
}

fn geometry(value: &Value) -> Geom {
    let coordinates = &value["coordinates"];
    match value["type"].as_str().unwrap() {
        "Point" => Geom::Point(point(coordinates)),
        "MultiPoint" => Geom::MultiPoint(line(coordinates)),
        "LineString" => Geom::LineString(line(coordinates)),
        "MultiLineString" => Geom::MultiLineString(lines(coordinates)),
        "Polygon" => Geom::Polygon(lines(coordinates)),
        "MultiPolygon" => {
            Geom::MultiPolygon(coordinates.as_array().unwrap().iter().map(lines).collect())
        }
        other => panic!("unexpected geometry {other}"),
    }
}

fn shape(geometry: &Geom) -> (u8, Vec<Line>) {
    match geometry {
        Geom::Point(point) => (0, vec![vec![*point]]),
        Geom::MultiPoint(points) => (1, vec![points.clone()]),
        Geom::LineString(points) => (2, vec![points.clone()]),
        Geom::MultiLineString(parts) => (3, parts.clone()),
        Geom::Polygon(rings) => (4, rings.clone()),
        Geom::MultiPolygon(polygons) => (5, polygons.concat()),
        Geom::Collection(members) => (
            6,
            members.iter().flat_map(|member| shape(member).1).collect(),
        ),
    }
}

fn near(expected: f64, actual: f64) -> Result<(), String> {
    if (expected - actual).abs() <= VALUE_TOLERANCE {
        Ok(())
    } else {
        Err(format!("{expected} became {actual}"))
    }
}

fn same<T: PartialEq + std::fmt::Debug>(what: &str, expected: T, actual: T) -> Result<(), String> {
    if expected == actual {
        Ok(())
    } else {
        Err(format!("{what} {expected:?} became {actual:?}"))
    }
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

fn lower(value: Option<impl std::fmt::Debug>, default: &str) -> String {
    value.map_or_else(
        || default.to_owned(),
        |value| format!("{value:?}").to_lowercase(),
    )
}

fn word<'a>(value: &'a Value, default: &'a str) -> &'a str {
    value.as_str().unwrap_or(default)
}

fn check_color(expected: &Value, actual: Color) -> Result<(), String> {
    let text = expected
        .as_str()
        .unwrap_or_default()
        .replace(' ', "")
        .to_lowercase();
    let channels: Vec<f64> = match (text.as_str(), text.strip_prefix('#')) {
        ("white", _) => vec![255.0, 255.0, 255.0],
        ("black", _) => vec![0.0; 3],
        (_, Some(hex)) => {
            let wide = if hex.len() == 3 {
                hex.chars().flat_map(|digit| [digit, digit]).collect()
            } else {
                hex.to_owned()
            };
            (0..3)
                .map(|i| f64::from(u8::from_str_radix(&wide[i * 2..i * 2 + 2], 16).unwrap()))
                .collect()
        }
        _ => text
            .trim_start_matches("rgba(")
            .trim_start_matches("rgb(")
            .trim_end_matches(')')
            .split(',')
            .map(|part| part.parse().unwrap())
            .collect(),
    };
    let own = [
        f64::from(actual.r),
        f64::from(actual.g),
        f64::from(actual.b),
        actual.a,
    ];
    for (i, own) in own.into_iter().enumerate() {
        near(channels.get(i).copied().unwrap_or(1.0), own)
            .map_err(|_| format!("color {expected} became {actual:?}"))?;
    }
    Ok(())
}

fn check_stroke(expected: &Value, actual: Option<&Stroke>) -> Result<(), String> {
    same("stroke presence", expected.is_object(), actual.is_some())?;
    let Some(stroke) = actual else {
        return Ok(());
    };
    check_color(&expected["color"], stroke.color)?;
    near(number(&expected["widthPx"]), stroke.width_px)?;
    let dash: Vec<f64> = expected["dashPx"]
        .as_array()
        .map(|dash| dash.iter().map(number).collect())
        .unwrap_or_default();
    let own = stroke.dash_px.clone().unwrap_or_default();
    same("dash length", dash.len(), own.len())?;
    for (expected, own) in dash.iter().zip(&own) {
        near(*expected, *own)?;
    }
    same(
        "cap",
        word(&expected["cap"], ""),
        lower(stroke.cap, "").as_str(),
    )?;
    same(
        "join",
        word(&expected["join"], ""),
        lower(stroke.join, "").as_str(),
    )
}

fn check_fill(expected: &Value, actual: Option<&Fill>) -> Result<(), String> {
    same("fill presence", expected.is_object(), actual.is_some())?;
    let Some(fill) = actual else {
        return Ok(());
    };
    check_color(&expected["color"], fill.color)?;
    let pattern = &expected["pattern"];
    same(
        "pattern presence",
        pattern.is_object(),
        fill.pattern.is_some(),
    )?;
    let Some(own) = fill.pattern else {
        return Ok(());
    };
    check_color(&pattern["color"], own.color)?;
    near(number(&pattern["sizePx"]), own.size_px)?;
    near(number(&pattern["lineWidthPx"]), own.line_width_px)?;
    same(
        "crossed pattern",
        pattern["kind"].as_str() != Some("diagonal"),
        own.cross,
    )
}

fn distance_to_line(point: P, line: &Line) -> f64 {
    line.windows(2)
        .map(|pair| {
            let (dx, dy) = (pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
            let squared = dx * dx + dy * dy;
            let along = if squared > 0.0 {
                (((point[0] - pair[0][0]) * dx + (point[1] - pair[0][1]) * dy) / squared)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            (point[0] - pair[0][0] - dx * along).hypot(point[1] - pair[0][1] - dy * along)
        })
        .fold(f64::INFINITY, f64::min)
}

fn check_geometry(
    name: Name,
    expected: &Geom,
    actual: &Geom,
    resolution: f64,
) -> Result<(), String> {
    let ((kind, expected), (own_kind, own)) = (shape(expected), shape(actual));
    same("geometry type", kind, own_kind)?;
    same("part count", expected.len(), own.len())?;
    let tolerance = POSITION_TOLERANCE_PX * resolution;
    for (expected, own) in expected.iter().zip(&own) {
        if name == Name::Turn && expected.len().abs_diff(own.len()) == 1 {
            for (points, line) in [(expected, own), (own, expected)] {
                let farthest = points
                    .iter()
                    .map(|&point| distance_to_line(point, line))
                    .fold(0.0, f64::max);
                if farthest > tolerance {
                    return Err(format!("outline off by {:.4} px", farthest / resolution));
                }
            }
            continue;
        }
        same("vertex count", expected.len(), own.len())?;
        for (i, (expected, own)) in expected.iter().zip(own).enumerate() {
            let off = (expected[0] - own[0]).hypot(expected[1] - own[1]);
            if off.is_nan() || off > tolerance {
                return Err(format!("vertex {i} off by {:.4} px", off / resolution));
            }
        }
    }
    Ok(())
}

fn check_text(expected: &Value, actual: &Paint) -> Result<(), String> {
    same("text presence", expected.is_object(), actual.text.is_some())?;
    let Some(text) = &actual.text else {
        return Ok(());
    };
    same("text", word(&expected["text"], ""), text.text.as_ref())?;
    let weight = if text.font.bold { "bold " } else { "" };
    same(
        "font",
        word(&expected["font"], ""),
        format!("{weight}{}px sans-serif", text.font.px).as_str(),
    )?;
    check_color(&expected["fill"], text.fill)?;
    let halo = &expected["halo"];
    same("halo presence", halo.is_object(), text.halo.is_some())?;
    if let Some(own) = text.halo {
        check_color(&halo["color"], own.color)?;
        near(number(&halo["widthPx"]), own.width_px)?;
    }
    near(
        expected["scale"].as_f64().unwrap_or(1.0),
        text.scale.unwrap_or(1.0),
    )?;
    let turn = (number(&expected["rotation"]) - text.rotation.unwrap_or(0.0)).rem_euclid(TAU);
    near(0.0, turn.min(TAU - turn))?;
    near(
        number(&expected["offsetXPx"]),
        text.offset_x_px.unwrap_or(0.0),
    )?;
    near(
        number(&expected["offsetYPx"]),
        text.offset_y_px.unwrap_or(0.0),
    )?;
    same(
        "align",
        word(&expected["align"], "center"),
        lower(text.align, "center").as_str(),
    )?;
    same(
        "baseline",
        word(&expected["baseline"], "middle"),
        lower(text.baseline, "middle").as_str(),
    )
}

fn check_paint(
    name: Name,
    expected: &Value,
    actual: &Paint,
    resolution: f64,
) -> Result<(), String> {
    check_geometry(
        name,
        &geometry(&expected["geometry"]),
        &actual.geometry,
        resolution,
    )?;
    check_stroke(&expected["stroke"], actual.stroke.as_ref())?;
    check_fill(&expected["fill"], actual.fill.as_ref())?;
    let circle = &expected["circle"];
    same(
        "circle presence",
        circle.is_object(),
        actual.circle.is_some(),
    )?;
    if let Some(own) = &actual.circle {
        near(number(&circle["radiusPx"]), own.radius_px)?;
        check_stroke(&circle["stroke"], own.stroke.as_ref())?;
        check_fill(&circle["fill"], own.fill.as_ref())?;
    }
    check_text(&expected["text"], actual)
}

fn is_visible(paint: &Value) -> bool {
    paint["stroke"].is_object()
        || paint["fill"].is_object()
        || paint["circle"].is_object()
        || !word(&paint["text"]["text"], "").trim().is_empty()
}

fn check_case(name: Name, case: &Value) -> Result<(), String> {
    let resolution = case["resolution"].as_f64().unwrap();
    let props = Props {
        radius: case["radius"].as_f64(),
        rotation: case["rotation"].as_f64(),
        designation: case["designation"].as_str().map(str::to_owned),
        identity: case["identity"].as_str().map(|identity| match identity {
            "friend" => Color::rgb(0, 0, 255),
            "neutral" => Color::rgb(0, 128, 0),
            "unknown" => Color::rgb(255, 255, 0),
            "hostileFaker" => Color::rgb(255, 0, 0),
            other => panic!("unexpected identity {other}"),
        }),
        hostile: case["identity"] == "hostileFaker",
        planned: case["planned"] == true,
        echelon: case["echelon"].as_str().map(|echelon| match echelon {
            "teamCrew" => Echelon::TeamCrew,
            "squad" => Echelon::Squad,
            "section" => Echelon::Section,
            "platoonDetachment" => Echelon::Platoon,
            "companyBatteryTroop" => Echelon::Company,
            "battalionSquadron" => Echelon::Battalion,
            "regimentGroup" => Echelon::Regiment,
            "brigade" => Echelon::Brigade,
            "division" => Echelon::Division,
            "corpsMef" => Echelon::Corps,
            "army" => Echelon::Army,
            "armyGroupFront" => Echelon::ArmyGroup,
            "regionTheater" => Echelon::Region,
            "command" => Echelon::Command,
            other => panic!("unexpected echelon {other}"),
        }),
        direction: case["direction"].as_str().map(|direction| match direction {
            "oneWay" => RouteDirection::OneWay,
            "twoWay" => RouteDirection::TwoWay,
            "alternating" => RouteDirection::Alternating,
            other => panic!("unexpected direction {other}"),
        }),
        ..Props::default()
    };
    let drawn = case["drawingResolution"].as_f64().unwrap_or(resolution);
    let base = geometry(&case["geometry"]);
    let context = Context {
        resolution,
        arrowhead_resolution: resolution,
    };
    let paints = render_built(name, &base, &props, drawn, &context)
        .map(|(_, paints)| paints)
        .unwrap_or_default();
    let expected: Vec<&Value> = case["paints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|paint| is_visible(paint))
        .collect();
    same("paint count", expected.len(), paints.len())?;
    for (i, (expected, own)) in expected.iter().zip(&paints).enumerate() {
        check_paint(name, expected, own, resolution).map_err(|why| format!("paint {i}: {why}"))?;
    }
    Ok(())
}

#[test]
fn every_graphic_matches_the_reference_paints() {
    let cases: Vec<Value> = serde_json::from_reader(GzDecoder::new(CASES)).unwrap();
    let mut covered = BTreeMap::<&str, usize>::new();
    let mut failures = Vec::new();
    for case in &cases {
        let id = case["name"].as_str().unwrap();
        let name = Name::from_name(id).unwrap_or_else(|| panic!("{id} is not ported"));
        *covered.entry(id).or_default() += 1;
        if let Err(why) = check_case(name, case) {
            failures.push(format!("{id} [{}] {why}", case["tag"]));
        }
    }
    assert_eq!(covered.len(), Name::ALL.len());
    assert!(covered.values().all(|&count| count >= 6), "{covered:?}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn every_graphic_matches_the_reference_after_zooming() {
    let cases: Vec<Value> = serde_json::from_reader(GzDecoder::new(ZOOM_CASES)).unwrap();
    let failures: Vec<_> = cases
        .iter()
        .filter_map(|case| {
            let id = case["name"].as_str().unwrap();
            let why = check_case(Name::from_name(id).unwrap(), case).err()?;
            Some(format!("{id} [{}] {why}", case["tag"]))
        })
        .collect();
    assert_eq!(cases.len(), Name::ALL.len() * 2);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn odd_input_never_panics_or_draws_nonfinite_geometry() {
    let odd = [
        0.0,
        -0.0,
        1e-12,
        1.0,
        -77.0,
        89.9,
        90.0,
        180.0,
        1e9,
        f64::NAN,
        f64::INFINITY,
    ];
    let mut seed = 7u32;
    let mut pick = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        odd[(seed >> 16) as usize % odd.len()]
    };
    for name in Name::ALL {
        for round in 0..60 {
            let mut points: Line = (0..round % 6).map(|_| [pick(), pick()]).collect();
            if round % 3 == 0
                && let Some(&first) = points.first()
            {
                points.push(first);
            }
            let base = match name.base_kind() {
                BaseKind::Point => Geom::Point([pick(), pick()]),
                BaseKind::Line => Geom::LineString(points),
                BaseKind::Polygon => Geom::Polygon(vec![points]),
            };
            let props = Props {
                radius: (round % 2 == 0).then(&mut pick),
                rotation: (round % 5 == 0).then(&mut pick),
                ..Props::default()
            };
            for resolution in [15.0, 1e-3, 1e7, 0.0, f64::NAN] {
                for paint in render(name, &base, &props, resolution).unwrap_or_default() {
                    assert!(
                        paint.geometry.is_finite(),
                        "{} drew nonfinite geometry",
                        name.as_str()
                    );
                }
            }
        }
    }
}
