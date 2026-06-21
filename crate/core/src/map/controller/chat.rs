// map/controller/chat.rs

use galileo::Map;

use crate::{
    felrax_message::{ChatMessage as ProtoChatMessage, Envelope},
    map::{
        chat::ChatMessage,
        controller::{ControllerResult, MapController},
        renderer::{RenderEvent, RenderReceiver},
    },
    plugin::PluginError,
    util::time::now_ts,
};

pub trait ChatReceiver {
    fn receive_chat(
        &mut self,
        map: &mut Map,
        msg: ProtoChatMessage,
        env: &Envelope,
    ) -> Result<ControllerResult, PluginError>;
}

impl ChatReceiver for MapController {
    fn receive_chat(
        &mut self,
        map: &mut Map,
        msg: ProtoChatMessage,
        env: &Envelope,
    ) -> Result<ControllerResult, PluginError> {
        if msg.recipient_uid != self.device.uid {
            return Ok(ControllerResult::unchanged());
        }

        let ts = msg
            .ts
            .as_ref()
            .map(|t| t.seconds as u64)
            .unwrap_or_else(|| now_ts().seconds as u64);

        let pushed = self.overlay.read().chat.write().push_message(
            env.sender_uid.clone(),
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

        let render = self.renderer.render(
            map,
            &self.overlay,
            RenderEvent::SetPliUnread {
                uid: env.sender_uid.clone(),

                unread: true,
            },
        )?;

        Ok(ControllerResult {
            map_changed: render.map_changed,

            ui_changed: true,
        })
    }
}
