use crate::{
    felrax_message::{ChatMessage as ProtoChatMessage, EncryptedEnvelopeContent},
    map::{
        MapError,
        chat::ChatMessage,
        controller::{ControllerResult, MapController},
        renderer::{RenderEvent, RenderReceiver},
    },
    time::now_ts,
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
        content: &EncryptedEnvelopeContent,
    ) -> Result<ControllerResult, MapError>;
}

impl ChatReceiver for MapController {
    fn receive_chat(
        &mut self,
        map: &mut Map,
        msg: ProtoChatMessage,
        content: &EncryptedEnvelopeContent,
    ) -> Result<ControllerResult, MapError> {
        if msg.recipient_uid != self.profile.read().identity.uid {
            return Ok(ControllerResult::unchanged());
        }

        let ts = msg
            .ts
            .as_ref()
            .map(|t| t.seconds as u64)
            .unwrap_or_else(|| now_ts().seconds as u64);

        let pushed = self.map_state.read().chat.write().push_message(
            content.sender_uid.clone(),
            ChatMessage {
                uid: msg.uid,
                text: msg.message,
                ts,
                from_self: false,
            },
        );

        if !pushed {
            return Ok(ControllerResult::unchanged());
        }

        let render = self.renderer.write().render(
            map,
            &self.map_state,
            RenderEvent::SetPliUnread {
                uid: content.sender_uid.clone(),
                unread: true,
            },
        )?;

        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: true,
        })
    }
}
