use crate::{
    felrax_message::ChatMessage as ProtoChatMessage,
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
    SendMessage {
        to_uid: String,
        text: String,
    },
    ReceiveMessage {
        from_uid: String,
        message: ChatMessage,
    },
    MarkRead {
        uid: String,
    },
}

pub trait ChatReceiver {
    fn receive_chat(
        &mut self,
        map: &mut Map,
        msg: ProtoChatMessage,
        sender_uid: &str,
        sent_at: u64,
    ) -> Result<ControllerResult, MapError>;
}

impl ChatReceiver for MapController {
    fn receive_chat(
        &mut self,
        map: &mut Map,
        msg: ProtoChatMessage,
        sender_uid: &str,
        sent_at: u64,
    ) -> Result<ControllerResult, MapError> {
        if msg.recipient_uid != self.profile.read().identity.uid {
            return Ok(ControllerResult::unchanged());
        }

        let pushed = self.map_state.read().chat.write().push_message(
            sender_uid.to_owned(),
            ChatMessage {
                uid: msg.uid,
                text: msg.message,
                ts: sent_at,
                from_self: false,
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
                uid: sender_uid.to_owned(),
                unread: true,
            },
        )?;

        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: true,
        })
    }
}
