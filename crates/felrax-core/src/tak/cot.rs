use crate::time;
use crate::{
    felrax_message::{
        Circle, Dot, Drawing, Feature, MilSymbol, Pli, PliSymbolKind, Point, Rectangle, drawing,
        feature,
    },
    map::{MapObjectInfo, MapObjectPayload, VehicleModelIdentity},
};
use thiserror::Error;

#[derive(Debug, Clone)]
pub enum TakCotObject {
    Upsert(MapObjectInfo),
    Remove(String),
    Chat(TakCotChat),
    Ignore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakCotChat {
    pub sender_uid: String,
    pub sender_callsign: String,
    pub recipient_uid: Option<String>,
    pub chatroom: Option<String>,
    pub group_uid: Option<String>,
    pub message_uid: String,
    pub text: String,
    pub timestamp: u64,
}

#[derive(Debug, Error)]
pub enum TakCotError {
    #[error("CoT event is missing a UID")]
    MissingUid,
    #[error("CoT event is missing a valid point")]
    MissingPoint,
    #[error("CoT XML is invalid or incomplete")]
    InvalidXml,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TakCotParser;

impl TakCotParser {
    pub const fn new() -> Self {
        Self
    }

    pub fn parse_events(
        &self,
        xml: &str,
        received_at: u64,
    ) -> Result<Vec<TakCotObject>, TakCotError> {
        let mut events = Vec::new();
        let mut offset = 0;
        while let Some(relative) = xml[offset..].find("<event") {
            let start = offset + relative;
            let end = xml[start..]
                .find("</event>")
                .map(|end| start + end + "</event>".len())
                .ok_or(TakCotError::InvalidXml)?;
            events.push(self.parse_event(&xml[start..end], received_at)?);
            offset = end;
        }
        if events.is_empty() {
            return Err(TakCotError::InvalidXml);
        }
        Ok(events)
    }

    pub fn parse_event(&self, xml: &str, received_at: u64) -> Result<TakCotObject, TakCotError> {
        let event_tag = Self::start_tag(xml, "event").ok_or(TakCotError::InvalidXml)?;
        let uid = Self::attribute(event_tag, "uid").ok_or(TakCotError::MissingUid)?;
        let object_id = format!("tak:{uid}");
        let event_type = Self::attribute(event_tag, "type").unwrap_or_default();
        if event_type.starts_with("t-x-takp-")
            || matches!(event_type.as_str(), "b-t-f-d" | "b-t-f-r")
            || Self::start_tag(xml, "__chatreceipt").is_some()
        {
            return Ok(TakCotObject::Ignore);
        }
        if event_type == "b-t-f" || Self::start_tag(xml, "__chat").is_some() {
            return Self::parse_chat(xml, &uid, timestamp_from_event(event_tag, received_at));
        }
        if Self::is_delete_event(&event_type) {
            let target_uid = Self::start_tag(xml, "link")
                .and_then(|tag| Self::attribute(tag, "uid"))
                .unwrap_or(uid);
            return Ok(TakCotObject::Remove(format!("tak:{target_uid}")));
        }

        let timestamp = Self::attribute(event_tag, "time")
            .and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok())
            .map(|value| value.timestamp().max(0) as u64)
            .unwrap_or(received_at);
        let course_degrees = Self::track_course_from_xml(xml);
        let point = Self::point_from_tag(xml, "point");
        let shape = Self::shape_from_xml(xml);
        let contact = Self::start_tag(xml, "contact");
        let track = Self::start_tag(xml, "track");
        let explicit_sidc = Self::start_tag(xml, "__milsym")
            .or_else(|| Self::start_tag(xml, "milsym"))
            .and_then(|tag| Self::attribute(tag, "sidc"));
        let callsign = contact
            .and_then(|tag| Self::attribute(tag, "callsign"))
            .or_else(|| Self::attribute(event_tag, "callsign"))
            .unwrap_or_else(|| uid.clone());

        if let Some(model) = Self::vehicle_model_from_xml(&event_type, xml) {
            let point = point.ok_or(TakCotError::MissingPoint)?;
            let callsign = if callsign == uid && !model.name.is_empty() {
                model.name.clone()
            } else {
                callsign
            };
            let pli = Pli {
                uid: object_id,
                callsign,
                pos: Some(point),
                ts: timestamp,
                course_degrees,
                symbol_style: PliSymbolKind::VehicleModel as i32,
                symbol_icon: Some(model.icon_identifier()),
                ..Default::default()
            };
            return Ok(TakCotObject::Upsert(MapObjectInfo::pli(
                pli,
                received_at,
                format!("tak:{uid}"),
                Vec::new(),
                false,
                xml.len(),
            )));
        }

        if shape.is_none() && Self::is_pli(&event_type, contact, track) {
            let point = point.ok_or(TakCotError::MissingPoint)?;
            let pli = Pli {
                uid: object_id,
                callsign,
                pos: Some(point),
                ts: timestamp,
                course_degrees,
                ..Default::default()
            };
            return Ok(TakCotObject::Upsert(MapObjectInfo::pli(
                pli,
                received_at,
                format!("tak:{uid}"),
                Vec::new(),
                false,
                xml.len(),
            )));
        }

        let point = point.or_else(|| shape.as_ref().and_then(TakShape::center));
        let point = point.ok_or(TakCotError::MissingPoint)?;
        let geom = match shape {
            Some(TakShape::Circle(radius)) => feature::Geom::Circle(Circle { radius_m: radius }),
            Some(TakShape::Ellipse {
                width,
                height,
                rotation_degrees,
            }) => feature::Geom::Drawing(Drawing {
                kind: drawing::Kind::Ellipse as i32,
                width_m: width,
                height_m: height,
                rotation_degrees,
                points: Vec::new(),
            }),
            Some(TakShape::Rectangle { width, height }) => feature::Geom::Rectangle(Rectangle {
                width_m: width,
                height_m: height,
            }),
            Some(TakShape::Drawing(points))
                if Self::is_rectangle_type(&event_type) && points.len() >= 2 =>
            {
                let (width, height) = Self::rectangle_dimensions(&points);
                feature::Geom::Rectangle(Rectangle {
                    width_m: width,
                    height_m: height,
                })
            }
            Some(TakShape::Drawing(mut points)) if points.len() >= 2 => {
                let closes = points.len() >= 4
                    && points
                        .first()
                        .zip(points.last())
                        .is_some_and(|(first, last)| {
                            (first.lat - last.lat).abs() < 1e-7
                                && (first.lon - last.lon).abs() < 1e-7
                        });
                let kind = if closes {
                    points.pop();
                    drawing::Kind::Shape
                } else if points.len() == 2 {
                    drawing::Kind::Line
                } else {
                    drawing::Kind::Freehand
                };
                feature::Geom::Drawing(Drawing {
                    kind: kind as i32,
                    width_m: 0.0,
                    height_m: 0.0,
                    rotation_degrees: 0.0,
                    points,
                })
            }
            _ if explicit_sidc.is_some() || Self::is_milsymbol(&event_type, contact, track) => {
                feature::Geom::Milsymbol(MilSymbol {
                    sidc: explicit_sidc.unwrap_or_else(|| event_type.clone()),
                    text_fields: std::collections::HashMap::new(),
                    standard: 0,
                })
            }
            _ => feature::Geom::Dot(Dot {}),
        };
        let feature = Feature {
            uid: object_id,
            style: None,
            pos: Some(point),
            geom: Some(geom),
        };
        Ok(TakCotObject::Upsert(MapObjectInfo::feature(
            feature,
            timestamp,
            format!("tak:{uid}"),
            Vec::new(),
            false,
            xml.len(),
        )))
    }

    fn is_pli(event_type: &str, contact: Option<&str>, track: Option<&str>) -> bool {
        contact
            .and_then(|tag| Self::attribute(tag, "callsign"))
            .is_some()
            || track.is_some()
            || event_type.eq_ignore_ascii_case("pli")
    }

    fn is_milsymbol(event_type: &str, contact: Option<&str>, track: Option<&str>) -> bool {
        event_type.starts_with("a-") && contact.is_none() && track.is_none()
    }

    fn is_delete_event(event_type: &str) -> bool {
        event_type == "t-x-d-d" || event_type.ends_with("-d-d")
    }

    fn is_rectangle_type(event_type: &str) -> bool {
        event_type.eq_ignore_ascii_case("u-d-r") || event_type.ends_with("-d-r")
    }

    fn parse_chat(xml: &str, event_uid: &str, timestamp: u64) -> Result<TakCotObject, TakCotError> {
        let chat_tag = Self::start_tag(xml, "__chat").ok_or(TakCotError::InvalidXml)?;
        let remarks_tag = Self::start_tag(xml, "remarks");
        let remarks = Self::tag_contents(xml, "remarks").unwrap_or_default();
        let sender_uid = Self::start_tag(xml, "link")
            .and_then(|tag| Self::attribute(tag, "uid"))
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                remarks_tag
                    .and_then(|tag| Self::attribute(tag, "source"))
                    .filter(|value| !value.trim().is_empty())
                    .map(|source| {
                        ["BAO.F.ATAK.", "BAO.F.WinTAK.", "BAO.F.iTAK."]
                            .iter()
                            .find_map(|prefix| source.strip_prefix(prefix))
                            .unwrap_or(&source)
                            .to_owned()
                    })
            })
            .or_else(|| {
                event_uid
                    .strip_prefix("GeoChat.")
                    .and_then(|value| value.split_once('.'))
                    .map(|(sender, _)| sender.to_owned())
            })
            .ok_or(TakCotError::MissingUid)?;
        let message_uid = Self::attribute(chat_tag, "messageId")
            .or_else(|| Self::attribute(chat_tag, "id"))
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| event_uid.to_owned());
        let sender_callsign = Self::attribute(chat_tag, "senderCallsign")
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| sender_uid.clone());
        let recipient_uid = remarks_tag
            .and_then(|tag| Self::attribute(tag, "to"))
            .filter(|value| !value.trim().is_empty());
        let chatroom =
            Self::attribute(chat_tag, "chatroom").filter(|value| !value.trim().is_empty());
        let group_uid = Self::start_tag(xml, "chatgrp")
            .and_then(|tag| Self::attribute(tag, "uid1"))
            .filter(|value| !value.trim().is_empty());
        Ok(TakCotObject::Chat(TakCotChat {
            sender_uid,
            sender_callsign,
            recipient_uid,
            chatroom,
            group_uid,
            message_uid,
            text: Self::decode_entities(remarks.trim()),
            timestamp,
        }))
    }
}

fn timestamp_from_event(event_tag: &str, received_at: u64) -> u64 {
    TakCotParser::attribute(event_tag, "time")
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok())
        .map(|value| value.timestamp().max(0) as u64)
        .unwrap_or(received_at)
}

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
    let point = pli.pos.as_ref()?;
    let timestamp = cot_timestamp(pli.ts);
    let stale = cot_timestamp(pli.ts.saturating_add(40));
    let vehicle_model = pli
        .symbol_icon
        .as_deref()
        .and_then(VehicleModelIdentity::from_icon_identifier);
    let event_type = if vehicle_model.is_some() {
        "u-d-v-m"
    } else {
        "a-f-G-U-C"
    };
    let course_degrees = pli
        .course_degrees
        .filter(|course| course.is_finite())
        .map(|course| course.rem_euclid(360.0))
        .unwrap_or_default();
    let accuracy = pli
        .accuracy_m
        .filter(|accuracy| accuracy.is_finite() && *accuracy > 0.0)
        .unwrap_or(9_999_999.0);
    let speed = pli
        .speed_mps
        .filter(|speed| speed.is_finite() && *speed >= 0.0)
        .unwrap_or(0.0);
    let model_detail = vehicle_model.as_ref().map_or_else(
        || format!("<track course='{course_degrees}' speed='{speed:.2}'/>"),
        |model| {
            format!(
                "<model type='vehicle' name='{}' category='{}'/><track course='{}' speed='{speed:.2}'/>",
                xml_escape(&model.name),
                model.category.cot_value(),
                course_degrees,
            )
        },
    );
    Some(format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<event version='2.0' uid='{}' type='{event_type}' time='{timestamp}' start='{timestamp}' stale='{stale}' how='m-g'><point lat='{:.7}' lon='{:.7}' hae='0' ce='{accuracy:.1}' le='{accuracy:.1}'/><detail><contact callsign='{}' endpoint='*:-1:stcp'/>{model_detail}<precisionlocation altsrc='{}'/><takv device='Felrax' platform='Felrax' os='Unknown' version='{}'/><uid Droid='{}'/></detail></event>",
        xml_escape(&pli.uid),
        point.lat,
        point.lon,
        xml_escape(&pli.callsign),
        xml_escape(&pli.provider),
        env!("CARGO_PKG_VERSION"),
        xml_escape(&pli.callsign),
    ))
}

pub fn encode_feature(feature: &Feature, updated_at: u64) -> Option<String> {
    let position = feature_position(feature)?;
    let timestamp = cot_timestamp(updated_at);
    let stale = cot_timestamp(updated_at.saturating_add(3600));
    let uid = xml_escape(&feature.uid);
    let mut detail = String::new();
    let event_type = match feature.geom.as_ref()? {
        feature::Geom::Dot(_) => "u-d-p",
        feature::Geom::Rectangle(rectangle) => {
            detail.push_str(&format!(
                "<shape><rectangle width='{:.2}' height='{:.2}'/></shape>",
                rectangle.width_m.abs(),
                rectangle.height_m.abs(),
            ));
            "u-d-r"
        }
        feature::Geom::Circle(circle) => {
            detail.push_str(&format!(
                "<shape><circle radius='{:.2}'/></shape>",
                circle.radius_m.abs(),
            ));
            "u-d-c"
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
                "u-d-e"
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
                let links = points
                    .into_iter()
                    .map(|point| format!("<link point='{:.7},{:.7}'/>", point.lat, point.lon))
                    .collect::<String>();
                detail.push_str(&format!("<shape>{links}</shape>"));
                "u-d-f"
            }
            drawing::Kind::Unspecified => return None,
        },
        feature::Geom::Text(text) => {
            detail.push_str(&format!("<remarks>{}</remarks>", xml_escape(&text.value)));
            "u-d-p"
        }
        feature::Geom::Milsymbol(symbol) => {
            detail.push_str(&format!("<__milsym sidc='{}'/>", xml_escape(&symbol.sidc)));
            "u-d-p"
        }
        feature::Geom::Milgraphic(graphic) => {
            let links = graphic
                .control_points
                .iter()
                .map(|point| format!("<link point='{:.7},{:.7}'/>", point.lat, point.lon))
                .collect::<String>();
            detail.push_str(&format!(
                "<shape>{links}</shape><__milsym sidc='{}'/>",
                xml_escape(&graphic.sidc)
            ));
            "u-d-f"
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
                "u-d-v-m"
            } else {
                if !icon.label.is_empty() {
                    detail.push_str(&format!("<remarks>{}</remarks>", xml_escape(&icon.label)));
                }
                "u-d-p"
            }
        }
        feature::Geom::Image(image) => {
            if !image.title.is_empty() {
                detail.push_str(&format!("<remarks>{}</remarks>", xml_escape(&image.title)));
            }
            "u-d-p"
        }
    };
    Some(format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<event version='2.0' uid='{uid}' type='{event_type}' time='{timestamp}' start='{timestamp}' stale='{stale}' how='m-g'><point lat='{:.7}' lon='{:.7}' hae='0' ce='9999999' le='9999999'/><detail>{detail}</detail></event>",
        position.lat, position.lon,
    ))
}

pub fn encode_chat(
    sender_uid: &str,
    sender_callsign: &str,
    recipient_uid: &str,
    message_uid: &str,
    text: &str,
) -> String {
    let timestamp = cot_timestamp(time::now_ts().seconds.max(0) as u64);
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<event version='2.0' uid='GeoChat.{}.{}' type='b-t-f' time='{timestamp}' start='{timestamp}' stale='{timestamp}' how='h-g-i-g-o'><point lat='0' lon='0' hae='0' ce='9999999' le='9999999'/><detail><__chat id='{}' chatroom='All Chat Rooms' senderCallsign='{}' messageId='{}'/><link uid='{}' relation='p-p'/><remarks source='{}' to='{}'>{}</remarks></detail></event>",
        xml_escape(sender_uid),
        xml_escape(message_uid),
        xml_escape(message_uid),
        xml_escape(sender_callsign),
        xml_escape(message_uid),
        xml_escape(recipient_uid),
        xml_escape(sender_uid),
        xml_escape(recipient_uid),
        xml_escape(text),
    )
}

fn feature_position(feature: &Feature) -> Option<Point> {
    feature
        .pos
        .clone()
        .or_else(|| match feature.geom.as_ref()? {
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

fn cot_timestamp(timestamp: u64) -> String {
    chrono::DateTime::from_timestamp(timestamp as i64, 0)
        .unwrap_or_else(chrono::Utc::now)
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\"', "&quot;")
        .replace('\'', "&apos;")
}

#[derive(Debug)]
enum TakShape {
    Circle(f64),
    Ellipse {
        width: f64,
        height: f64,
        rotation_degrees: f64,
    },
    Rectangle {
        width: f64,
        height: f64,
    },
    Drawing(Vec<Point>),
}

impl TakShape {
    fn center(&self) -> Option<Point> {
        match self {
            Self::Circle(_) | Self::Ellipse { .. } | Self::Rectangle { .. } => None,
            Self::Drawing(points) if !points.is_empty() => {
                let (lat, lon) = points.iter().fold((0.0, 0.0), |(lat, lon), point| {
                    (lat + point.lat, lon + point.lon)
                });
                let count = points.len() as f64;
                Some(Point {
                    lat: lat / count,
                    lon: lon / count,
                })
            }
            Self::Drawing(_) => None,
        }
    }
}

impl TakCotParser {
    fn vehicle_model_from_xml(event_type: &str, xml: &str) -> Option<VehicleModelIdentity> {
        let model_tag = Self::start_tag(xml, "model")?;
        let model_type = Self::attribute(model_tag, "type").unwrap_or_default();
        if !event_type.eq_ignore_ascii_case("u-d-v-m")
            && !model_type.eq_ignore_ascii_case("vehicle")
        {
            return None;
        }
        let name = Self::attribute(model_tag, "name")?;
        if name.trim().is_empty() {
            return None;
        }
        let category = Self::attribute(model_tag, "category").unwrap_or_default();
        Some(VehicleModelIdentity::from_cot(&category, &name, None))
    }

    fn track_course_from_xml(xml: &str) -> Option<f64> {
        Self::start_tag(xml, "track")
            .and_then(|tag| Self::attribute(tag, "course"))
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|course| course.is_finite())
            .map(|course| course.rem_euclid(360.0))
    }

    fn shape_from_xml(xml: &str) -> Option<TakShape> {
        let shape = Self::tag_contents(xml, "shape").unwrap_or(xml);
        if let Some(tag) = Self::start_tag(shape, "circle") {
            let radius = Self::attribute(tag, "radius")?.parse::<f64>().ok()?;
            return (radius.is_finite() && radius > 0.0).then_some(TakShape::Circle(radius));
        }
        if let Some(tag) = Self::start_tag(shape, "ellipse") {
            let major = Self::attribute(tag, "major")?.parse::<f64>().ok()?;
            let minor = Self::attribute(tag, "minor")
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(major);
            let rotation_degrees = Self::attribute(tag, "angle")
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0);
            if major.is_finite()
                && major > 0.0
                && minor.is_finite()
                && minor > 0.0
                && rotation_degrees.is_finite()
            {
                return Some(TakShape::Ellipse {
                    width: major * 2.0,
                    height: minor * 2.0,
                    rotation_degrees,
                });
            }
            return None;
        }
        if let Some(tag) = Self::start_tag(shape, "rectangle") {
            let width = Self::attribute(tag, "width")
                .or_else(|| Self::attribute(tag, "width_m"))
                .and_then(|value| value.parse::<f64>().ok());
            let height = Self::attribute(tag, "height")
                .or_else(|| Self::attribute(tag, "height_m"))
                .and_then(|value| value.parse::<f64>().ok());
            if let (Some(width), Some(height)) = (width, height)
                && width.is_finite()
                && height.is_finite()
                && width > 0.0
                && height > 0.0
            {
                return Some(TakShape::Rectangle { width, height });
            }
        }
        let points = Self::repeated_link_points(shape);
        (points.len() >= 2).then_some(TakShape::Drawing(points))
    }

    fn repeated_link_points(xml: &str) -> Vec<Point> {
        let mut points = Vec::new();
        let mut offset = 0;
        while let Some(relative) = xml[offset..].find("<link") {
            let start = offset + relative;
            let Some(end) = xml[start..].find('>') else {
                break;
            };
            let tag = &xml[start..start + end + 1];
            if let Some(value) = Self::attribute(tag, "point")
                && let Some(point) = Self::parse_point_pair(&value)
            {
                points.push(point);
            }
            offset = start + end + 1;
        }
        points
    }

    fn point_from_tag(xml: &str, name: &str) -> Option<Point> {
        let tag = Self::start_tag(xml, name)?;
        let lat = Self::attribute(tag, "lat")?.parse().ok()?;
        let lon = Self::attribute(tag, "lon")?.parse().ok()?;
        Self::valid_point(lat, lon)
    }

    fn parse_point_pair(value: &str) -> Option<Point> {
        let mut values = value.split(',');
        let lat = values.next()?.trim().parse().ok()?;
        let lon = values.next()?.trim().parse().ok()?;
        Self::valid_point(lat, lon)
    }

    fn rectangle_dimensions(points: &[Point]) -> (f64, f64) {
        let min_lat = points
            .iter()
            .map(|point| point.lat)
            .fold(f64::INFINITY, f64::min);
        let max_lat = points
            .iter()
            .map(|point| point.lat)
            .fold(f64::NEG_INFINITY, f64::max);
        let min_lon = points
            .iter()
            .map(|point| point.lon)
            .fold(f64::INFINITY, f64::min);
        let max_lon = points
            .iter()
            .map(|point| point.lon)
            .fold(f64::NEG_INFINITY, f64::max);
        let center_lat = (min_lat + max_lat) * 0.5;
        (
            ((max_lon - min_lon).abs() * 111_320.0 * center_lat.to_radians().cos()).max(1.0),
            ((max_lat - min_lat).abs() * 111_320.0).max(1.0),
        )
    }

    fn valid_point(lat: f64, lon: f64) -> Option<Point> {
        (lat.is_finite()
            && (-90.0..=90.0).contains(&lat)
            && lon.is_finite()
            && (-180.0..=180.0).contains(&lon))
        .then_some(Point { lat, lon })
    }

    fn start_tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
        let prefix = format!("<{name}");
        let start = xml.find(&prefix)?;
        let end = xml[start..].find('>')? + start + 1;
        Some(&xml[start..end])
    }

    fn tag_contents<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
        let start_tag = format!("<{name}");
        let start = xml.find(&start_tag)?;
        let content_start = xml[start..].find('>')? + start + 1;
        let end = xml[content_start..].find(&format!("</{name}>"))? + content_start;
        Some(&xml[content_start..end])
    }

    fn attribute(tag: &str, name: &str) -> Option<String> {
        let mut offset = 0;
        while let Some(relative) = tag[offset..].find(name) {
            let start = offset + relative;
            let boundary = tag[..start].chars().next_back();
            if boundary.is_none_or(|value| value.is_ascii_whitespace()) {
                let value = tag[start + name.len()..].trim_start();
                let value = value.strip_prefix('=')?.trim_start();
                let quote = value.chars().next()?;
                if quote != '"' && quote != '\'' {
                    return None;
                }
                let value = &value[quote.len_utf8()..];
                let end = value.find(quote)?;
                return Some(Self::decode_entities(&value[..end]));
            }
            offset = start + name.len();
        }
        None
    }

    fn decode_entities(value: &str) -> String {
        let mut value = value.to_owned();
        for (entity, replacement) in [
            ("&amp;", "&"),
            ("&quot;", "\""),
            ("&apos;", "'"),
            ("&lt;", "<"),
            ("&gt;", ">"),
        ] {
            value = value.replace(entity, replacement);
        }
        value
    }
}
