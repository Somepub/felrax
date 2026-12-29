//! Runtime state types and access for the plugin system.

use super::{
    GpsLocation, HashMap, HashSet, Instant, LocationStatus, OwnedObject, PluginChatConversation,
    PluginEventContext, PluginGroup, PluginManagedPlugin, PluginMapObject, PluginPolicy,
    PluginUiProfile, PresenceRegistry, PublicationOperation, Session, discovery,
};
#[derive(Default)]
pub(super) struct HostState {
    pub(super) task_generation: u64,
    pub(super) cursor: u64,
    pub(super) policies: HashMap<String, PluginPolicy>,
    pub(super) disabled: HashSet<String>,
    pub(super) sessions: HashMap<u64, Session>,
    pub(super) groups: HashMap<String, PluginGroup>,
    pub(super) objects: HashMap<String, PluginMapObject>,
    pub(super) owners: HashMap<String, OwnedObject>,
    pub(super) pending_context: HashMap<String, PluginEventContext>,
    pub(super) publication_operations: HashMap<String, PublicationOperation>,
    pub(super) presence: PresenceRegistry,
    pub(super) inbound_invites: HashMap<String, discovery::NearbyInviteRequest>,
    pub(super) nearby_devices: HashMap<String, discovery::NearbyDevice>,
    pub(super) ui_profile: Option<PluginUiProfile>,
    pub(super) location_status: Option<LocationStatus>,
    pub(super) current_gps: Option<GpsLocation>,
    pub(super) chats: Vec<PluginChatConversation>,
    pub(super) chats_initialized: bool,
    pub(super) last_chat_refresh: Option<Instant>,
    pub(super) notified_chat_messages: HashSet<String>,
    pub(super) network_monitor_sequence: Option<u64>,
    pub(super) managed_plugins: Vec<PluginManagedPlugin>,
    pub(super) hosted_managed_plugins: Option<Vec<PluginManagedPlugin>>,
    pub(super) plugin_management_checked_at: Option<Instant>,
}
