use super::TakCotParser;
use super::{cot_timestamp, replace_element_attribute, xml_escape};
use crate::time;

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
    let chat = format!(
        "<__chat parent='RootContactGroup' groupOwner='false' id='{}' chatroom='{}' senderCallsign='{}' messageId='{}'><chatgrp id='{}' uid0='{}' uid1='{}'/></__chat>",
        xml_escape(chatroom),
        xml_escape(chatroom),
        xml_escape(sender_callsign),
        xml_escape(message_uid),
        xml_escape(chatroom),
        xml_escape(sender_uid),
        xml_escape(chatroom),
    );
    chat_event(
        sender_uid,
        chatroom,
        recipient_uid,
        message_uid,
        &chat,
        text,
    )
}

pub(super) fn chat_event(
    sender_uid: &str,
    conversation_id: &str,
    recipient_uid: &str,
    message_uid: &str,
    chat: &str,
    text: &str,
) -> String {
    let now = time::now_ts().seconds.max(0) as u64;
    let timestamp = cot_timestamp(now);
    let stale = cot_timestamp(now.saturating_add(86_400));
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<event version='2.0' uid='GeoChat.{}.{}.{}' type='b-t-f' time='{timestamp}' start='{timestamp}' stale='{stale}' how='h-g-i-g-o'><point lat='0' lon='0' hae='9999999' ce='9999999' le='9999999'/><detail>{chat}<link uid='{}' type='a-f-G-U-C' relation='p-p'/><remarks source='BAO.F.ATAK.{}' to='{}' time='{timestamp}'>{}</remarks></detail></event>",
        xml_escape(sender_uid),
        xml_escape(conversation_id),
        xml_escape(message_uid),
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
    // The first contact in our room hierarchy is the sender.
    let room = cot.contains("<hierarchy>");
    if room {
        cot = replace_element_attribute(&cot, "contact", "name", callsign);
    }
    if uid.trim().is_empty() {
        return cot;
    }
    if room {
        cot = replace_element_attribute(&cot, "contact", "uid", uid);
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

pub(super) fn looks_like_tak_uid(value: &str) -> bool {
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
