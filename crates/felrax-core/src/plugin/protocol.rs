use crate::group::{
    discovery::{NearbyDevice, NearbyInviteRequest},
    display_group_id,
    presence::GroupPresence,
    Group, GroupMember, MemberKeyPackage,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PLUGIN_API_VERSION: u32 = 1;

pub mod capability {
    pub const GROUPS_READ: &str = "groups.read";
    pub const GROUPS_CREATE: &str = "groups.create";
    pub const GROUPS_SETTINGS_WRITE: &str = "groups.settings.write";
    pub const GROUPS_CREDENTIALS_WRITE: &str = "groups.credentials.write";
    pub const GROUPS_DELETE: &str = "groups.delete";
    pub const GROUPS_MEMBERS_READ: &str = "groups.members.read";
    pub const GROUPS_MEMBERS_MANAGE: &str = "groups.members.manage";
    pub const GROUPS_PRESENCE: &str = "groups.presence";
    pub const DISCOVERY: &str = "discovery.nearby";
    pub const MAP_OBJECTS_READ: &str = "map.objects.read";
    pub const MAP_OBJECTS_WRITE_OWN: &str = "map.objects.write.own";
    pub const MAP_OBJECTS_WRITE_ANY: &str = "map.objects.write.any";
    pub const MAP_OBJECTS_PUBLISH: &str = "map.objects.publish";
    pub const NETWORK_TRANSPORT: &str = "network.transport";

    pub const ALL: &[&str] = &[
        GROUPS_READ,
        GROUPS_CREATE,
        GROUPS_SETTINGS_WRITE,
        GROUPS_CREDENTIALS_WRITE,
        GROUPS_DELETE,
        GROUPS_MEMBERS_READ,
        GROUPS_MEMBERS_MANAGE,
        GROUPS_PRESENCE,
        DISCOVERY,
        MAP_OBJECTS_READ,
        MAP_OBJECTS_WRITE_OWN,
        MAP_OBJECTS_WRITE_ANY,
        MAP_OBJECTS_PUBLISH,
        NETWORK_TRANSPORT,
    ];
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default = "default_api_version")]
    pub api_version: u32,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

fn default_api_version() -> u32 {
    PLUGIN_API_VERSION
}

fn default_presence_ttl() -> u64 {
    90
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRequestEnvelope {
    pub request_id: String,
    #[serde(default)]
    pub session_id: Option<u64>,
    #[serde(flatten)]
    pub command: PluginCommand,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PluginCommand {
    Connect {
        plugin_id: String,
        api_version: u32,
        #[serde(default)]
        token: Option<String>,
        #[serde(default)]
        capabilities: Vec<String>,
    },
    Subscribe {
        #[serde(default)]
        groups: bool,
        #[serde(default)]
        map_objects: bool,
        #[serde(default)]
        network: bool,
        #[serde(default)]
        presence: bool,
        #[serde(default)]
        discovery: bool,
        #[serde(default)]
        include_snapshot: bool,
    },
    ListGroups,
    CreateGroup {
        name: String,
    },
    UpdateGroup {
        id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        enabled: Option<bool>,
        #[serde(default)]
        send: Option<bool>,
        #[serde(default)]
        receive: Option<bool>,
        #[serde(default)]
        auto_send: Option<bool>,
        #[serde(default)]
        location_send: Option<bool>,
    },
    RemoveGroup {
        id: String,
    },
    RotateGroupTrafficKey {
        id: String,
    },
    ListGroupMembers {
        id: String,
    },
    RemoveGroupMember {
        id: String,
        device_id: String,
    },
    SetGroupMemberRole {
        id: String,
        device_id: String,
        role: crate::group::MemberRole,
    },
    ListPendingGroupKeyPackages {
        id: String,
    },
    ApplyGroupKeyPackage {
        id: String,
        package: MemberKeyPackage,
    },
    ListNearbyDevices,
    CreateDiscoveryAnnouncement {
        discovery_id: String,
        #[serde(default)]
        display_name: Option<String>,
        #[serde(default)]
        capabilities: Vec<String>,
        expires_at: u64,
    },
    AnnounceNearbyDevice {
        device: NearbyDevice,
    },
    RemoveNearbyDevice {
        discovery_id: String,
    },
    AcceptNearbyInvite {
        encrypted_invite: String,
    },
    StageNearbyInvite {
        request: NearbyInviteRequest,
    },
    ListGroupPresence {
        id: String,
    },
    CreateGroupPresence {
        id: String,
        #[serde(default)]
        capabilities: Vec<String>,
        app_version: String,
        #[serde(default = "default_presence_ttl")]
        ttl_secs: u64,
    },
    ObserveGroupPresence {
        presence: GroupPresence,
    },
    ListMapObjects,
    CreateMapObject {
        object: PluginFeature,
        #[serde(default)]
        persistence: PluginObjectPersistence,
    },
    UpdateMapObject {
        object: PluginFeature,
        #[serde(default)]
        expected_revision: Option<u64>,
    },
    RemoveMapObject {
        id: String,
        #[serde(default)]
        expected_revision: Option<u64>,
    },
    PublishMapObject {
        id: String,
        groups: Vec<String>,
    },
    SendNetworkEnvelope {
        data_base64: String,
    },
    Heartbeat,
    Disconnect,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginResponseEnvelope {
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<u64>,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<PluginResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<PluginError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PluginResult {
    Welcome {
        api_version: u32,
        plugin_id: String,
        granted_capabilities: Vec<String>,
    },
    Subscribed {
        cursor: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        groups: Option<Vec<PluginGroup>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        map_objects: Option<Vec<PluginMapObject>>,
    },
    Groups {
        groups: Vec<PluginGroup>,
    },
    Group {
        group: PluginGroup,
    },
    GroupMembers {
        members: Vec<GroupMember>,
    },
    GroupKeyRotation {
        group: PluginGroup,
        packages: Vec<MemberKeyPackage>,
    },
    GroupKeyPackages {
        packages: Vec<MemberKeyPackage>,
    },
    NearbyDevices {
        devices: Vec<NearbyDevice>,
    },
    DiscoveryAnnouncement {
        device: NearbyDevice,
    },
    GroupPresence {
        presence: Vec<GroupPresence>,
    },
    MapObjects {
        objects: Vec<PluginMapObject>,
    },
    MapObject {
        object: PluginMapObject,
    },
    NetworkAck {
        data_base64: String,
    },
    PublishAccepted {
        operation_id: String,
    },
    Heartbeat {
        server_time: u64,
    },
    Accepted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginEventEnvelope {
    pub cursor: u64,
    #[serde(flatten)]
    pub event: PluginEvent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PluginEvent {
    GroupAdded {
        group: PluginGroup,
        context: PluginEventContext,
    },
    GroupUpdated {
        before: PluginGroup,
        group: PluginGroup,
        context: PluginEventContext,
    },
    GroupRemoved {
        group: PluginGroup,
        context: PluginEventContext,
    },
    MapObjectAdded {
        object: PluginMapObject,
        context: PluginEventContext,
    },
    MapObjectUpdated {
        before: PluginMapObject,
        object: PluginMapObject,
        context: PluginEventContext,
    },
    MapObjectRemoved {
        object: PluginMapObject,
        context: PluginEventContext,
    },
    MapObjectPublishQueued {
        operation_id: String,
        object_id: String,
        group_id: String,
        context: PluginEventContext,
    },
    MapObjectPublishDispatched {
        operation_id: String,
        object_id: String,
        group_id: String,
        transports: usize,
        context: PluginEventContext,
    },
    MapObjectPublishFailed {
        operation_id: String,
        object_id: String,
        group_id: String,
        reason: String,
        context: PluginEventContext,
    },
    NetworkEnvelope {
        data_base64: String,
    },
    NearbyDeviceUpdated {
        device: NearbyDevice,
    },
    NearbyDeviceRemoved {
        discovery_id: String,
    },
    NearbyInviteRequested {
        request: NearbyInviteRequest,
    },
    GroupPresenceUpdated {
        presence: GroupPresence,
    },
    Overflow {
        dropped: u64,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginEventContext {
    pub cause: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginGroup {
    pub id: String,
    pub name: String,
    pub receive: bool,
    pub send: bool,
    pub enabled: bool,
    pub auto_send: bool,
    pub location_send: bool,
    pub key_epoch: u64,
    pub owner_device_id: String,
    pub active_members: usize,
}

impl From<&Group> for PluginGroup {
    fn from(group: &Group) -> Self {
        Self {
            id: display_group_id(group.id),
            name: group.name.clone(),
            receive: group.receive,
            send: group.send,
            enabled: group.enabled,
            auto_send: group.auto_send,
            location_send: group.location_send,
            key_epoch: group.key_epoch,
            owner_device_id: group.owner_device_id.clone(),
            active_members: group
                .members
                .values()
                .filter(|member| member.status == crate::group::MemberStatus::Active)
                .count(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginObjectPersistence {
    #[default]
    Session,
    Persistent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginMapObject {
    pub id: String,
    pub revision: u64,
    pub created_at: u64,
    pub updated_at: u64,
    pub sender_uid: String,
    pub groups: Vec<String>,
    pub internal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_plugin_id: Option<String>,
    pub payload: PluginMapPayload,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PluginMapPayload {
    Feature {
        feature: PluginFeature,
    },
    Pli {
        callsign: String,
        position: PluginPoint,
        self_marker: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginFeature {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<PluginPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<PluginStyle>,
    pub geometry: PluginGeometry,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PluginPoint {
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<PluginColor>,
    #[serde(default)]
    pub stroke: f32,
    #[serde(default)]
    pub size: f32,
    #[serde(default)]
    pub fill: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_color: Option<PluginColor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginColor {
    pub r: u32,
    pub g: u32,
    pub b: u32,
    pub a: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PluginGeometry {
    Dot,
    Rectangle {
        width_m: f64,
        height_m: f64,
    },
    Circle {
        radius_m: f64,
    },
    Text {
        value: String,
        size: u32,
    },
    MilSymbol {
        sidc: String,
        #[serde(default)]
        text_fields: BTreeMap<String, String>,
        #[serde(default)]
        standard: u32,
    },
    MilGraphic {
        sidc: String,
        control_points: Vec<PluginPoint>,
    },
    PhosphorIcon {
        name: String,
        #[serde(default)]
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label_color: Option<PluginColor>,
        #[serde(default)]
        label_size: u32,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSessionStatus {
    pub session_id: u64,
    pub plugin_id: String,
    pub capabilities: Vec<String>,
    pub queued_events: usize,
    pub connected_at: u64,
    pub last_seen: u64,
    pub health: PluginSessionHealth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginSessionHealth {
    Healthy,
    Unresponsive,
}
