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
            assert_eq!(chat.group_uid.as_deref(), room.then_some("Team"));
            assert_eq!(
                chat.recipient_uid.as_deref(),
                (!room).then_some("ANDROID-local")
            );
        }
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
}
