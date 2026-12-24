//! Module definitions for tak components.

mod cot;
pub(crate) use cot::{address_geochat_cot, encode_leave_notice, encode_room_reply};
mod import;
#[cfg(not(target_arch = "wasm32"))]
mod package_import;

#[cfg(not(target_arch = "wasm32"))]
mod groups;
#[cfg(not(target_arch = "wasm32"))]
mod transport;

pub use cot::{
    TAK_BROADCAST_CHATROOM, TAK_BROADCAST_GROUP, TakCotChat, TakCotError, TakCotObject,
    TakCotParser, TakRoomEvent, add_group, encode_chat, encode_chat_to_room, encode_feature,
    encode_feature_with_sender, encode_map_object, encode_pli, encode_pli_with_stale,
    encode_remove, is_tak_broadcast_chatroom, normalize_tak_chatroom,
    parse_tak_server_contact_chat_id, parse_tak_server_group_chat_id, set_chat_recipient_callsign,
    set_chat_sender_identity, set_chatroom, set_feature_sender_uid, set_pli_identity,
    tak_server_contact_chat_id, tak_server_group_chat_id,
};
pub use import::{TakServerImport, import_tak_file};

#[cfg(not(target_arch = "wasm32"))]
pub use transport::TakServerManager;

#[derive(Debug, Clone)]
pub struct TakOutboundMessage {
    pub cot: String,
    pub server_ids: Option<Vec<String>>,
    pub group_name: Option<String>,
    pub all_active_groups: bool,
}
