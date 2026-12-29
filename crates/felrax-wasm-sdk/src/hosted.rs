//! Hosted browser runtime setup for the WebAssembly SDK.

use felrax_core::group::display_group_id;
use felrax_core::group::{GroupAuditEntry, GroupMember};
use felrax_core::plugin::PluginEventEnvelope;
use felrax_core::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    felrax_message::{Pli, Point},
    group::{Group, GroupId, discovery},
    map::{FeatureInput, MapObjectInfo, MapStateHandle},
    platform::{
        location::{GpsLocation, LocationStatus, apply_profile_settings, searching_status_for},
        try_get_platform_context,
    },
    plugin::{
        PluginChatConversation, PluginCommand, PluginEvent, PluginFeature, PluginGroup,
        PluginManagedPlugin, PluginManagedState, PluginMapObject, PluginMapPayload,
        PluginObjectPersistence, PluginResult, PluginUiSnapshot, capability,
    },
    profile::{LocationMode, ProfileHandle, Settings},
};
use std::{cell::RefCell, collections::BTreeMap};
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = globalThis, js_name = __felraxCanvasCommand)]
    fn send_canvas_command(command: JsValue);
}

thread_local! {
    static HOSTED_STATE: RefCell<Option<HostedState>> = const { RefCell::new(None) };
}

struct HostedState {
    dispatcher: DispatcherHandle,
    profile: ProfileHandle,
    map_state: MapStateHandle,
    applied_location_settings: RefCell<Option<Settings>>,
    pending_shared_groups: RefCell<BTreeMap<String, Vec<GroupId>>>,
}

pub(crate) fn install(
    dispatcher: DispatcherHandle,
    profile: ProfileHandle,
    map_state: MapStateHandle,
) {
    HOSTED_STATE.with(|state| {
        *state.borrow_mut() = Some(HostedState {
            dispatcher,
            profile,
            map_state,
            applied_location_settings: RefCell::new(None),
            pending_shared_groups: RefCell::new(BTreeMap::new()),
        });
    });
}

pub(crate) fn is_installed() -> bool {
    HOSTED_STATE.with(|state| state.borrow().is_some())
}

pub(crate) fn forward_feature(event: FeatureInput) -> Result<(), JsValue> {
    let command = match event {
        FeatureInput::Add { feature } | FeatureInput::AddPlugin { feature, .. } => {
            PluginCommand::CreateMapObject {
                object: PluginFeature::from_feature(&feature)
                    .map_err(|error| JsValue::from_str(&error.message))?,
                persistence: PluginObjectPersistence::Persistent,
            }
        }
        FeatureInput::AddAndPublish { feature, groups } => {
            let object = PluginFeature::from_feature(&feature)
                .map_err(|error| JsValue::from_str(&error.message))?;
            HOSTED_STATE.with(|state| {
                let state = state.borrow();
                let state = state
                    .as_ref()
                    .ok_or_else(|| JsValue::from_str("hosted Felrax map is not initialized"))?;
                state
                    .pending_shared_groups
                    .borrow_mut()
                    .insert(feature.uid.clone(), groups);
                Ok::<(), JsValue>(())
            })?;
            PluginCommand::CreateMapObject {
                object,
                persistence: PluginObjectPersistence::Persistent,
            }
        }
        FeatureInput::Update { feature } => PluginCommand::UpdateMapObject {
            object: PluginFeature::from_feature(&feature)
                .map_err(|error| JsValue::from_str(&error.message))?,
            expected_revision: None,
        },
        FeatureInput::Share { uid, groups, .. } => PluginCommand::PublishMapObject {
            id: uid,
            groups: groups.into_iter().map(display_group_id).collect(),
        },
        FeatureInput::Remove { uid } => PluginCommand::RemoveMapObject {
            id: uid,
            expected_revision: None,
        },
        FeatureInput::SendToTak { .. } => {
            return Err(JsValue::from_str(
                "TAK Server delivery requires the native runtime",
            ));
        }
        FeatureInput::MirrorUpsert { .. } | FeatureInput::MirrorRemove { .. } => return Ok(()),
    };
    forward_command(command)
}

pub(crate) fn forward_command(command: PluginCommand) -> Result<(), JsValue> {
    let value = serde_wasm_bindgen::to_value(&command)
        .map_err(|error| js_error("unable to encode hosted canvas command", error))?;
    send_canvas_command(value);
    Ok(())
}

#[wasm_bindgen(js_name = complete_hosted_command)]
pub fn complete_command(command: JsValue, result: JsValue) -> Result<(), JsValue> {
    let command: PluginCommand = serde_wasm_bindgen::from_value(command)
        .map_err(|error| js_error("invalid completed hosted command", error))?;
    let result: PluginResult = serde_wasm_bindgen::from_value(result)
        .map_err(|error| js_error("invalid completed hosted command result", error))?;
    let (
        PluginCommand::CreateMapObject { object, .. },
        PluginResult::MapObject {
            object: created_object,
        },
    ) = (command, result)
    else {
        return Ok(());
    };
    if object.id != created_object.id {
        return Err(JsValue::from_str(
            "completed hosted map-object command returned a different object",
        ));
    }
    let feature = object
        .to_feature()
        .map_err(|error| JsValue::from_str(&error.message))?;
    let shared_groups = HOSTED_STATE.with(|state| -> Result<Option<Vec<GroupId>>, JsValue> {
        let state = state.borrow();
        let state = state
            .as_ref()
            .ok_or_else(|| JsValue::from_str("hosted Felrax map is not initialized"))?;
        if let Some(groups) = state
            .pending_shared_groups
            .borrow_mut()
            .remove(&feature.uid)
        {
            return Ok((!groups.is_empty()).then_some(groups));
        }
        if state.profile.read().groups.auto_send_group().is_some() {
            return Ok(None);
        }
        let pending = state.map_state.read().pending_feature_shares.clone();
        if !pending
            .read()
            .iter()
            .any(|queued| queued.uid == feature.uid)
        {
            pending.write().push_back(feature);
        }
        Ok(None)
    })?;
    if let Some(groups) = shared_groups {
        forward_command(PluginCommand::PublishMapObject {
            id: object.id,
            groups: groups.into_iter().map(display_group_id).collect(),
        })?;
    }
    Ok(())
}

#[wasm_bindgen(js_name = apply_hosted_snapshot)]
pub fn apply_snapshot(value: JsValue) -> Result<(), JsValue> {
    let snapshot: PluginUiSnapshot = serde_wasm_bindgen::from_value(value)
        .map_err(|error| js_error("invalid native UI snapshot", error))?;
    let result = HOSTED_STATE.with(|state| {
        let state = state.borrow();
        let state = state
            .as_ref()
            .ok_or_else(|| JsValue::from_str("hosted Felrax map is not initialized"))?;
        let location_settings = snapshot.settings.clone();
        let native_location_status = snapshot.location_status.clone();
        let native_current_gps = snapshot.current_gps.clone();
        apply_identity_and_groups(&state.profile, &snapshot);
        {
            let mut profile = state.profile.write();
            profile.tasks.records = snapshot
                .tasks
                .iter()
                .map(|record| (record.task.uid.clone(), record.clone()))
                .collect();
            profile.tasks.generation = profile.tasks.generation.wrapping_add(1);
        }
        apply_chats(&state.map_state, snapshot.chats);
        if let Some(platform) = try_get_platform_context() {
            platform.profile_store.mark_hosted_ready();
            apply_hosted_location_settings(state, &location_settings);
            apply_hosted_location(
                state,
                &location_settings,
                native_location_status,
                native_current_gps,
            );
            platform
                .network
                .monitor()
                .replace_wire_snapshot(snapshot.network_monitor);
            platform
                .plugins
                .set_hosted_managed_plugins(hosted_plugins(snapshot.plugins));
        }

        for device in snapshot.nearby_devices {
            discovery::announce(device);
        }
        apply_invites(snapshot.pending_invites);
        let snapshot_ids = snapshot
            .map_objects
            .iter()
            .map(|object| object.id.as_str())
            .collect::<std::collections::HashSet<_>>();
        let stale_ids = state
            .map_state
            .read()
            .object_info
            .read()
            .all()
            .filter(|info| !snapshot_ids.contains(info.object_id.as_str()))
            .map(|info| info.object_id.clone())
            .collect::<Vec<_>>();
        for uid in stale_ids {
            state
                .dispatcher
                .dispatch_feature(FeatureInput::MirrorRemove { uid });
        }
        let own_uid = state.profile.read().identity.uid.clone();
        for object in snapshot.map_objects {
            state
                .dispatcher
                .dispatch_feature(FeatureInput::MirrorUpsert {
                    info: Box::new(map_object_info(object, &own_uid)?),
                });
        }
        Ok(())
    });
    if result.is_ok() {
        felrax_egui::request_repaint();
    }
    result
}

fn apply_invites(invites: Vec<discovery::NearbyInviteRequest>) {
    let invite_ids = invites
        .iter()
        .map(|invite| invite.request_id.as_str())
        .collect::<std::collections::HashSet<_>>();
    for request in discovery::pending_inbound_invites() {
        if !invite_ids.contains(request.request_id.as_str()) {
            discovery::take_inbound_invite(&request.request_id);
        }
    }
    for invite in invites {
        discovery::stage_inbound_invite(invite);
    }
}

#[wasm_bindgen(js_name = apply_hosted_event)]
pub fn apply_event(value: JsValue) -> Result<(), JsValue> {
    let event: PluginEventEnvelope = serde_wasm_bindgen::from_value(value)
        .map_err(|error| js_error("invalid native UI event", error))?;
    let result = HOSTED_STATE.with(|state| {
        let state = state.borrow();
        let state = state
            .as_ref()
            .ok_or_else(|| JsValue::from_str("hosted Felrax map is not initialized"))?;
        match event.event {
            PluginEvent::GroupAdded { group, .. } | PluginEvent::GroupUpdated { group, .. } => {
                upsert_group(&state.profile, group, Vec::new())?;
            }
            PluginEvent::GroupRemoved { group, .. } => {
                let id = parse_group_id(&group.id)?;
                state
                    .profile
                    .write()
                    .groups
                    .entries
                    .retain(|_, candidate| candidate.id != id);
            }
            PluginEvent::MapObjectAdded { object, .. }
            | PluginEvent::MapObjectUpdated { object, .. } => {
                let own_uid = state.profile.read().identity.uid.clone();
                state
                    .dispatcher
                    .dispatch_feature(FeatureInput::MirrorUpsert {
                        info: Box::new(map_object_info(*object, &own_uid)?),
                    });
            }
            PluginEvent::MapObjectRemoved { object, .. } => {
                state
                    .dispatcher
                    .dispatch_feature(FeatureInput::MirrorRemove { uid: object.id });
            }
            PluginEvent::NearbyDeviceUpdated { device } => discovery::announce(device),
            PluginEvent::NearbyDeviceRemoved { discovery_id } => {
                discovery::remove(&discovery_id);
            }
            PluginEvent::NearbyInviteUpdated { invite } => {
                discovery::stage_inbound_invite(*invite);
            }
            PluginEvent::NearbyInviteRemoved { request_id } => {
                discovery::take_inbound_invite(&request_id);
            }
            PluginEvent::UiProfileUpdated { profile } => {
                let location_settings = profile.settings.clone();
                let mut local = state.profile.write();
                local.identity.uid = profile.device_id;
                local.identity.callsign = profile.callsign;
                local.settings = profile.settings;
                local.map_camera = profile.map_camera;
                drop(local);
                apply_hosted_location_settings(state, &location_settings);
            }
            PluginEvent::LocationUpdated {
                status,
                current_gps,
            } => {
                let settings = state.profile.read().settings.clone();
                apply_hosted_location(state, &settings, status, current_gps);
            }
            PluginEvent::ChatUpdated { chats } => apply_chats(&state.map_state, chats),
            PluginEvent::NetworkMonitorEvent { event, totals } => {
                if let Some(platform) = try_get_platform_context() {
                    platform.network.monitor().apply_wire_event(event, totals);
                }
            }
            PluginEvent::NetworkMonitorReset { snapshot } => {
                if let Some(platform) = try_get_platform_context() {
                    platform.network.monitor().replace_wire_snapshot(snapshot);
                }
            }
            PluginEvent::PluginManagementUpdated { plugins } => {
                if let Some(platform) = try_get_platform_context() {
                    platform
                        .plugins
                        .set_hosted_managed_plugins(hosted_plugins(plugins));
                }
            }
            _ => {}
        }
        Ok(())
    });
    if result.is_ok() {
        felrax_egui::request_repaint();
    }
    result
}

fn hosted_plugins(plugins: Vec<PluginManagedPlugin>) -> Vec<PluginManagedPlugin> {
    let mut plugins = plugins
        .into_iter()
        .filter(|plugin| {
            let embedded = plugin.version.eq_ignore_ascii_case("javascript")
                || plugin
                    .detail
                    .as_deref()
                    .is_some_and(|detail| detail.contains("JavaScript WebView plugin"));
            embedded
                || !plugin
                    .capabilities
                    .iter()
                    .any(|value| value == capability::NETWORK_TRANSPORT)
        })
        .collect::<Vec<_>>();
    plugins.push(PluginManagedPlugin {
        plugin_id: "network".to_owned(),
        name: "network".to_owned(),
        version: "Embedded".to_owned(),
        capabilities: vec![
            capability::NETWORK_TRANSPORT.to_owned(),
            capability::DISCOVERY.to_owned(),
            capability::GROUPS_PRESENCE.to_owned(),
            capability::GROUPS_READ.to_owned(),
        ],
        development: false,
        enabled: true,
        state: PluginManagedState::Running,
        detail: Some("Embedded WebView transport".to_owned()),
        sessions: 1,
    });
    plugins.sort_by(|left, right| left.name.cmp(&right.name));
    plugins
}

fn apply_hosted_location(
    state: &HostedState,
    settings: &Settings,
    native_status: LocationStatus,
    native_current_gps: Option<GpsLocation>,
) {
    if settings.location_mode != LocationMode::WebNetwork {
        state
            .dispatcher
            .dispatch(DispatcherEvent::LocationStatus(native_status.clone()));
        *state.map_state.read().location_status.write() = native_status;
        if let Some(gps) = native_current_gps {
            state.dispatcher.dispatch_hosted_gps(gps);
        } else {
            *state.map_state.read().current_gps.write() = None;
        }
    }
}

fn apply_hosted_location_settings(state: &HostedState, settings: &Settings) {
    let mirrored_native = (settings.location_mode != LocationMode::WebNetwork).then(|| {
        let map_state = state.map_state.read();
        (
            searching_status_for(settings.location_mode, settings.native_location_platform),
            map_state.current_gps.read().clone(),
        )
    });
    let already_applied = state
        .applied_location_settings
        .borrow()
        .as_ref()
        .is_some_and(|applied| applied == settings);
    if !already_applied && let Some(platform) = try_get_platform_context() {
        match apply_profile_settings(&platform.location, settings) {
            Ok(()) => *state.applied_location_settings.borrow_mut() = Some(settings.clone()),
            Err(error) => {
                log::warn!("Unable to apply hosted browser location settings: {error}");
            }
        }
    }
    if let Some((status, current_gps)) = mirrored_native {
        state
            .dispatcher
            .dispatch(DispatcherEvent::LocationStatus(status.clone()));
        *state.map_state.read().location_status.write() = status;
        *state.map_state.read().current_gps.write() = current_gps;
    }
}

fn apply_chats(map_state: &MapStateHandle, conversations: Vec<PluginChatConversation>) {
    let state = map_state.read();
    let mut chat = state.chat.write();
    chat.chats.clear();
    chat.unread.clear();
    chat.seen_uids.clear();
    for conversation in conversations {
        for message in &conversation.messages {
            chat.seen_uids.insert(message.uid.clone());
        }
        if conversation.unread > 0 {
            chat.unread
                .insert(conversation.device_id.clone(), conversation.unread);
        }
        chat.chats
            .insert(conversation.device_id, conversation.messages);
    }
}

fn apply_identity_and_groups(profile: &ProfileHandle, snapshot: &PluginUiSnapshot) {
    let mut profile = profile.write();
    profile.identity.uid.clone_from(&snapshot.device_id);
    profile.identity.callsign.clone_from(&snapshot.callsign);
    profile.settings.clone_from(&snapshot.settings);
    profile.map_camera = snapshot.map_camera;
    profile.groups.entries.clear();
    for snapshot in &snapshot.groups {
        if let Ok(id) = parse_group_id(&snapshot.group.id) {
            let group = group_from_snapshot(
                id,
                &snapshot.group,
                snapshot.members.clone(),
                snapshot.audit_log.clone(),
            );
            profile.groups.entries.insert(group.name.clone(), group);
        }
    }
}

fn upsert_group(
    profile: &ProfileHandle,
    group: PluginGroup,
    members: Vec<GroupMember>,
) -> Result<(), JsValue> {
    let id = parse_group_id(&group.id)?;
    let mut profile = profile.write();
    let prior_members = profile
        .groups
        .entries
        .values()
        .find(|candidate| candidate.id == id)
        .map(|candidate| candidate.members.clone())
        .unwrap_or_default();
    let prior_audit_log = profile
        .groups
        .entries
        .values()
        .find(|candidate| candidate.id == id)
        .map(|candidate| candidate.audit_log.clone())
        .unwrap_or_default();
    profile
        .groups
        .entries
        .retain(|_, candidate| candidate.id != id);
    let group = group_from_snapshot(
        id,
        &group,
        if members.is_empty() {
            prior_members.into_values().collect()
        } else {
            members
        },
        prior_audit_log,
    );
    profile.groups.entries.insert(group.name.clone(), group);
    Ok(())
}

fn group_from_snapshot(
    id: GroupId,
    snapshot: &PluginGroup,
    members: Vec<GroupMember>,
    audit_log: Vec<GroupAuditEntry>,
) -> Group {
    Group {
        id,
        name: snapshot.name.clone(),
        protocol: snapshot.protocol,
        key_epoch: snapshot.key_epoch,
        static_group_key: None,
        owner_device_id: snapshot.owner_device_id.clone(),
        members: members
            .into_iter()
            .map(|member| (member.device_id.clone(), member))
            .collect::<BTreeMap<_, _>>(),
        audit_log,
        receive: snapshot.receive,
        send: snapshot.send,
        enabled: snapshot.enabled,
        auto_send: snapshot.auto_send,
        location_send: snapshot.location_send,
    }
}

fn map_object_info(object: PluginMapObject, own_uid: &str) -> Result<MapObjectInfo, JsValue> {
    let groups = object
        .groups
        .iter()
        .map(|group| parse_group_id(group))
        .collect::<Result<Vec<_>, _>>()?;
    let mut info = match object.payload {
        PluginMapPayload::Feature { feature } => MapObjectInfo::feature(
            feature
                .to_feature()
                .map_err(|error| JsValue::from_str(&error.message))?,
            object.created_at,
            object.sender_uid,
            groups,
            object.internal,
            0,
        ),
        PluginMapPayload::Pli {
            callsign,
            position,
            self_marker,
        } => {
            let self_marker = self_marker || (object.id == own_uid && object.sender_uid == own_uid);
            let pli = Pli {
                uid: object.id.clone(),
                callsign,
                pos: Some(Point {
                    lat: position.lat,
                    lon: position.lon,
                }),
                ts: object.updated_at,
                ..Pli::default()
            };
            if self_marker {
                MapObjectInfo::self_marker(pli, object.created_at, object.sender_uid, groups, 0)
            } else {
                MapObjectInfo::pli(
                    pli,
                    object.created_at,
                    object.sender_uid,
                    groups,
                    object.internal,
                    0,
                )
            }
        }
    };
    info.updated_at = object.updated_at;
    info.received_at = (object.received_at > 0).then_some(object.received_at);
    info.owner_plugin_id = object.owner_plugin_id;
    Ok(info)
}

fn parse_group_id(value: &str) -> Result<GroupId, JsValue> {
    u128::from_str_radix(value.trim_start_matches("0x"), 16)
        .map_err(|_| JsValue::from_str("native snapshot contains an invalid Group ID"))
}

fn js_error(label: &str, error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&format!("{label}: {error}"))
}
