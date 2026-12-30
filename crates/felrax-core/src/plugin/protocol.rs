//! Protocol handling for the plugin system.
use crate::{
    felrax_message::MapTask,
    tasks::{Change as TaskChange, TaskRecord},
};

use crate::{
    group::{
        Group, GroupAuditEntry, GroupMember, GroupProtocol, MemberRole, MemberStatus,
        discovery::{NearbyDevice, NearbyInviteRequest},
        display_group_id,
        presence::GroupPresence,
    },
    map::ChatMessage,
    network::monitor::{
        NetworkEventWire, NetworkIngressSource, NetworkMonitorSnapshotWire, NetworkTotals,
    },
    platform::location::{GpsLocation, LocationReportState, LocationStatus},
    profile::{MapCamera, Settings},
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
    pub const LOCATION_WRITE: &str = "location.write";
    pub const MAP_OBJECTS_READ: &str = "map.objects.read";
    pub const MAP_OBJECTS_WRITE_OWN: &str = "map.objects.write.own";
    pub const MAP_OBJECTS_WRITE_ANY: &str = "map.objects.write.any";
    pub const MAP_OBJECTS_PUBLISH: &str = "map.objects.publish";
    pub const NETWORK_TRANSPORT: &str = "network.transport";
    pub const WEB_UI: &str = "web.ui";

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
        LOCATION_WRITE,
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
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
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
    GetUiSnapshot,
    UpdateUiProfile {
        callsign: String,
        settings: Box<Settings>,
        map_camera: Option<MapCamera>,
    },
    DispatchGps {
        location: GpsLocation,
    },
    CreateGroupWithMembers {
        name: String,
        device_ids: Vec<String>,
    },
    InviteGroupMember {
        id: String,
        device_id: String,
    },
    DecideNearbyInvite {
        invite_request_id: String,
        accepted: bool,
    },
    SendChatMessage {
        to_uid: String,
        text: String,
    },
    SendGroupChatMessage {
        group_id: String,
        text: String,
    },
    ClearLocalMapObjects,
    ClearNetworkMonitor,
    RefreshManagedPlugins,
    SetManagedPluginEnabled {
        plugin_id: String,
        enabled: bool,
    },
    UninstallManagedPlugin {
        plugin_id: String,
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
    ListGroupMembers {
        id: String,
    },
    ListGroupAudit {
        id: String,
    },
    RemoveGroupMember {
        id: String,
        device_id: String,
    },
    SetGroupMemberRole {
        id: String,
        device_id: String,
        role: MemberRole,
    },
    ListNearbyDevices,
    AnnounceNearbyDevice {
        device: NearbyDevice,
    },
    RemoveNearbyDevice {
        discovery_id: String,
    },
    AcceptNearbyInvite {
        request: Box<NearbyInviteRequest>,
    },
    StageNearbyInvite {
        request: Box<NearbyInviteRequest>,
    },
    ListGroupPresence {
        id: String,
    },
    ObserveGroupPresence {
        presence: GroupPresence,
    },
    ListDroneFeeds,
    UpsertDroneFeed {
        feed: super::DroneFeed,
    },
    RemoveDroneFeed {
        id: String,
    },
    SyncDroneFeeds {
        feeds: Vec<super::DroneFeed>,
    },
    OpenMapTasks {
        #[serde(default)]
        external_reference: Option<String>,
        #[serde(default)]
        mode: PluginTaskUiMode,
    },
    ApplyHostedTask {
        change: TaskChange,
        groups: std::collections::BTreeSet<String>,
    },
    CreateMapTask {
        task: MapTask,
    },
    GetMapTask {
        id: String,
    },
    UpdateMapTask {
        task: MapTask,
    },
    RemoveMapTask {
        id: String,
        expected_revision: u64,
    },
    PublishMapTask {
        id: String,
        groups: Vec<String>,
        expected_revision: u64,
    },
    ListMapTasks {
        #[serde(default)]
        external_reference: Option<String>,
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
        source: NetworkIngressSource,
    },
    SendNetworkEnvelopes {
        data_base64: Vec<String>,
        source: NetworkIngressSource,
    },
    ReportReplayStatus {
        active: bool,
        scanned: u64,
        total: u64,
        #[serde(default)]
        server_total: u64,
    },
    ServerAccess,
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
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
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
    UiSnapshot {
        snapshot: Box<PluginUiSnapshot>,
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
    GroupAudit {
        entries: Vec<GroupAuditEntry>,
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
    DroneFeeds {
        feeds: Vec<super::DroneFeed>,
    },
    MapTasks {
        tasks: Vec<TaskRecord>,
    },
    MapTask {
        task: Box<TaskRecord>,
    },
    MapObjects {
        objects: Vec<PluginMapObject>,
    },
    MapObject {
        object: Box<PluginMapObject>,
    },
    NetworkAck {
        data_base64: String,
    },
    PublishAccepted {
        operation_id: String,
    },
    ServerAccess {
        groups: Vec<String>,
        device_key: String,
        device_auth: String,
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
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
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
    MapTasksChanged,
    MapObjectAdded {
        object: Box<PluginMapObject>,
        context: PluginEventContext,
    },
    MapObjectUpdated {
        before: Box<PluginMapObject>,
        object: Box<PluginMapObject>,
        context: PluginEventContext,
    },
    MapObjectRemoved {
        object: Box<PluginMapObject>,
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
    NearbyInviteUpdated {
        invite: Box<NearbyInviteRequest>,
    },
    NearbyInviteRemoved {
        request_id: String,
    },
    GroupPresenceUpdated {
        presence: GroupPresence,
    },
    UiProfileUpdated {
        profile: Box<PluginUiProfile>,
    },
    LocationUpdated {
        status: LocationStatus,
        current_gps: Option<GpsLocation>,
    },
    ChatUpdated {
        chats: Vec<PluginChatConversation>,
    },
    NetworkMonitorEvent {
        event: NetworkEventWire,
        totals: NetworkTotals,
    },
    NetworkMonitorReset {
        snapshot: NetworkMonitorSnapshotWire,
    },
    PluginManagementUpdated {
        plugins: Vec<PluginManagedPlugin>,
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
    #[serde(default)]
    pub protocol: GroupProtocol,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginGroupSnapshot {
    #[serde(flatten)]
    pub group: PluginGroup,
    pub members: Vec<GroupMember>,
    pub audit_log: Vec<GroupAuditEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginUiSnapshot {
    pub device_id: String,
    pub callsign: String,
    pub settings: Settings,
    pub map_camera: Option<MapCamera>,
    pub location_status: LocationStatus,
    pub location_report: LocationReportState,
    pub current_gps: Option<GpsLocation>,
    pub groups: Vec<PluginGroupSnapshot>,
    pub map_objects: Vec<PluginMapObject>,
    #[serde(default)]
    pub tasks: Vec<TaskRecord>,
    pub nearby_devices: Vec<NearbyDevice>,
    pub pending_invites: Vec<NearbyInviteRequest>,
    pub chats: Vec<PluginChatConversation>,
    pub network_monitor: NetworkMonitorSnapshotWire,
    pub plugins: Vec<PluginManagedPlugin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginChatConversation {
    pub device_id: String,
    pub messages: Vec<ChatMessage>,
    pub unread: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginManagedState {
    Stopped,
    Starting,
    Running,
    Unresponsive,
    Crashed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManagedPlugin {
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    pub capabilities: Vec<String>,
    pub development: bool,
    pub enabled: bool,
    pub state: PluginManagedState,
    pub detail: Option<String>,
    pub sessions: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginUiProfile {
    pub device_id: String,
    pub callsign: String,
    pub settings: Settings,
    pub map_camera: Option<MapCamera>,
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
                .filter(|member| member.status == MemberStatus::Active)
                .count(),
            protocol: group.protocol,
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
    pub received_at: u64,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginTaskUiMode {
    #[default]
    Browse,
    Create,
    SelectLocation,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginLineStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
    DashDot,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginStyle {
    #[serde(default)]
    pub line_style: PluginLineStyle,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginMarkerRoute {
    pub marker_uid: String,
    pub speed_kmh: u32,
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
    Ellipse {
        width_m: f64,
        height_m: f64,
        #[serde(default)]
        rotation_degrees: f64,
    },
    Shape {
        points: Vec<PluginPoint>,
    },
    Freehand {
        points: Vec<PluginPoint>,
    },
    Line {
        points: Vec<PluginPoint>,
    },
    DottedLine {
        points: Vec<PluginPoint>,
    },
    Text {
        value: String,
        size: u32,
    },
    MilSymbol {
        sidc: String,
        #[serde(default)]
        text_fields: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outline: Option<bool>,
    },
    MilGraphic {
        sidc: String,
        control_points: Vec<PluginPoint>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<PluginMarkerRoute>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        drawing_resolution: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<f64>,
    },
    PhosphorIcon {
        name: String,
        #[serde(default)]
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label_color: Option<PluginColor>,
        #[serde(default)]
        label_size: u32,
        #[serde(default)]
        size_points: u32,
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
