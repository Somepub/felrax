use super::{cot_timestamp, replace_element_attribute, tak_sidc, xml_escape};
use crate::map::VehicleModelIdentity;
use crate::{
    felrax_message::{Feature, Pli, Point, Rgba, Style, drawing, feature},
    map::{MapObjectInfo, MapObjectPayload},
    milsymbol::number_sidc_to_letter,
    time,
};
use std::collections::HashMap;

pub fn encode_map_object(info: &MapObjectInfo) -> Option<String> {
    match &info.payload {
        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => encode_pli(pli),
        MapObjectPayload::Feature(feature) => encode_feature(feature, info.updated_at),
    }
}

pub fn encode_remove(uid: &str) -> String {
    let timestamp = cot_timestamp(time::now_ts().seconds.max(0) as u64);
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<event version='2.0' uid='{}' type='t-x-d-d' time='{timestamp}' start='{timestamp}' stale='{timestamp}' how='m-g'><point lat='0' lon='0' hae='0' ce='9999999' le='9999999'/><detail><link uid='{}' relation='none'/></detail></event>",
        xml_escape(&format!("felrax-remove:{uid}")),
        xml_escape(uid),
    )
}

pub fn encode_pli(pli: &Pli) -> Option<String> {
    encode_pli_with_stale(pli, 40)
}

pub fn encode_pli_with_stale(pli: &Pli, stale_after_secs: u64) -> Option<String> {
    let point = pli.pos.as_ref()?;
    let timestamp = cot_timestamp(pli.ts);
    let stale = cot_timestamp(pli.ts.saturating_add(stale_after_secs.max(1)));
    let event_type = "a-f-G-U-C";
    let course_degrees = pli
        .course_degrees
        .filter(|course| course.is_finite())
        .map(|course| course.rem_euclid(360.0))
        .unwrap_or_default();
    let accuracy = pli
        .accuracy_m
        .filter(|accuracy| accuracy.is_finite() && *accuracy > 0.0)
        .unwrap_or(9_999_999.0);
    let geopoint_source = match pli.provider.as_str() {
        "Android GNSS" | "Linux GPSD" | "Serial GPS" | "NMEA UDP" => "GPS",
        "Manual" => "USER",
        _ => "CALCULATED",
    };
    let speed = pli
        .speed_mps
        .filter(|speed| speed.is_finite() && *speed >= 0.0)
        .unwrap_or(0.0);
    let track = format!("<track course='{course_degrees}' speed='{speed:.2}'/>");
    Some(format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<event version='2.0' uid='{}' type='{event_type}' time='{timestamp}' start='{timestamp}' stale='{stale}' how='m-g'><point lat='{:.7}' lon='{:.7}' hae='0' ce='{accuracy:.1}' le='9999999.0'/><detail><contact callsign='{}' endpoint='*:-1:stcp'/>{track}<precisionlocation geopointsrc='{geopoint_source}' altsrc='???'/><takv device='Felrax' platform='Felrax' os='Unknown' version='{}'/><uid Droid='{}'/></detail></event>",
        xml_escape(&pli.uid),
        point.lat,
        point.lon,
        xml_escape(&pli.callsign),
        env!("CARGO_PKG_VERSION"),
        xml_escape(&pli.callsign),
    ))
}

pub fn encode_feature_with_sender(
    feature: &Feature,
    updated_at: u64,
    sender_uid: &str,
    _sender_callsign: &str,
) -> Option<String> {
    let mut cot = encode_feature(feature, updated_at)?;
    let detail = format!(
        "<creator uid='{}'/><link uid='{}' type='a-f-G-U-C' relation='p-p'/>",
        xml_escape(sender_uid),
        xml_escape(sender_uid),
    );
    if let Some(index) = cot.find("<detail>") {
        let insert_at = index + "<detail>".len();
        cot.insert_str(insert_at, &detail);
    }
    Some(cot)
}

pub fn add_group(cot: &str, group_name: &str) -> String {
    let group_name = group_name.trim();
    if group_name.is_empty() || cot.contains("<__group") {
        return cot.to_owned();
    }
    let Some(index) = cot.find("<detail>") else {
        return cot.to_owned();
    };
    let insert_at = index + "<detail>".len();
    let group = format!(
        "<__group name='{}' role='Team Member'/>",
        xml_escape(group_name)
    );
    let mut result = cot.to_owned();
    result.insert_str(insert_at, &group);
    result
}

pub fn set_pli_identity(cot: &str, uid: &str, callsign: &str) -> String {
    let mut result = if uid.trim().is_empty() {
        cot.to_owned()
    } else {
        replace_element_attribute(cot, "event", "uid", uid)
    };
    result = replace_element_attribute(&result, "contact", "callsign", callsign);
    replace_element_attribute(&result, "uid", "Droid", callsign)
}

pub fn set_feature_sender_uid(cot: &str, uid: &str) -> String {
    if uid.trim().is_empty() {
        return cot.to_owned();
    }
    let cot = replace_element_attribute(cot, "link", "uid", uid);
    replace_element_attribute(&cot, "creator", "uid", uid)
}

pub fn encode_feature(feature: &Feature, updated_at: u64) -> Option<String> {
    let position = feature_position(feature)?;
    let timestamp = cot_timestamp(updated_at);
    let stale = cot_timestamp(updated_at.saturating_add(3600));
    let uid = xml_escape(&feature.uid);
    let mut detail = String::new();
    let event_type = match feature.geom.as_ref()? {
        feature::Geom::Dot(_) => {
            let color = feature
                .style
                .as_ref()
                .and_then(|style| style.rgba.as_ref().or(style.fill_rgba.as_ref()))
                .map(rgba_to_argb)
                .unwrap_or(-1);
            detail.push_str(&format!(
                "<status readiness='true'/><archive/><color argb='{color}'/><usericon iconsetpath='COT_MAPPING_SPOTMAP/b-m-p-s-m/{color}'/>"
            ));
            "b-m-p-s-m".to_owned()
        }
        feature::Geom::Rectangle(rectangle) => {
            push_drawing_links(
                &mut detail,
                &rectangle_points(position, rectangle.width_m, rectangle.height_m)?,
                true,
            );
            "u-d-f".to_owned()
        }
        feature::Geom::Circle(circle) => {
            detail.push_str(&format!(
                "<shape><ellipse major='{:.2}' minor='{:.2}' angle='360'/></shape>",
                circle.radius_m.abs(),
                circle.radius_m.abs(),
            ));
            "u-d-c-c".to_owned()
        }
        feature::Geom::Drawing(drawing) => match drawing::Kind::try_from(drawing.kind).ok()? {
            drawing::Kind::Ellipse => {
                let major = drawing.width_m.abs() * 0.5;
                let minor = drawing.height_m.abs() * 0.5;
                if !major.is_finite()
                    || major <= 0.0
                    || !minor.is_finite()
                    || minor <= 0.0
                    || !drawing.rotation_degrees.is_finite()
                {
                    return None;
                }
                detail.push_str(&format!(
                    "<shape><ellipse major='{major:.2}' minor='{minor:.2}' angle='{:.2}'/></shape>",
                    drawing.rotation_degrees,
                ));
                "u-d-c-c".to_owned()
            }
            drawing::Kind::Shape | drawing::Kind::Freehand | drawing::Kind::Line => {
                if drawing.points.len() < 2 {
                    return None;
                }
                let mut points = drawing.points.iter().collect::<Vec<_>>();
                if drawing::Kind::try_from(drawing.kind).ok()? == drawing::Kind::Shape
                    && points
                        .first()
                        .zip(points.last())
                        .is_some_and(|(first, last)| {
                            (first.lat - last.lat).abs() >= 1e-7
                                || (first.lon - last.lon).abs() >= 1e-7
                        })
                {
                    points.push(points[0]);
                }
                let points = points.into_iter().copied().collect::<Vec<_>>();
                push_drawing_links(&mut detail, &points, false);
                "u-d-f".to_owned()
            }
            drawing::Kind::Unspecified => return None,
        },
        feature::Geom::Text(text) => {
            detail.push_str(&format!("<remarks>{}</remarks>", xml_escape(&text.value)));
            "u-d-p".to_owned()
        }
        feature::Geom::Milsymbol(symbol) => {
            let callsign = symbol
                .text_fields
                .get("unique_designation")
                .map(String::as_str)
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| atak_marker_callsign(&feature.uid));
            let sidc = tak_sidc(&symbol.sidc);
            push_milsymbol_details(&mut detail, &sidc, &callsign, &symbol.text_fields);
            cot_type_for_sidc(&sidc)
        }
        feature::Geom::Milgraphic(graphic) => {
            push_drawing_links(&mut detail, &graphic.control_points, false);
            let sidc = xml_escape(&tak_sidc(&graphic.sidc));
            detail.push_str(&format!("<__milsym id='{sidc}'/><__milicon id='{sidc}'/>"));
            "u-d-f".to_owned()
        }
        feature::Geom::PhosphorIcon(icon) => {
            if let Some(model) = VehicleModelIdentity::from_icon_identifier(&icon.name) {
                let callsign = if icon.label.trim().is_empty() {
                    model.name.as_str()
                } else {
                    icon.label.as_str()
                };
                detail.push_str(&format!(
                    "<contact callsign='{}'/><model type='vehicle' name='{}' category='{}'/><track course='{}' speed='0'/>",
                    xml_escape(callsign),
                    xml_escape(&model.name),
                    model.category.cot_value(),
                    model.course_degrees.unwrap_or_default(),
                ));
                "u-d-v-m".to_owned()
            } else {
                if !icon.label.trim().is_empty() {
                    detail.push_str(&format!(
                        "<contact callsign='{}'/>",
                        xml_escape(&icon.label)
                    ));
                }
                "u-d-p".to_owned()
            }
        }
        feature::Geom::Image(image) => {
            if !image.title.is_empty() {
                detail.push_str(&format!(
                    "<contact callsign='{}'/><remarks>{}</remarks>",
                    xml_escape(&image.title),
                    xml_escape(&image.title)
                ));
            }
            "u-d-p".to_owned()
        }
    };
    if matches!(
        feature.geom.as_ref()?,
        feature::Geom::Rectangle(_)
            | feature::Geom::Circle(_)
            | feature::Geom::Drawing(_)
            | feature::Geom::Milgraphic(_)
    ) {
        push_drawing_style(&mut detail, feature.style.as_ref());
    }
    Some(format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<event version='2.0' uid='{uid}' type='{event_type}' time='{timestamp}' start='{timestamp}' stale='{stale}' how='m-g'><point lat='{:.7}' lon='{:.7}' hae='0' ce='9999999' le='9999999'/><detail>{detail}</detail></event>",
        position.lat, position.lon,
    ))
}

fn push_drawing_links(detail: &mut String, points: &[Point], closed: bool) {
    for point in points {
        detail.push_str(&format!(
            "<link point='{:.7},{:.7}'/>",
            point.lat, point.lon
        ));
    }
    if closed && let Some(first) = points.first() {
        detail.push_str(&format!(
            "<link point='{:.7},{:.7}'/>",
            first.lat, first.lon
        ));
    }
}

fn rectangle_points(position: Point, width_m: f64, height_m: f64) -> Option<Vec<Point>> {
    let width = width_m.abs();
    let height = height_m.abs();
    if !width.is_finite() || width <= 0.0 || !height.is_finite() || height <= 0.0 {
        return None;
    }
    let lat_delta = height * 0.5 / 111_320.0;
    let lon_delta = width * 0.5 / (111_320.0 * position.lat.to_radians().cos().abs().max(0.000001));
    Some(vec![
        Point {
            lat: position.lat - lat_delta,
            lon: position.lon - lon_delta,
        },
        Point {
            lat: position.lat - lat_delta,
            lon: position.lon + lon_delta,
        },
        Point {
            lat: position.lat + lat_delta,
            lon: position.lon + lon_delta,
        },
        Point {
            lat: position.lat + lat_delta,
            lon: position.lon - lon_delta,
        },
    ])
}

fn push_drawing_style(detail: &mut String, style: Option<&Style>) {
    let stroke_width = style
        .map(|style| style.stroke)
        .filter(|stroke| stroke.is_finite() && *stroke > 0.0)
        .unwrap_or(3.0);
    let stroke_color = style
        .and_then(|style| style.rgba.as_ref())
        .map(rgba_to_argb)
        .unwrap_or(-1);
    detail.push_str(&format!(
        "<strokeColor value='{stroke_color}'/><strokeWeight value='{stroke_width:.2}'/>"
    ));
    if let Some(fill_color) = style
        .filter(|style| style.fill)
        .and_then(|style| style.fill_rgba.as_ref().or(style.rgba.as_ref()))
        .map(rgba_to_argb)
    {
        detail.push_str(&format!("<fillColor value='{fill_color}'/>"));
    }
    detail.push_str("<archive/><labels_on value='false'/>");
}

fn push_milsymbol_details(
    detail: &mut String,
    sidc: &str,
    callsign: &str,
    text_fields: &HashMap<String, String>,
) {
    let sidc = xml_escape(&tak_sidc(sidc));
    detail.push_str(&format!(
        "<contact callsign='{}'/><archive/><__milsym id='{sidc}'/><__milicon id='{sidc}'/>",
        xml_escape(callsign)
    ));
    if let Some(path) = text_fields
        .get("tak_usericon_path")
        .filter(|path| !path.trim().is_empty())
    {
        detail.push_str(&format!("<usericon iconsetpath='{}'/>", xml_escape(path)));
    }
    if let Some(remarks) = text_fields
        .get("additional_information")
        .filter(|remarks| !remarks.trim().is_empty())
    {
        detail.push_str(&format!("<remarks>{}</remarks>", xml_escape(remarks)));
    }
    if text_fields.is_empty() {
        return;
    }
    let mut fields = text_fields
        .iter()
        .filter(|(key, _)| key.as_str() != "tak_usericon_path")
        .collect::<Vec<_>>();
    fields.sort_unstable_by_key(|(left, _)| *left);
    if fields.is_empty() {
        return;
    }
    detail.push_str("<__felrax_milsymbol_text>");
    for (key, value) in fields {
        detail.push_str(&format!(
            "<field key='{}' value='{}'/>",
            xml_escape(key),
            xml_escape(value)
        ));
    }
    detail.push_str("</__felrax_milsymbol_text>");
}

fn rgba_to_argb(rgba: &Rgba) -> i32 {
    ((rgba.a.min(255) << 24) | (rgba.r.min(255) << 16) | (rgba.g.min(255) << 8) | rgba.b.min(255))
        as i32
}

fn atak_marker_callsign(uid: &str) -> String {
    let hash = uid.bytes().fold(2_166_136_261_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    });
    format!("R.6.{:06}", hash % 1_000_000)
}

fn cot_type_for_sidc(sidc: &str) -> String {
    let sidc = tak_sidc(sidc);
    if sidc.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
        return cot_type_for_legacy_sidc(&sidc);
    }
    if let Some(legacy_sidc) = number_sidc_to_letter(&sidc) {
        return cot_type_for_legacy_sidc(&legacy_sidc);
    }
    let sidc = sidc.as_str();
    let bytes = sidc.as_bytes();
    let is_numeric = bytes.len() >= 2 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit();
    let affiliation_code = if is_numeric {
        bytes.get(3).copied().unwrap_or(b'0') as char
    } else {
        bytes.get(1).copied().unwrap_or(b'U') as char
    };
    let affiliation = match affiliation_code.to_ascii_uppercase() {
        'F' | 'A' | 'D' | 'M' | '2' | '3' => 'f',
        'H' | 'S' | 'J' | 'K' | '5' | '6' => {
            if is_numeric && bytes.get(2) == Some(&b'1') {
                'f'
            } else {
                'h'
            }
        }
        'N' | 'L' | '4' => 'n',
        _ => 'u',
    };
    let dimension = if is_numeric {
        let symbol_set = sidc.get(4..6).unwrap_or_default();
        match symbol_set {
            "01" | "02" | "05" | "06" | "50" | "51" => 'A',
            "00" | "30" | "15" | "52" | "53" => 'S',
            "35" | "36" | "39" | "54" => 'U',
            _ => 'G',
        }
    } else {
        match bytes.get(2).copied().unwrap_or(b'G') as char {
            'A' | 'P' => 'A',
            'S' => 'S',
            'U' => 'U',
            _ => 'G',
        }
    };
    let mut cot_type = format!("a-{affiliation}-{dimension}");
    if !is_numeric && let Some(function_id) = sidc.get(4..10) {
        for code in function_id
            .chars()
            .filter(|code| code.is_ascii_alphanumeric())
        {
            cot_type.push('-');
            cot_type.push(code.to_ascii_uppercase());
        }
    }
    cot_type
}

fn cot_type_for_legacy_sidc(sidc: &str) -> String {
    let bytes = sidc.as_bytes();
    let affiliation = match bytes.get(1).copied().unwrap_or(b'U') {
        b'F' | b'A' | b'D' | b'M' => 'f',
        b'H' | b'S' | b'J' | b'K' => 'h',
        b'N' | b'L' => 'n',
        _ => 'u',
    };
    let dimension = match bytes.get(2).copied().unwrap_or(b'G') {
        b'A' | b'P' => 'A',
        b'S' => 'S',
        b'U' => 'U',
        _ => 'G',
    };
    let mut cot_type = format!("a-{affiliation}-{dimension}");
    if let Some(function_id) = sidc.get(4..10) {
        for code in function_id.trim_end_matches('-').chars() {
            if code.is_ascii_alphanumeric() {
                cot_type.push('-');
                cot_type.push(code.to_ascii_uppercase());
            }
        }
    }
    cot_type
}

fn feature_position(feature: &Feature) -> Option<Point> {
    feature.pos.or_else(|| match feature.geom.as_ref()? {
        feature::Geom::Milgraphic(graphic) if !graphic.control_points.is_empty() => {
            let (lat, lon) = graphic
                .control_points
                .iter()
                .fold((0.0, 0.0), |(lat, lon), point| {
                    (lat + point.lat, lon + point.lon)
                });
            let count = graphic.control_points.len() as f64;
            Some(Point {
                lat: lat / count,
                lon: lon / count,
            })
        }
        feature::Geom::Drawing(drawing) if !drawing.points.is_empty() => {
            let (lat, lon) = drawing.points.iter().fold((0.0, 0.0), |(lat, lon), point| {
                (lat + point.lat, lon + point.lon)
            });
            let count = drawing.points.len() as f64;
            Some(Point {
                lat: lat / count,
                lon: lon / count,
            })
        }
        _ => None,
    })
}
