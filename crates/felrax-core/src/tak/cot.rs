//! CoT message encoding and decoding for TAK integration.

mod chat;
mod encoding;
mod parser;
mod shape;

use crate::{
    felrax_message::Rgba,
    map::MapObjectInfo,
    milsymbol::{letter_sidc_to_number, number_sidc_to_letter},
};
use thiserror::Error;

pub use chat::{
    TAK_BROADCAST_CHATROOM, TAK_BROADCAST_GROUP, encode_chat, encode_chat_to_room,
    is_tak_broadcast_chatroom, normalize_tak_chatroom, parse_tak_server_contact_chat_id,
    parse_tak_server_group_chat_id, set_chat_recipient_callsign, set_chat_sender_identity,
    set_chatroom, tak_server_contact_chat_id, tak_server_group_chat_id,
};
pub use encoding::{
    add_group, encode_feature, encode_feature_with_sender, encode_map_object, encode_pli,
    encode_pli_with_stale, encode_remove, set_feature_sender_uid, set_pli_identity,
};

#[derive(Debug, Clone)]
pub enum TakCotObject {
    Upsert(Box<MapObjectInfo>),
    Remove(String),
    Chat(TakCotChat),
    Ignore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakRoomEvent {
    pub id: String,
    pub owner: bool,
    pub delete_child: Option<String>,
    pub has_group_hierarchy: bool,
    pub hierarchy: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakCotChat {
    pub room_event: Box<TakRoomEvent>,
    pub sender_uid: String,
    pub sender_callsign: String,
    pub recipient_uid: Option<String>,
    pub chatroom: Option<String>,
    pub group_uid: Option<String>,
    pub participant_uids: Vec<String>,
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
    #[error("CoT XML exceeds the 8 MiB input limit")]
    InputTooLarge,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TakCotParser;

fn cot_timestamp(timestamp: u64) -> String {
    chrono::DateTime::from_timestamp(timestamp as i64, 0)
        .unwrap_or_else(chrono::Utc::now)
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub(crate) fn encode_leave_notice(
    uid: &str,
    callsign: &str,
    room: (&str, &str),
    roster: &std::collections::BTreeMap<String, String>,
    recipients: &[String],
) -> Option<String> {
    encode_room_reply(
        uid,
        callsign,
        room,
        roster,
        recipients,
        &crate::envelope::random_object_id(),
        &format!("{callsign} left the group."),
    )
}

pub(crate) fn encode_room_reply(
    uid: &str,
    callsign: &str,
    room: (&str, &str),
    roster: &std::collections::BTreeMap<String, String>,
    recipients: &[String],
    message_id: &str,
    text: &str,
) -> Option<String> {
    let (room_id, name) = room;
    if is_tak_broadcast_chatroom(room_id)
        || is_tak_broadcast_chatroom(name)
        || room_id.trim().is_empty()
    {
        return None;
    }
    use std::fmt::Write;
    // Even a two-person room needs a group hierarchy to distinguish it from a DM.
    let id = xml_escape(room_id);
    let label = xml_escape(name);
    let mut group = format!("<chatgrp id='{id}' uid0='{}'", xml_escape(uid));
    let mut members = format!(
        "<contact uid='{}' name='{}'/>",
        xml_escape(uid),
        xml_escape(callsign)
    );
    let mut index = 0;
    for (peer, display) in roster {
        if peer.is_empty()
            || peer == uid
            || peer == room_id
            || display.eq_ignore_ascii_case(callsign)
        {
            continue;
        }
        index += 1;
        let peer = xml_escape(peer);
        write!(group, " uid{index}='{peer}'").unwrap();
        write!(
            members,
            "<contact uid='{peer}' name='{}'/>",
            xml_escape(display)
        )
        .unwrap();
    }
    if index == 0 {
        return None;
    }
    let detail = format!(
        "<__chat parent='UserGroups' groupOwner='false' id='{id}' chatroom='{label}' senderCallsign='{}' messageId='{}'>{group}/><hierarchy><group uid='UserGroups' name='User Groups'><group uid='{id}' name='{label}'>{members}</group></group></hierarchy></__chat>",
        xml_escape(callsign),
        xml_escape(message_id)
    );
    let cot = chat::chat_event(uid, room_id, room_id, message_id, &detail, text);
    address_geochat_cot(&cot, recipients)
}

pub(crate) fn address_geochat_cot(cot: &str, recipients: &[String]) -> Option<String> {
    if recipients.is_empty() || !cot.contains("</detail>") || cot.contains("<marti") {
        return None;
    }
    let mut routing = String::from("<marti>");
    for name in recipients {
        if name.trim().is_empty() || is_tak_broadcast_chatroom(name) {
            return None;
        }
        routing.push_str(&format!("<dest callsign='{}'/>", xml_escape(name)));
    }
    routing.push_str("</marti></detail>");
    Some(cot.replacen("</detail>", &routing, 1))
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\"', "&quot;")
        .replace('\'', "&apos;")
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

#[cfg(test)]
mod tests {
    use super::{TakCotObject, TakCotParser, encode_feature};
    use crate::felrax_message::feature;
    use crate::map::MapObjectPayload;

    #[test]
    fn device_reports_and_placed_symbols_can_share_a_cot_type() {
        for (detail, expected_pli) in [
            ("<contact callsign='Test'/><takv platform='TAKX'/>", true),
            ("<contact callsign='Test'/><uid Droid='Test'/>", true),
            (
                "<contact callsign='Test' endpoint='*:-1:stcp'/><track speed='0'/>",
                true,
            ),
            ("<uid Droid='Test'/><precisionlocation/>", true),
            ("<contact callsign='Test'/><__group name='Blue'/>", false),
            (
                "<contact callsign='Test'/><archive/><takv platform='TAKX'/><__milsym id='SFGPUC---------'/>",
                false,
            ),
        ] {
            let xml = format!(
                "<event uid='report' type='a-f-G-U-C'><point lat='1' lon='2'/><detail>{detail}</detail></event>"
            );
            let TakCotObject::Upsert(info) = TakCotParser::new().parse_event(&xml, 1).unwrap()
            else {
                panic!("expected update")
            };
            assert_eq!(
                matches!(info.payload, MapObjectPayload::Pli(_)),
                expected_pli,
                "{detail}"
            );
        }
    }

    #[test]
    fn geochat_room_id_is_not_a_participant_but_owner_is() {
        let xml = r#"<event uid="GeoChat.owner.team.msg" type="b-t-f"><detail><__chat groupOwner="true" id="team" chatroom="Team" senderCallsign="LACTOSE"><chatgrp uid0="owner" uid1="team"/></__chat><remarks to="MkLinux"/></detail></event>"#;
        let TakCotObject::Chat(chat) = TakCotParser::new().parse_event(xml, 1).unwrap() else {
            panic!("expected chat")
        };
        assert_eq!(chat.participant_uids, ["owner"]);
        assert_eq!(chat.sender_callsign, "LACTOSE");
        assert_eq!(chat.group_uid.as_deref(), Some("Team"));
    }

    #[test]
    fn geochat_group_addressed_to_a_participant_is_a_room() {
        for (owner, extra, room) in [
            ("true", "", true),
            ("false", "uid2='peer'", true),
            ("false", "", false),
        ] {
            let xml = format!(
                "<event version='2.0' uid='GeoChat.sender.room.msg' type='b-t-f' how='h-g-i-g-o'><detail><__chat groupOwner='{owner}' chatroom='Team' id='room'><chatgrp uid0='sender' uid1='ANDROID-local' {extra}/></__chat><remarks to='ANDROID-local'>hello</remarks></detail></event>"
            );
            let TakCotObject::Chat(chat) = TakCotParser::new().parse_event(&xml, 1).unwrap() else {
                panic!("expected chat")
            };
            assert_eq!(
                chat.participant_uids.len(),
                if !room {
                    0
                } else if extra.is_empty() {
                    2
                } else {
                    3
                }
            );
            assert_eq!(chat.group_uid.as_deref(), room.then_some("Team"));
            assert_eq!(
                chat.recipient_uid.as_deref(),
                (!room).then_some("ANDROID-local")
            );
        }
    }

    #[test]
    fn takx_direct_and_room_remarks_have_event_time() {
        let direct = super::encode_chat("me", "Local", "peer", "msg", "hello");
        let room = super::encode_room_reply(
            "me",
            "Local",
            ("room-id", "Team"),
            &std::collections::BTreeMap::from([("peer".into(), "Peer".into())]),
            &["Peer".into()],
            "msg",
            "hello",
        )
        .unwrap();
        for xml in [direct, room] {
            let time = |tag| {
                let element = TakCotParser::start_tag(&xml, tag).unwrap();
                TakCotParser::attribute(element, "time").unwrap()
            };
            let timestamp = time("remarks");
            assert_eq!(timestamp, time("event"));
            chrono::DateTime::parse_from_rfc3339(&timestamp).unwrap();
        }
    }

    #[test]
    fn directed_chat_preserves_room_and_message_identity() {
        let reply = |recipients: &[String]| {
            super::encode_room_reply(
                "me",
                "Local",
                ("room-id", "Team"),
                &std::collections::BTreeMap::from([("peer".into(), "Peer".into())]),
                recipients,
                "msg-id",
                "A & B",
            )
        };
        assert!(reply(&[]).is_none());
        let xml = reply(&["Peer".into()]).unwrap();
        assert!(xml.contains("<marti><dest callsign='Peer'/></marti>"));
        let TakCotObject::Chat(chat) = TakCotParser::new().parse_event(&xml, 1).unwrap() else {
            panic!("expected chat")
        };
        assert!(xml.contains("uid='GeoChat.me.room-id.msg-id'"));
        assert!(xml.contains("parent='UserGroups'"));
        assert!(xml.contains("uid0='me' uid1='peer'"));
        let sent = super::set_chat_sender_identity(&xml, "server-me", "Server Local");
        assert!(sent.contains("<contact uid='server-me' name='Server Local'/>"));
        assert!(sent.contains("uid0='server-me' uid1='peer'"));
        assert!(chat.room_event.has_group_hierarchy);
        assert_eq!(chat.room_event.hierarchy["peer"], "Peer");
        assert!(!chat.room_event.owner);
        assert_eq!(chat.message_uid, "msg-id");
        assert_eq!(chat.room_event.id, "room-id");
        assert_eq!(chat.group_uid.as_deref(), Some("Team"));
        assert_eq!(chat.text, "A & B");
    }

    #[test]
    fn leave_is_directed_chat_never_delete_or_broadcast() {
        let encode = |name, recipients: &[String]| {
            super::encode_leave_notice(
                "self",
                "MkLinux",
                ("room-1", name),
                &std::collections::BTreeMap::from([("peer".into(), "Peer & Co".into())]),
                recipients,
            )
        };
        assert!(encode("Team", &[]).is_none());
        assert!(encode("All Chat Rooms", &["Peer".into()]).is_none());
        let xml = encode("A & B", &["Peer & Co".into()]).unwrap();
        assert!(xml.contains("<marti><dest callsign='Peer &amp; Co'/></marti>"));
        let TakCotObject::Chat(chat) = TakCotParser::new().parse_event(&xml, 1).unwrap() else {
            panic!("expected chat")
        };
        assert_eq!(chat.room_event.id, "room-1");
        assert_eq!(chat.group_uid.as_deref(), Some("A & B"));
        assert_eq!(chat.text, "MkLinux left the group.");
        assert!(!chat.room_event.owner && chat.room_event.delete_child.is_none());
    }

    #[test]
    fn directed_share_escapes_destinations_and_never_falls_back_to_broadcast() {
        let cot = "<event><detail><archive/></detail></event>";
        assert!(super::address_geochat_cot(cot, &[]).is_none());
        assert!(super::address_geochat_cot(cot, &["All Chat Rooms".into()]).is_none());
        let xml = super::address_geochat_cot(cot, &["A&B".into(), "C".into()]).unwrap();
        assert_eq!(
            xml,
            "<event><detail><archive/><marti><dest callsign='A&amp;B'/><dest callsign='C'/></marti></detail></event>"
        );
    }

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

    #[test]
    fn target_number_can_be_changed_after_a_trip_through_tak() {
        use crate::felrax_message::{Feature, MilSymbol, Point};

        let encode = |number: &str| {
            let feature = Feature {
                uid: "target-1".to_owned(),
                pos: Some(Point {
                    lat: 59.4,
                    lon: 24.7,
                }),
                geom: Some(feature::Geom::Milsymbol(MilSymbol {
                    outline: None,
                    sidc: "130325000024060100000000000000".to_owned(),
                    text_fields: [("target_number".to_owned(), number.to_owned())].into(),
                })),
                ..Default::default()
            };
            encode_feature(&feature, 1).unwrap()
        };
        let TakCotObject::Upsert(info) = TakCotParser::new()
            .parse_event(&encode("AB1234"), 1)
            .unwrap()
        else {
            panic!("expected a parsed feature");
        };
        let MapObjectPayload::Feature(mut feature) = info.payload else {
            panic!("expected a feature payload");
        };
        let Some(feature::Geom::Milsymbol(symbol)) = feature.geom.as_mut() else {
            panic!("expected a military symbol");
        };
        assert_eq!(symbol.text_fields.len(), 1);
        assert_eq!(symbol.text_fields["target_number"], "AB1234");

        symbol
            .text_fields
            .insert("target_number".to_owned(), "AB1300".to_owned());
        let changed = encode_feature(&feature, 1).unwrap();
        assert!(changed.contains("<contact callsign='AB1300'/>"));
        assert!(!changed.contains("AB1234"));
    }
}
