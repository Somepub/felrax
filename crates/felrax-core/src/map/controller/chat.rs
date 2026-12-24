//! Group chat panel for map controller.

use crate::{
    felrax_message::ChatMessage as ProtoChatMessage,
    group::{GroupId, display_group_id},
    map::{
        MapError,
        chat::ChatMessage,
        controller::{ControllerResult, MapController},
        renderer::{RenderEvent, RenderReceiver},
    },
};
use galileo::Map;

#[derive(Debug, Clone)]
pub enum ChatInput {
    Open {
        uid: String,
    },
    Close,
    HideTakRoom {
        uid: String,
        /// None is local only. Check the roster again before sending a notice.
        notify: Option<(std::collections::BTreeMap<String, String>, Vec<String>)>,
    },
    SendTakRoom {
        uid: String,
        roster: std::collections::BTreeMap<String, String>,
        recipients: Vec<String>,
        text: String,
    },
    SendMessage {
        to_uid: String,
        text: String,
    },
    SendGroupMessage {
        group_id: GroupId,
        text: String,
    },
    ReceiveMessage {
        from_uid: String,
        message: ChatMessage,
    },
    ReceiveTakMessage {
        server_id: String,
        sender_uid: String,
        sender_name: String,
        recipient_uid: Option<String>,
        chatroom: Option<String>,
        group_uid: Option<String>,
        room_event: Box<crate::tak::TakRoomEvent>,
        participants: std::collections::BTreeMap<String, String>,
        message: ChatMessage,
    },
    MarkRead {
        uid: String,
    },
    MarkGroupRead {
        group_id: GroupId,
    },
}

pub trait ChatReceiver {
    fn receive_chat(
        &mut self,
        map: &mut Map,
        msg: ProtoChatMessage,
        sender_uid: &str,
        sent_at: u64,
        group_id: GroupId,
    ) -> Result<ControllerResult, MapError>;
}

impl ChatReceiver for MapController {
    fn receive_chat(
        &mut self,
        map: &mut Map,
        msg: ProtoChatMessage,
        sender_uid: &str,
        sent_at: u64,
        group_id: GroupId,
    ) -> Result<ControllerResult, MapError> {
        let identity_uid = self.profile.read().identity.uid.clone();
        let sender_name = self
            .profile
            .read()
            .groups
            .entries
            .values()
            .find_map(|group| {
                group
                    .members
                    .get(sender_uid)
                    .map(|member| member.display_name.clone())
            })
            .unwrap_or_else(|| sender_uid.to_owned());
        let conversation_id = if msg.recipient_uid.is_empty() {
            display_group_id(group_id)
        } else if msg.recipient_uid == identity_uid {
            sender_uid.to_owned()
        } else {
            return Ok(ControllerResult::unchanged());
        };

        let pushed = self.map_state.read().chat.write().push_message(
            conversation_id.clone(),
            ChatMessage {
                uid: msg.uid,
                text: msg.message,
                ts: sent_at,
                from_self: false,
                sender_uid: sender_uid.to_owned(),
                sender_name,
            },
        );

        if !pushed {
            return Ok(ControllerResult::unchanged());
        }

        self.persist_chat_history();

        let render = self.renderer.write().render(
            map,
            &self.map_state,
            RenderEvent::SetPliUnread {
                uid: conversation_id,
                unread: true,
            },
        )?;

        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: true,
        })
    }
}
