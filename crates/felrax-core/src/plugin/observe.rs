//! Observe handling for the plugin system.

use super::{
    MAX_SESSION_EVENTS, OwnedObject, PluginEvent, PluginEventContext, PluginEventEnvelope,
    PluginGroup, PluginHost, PluginObjectPersistence,
    geometry::{map_object_from_info, same_object_content},
    system_context,
};
use crate::{
    group::display_group_id, network::bus::PublishUpdateKind, notifications::NotificationEvent,
    notifications::NotificationKind,
};
use std::collections::HashMap;

impl PluginHost {
    pub(super) fn refresh_publications(&self) {
        while let Ok(update) = self.publication_rx.try_recv() {
            let context = {
                let mut state = self.state.lock();
                let Some(operation) = state.publication_operations.get_mut(&update.operation_id)
                else {
                    continue;
                };
                let context = operation.context.clone();
                if matches!(
                    update.kind,
                    PublishUpdateKind::Dispatched { .. }
                        | PublishUpdateKind::Failed { .. }
                        | PublishUpdateKind::Expired { .. }
                ) {
                    operation.pending_groups.remove(&update.group_id);
                }
                if operation.pending_groups.is_empty() {
                    state.publication_operations.remove(&update.operation_id);
                }
                context
            };
            let operation_id = update.operation_id;
            let object_id = update.object_id;
            let group_id = display_group_id(update.group_id);
            let event = match update.kind {
                PublishUpdateKind::Queued => PluginEvent::MapObjectPublishQueued {
                    operation_id,
                    object_id,
                    group_id,
                    context,
                },
                PublishUpdateKind::Retried { .. } => PluginEvent::MapObjectPublishQueued {
                    operation_id,
                    object_id,
                    group_id,
                    context,
                },
                PublishUpdateKind::Dispatched { transports } => {
                    PluginEvent::MapObjectPublishDispatched {
                        operation_id,
                        object_id,
                        group_id,
                        transports,
                        context,
                    }
                }
                PublishUpdateKind::Failed { reason } => PluginEvent::MapObjectPublishFailed {
                    operation_id,
                    object_id,
                    group_id,
                    reason,
                    context,
                },
                PublishUpdateKind::Expired { reason } => PluginEvent::MapObjectPublishFailed {
                    operation_id,
                    object_id,
                    group_id,
                    reason,
                    context,
                },
            };
            self.publish(event);
        }
    }

    pub(super) fn refresh_groups(&self) {
        self.refresh_groups_with_context(PluginEventContext {
            cause: "system".to_owned(),
            ..Default::default()
        });
    }

    pub(super) fn refresh_groups_with_context(&self, event_context: PluginEventContext) {
        let current = self
            .profile_store
            .profile()
            .read()
            .groups
            .entries
            .values()
            .map(|group| {
                let group = PluginGroup::from(group);
                (group.id.clone(), group)
            })
            .collect::<HashMap<_, _>>();
        let events = {
            let mut state = self.state.lock();
            let mut events = Vec::new();
            for (id, group) in &current {
                match state.groups.get(id) {
                    None => events.push(PluginEvent::GroupAdded {
                        group: group.clone(),
                        context: event_context.clone(),
                    }),
                    Some(before) if before != group => events.push(PluginEvent::GroupUpdated {
                        before: before.clone(),
                        group: group.clone(),
                        context: event_context.clone(),
                    }),
                    _ => {}
                }
            }
            for (id, group) in &state.groups {
                if !current.contains_key(id) {
                    events.push(PluginEvent::GroupRemoved {
                        group: group.clone(),
                        context: event_context.clone(),
                    });
                }
            }
            state.groups = current;
            events
        };
        for event in events {
            self.publish(event);
        }
    }

    pub(super) fn refresh_map_objects(&self) {
        let infos = self
            .map_state
            .read()
            .object_info
            .read()
            .all()
            .cloned()
            .collect::<Vec<_>>();
        let events = {
            let mut state = self.state.lock();
            let mut current = HashMap::new();
            for info in &infos {
                if let Some(owner_plugin_id) = info.owner_plugin_id.as_ref() {
                    state
                        .owners
                        .entry(info.object_id.clone())
                        .or_insert_with(|| OwnedObject {
                            plugin_id: owner_plugin_id.clone(),
                            session_id: 0,
                            persistence: if info.plugin_persistent {
                                PluginObjectPersistence::Persistent
                            } else {
                                PluginObjectPersistence::Session
                            },
                        });
                }
                if let Ok(mut object) = map_object_from_info(
                    info,
                    info.owner_plugin_id.clone().or_else(|| {
                        state
                            .owners
                            .get(&info.object_id)
                            .map(|owner| owner.plugin_id.clone())
                    }),
                ) {
                    object.revision = state
                        .objects
                        .get(&info.object_id)
                        .map(|old| {
                            if same_object_content(old, &object) {
                                old.revision
                            } else {
                                old.revision.saturating_add(1)
                            }
                        })
                        .unwrap_or(1);
                    current.insert(info.object_id.clone(), object);
                }
            }
            let mut events = Vec::new();
            for (id, object) in &current {
                match state.objects.get(id) {
                    None => {
                        let context = state
                            .pending_context
                            .remove(id)
                            .unwrap_or_else(system_context);
                        events.push(PluginEvent::MapObjectAdded {
                            object: object.clone(),
                            context,
                        })
                    }
                    Some(before) if before != object => {
                        let before = before.clone();
                        let context = state
                            .pending_context
                            .remove(id)
                            .unwrap_or_else(system_context);
                        events.push(PluginEvent::MapObjectUpdated {
                            before,
                            object: object.clone(),
                            context,
                        })
                    }
                    _ => {}
                }
            }
            let removed = state
                .objects
                .iter()
                .filter(|(id, _)| !current.contains_key(*id))
                .map(|(id, object)| (id.clone(), object.clone()))
                .collect::<Vec<_>>();
            for (id, object) in removed {
                let context = state
                    .pending_context
                    .remove(&id)
                    .unwrap_or_else(system_context);
                events.push(PluginEvent::MapObjectRemoved { object, context });
            }
            let removed_owned = state
                .owners
                .keys()
                .filter(|id| !current.contains_key(*id) && state.objects.contains_key(*id))
                .cloned()
                .collect::<Vec<_>>();
            for id in removed_owned {
                state.owners.remove(&id);
            }
            state.objects = current;
            events
        };
        for event in events {
            self.publish(event);
        }
    }

    pub(super) fn publish(&self, event: PluginEvent) {
        let mut state = self.state.lock();
        let mut notifications = Vec::new();
        match &event {
            PluginEvent::NearbyInviteUpdated { invite } => {
                let sender_callsign = invite
                    .members
                    .get(&invite.sender_device_id)
                    .map(|member| member.display_name.trim())
                    .filter(|name| !name.is_empty())
                    .unwrap_or("Group member");
                notifications.push(NotificationEvent {
                    id: format!("invite:{}", invite.request_id),
                    kind: NotificationKind::GroupInvite,
                    title: "Group invitation".to_owned(),
                    body: format!(
                        "{sender_callsign} invited you to join {}",
                        invite.group_name
                    ),
                    created_at: invite.expires_at.saturating_sub(10 * 60),
                });
            }
            PluginEvent::ChatUpdated { chats } => {
                let own_uid = self.profile_store.profile().read().identity.uid.clone();
                for conversation in chats {
                    for message in &conversation.messages {
                        if message.from_self
                            || (!own_uid.is_empty() && message.sender_uid == own_uid)
                            || !state.notified_chat_messages.insert(message.uid.clone())
                        {
                            continue;
                        }
                        let profile = self.profile_store.profile();
                        let profile = profile.read();
                        let group = profile
                            .groups
                            .entries
                            .values()
                            .find(|group| display_group_id(group.id) == conversation.device_id);
                        let group_name = group.map(|group| group.name.clone());
                        let sender_name = group
                            .and_then(|group| group.members.get(&message.sender_uid))
                            .map(|member| member.display_name.trim().to_owned())
                            .filter(|name| !name.is_empty())
                            .or_else(|| {
                                profile.groups.entries.values().find_map(|group| {
                                    group
                                        .members
                                        .get(&message.sender_uid)
                                        .map(|member| member.display_name.trim().to_owned())
                                        .filter(|name| !name.is_empty())
                                })
                            })
                            .or_else(|| {
                                let name = message.sender_name.trim();
                                (!name.is_empty() && name != message.sender_uid)
                                    .then(|| name.to_owned())
                            })
                            .unwrap_or_else(|| "Group member".to_owned());
                        notifications.push(NotificationEvent {
                            id: format!("chat:{}", message.uid),
                            kind: NotificationKind::Chat,
                            title: group_name.map_or_else(
                                || format!("Chat from {sender_name}"),
                                |group_name| format!("Chat from {sender_name} in {group_name}"),
                            ),
                            body: if message.text.trim().is_empty() {
                                "Sent a message".to_owned()
                            } else {
                                message.text.clone()
                            },
                            created_at: message.ts,
                        });
                    }
                }
            }
            _ => {}
        }
        let settings = self
            .profile_store
            .profile()
            .read()
            .settings
            .notifications
            .clone();
        notifications.retain(|event| settings.allows(event.kind));
        state.cursor = state.cursor.saturating_add(1);
        let cursor = state.cursor;
        for session in state.sessions.values_mut() {
            let subscribed = match &event {
                PluginEvent::GroupAdded { .. }
                | PluginEvent::GroupUpdated { .. }
                | PluginEvent::GroupRemoved { .. } => session.groups,
                PluginEvent::MapObjectAdded { .. }
                | PluginEvent::MapObjectUpdated { .. }
                | PluginEvent::MapObjectRemoved { .. }
                | PluginEvent::MapObjectPublishQueued { .. }
                | PluginEvent::MapObjectPublishDispatched { .. }
                | PluginEvent::MapObjectPublishFailed { .. } => session.map_objects,
                PluginEvent::NetworkEnvelope { .. } => session.network,
                PluginEvent::NearbyDeviceUpdated { .. }
                | PluginEvent::NearbyDeviceRemoved { .. }
                | PluginEvent::NearbyInviteUpdated { .. }
                | PluginEvent::NearbyInviteRemoved { .. } => session.discovery,
                PluginEvent::GroupPresenceUpdated { .. } => session.presence,
                PluginEvent::UiProfileUpdated { .. } | PluginEvent::LocationUpdated { .. } => {
                    session.capabilities.contains(super::capability::WEB_UI)
                }
                PluginEvent::ChatUpdated { .. }
                | PluginEvent::NetworkMonitorEvent { .. }
                | PluginEvent::NetworkMonitorReset { .. }
                | PluginEvent::PluginManagementUpdated { .. } => {
                    session.capabilities.contains(super::capability::WEB_UI)
                }
                PluginEvent::Overflow { .. } => true,
            };
            if !subscribed {
                continue;
            }
            push_event(session, cursor, event.clone());
            session.event_signal.notify();
        }
        drop(state);
        for notification in notifications {
            self.notifications.publish(notification);
        }
    }
}

fn push_event(session: &mut super::Session, cursor: u64, event: PluginEvent) {
    // Reserve room for both an overflow marker and the new event. The marker
    // tells consumers to refresh snapshots; this deque is not a durable replay log.
    while session.events.len() >= MAX_SESSION_EVENTS - 1 {
        session.events.pop_front();
        session.dropped = session.dropped.saturating_add(1);
    }
    if session.dropped > 0 {
        session.events.push_back(PluginEventEnvelope {
            cursor,
            event: PluginEvent::Overflow {
                dropped: std::mem::take(&mut session.dropped),
            },
        });
    }
    session
        .events
        .push_back(PluginEventEnvelope { cursor, event });
}
