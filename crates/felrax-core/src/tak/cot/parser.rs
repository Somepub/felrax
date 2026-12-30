use super::chat::{
    TAK_BROADCAST_CHATROOM, is_tak_broadcast_chatroom, looks_like_tak_uid, normalize_tak_chatroom,
};
use super::shape::TakShape;
use super::{
    TakCotChat, TakCotError, TakCotObject, TakCotParser, parse_cot_color, sidc_for_cot_type,
    tak_sidc,
};
use crate::{
    felrax_message::{
        Circle, Dot, Drawing, Feature, MilGraphic, MilSymbol, PhosphorIcon, Pli, PliSymbolKind,
        Rectangle, Style, drawing, feature,
    },
    map::MapObjectInfo,
    milsymbol::{
        LEGACY_TAK_MILSYMBOL_FIELD, letter_sidc_to_number, lookup_icon, number_sidc_to_letter,
    },
    profile::TakServerContact,
};
use std::collections::HashMap;

const MAX_COT_XML_BYTES: usize = 8 * 1024 * 1024;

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
        contacts: &[TakServerContact],
    ) -> Result<Vec<TakCotObject>, TakCotError> {
        if xml.len() > MAX_COT_XML_BYTES {
            return Err(TakCotError::InputTooLarge);
        }

        let ranges = event_ranges(xml)?;
        if ranges.is_empty() {
            return Err(TakCotError::InvalidXml);
        }
        ranges
            .into_iter()
            .map(|range| self.parse_event_with_contacts(&xml[range], received_at, contacts))
            .collect()
    }

    pub fn parse_event(&self, xml: &str, received_at: u64) -> Result<TakCotObject, TakCotError> {
        self.parse_event_with_contacts(xml, received_at, &[])
    }

    fn parse_event_with_contacts(
        &self,
        xml: &str,
        received_at: u64,
        contacts: &[TakServerContact],
    ) -> Result<TakCotObject, TakCotError> {
        if xml.len() > MAX_COT_XML_BYTES {
            return Err(TakCotError::InputTooLarge);
        }
        let document = roxmltree::Document::parse(xml).map_err(|_| TakCotError::InvalidXml)?;
        if document.root_element().tag_name().name() != "event" {
            return Err(TakCotError::InvalidXml);
        }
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
                document.root_element(),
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
        let is_pli = Self::is_pli(
            &event_type,
            document.root_element(),
            event_roster_callsign.is_some(),
        );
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
                geom: Some(feature::Geom::PhosphorIcon(PhosphorIcon {
                    name: model.icon_identifier(),
                    label: if object_callsign == uid {
                        model.map_label().to_owned()
                    } else {
                        object_callsign
                    },
                    ..Default::default()
                })),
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
                    route: None,
                    drawing_resolution: 0.0,
                    width: 0.0,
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
                    outline: None,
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

    fn is_pli(event_type: &str, event: roxmltree::Node<'_, '_>, known_device: bool) -> bool {
        if event_type.eq_ignore_ascii_case("pli") {
            return true;
        }
        if !event_type
            .get(..2)
            .is_some_and(|s| s.eq_ignore_ascii_case("a-"))
        {
            return false;
        }
        let Some(detail) = event.children().find(|n| n.has_tag_name("detail")) else {
            return false;
        };
        let tag = |name: &str| detail.children().find(|n| n.has_tag_name(name));
        let has_value = |name: &str, attr: &str| {
            tag(name)
                .and_then(|n| n.attribute(attr))
                .is_some_and(|v| !v.trim().is_empty())
        };
        let droid = has_value("uid", "Droid");
        let precision = tag("precisionlocation").is_some();
        if droid && precision {
            return true;
        }
        // A placed marker can share a device's CoT type and callsign. Match
        // the event UID itself against the roster, never the creator's UID.
        if tag("archive").is_some() || tag("creator").is_some() {
            return false;
        }
        let endpoint = has_value("contact", "endpoint");
        let client = has_value("takv", "platform");
        known_device
            || (has_value("contact", "callsign")
                && (droid
                    || client
                    || (endpoint
                        && (precision || tag("track").is_some() || tag("__group").is_some()))))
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
        let sidc = sidc.replace(['-', ' '], "");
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
        if let Some(contents) = felrax_fields {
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
            .filter(|value| fields.get("target_number") != Some(value))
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
        event: roxmltree::Node<'_, '_>,
        contacts: &[TakServerContact],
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
        // Custom GeoChat rooms can address an individual participant in
        // remarks.to / uid1 while carrying a separate room name.
        let chat = event.descendants().find(|n| n.has_tag_name("__chat"));
        let id = Self::attribute(chat_tag, "id")
            .or_else(|| chat_group.and_then(|tag| Self::attribute(tag, "id")))
            .unwrap_or_default();
        let owner =
            Self::attribute(chat_tag, "groupOwner").is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let delete_child =
            Self::attribute(chat_tag, "deleteChild").filter(|value| !value.trim().is_empty());
        // A hierarchy may include sibling rooms. Only the matching subtree
        // represents this room's membership.
        let group = chat.and_then(|node| {
            node.descendants().find(|n| {
                n.has_tag_name("group") && !id.is_empty() && n.attribute("uid") == Some(id.as_str())
            })
        });
        let mut hierarchy = std::collections::BTreeMap::new();
        let mut participant_uids = Vec::new();
        if let Some(chat) = chat {
            for node in chat.descendants() {
                if node.has_tag_name("chatgrp") {
                    for attr in node.attributes() {
                        if attr
                            .name()
                            .strip_prefix("uid")
                            .is_some_and(|s| s.parse::<usize>().is_ok())
                        {
                            participant_uids.push(attr.value().trim().to_owned());
                        }
                    }
                } else if node.has_tag_name("contact")
                    && node.ancestors().find(|n| n.has_tag_name("group")) == group
                    && let Some(uid) = node
                        .attribute("uid")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                {
                    hierarchy.insert(
                        uid.to_owned(),
                        node.attribute("name").unwrap_or_default().to_owned(),
                    );
                }
            }
        }
        if owner && group.is_some() {
            participant_uids.clear();
        }
        participant_uids.extend(hierarchy.keys().cloned());
        let explicit_group = owner
            || group.is_some()
            || chat_group.is_some_and(|tag| Self::attribute(tag, "uid2").is_some());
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
        let group_uid = if explicit_group && chatroom.is_some() {
            chatroom.clone()
        } else if recipient_is_contact || recipient_is_direct {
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
        if let Some(room) = &group_uid
            && !is_tak_broadcast_chatroom(room)
        {
            participant_uids.retain(|uid| !uid.is_empty() && uid != room && uid != &id);
            // uid1 can be the room ID, leaving the sender as the only known peer.
            participant_uids.push(sender_uid.clone());
            participant_uids.sort();
            participant_uids.dedup();
        } else {
            participant_uids.clear();
        }
        Ok(TakCotObject::Chat(TakCotChat {
            room_event: Box::new(super::TakRoomEvent {
                id,
                owner,
                delete_child,
                has_group_hierarchy: group.is_some(),
                hierarchy,
            }),
            participant_uids,
            sender_uid,
            sender_callsign,
            recipient_uid: if explicit_group && group_uid.is_some() {
                None
            } else {
                recipient_uid
            },
            chatroom,
            group_uid,
            message_uid,
            text: Self::decode_entities(remarks.trim()),
            timestamp,
        }))
    }
}

fn event_ranges(xml: &str) -> Result<Vec<std::ops::Range<usize>>, TakCotError> {
    if let Ok(document) = roxmltree::Document::parse(xml) {
        return ranges_from_document(&document, 0);
    }

    let declaration_bytes = xml
        .find("?>")
        .filter(|end| xml[..*end].trim_start().starts_with("<?xml"))
        .map_or(0, |end| end + 2);
    let body = &xml[declaration_bytes..];
    let prefix = "<felrax-events>";
    let wrapped = format!("{prefix}{body}</felrax-events>");
    let document = roxmltree::Document::parse(&wrapped).map_err(|_| TakCotError::InvalidXml)?;
    let prefix_bytes = prefix.len() + declaration_bytes;
    ranges_from_document(&document, prefix_bytes)
}

fn ranges_from_document(
    document: &roxmltree::Document<'_>,
    source_offset: usize,
) -> Result<Vec<std::ops::Range<usize>>, TakCotError> {
    let root = document.root_element();
    let event_nodes = if root.tag_name().name() == "event" {
        vec![root]
    } else if root.tag_name().name() == "events" || root.tag_name().name() == "felrax-events" {
        root.children()
            .filter(|node| node.is_element() && node.tag_name().name() == "event")
            .collect()
    } else {
        return Err(TakCotError::InvalidXml);
    };

    event_nodes
        .into_iter()
        .map(|node| {
            let range = node.range();
            let start = range
                .start
                .checked_sub(source_offset)
                .ok_or(TakCotError::InvalidXml)?;
            let end = range
                .end
                .checked_sub(source_offset)
                .ok_or(TakCotError::InvalidXml)?;
            Ok(start..end)
        })
        .collect()
}

fn timestamp_from_event(event_tag: &str, received_at: u64) -> u64 {
    TakCotParser::attribute(event_tag, "time")
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok())
        .map(|value| value.timestamp().max(0) as u64)
        .unwrap_or(received_at)
}
