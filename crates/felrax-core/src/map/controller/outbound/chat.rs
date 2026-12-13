use super::super::{ChatMessage, EnvelopeBuilder, GroupId, MapController, display_group_id};
use crate::tak;
impl MapController {
    pub fn broadcast_chat_message(&self, to_uid: String, text: String, message_uid: String) {
        if let Some((server_id, room)) = tak::parse_tak_server_group_chat_id(&to_uid) {
            let broadcast_room = tak::is_tak_broadcast_chatroom(room);
            let identity = self.profile.read().identity.clone();
            if broadcast_room
                && !self
                    .profile
                    .read()
                    .settings
                    .tak_servers
                    .iter()
                    .find(|server| server.id == server_id)
                    .is_some_and(|server| server.enabled && server.tak_broadcast_chat_enabled)
            {
                return;
            }
            let room = tak::normalize_tak_chatroom(room);
            let cot = tak::encode_chat_to_room(
                &identity.uid,
                &identity.callsign,
                &room,
                &room,
                &message_uid,
                &text,
            );
            if broadcast_room {
                self.send_tak_to_servers(Some(cot), &[server_id.to_owned()]);
            } else {
                self.send_tak_to_server_group(cot, server_id, &room);
            }
            return;
        }
        if let Some((server_id, recipient_uid)) = tak::parse_tak_server_contact_chat_id(&to_uid) {
            let identity = self.profile.read().identity.clone();
            let cot = tak::encode_chat(
                &identity.uid,
                &identity.callsign,
                recipient_uid,
                &message_uid,
                &text,
            );
            self.send_tak_to_servers(Some(cot), &[server_id.to_owned()]);
            return;
        }
        if let Some(recipient_uid) = to_uid.strip_prefix("tak:") {
            let identity = self.profile.read().identity.clone();
            let cot = tak::encode_chat(
                &identity.uid,
                &identity.callsign,
                recipient_uid,
                &message_uid,
                &text,
            );
            let server_ids = self
                .map_state
                .read()
                .object_info
                .read()
                .get(&to_uid)
                .map(|info| info.tak_server_ids.clone())
                .unwrap_or_default();
            if server_ids.is_empty() {
                self.send_tak(Some(cot));
            } else {
                self.send_tak_to_servers(Some(cot), &server_ids);
            }
            return;
        }
        if let Some(room) = to_uid.strip_prefix("takgroup:") {
            let identity = self.profile.read().identity.clone();
            let room = tak::normalize_tak_chatroom(room);
            let cot = tak::encode_chat_to_room(
                &identity.uid,
                &identity.callsign,
                &room,
                &room,
                &message_uid,
                &text,
            );
            if tak::is_tak_broadcast_chatroom(&room) {
                self.send_tak(Some(cot));
            } else {
                let server_ids = self
                    .profile
                    .read()
                    .settings
                    .tak_servers
                    .iter()
                    .filter(|server| server.enabled && server.send_to_tak)
                    .map(|server| server.id.clone())
                    .collect::<Vec<_>>();
                for server_id in server_ids {
                    self.send_tak_to_server_group(cot.clone(), &server_id, &room);
                }
            }
            return;
        }
        let groups = self.profile.read().groups.active_send_groups();
        let identity = self.profile.read().identity.clone();
        self.send_tak(Some(tak::encode_chat(
            &identity.uid,
            &identity.callsign,
            &to_uid,
            &message_uid,
            &text,
        )));
        self.broadcast_to(&groups, |identity, group, sequence| {
            EnvelopeBuilder::chat_message_command(
                identity,
                group,
                sequence,
                ChatMessage {
                    uid: message_uid.clone(),
                    recipient_uid: to_uid.clone(),
                    message: text.clone(),
                },
            )
        });
    }

    pub fn broadcast_group_chat_message(
        &self,
        group_id: GroupId,
        text: String,
        message_uid: String,
    ) {
        let enabled = self
            .profile
            .read()
            .groups
            .active_send_groups()
            .contains(&group_id);
        if !enabled {
            return;
        }

        let (identity, group_name, server_ids) = {
            let profile = self.profile.read();
            (
                profile.identity.clone(),
                profile
                    .groups
                    .name_for_id(group_id)
                    .map(str::to_owned)
                    .unwrap_or_else(|| display_group_id(group_id)),
                profile
                    .settings
                    .tak_servers
                    .iter()
                    .filter(|server| server.enabled && server.send_to_tak)
                    .map(|server| server.id.clone())
                    .collect::<Vec<_>>(),
            )
        };
        if !server_ids.is_empty() {
            let cot = tak::encode_chat_to_room(
                &identity.uid,
                &identity.callsign,
                &group_name,
                &group_name,
                &message_uid,
                &text,
            );
            self.send_tak_to_active_groups(cot, &server_ids, Some(&group_name));
        }

        self.broadcast_to(&[group_id], |identity, group, sequence| {
            EnvelopeBuilder::chat_message_command(
                identity,
                group,
                sequence,
                ChatMessage {
                    uid: message_uid.clone(),
                    recipient_uid: String::new(),
                    message: text.clone(),
                },
            )
        });
    }
}
