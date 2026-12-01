//! CoT message encoding and decoding for TAK integration.

use crate::map::VehicleModelIdentity;
use crate::time;
use crate::{
    felrax_message::{
        Circle, Dot, Drawing, Feature, MilGraphic, MilSymbol, Pli, PliSymbolKind, Point, Rectangle,
        Rgba, Style, drawing, feature,
    },
    map::{MapObjectInfo, MapObjectPayload},
    milsymbol::{
        LEGACY_TAK_MILSYMBOL_FIELD, letter_sidc_to_number, lookup_icon, number_sidc_to_letter,
    },
};
use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Clone)]
pub enum TakCotObject {
    Upsert(Box<MapObjectInfo>),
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
        self.parse_events_with_contacts(xml, received_at, &[])
    }

    pub fn parse_events_with_contacts(
        &self,
        xml: &str,
        received_at: u64,
        contacts: &[crate::profile::TakServerContact],
    ) -> Result<Vec<TakCotObject>, TakCotError> {
        let mut events = Vec::new();
        let mut offset = 0;
        while let Some(relative) = xml[offset..].find("<event") {
            let start = offset + relative;
            let end = xml[start..]
                .find("</event>")
                .map(|end| start + end + "</event>".len())
                .ok_or(TakCotError::InvalidXml)?;
            events.push(self.parse_event_with_contacts(&xml[start..end], received_at, contacts)?);
            offset = end;
        }
        if events.is_empty() {
            return Err(TakCotError::InvalidXml);
        }
        Ok(events)
    }

    pub fn parse_event(&self, xml: &str, received_at: u64) -> Result<TakCotObject, TakCotError> {
        self.parse_event_with_contacts(xml, received_at, &[])
    }

    fn parse_event_with_contacts(
        &self,
        xml: &str,
        received_at: u64,
        contacts: &[crate::profile::TakServerContact],
    ) -> Result<TakCotObject, TakCotError> {
        let event_tag = Self::start_tag(xml, "event").ok_or(TakCotError::InvalidXml)?;
        let uid = Self::attribute(event_tag, "uid").ok_or(TakCotError::MissingUid)?;
        let object_id = format!("tak:{uid}");
        let source_link = Self::source_link(xml);
        let creator = Self::start_tag(xml, "creator");
        let creator_uid = creator
            .and_then(|tag| Self::attribute(tag, "uid"))
            .filter(|sender_uid| !sender_uid.trim().is_empty());
        let sender_uid = creator_uid
            .clone()
            .or_else(|| {
                source_link
                    .and_then(|tag| Self::attribute(tag, "uid"))
                    .filter(|sender_uid| !sender_uid.trim().is_empty())
            })
            .unwrap_or_else(|| uid.clone());
        let event_type = Self::attribute(event_tag, "type").unwrap_or_default();
        if event_type.starts_with("t-x-takp-")
            || matches!(event_type.as_str(), "b-t-f-d" | "b-t-f-r")
            || Self::start_tag(xml, "__chatreceipt").is_some()
        {
            return Ok(TakCotObject::Ignore);
        }
        if event_type == "b-t-f" || Self::start_tag(xml, "__chat").is_some() {
            return Self::parse_chat(
                xml,
                &uid,
                timestamp_from_event(event_tag, received_at),
                contacts,
            );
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
        let explicit_sidc = Self::explicit_sidc(xml);
        let milsymbol_text_fields = Self::milsymbol_text_fields(xml);
        let usericon_path =
            Self::start_tag(xml, "usericon").and_then(|tag| Self::attribute(tag, "iconsetpath"));
        let explicit_sender_callsign = Self::start_tag(xml, "__sender")
            .and_then(|tag| Self::attribute(tag, "callsign"))
            .filter(|callsign| !callsign.trim().is_empty());
        let creator_callsign = creator
            .and_then(|tag| Self::attribute(tag, "callsign"))
            .filter(|callsign| !callsign.trim().is_empty());
        let link_callsign = source_link
            .and_then(|tag| {
                Self::attribute(tag, "parent_callsign").or_else(|| Self::attribute(tag, "callsign"))
            })
            .filter(|callsign| !callsign.trim().is_empty());
        let sender_roster_callsign = contacts
            .iter()
            .find(|contact| contact.uid.eq_ignore_ascii_case(&sender_uid))
            .map(|contact| contact.callsign.clone())
            .filter(|callsign| !callsign.trim().is_empty());
        let event_roster_callsign = contacts
            .iter()
            .find(|contact| contact.uid.eq_ignore_ascii_case(&uid))
            .map(|contact| contact.callsign.clone())
            .filter(|callsign| !callsign.trim().is_empty());
        let event_callsign = contact
            .and_then(|tag| Self::attribute(tag, "callsign"))
            .or_else(|| Self::attribute(event_tag, "callsign"))
            .filter(|callsign| !callsign.trim().is_empty());
        let is_pli = Self::is_pli(&event_type, xml);
        let sender_callsign = creator_callsign
            .as_ref()
            .filter(|callsign| !looks_like_tak_uid(callsign))
            .cloned()
            .or_else(|| {
                explicit_sender_callsign
                    .as_ref()
                    .filter(|callsign| !looks_like_tak_uid(callsign))
                    .cloned()
            })
            .or_else(|| {
                link_callsign
                    .as_ref()
                    .filter(|callsign| !looks_like_tak_uid(callsign))
                    .cloned()
            })
            .or(sender_roster_callsign)
            .or(event_roster_callsign.clone())
            .or(creator_callsign)
            .or(explicit_sender_callsign)
            .or(link_callsign)
            .or_else(|| is_pli.then(|| event_roster_callsign.clone()).flatten())
            .or_else(|| is_pli.then(|| event_callsign.clone()).flatten());
        let classification = if is_pli {
            "pli"
        } else if explicit_sidc.is_some() || Self::is_milsymbol(&event_type) {
            "milsymbol"
        } else {
            "feature"
        };
        if !is_pli || explicit_sidc.is_some() {
            log::debug!(
                "TAK CoT classified uid={} type={} class={} sidc={} sender_uid={} sender_callsign={}",
                uid,
                event_type,
                classification,
                explicit_sidc.as_deref().unwrap_or_default(),
                sender_uid,
                sender_callsign.as_deref().unwrap_or_default()
            );
        }
        let object_callsign = event_roster_callsign
            .clone()
            .or_else(|| {
                event_callsign
                    .as_ref()
                    .filter(|callsign| !looks_like_tak_uid(callsign))
                    .cloned()
            })
            .or_else(|| sender_callsign.clone())
            .or(event_callsign)
            .unwrap_or_else(|| uid.clone());

        if is_pli {
            let point = point.ok_or(TakCotError::MissingPoint)?;
            let vehicle_model = Self::vehicle_model_from_xml(&event_type, xml);
            let symbol_sidc = explicit_sidc.filter(|sidc| !sidc.trim().is_empty());
            let symbol_style = if symbol_sidc.is_some() {
                PliSymbolKind::Milsymbol as i32
            } else if vehicle_model.is_some() {
                PliSymbolKind::VehicleModel as i32
            } else {
                PliSymbolKind::Hexagon as i32
            };
            let symbol_icon = vehicle_model
                .map(|model| model.icon_identifier())
                .or(usericon_path);
            let pli = Pli {
                uid: object_id,
                callsign: object_callsign,
                pos: Some(point),
                ts: timestamp,
                course_degrees,
                symbol_style,
                symbol_sidc,
                symbol_icon,
                ..Default::default()
            };
            return Ok(TakCotObject::Upsert(Box::new(MapObjectInfo::pli(
                pli,
                received_at,
                format!("tak:{uid}"),
                Vec::new(),
                false,
                xml.len(),
            ))));
        }

        if let Some(model) = Self::vehicle_model_from_xml(&event_type, xml) {
            let point = point.ok_or(TakCotError::MissingPoint)?;
            let feature = Feature {
                uid: object_id,
                style: None,
                pos: Some(point),
                geom: Some(feature::Geom::PhosphorIcon(
                    crate::felrax_message::PhosphorIcon {
                        name: model.icon_identifier(),
                        label: if object_callsign == uid {
                            model.map_label().to_owned()
                        } else {
                            object_callsign
                        },
                        ..Default::default()
                    },
                )),
            };
            let mut info = MapObjectInfo::feature(
                feature,
                timestamp,
                format!("tak:{sender_uid}"),
                Vec::new(),
                false,
                xml.len(),
            );
            info.sender_callsign = sender_callsign;
            return Ok(TakCotObject::Upsert(Box::new(info)));
        }

        let point = point.or_else(|| shape.as_ref().and_then(TakShape::center));
        let point = point.ok_or(TakCotError::MissingPoint)?;
        let geom = match shape {
            Some(TakShape::Drawing(points)) if explicit_sidc.is_some() => {
                feature::Geom::Milgraphic(MilGraphic {
                    sidc: explicit_sidc.clone().unwrap_or_default(),
                    control_points: points,
                })
            }
            Some(TakShape::Circle(radius)) => feature::Geom::Circle(Circle { radius_m: radius }),
            Some(TakShape::Ellipse {
                width,
                height,
                rotation_degrees: _,
            }) if event_type.ends_with("-c-c") && (width - height).abs() < 0.01 => {
                feature::Geom::Circle(Circle {
                    radius_m: width * 0.5,
                })
            }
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
            _ if explicit_sidc.is_some() || Self::is_milsymbol(&event_type) => {
                feature::Geom::Milsymbol(MilSymbol {
                    sidc: explicit_sidc
                        .or_else(|| sidc_for_cot_type(&event_type))
                        .unwrap_or(event_type),
                    text_fields: milsymbol_text_fields,
                })
            }
            _ => feature::Geom::Dot(Dot {}),
        };
        let feature = Feature {
            uid: object_id,
            style: Self::style_from_xml(xml),
            pos: Some(point),
            geom: Some(geom),
        };
        let mut info = MapObjectInfo::feature(
            feature,
            timestamp,
            format!("tak:{sender_uid}"),
            Vec::new(),
            false,
            xml.len(),
        );
        info.sender_callsign = sender_callsign;
        Ok(TakCotObject::Upsert(Box::new(info)))
    }

    fn is_pli(event_type: &str, xml: &str) -> bool {
        event_type.eq_ignore_ascii_case("pli")
            || (event_type
                .get(..2)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("a-"))
                && Self::start_tag(xml, "uid")
                    .and_then(|tag| Self::attribute(tag, "Droid"))
                    .is_some_and(|droid| !droid.trim().is_empty())
                && Self::start_tag(xml, "precisionlocation").is_some())
    }

    fn explicit_sidc(xml: &str) -> Option<String> {
        let candidates = ["__milsym", "milsym", "__milicon"]
            .into_iter()
            .filter_map(|name| Self::start_tag(xml, name))
            .filter_map(|tag| {
                Self::attribute(tag, "id")
                    .or_else(|| Self::attribute(tag, "sidc"))
                    .filter(|sidc| !sidc.trim().is_empty())
            })
            .map(|sidc| {
                if sidc.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                    tak_sidc(&sidc)
                } else {
                    letter_sidc_to_number(&sidc).unwrap_or(sidc)
                }
            })
            .collect::<Vec<_>>();
        let mut best = None;
        for (index, sidc) in candidates.iter().enumerate() {
            let score = (Self::sidc_has_main_icon(sidc), Self::sidc_specificity(sidc));
            if best.is_none_or(|(_, best_score)| score > best_score) {
                best = Some((index, score));
            }
        }
        best.map(|(index, _)| candidates[index].clone())
    }

    fn sidc_has_main_icon(sidc: &str) -> bool {
        let sidc = sidc.replace('-', "").replace(' ', "");
        if sidc.len() < 16 || !sidc.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
        lookup_icon(true, &sidc[4..6], &sidc[10..16]).is_some()
    }

    fn sidc_specificity(sidc: &str) -> usize {
        let legacy_sidc = number_sidc_to_letter(sidc).unwrap_or_else(|| sidc.to_owned());
        legacy_sidc
            .as_bytes()
            .get(4..12)
            .map(|fields| {
                fields
                    .iter()
                    .filter(|byte| byte.is_ascii_alphanumeric())
                    .count()
            })
            .unwrap_or_default()
    }

    fn milsymbol_text_fields(xml: &str) -> HashMap<String, String> {
        let mut fields = HashMap::new();
        let felrax_fields = Self::tag_contents(xml, "__felrax_milsymbol_text");
        if let Some(contents) = felrax_fields.as_deref() {
            let mut remaining = contents;
            while let Some(start) = remaining.find("<field") {
                let Some(end) = remaining[start..].find('>') else {
                    break;
                };
                let tag_end = start + end + 1;
                let tag = &remaining[start..tag_end];
                if let (Some(key), Some(value)) =
                    (Self::attribute(tag, "key"), Self::attribute(tag, "value"))
                    && !key.trim().is_empty()
                {
                    fields.insert(key, value);
                }
                remaining = &remaining[tag_end..];
            }
        }
        if let Some(callsign) = Self::start_tag(xml, "contact")
            .and_then(|tag| Self::attribute(tag, "callsign"))
            .filter(|value| !value.trim().is_empty())
        {
            fields
                .entry("unique_designation".to_owned())
                .or_insert(callsign);
        }
        if let Some(remarks) = Self::tag_contents(xml, "remarks")
            .map(Self::decode_entities)
            .filter(|value| !value.trim().is_empty())
        {
            fields
                .entry("additional_information".to_owned())
                .or_insert(remarks);
        }
        if let Some(path) = Self::start_tag(xml, "usericon")
            .and_then(|tag| Self::attribute(tag, "iconsetpath"))
            .filter(|value| !value.trim().is_empty())
        {
            fields.insert("tak_usericon_path".to_owned(), path);
        }
        if felrax_fields.is_none() {
            fields.insert(LEGACY_TAK_MILSYMBOL_FIELD.to_owned(), "true".to_owned());
        }
        fields
    }

    fn is_milsymbol(event_type: &str) -> bool {
        event_type.starts_with("a-")
    }

    fn source_link(xml: &str) -> Option<&str> {
        let mut offset = 0;
        while let Some(relative) = xml[offset..].find("<link") {
            let start = offset + relative;
            let end = xml[start..].find('>')? + start + 1;
            let tag = &xml[start..end];
            let relation = Self::attribute(tag, "relation");
            if Self::attribute(tag, "uid").is_some()
                && Self::attribute(tag, "point").is_none()
                && relation.as_deref() != Some("p-c")
            {
                return Some(tag);
            }
            offset = end;
        }
        None
    }

    fn style_from_xml(xml: &str) -> Option<Style> {
        let stroke = Self::start_tag(xml, "strokeWeight")
            .and_then(|tag| Self::attribute(tag, "value"))
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|value| value.is_finite() && *value > 0.0);
        let rgba = Self::start_tag(xml, "strokeColor")
            .and_then(|tag| Self::attribute(tag, "value"))
            .and_then(|value| parse_cot_color(&value))
            .or_else(|| {
                Self::start_tag(xml, "color")
                    .and_then(|tag| Self::attribute(tag, "argb"))
                    .and_then(|value| parse_cot_color(&value))
            });
        let fill_rgba = Self::start_tag(xml, "fillColor")
            .and_then(|tag| Self::attribute(tag, "value"))
            .and_then(|value| parse_cot_color(&value));
        (stroke.is_some() || rgba.is_some() || fill_rgba.is_some()).then_some(Style {
            rgba,
            stroke: stroke.unwrap_or_default(),
            fill: fill_rgba.is_some(),
            fill_rgba,
            ..Default::default()
        })
    }

    fn is_delete_event(event_type: &str) -> bool {
        event_type == "t-x-d-d" || event_type.ends_with("-d-d")
    }

    fn is_rectangle_type(event_type: &str) -> bool {
        event_type.eq_ignore_ascii_case("u-d-r") || event_type.ends_with("-d-r")
    }

    fn parse_chat(
        xml: &str,
        event_uid: &str,
        timestamp: u64,
        contacts: &[crate::profile::TakServerContact],
    ) -> Result<TakCotObject, TakCotError> {
        let chat_tag = Self::start_tag(xml, "__chat").ok_or(TakCotError::InvalidXml)?;
        let remarks_tag = Self::start_tag(xml, "remarks");
        let remarks = Self::tag_contents(xml, "remarks").unwrap_or_default();
        let chat_group = Self::start_tag(xml, "chatgrp");
        let sender_uid = chat_group
            .and_then(|tag| Self::attribute(tag, "uid0"))
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                Self::start_tag(xml, "link")
                    .and_then(|tag| Self::attribute(tag, "uid"))
                    .filter(|value| !value.trim().is_empty())
            })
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
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| event_uid.to_owned());
        let sender_callsign = contacts
            .iter()
            .find(|contact| contact.uid.eq_ignore_ascii_case(&sender_uid))
            .map(|contact| contact.callsign.clone())
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                Self::attribute(chat_tag, "senderCallsign").filter(|value| !value.trim().is_empty())
            })
            .unwrap_or_else(|| sender_uid.clone());
        let remarks_recipient_uid = remarks_tag
            .and_then(|tag| Self::attribute(tag, "to"))
            .filter(|value| !value.trim().is_empty());
        let raw_chatroom = Self::attribute(chat_tag, "chatroom")
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                chat_group
                    .and_then(|tag| Self::attribute(tag, "uid1"))
                    .filter(|value| !value.trim().is_empty())
            });
        let chat_group_recipient_uid = chat_group
            .and_then(|tag| Self::attribute(tag, "uid1"))
            .filter(|value| !value.trim().is_empty());
        let recipient_uid = remarks_recipient_uid.or_else(|| {
            chat_group_recipient_uid.filter(|recipient| {
                let is_contact = contacts.iter().any(|contact| {
                    contact.uid.eq_ignore_ascii_case(recipient)
                        || contact.callsign.eq_ignore_ascii_case(recipient)
                });
                (is_contact || looks_like_tak_uid(recipient))
                    && raw_chatroom
                        .as_deref()
                        .is_some_and(|room| !room.eq_ignore_ascii_case(recipient))
            })
        });
        let chatroom = raw_chatroom.as_deref().map(normalize_tak_chatroom);
        let recipient_is_contact = recipient_uid.as_ref().is_some_and(|recipient| {
            contacts.iter().any(|contact| {
                contact.uid.eq_ignore_ascii_case(recipient)
                    || contact.callsign.eq_ignore_ascii_case(recipient)
            })
        });
        let recipient_is_direct = recipient_uid.as_ref().is_some_and(|recipient| {
            !is_tak_broadcast_chatroom(recipient)
                && !recipient_is_contact
                && (looks_like_tak_uid(recipient)
                    || raw_chatroom
                        .as_deref()
                        .is_some_and(|room| !room.eq_ignore_ascii_case(recipient)))
        });
        let group_uid = if recipient_is_contact || recipient_is_direct {
            None
        } else if recipient_uid
            .as_deref()
            .is_some_and(is_tak_broadcast_chatroom)
            || raw_chatroom
                .as_deref()
                .is_some_and(is_tak_broadcast_chatroom)
        {
            Some(TAK_BROADCAST_CHATROOM.to_owned())
        } else if recipient_uid.is_none()
            || raw_chatroom.as_deref().is_some_and(|room| {
                recipient_uid
                    .as_deref()
                    .is_none_or(|recipient| room.eq_ignore_ascii_case(recipient))
            })
        {
            raw_chatroom.clone()
        } else {
            None
        };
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

fn replace_element_attribute(xml: &str, element: &str, attribute: &str, value: &str) -> String {
    let Some(start) = xml.find(&format!("<{element} ")) else {
        return xml.to_owned();
    };
    let Some(relative_end) = xml[start..].find('>') else {
        return xml.to_owned();
    };
    let end = start + relative_end + 1;
    let tag = &xml[start..end];
    let Some(attribute_start) = tag.find(&format!("{attribute}=")) else {
        return xml.to_owned();
    };
    let value_start = attribute_start + attribute.len() + 1;
    let Some(quote) = tag[value_start..].chars().next() else {
        return xml.to_owned();
    };
    if quote != '\'' && quote != '"' {
        return xml.to_owned();
    }
    let content_start = value_start + quote.len_utf8();
    let Some(relative_value_end) = tag[content_start..].find(quote) else {
        return xml.to_owned();
    };
    let value_end = content_start + relative_value_end;
    let mut result = String::with_capacity(xml.len() + value.len());
    result.push_str(&xml[..start + content_start]);
    result.push_str(&xml_escape(value));
    result.push_str(&xml[start + value_end..]);
    result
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

fn push_drawing_style(detail: &mut String, style: Option<&crate::felrax_message::Style>) {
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
    fields.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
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

fn rgba_to_argb(rgba: &crate::felrax_message::Rgba) -> i32 {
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

fn tak_sidc(sidc: &str) -> String {
    let number_sidc = if matches!(sidc.len(), 20 | 30)
        && sidc.starts_with("14")
        && sidc.bytes().all(|byte| byte.is_ascii_digit())
    {
        format!("11{}", &sidc[2..20])
    } else {
        letter_sidc_to_number(sidc).unwrap_or_else(|| sidc.to_owned())
    };
    number_sidc_to_letter(&number_sidc).unwrap_or(number_sidc)
}

#[cfg(test)]
mod tests {
    use super::{MapObjectPayload, TakCotObject, TakCotParser, encode_feature};
    use crate::felrax_message::feature;

    #[test]
    fn legacy_armored_symbol_imports_renders_and_exports_as_same_sidc() {
        let legacy_sidc = "SFGPUCIZ--*****";
        let cot = format!(
            "<event version='2.0' uid='tank-1' type='u-d-p' time='2026-12-01T00:00:00Z' start='2026-12-01T00:00:00Z' stale='2026-12-01T01:00:00Z' how='m-g'><point lat='59.4' lon='24.7' hae='0' ce='10' le='10'/><detail><contact callsign='Tank'/><__milsym id='{legacy_sidc}'/><__milicon id='{legacy_sidc}'/></detail></event>"
        );
        let TakCotObject::Upsert(info) = TakCotParser::new().parse_event(&cot, 1).unwrap() else {
            panic!("expected a parsed feature");
        };
        let MapObjectPayload::Feature(feature) = info.payload else {
            panic!("expected a feature payload");
        };
        let Some(feature::Geom::Milsymbol(symbol)) = feature.geom.as_ref() else {
            panic!("expected a military symbol");
        };

        assert_eq!(&symbol.sidc[10..16], "121102");

        let encoded = encode_feature(&feature, 1).unwrap();
        assert!(encoded.contains("<__milsym id='SFGPUCIZ-------'/>"));
        assert!(encoded.contains("<__milicon id='SFGPUCIZ-------'/>"));
    }

    #[test]
    fn screenshot_legacy_sidc_imports_and_exports_with_its_catalog_icon() {
        let legacy_sidc = "SNG*UCI---******";
        let cot = format!(
            "<event version='2.0' uid='legacy-1' type='u-d-p' time='2026-12-01T00:00:00Z' start='2026-12-01T00:00:00Z' stale='2026-12-01T01:00:00Z' how='m-g'><point lat='59.4' lon='24.7' hae='0' ce='10' le='10'/><detail><contact callsign='Legacy'/><__milsym id='{legacy_sidc}'/><__milicon id='{legacy_sidc}'/></detail></event>"
        );
        let TakCotObject::Upsert(info) = TakCotParser::new().parse_event(&cot, 1).unwrap() else {
            panic!("expected a parsed feature");
        };
        let MapObjectPayload::Feature(feature) = info.payload else {
            panic!("expected a feature payload");
        };
        let Some(feature::Geom::Milsymbol(symbol)) = feature.geom.as_ref() else {
            panic!("expected a military symbol");
        };

        assert_eq!(&symbol.sidc[10..16], "121100");
        let encoded = encode_feature(&feature, 1).unwrap();
        assert!(encoded.contains("<__milsym id='SNGPUCI--------'/>"));
        assert!(encoded.contains("<__milicon id='SNGPUCI--------'/>"));
    }
}

fn sidc_for_cot_type(event_type: &str) -> Option<String> {
    let mut segments = event_type.split('-');
    if segments.next()? != "a" {
        return None;
    }
    let affiliation = match segments.next()?.to_ascii_lowercase().as_str() {
        "f" => 'F',
        "h" => 'H',
        "n" => 'N',
        "u" => 'U',
        _ => return None,
    };
    let dimension = match segments.next()?.to_ascii_uppercase().as_str() {
        "A" => 'A',
        "G" | "D" => 'G',
        "S" => 'S',
        "U" => 'U',
        "P" => 'P',
        _ => return None,
    };
    let mut function_id = ['-'; 6];
    for (index, segment) in segments.take(6).enumerate() {
        let mut chars = segment.chars();
        if let (Some(code), None) = (chars.next(), chars.next())
            && code.is_ascii_alphanumeric()
        {
            function_id[index] = code.to_ascii_uppercase();
        }
    }
    let legacy_sidc = format!(
        "S{affiliation}{dimension}P{}*****",
        function_id.iter().copied().collect::<String>()
    );
    Some(letter_sidc_to_number(&legacy_sidc).unwrap_or(legacy_sidc))
}

fn parse_cot_color(value: &str) -> Option<Rgba> {
    let value = value.trim();
    let argb = if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        value.parse::<i64>().ok()? as u32
    };
    Some(Rgba {
        r: (argb >> 16) & 0xff,
        g: (argb >> 8) & 0xff,
        b: argb & 0xff,
        a: argb >> 24,
    })
}

pub fn encode_chat(
    sender_uid: &str,
    sender_callsign: &str,
    recipient_uid: &str,
    message_uid: &str,
    text: &str,
) -> String {
    encode_chat_to_room(
        sender_uid,
        sender_callsign,
        recipient_uid,
        recipient_uid,
        message_uid,
        text,
    )
}

pub fn encode_chat_to_room(
    sender_uid: &str,
    sender_callsign: &str,
    recipient_uid: &str,
    chatroom: &str,
    message_uid: &str,
    text: &str,
) -> String {
    let now = time::now_ts().seconds.max(0) as u64;
    let timestamp = cot_timestamp(now);
    let stale = cot_timestamp(now.saturating_add(86_400));
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<event version='2.0' uid='GeoChat.{}.{}.{}' type='b-t-f' time='{timestamp}' start='{timestamp}' stale='{stale}' how='h-g-i-g-o'><point lat='0' lon='0' hae='9999999' ce='9999999' le='9999999'/><detail><__chat parent='RootContactGroup' groupOwner='false' id='{}' chatroom='{}' senderCallsign='{}' messageId='{}'><chatgrp id='{}' uid0='{}' uid1='{}'/></__chat><link uid='{}' type='a-f-G-U-C' relation='p-p'/><remarks source='BAO.F.ATAK.{}' to='{}'>{}</remarks></detail></event>",
        xml_escape(sender_uid),
        xml_escape(chatroom),
        xml_escape(message_uid),
        xml_escape(chatroom),
        xml_escape(chatroom),
        xml_escape(sender_callsign),
        xml_escape(message_uid),
        xml_escape(chatroom),
        xml_escape(sender_uid),
        xml_escape(chatroom),
        xml_escape(sender_uid),
        xml_escape(sender_uid),
        xml_escape(recipient_uid),
        xml_escape(text),
    )
}

pub const TAK_BROADCAST_CHATROOM: &str = "All Chat Rooms";
pub const TAK_BROADCAST_GROUP: &str = "__ANON__";
const TAK_SERVER_GROUP_CHAT_PREFIX: &str = "takgroup:";
const TAK_SERVER_CONTACT_CHAT_PREFIX: &str = "takcontact:";

pub fn tak_server_group_chat_id(server_id: &str, room: &str) -> String {
    format!("{TAK_SERVER_GROUP_CHAT_PREFIX}{server_id}:{room}")
}

pub fn parse_tak_server_group_chat_id(value: &str) -> Option<(&str, &str)> {
    value
        .strip_prefix(TAK_SERVER_GROUP_CHAT_PREFIX)?
        .split_once(':')
}

pub fn tak_server_contact_chat_id(server_id: &str, recipient_uid: &str) -> String {
    format!("{TAK_SERVER_CONTACT_CHAT_PREFIX}{server_id}:{recipient_uid}")
}

pub fn parse_tak_server_contact_chat_id(value: &str) -> Option<(&str, &str)> {
    value
        .strip_prefix(TAK_SERVER_CONTACT_CHAT_PREFIX)?
        .split_once(':')
}

pub fn is_tak_broadcast_chatroom(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "__anon" | "__anon__" | "all chat rooms" | "atak broadcast" | "broadcast"
    )
}

pub fn normalize_tak_chatroom(value: &str) -> String {
    let value = value.trim();
    if is_tak_broadcast_chatroom(value) {
        TAK_BROADCAST_CHATROOM.to_owned()
    } else {
        value.to_owned()
    }
}

pub fn set_chatroom(cot: &str, chatroom: &str) -> String {
    let chatroom = normalize_tak_chatroom(chatroom);
    let cot = replace_element_attribute(cot, "__chat", "id", &chatroom);
    let cot = replace_element_attribute(&cot, "__chat", "chatroom", &chatroom);
    let cot = replace_element_attribute(&cot, "chatgrp", "id", &chatroom);
    let cot = replace_element_attribute(&cot, "chatgrp", "uid1", &chatroom);
    let cot = replace_element_attribute(&cot, "remarks", "to", &chatroom);
    replace_chat_event_room(&cot, &chatroom)
}

pub fn set_chat_sender_identity(cot: &str, uid: &str, callsign: &str) -> String {
    let mut cot = replace_element_attribute(cot, "__chat", "senderCallsign", callsign);
    if uid.trim().is_empty() {
        return cot;
    }
    cot = replace_element_attribute(&cot, "chatgrp", "uid0", uid);
    cot = replace_element_attribute(&cot, "link", "uid", uid);
    cot = replace_element_attribute(&cot, "remarks", "source", &format!("BAO.F.ATAK.{uid}"));
    replace_chat_event_sender(&cot, uid)
}

pub fn set_chat_recipient_callsign(cot: &str, recipient_uid: &str, callsign: &str) -> String {
    let recipient =
        TakCotParser::start_tag(cot, "remarks").and_then(|tag| TakCotParser::attribute(tag, "to"));
    if !recipient
        .as_deref()
        .is_some_and(|recipient| recipient.eq_ignore_ascii_case(recipient_uid))
    {
        return cot.to_owned();
    }
    replace_element_attribute(cot, "__chat", "chatroom", callsign)
}

fn replace_chat_event_sender(xml: &str, sender_uid: &str) -> String {
    let Some(event) = TakCotParser::start_tag(xml, "event") else {
        return xml.to_owned();
    };
    let Some(event_uid) = TakCotParser::attribute(event, "uid") else {
        return xml.to_owned();
    };
    let Some(remainder) = event_uid.strip_prefix("GeoChat.").and_then(|value| {
        value
            .split_once('.')
            .map(|(_, room_and_message)| room_and_message)
    }) else {
        return xml.to_owned();
    };
    replace_element_attribute(
        xml,
        "event",
        "uid",
        &format!("GeoChat.{sender_uid}.{remainder}"),
    )
}

fn replace_chat_event_room(xml: &str, chatroom: &str) -> String {
    let Some(event) = TakCotParser::start_tag(xml, "event") else {
        return xml.to_owned();
    };
    let Some(event_uid) = TakCotParser::attribute(event, "uid") else {
        return xml.to_owned();
    };
    let Some((sender, room_and_message)) = event_uid
        .strip_prefix("GeoChat.")
        .and_then(|value| value.split_once('.'))
    else {
        return xml.to_owned();
    };
    let Some((_, message_uid)) = room_and_message.rsplit_once('.') else {
        return xml.to_owned();
    };
    replace_element_attribute(
        xml,
        "event",
        "uid",
        &format!("GeoChat.{sender}.{chatroom}.{message_uid}"),
    )
}

fn looks_like_tak_uid(value: &str) -> bool {
    let value = value.strip_prefix("tak:").unwrap_or(value);
    if ["ANDROID-", "ATAK-", "WinTAK-", "iTAK-"]
        .iter()
        .any(|prefix| value.starts_with(prefix))
    {
        return true;
    }
    let mut parts = value.split('.');
    parts.next().is_some_and(|first| first.len() <= 4)
        && parts.next().is_some()
        && parts.next().is_some()
        && parts.all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '-')
        })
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
