//! Plugin protocol, permissions, commands, and session state.

mod drone_feed;
mod geometry;
mod group_commands;
mod maintenance;
mod map_object_commands;
mod observe;
mod permissions;
mod protocol;
mod requests;
mod session;
mod state;
mod ui_commands;

#[cfg(test)]
mod tests;

use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    group::{GroupId, GroupProtocol, discovery, presence::PresenceRegistry},
    map::{FeatureInput, MapStateHandle},
    network::bus::{NetworkBus, PublishUpdate},
    notifications::{NotificationCenter, NotificationCenterHandle},
    platform::location::{GpsLocation, LocationStatus},
    profile::ProfileStoreHandle,
    time::now_ts,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
pub(crate) use drone_feed::is_uav_sidc;
pub use drone_feed::{
    DRONE_UAV_SIDC, DroneFeed, symbol_object_id as drone_symbol_object_id,
    trail_object_id as drone_trail_object_id,
};
use parking_lot::Mutex;
use permissions::{plugin_error, require};
pub use protocol::{
    PLUGIN_API_VERSION, PluginChatConversation, PluginColor, PluginCommand, PluginError,
    PluginEvent, PluginEventContext, PluginEventEnvelope, PluginFeature, PluginGeometry,
    PluginGroup, PluginGroupSnapshot, PluginLineStyle, PluginManagedPlugin, PluginManagedState,
    PluginManifest, PluginMapObject, PluginMapPayload, PluginMarkerRoute, PluginObjectPersistence,
    PluginPoint, PluginRequestEnvelope, PluginResponseEnvelope, PluginResult, PluginSessionHealth,
    PluginSessionStatus, PluginStyle, PluginTaskUiMode, PluginUiProfile, PluginUiSnapshot,
    capability,
};
use session::{OwnedObject, PluginPolicy, PublicationOperation, Session};
use state::HostState;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use web_time::{Duration, Instant};

const MAX_SESSION_EVENTS: usize = 4_096;
const SESSION_UNRESPONSIVE_AFTER: Duration = Duration::from_secs(30);
const MAX_SESSION_ID: u64 = (1 << 53) - 1;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisteredPlugin {
    pub plugin_id: String,
    pub capabilities: Vec<String>,
    pub enabled: bool,
    pub connected: bool,
}

pub struct PluginHost {
    profile_store: ProfileStoreHandle,
    map_state: MapStateHandle,
    dispatcher: DispatcherHandle,
    network: Arc<NetworkBus>,
    discovery: discovery::DiscoveryServiceHandle,
    notifications: NotificationCenterHandle,
    publication_tx: crossbeam_channel::Sender<PublishUpdate>,
    publication_rx: crossbeam_channel::Receiver<PublishUpdate>,
    local_discovery: AtomicBool,
    default_group_protocol: Mutex<GroupProtocol>,
    plugin_started_at: Mutex<HashMap<String, Instant>>,
    state: Mutex<HostState>,
}

impl PluginHost {
    pub fn new(
        profile_store: ProfileStoreHandle,
        map_state: MapStateHandle,
        dispatcher: DispatcherHandle,
        network: Arc<NetworkBus>,
    ) -> Arc<Self> {
        let discovery = Arc::new(discovery::DiscoveryService::new(network.clone()));
        Self::new_with_discovery(profile_store, map_state, dispatcher, network, discovery)
    }

    pub fn new_with_discovery(
        profile_store: ProfileStoreHandle,
        map_state: MapStateHandle,
        dispatcher: DispatcherHandle,
        network: Arc<NetworkBus>,
        discovery: discovery::DiscoveryServiceHandle,
    ) -> Arc<Self> {
        let (publication_tx, publication_rx) = crossbeam_channel::unbounded();
        let notifications = Arc::new(NotificationCenter::default());
        let host = Arc::new(Self {
            profile_store,
            map_state,
            dispatcher,
            network,
            discovery,
            notifications,
            publication_tx,
            publication_rx,
            local_discovery: AtomicBool::new(true),
            default_group_protocol: Mutex::new(GroupProtocol::StaticGroupKey),
            plugin_started_at: Mutex::new(HashMap::new()),
            state: Mutex::new(HostState::default()),
        });
        host.refresh_observed_state();
        host
    }

    pub fn notifications(&self) -> NotificationCenterHandle {
        self.notifications.clone()
    }

    pub(crate) fn mark_plugin_started(&self, plugin_id: &str) {
        self.plugin_started_at
            .lock()
            .insert(plugin_id.to_owned(), Instant::now());
    }

    pub(crate) fn clear_plugin_started(&self, plugin_id: &str) {
        self.plugin_started_at.lock().remove(plugin_id);
    }

    pub(crate) fn plugin_started_at(&self, plugin_id: &str) -> Option<Instant> {
        self.plugin_started_at.lock().get(plugin_id).copied()
    }

    pub fn set_local_discovery(&self, enabled: bool) {
        self.local_discovery.store(enabled, Ordering::Release);
    }

    pub fn set_default_group_protocol(&self, protocol: GroupProtocol) {
        *self.default_group_protocol.lock() = protocol;
    }

    pub fn default_group_protocol(&self) -> GroupProtocol {
        *self.default_group_protocol.lock()
    }

    pub fn register_plugin(
        &self,
        plugin_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = String>,
        token: Option<String>,
    ) {
        let capabilities = capabilities
            .into_iter()
            .filter(|capability| capability::ALL.contains(&capability.as_str()))
            .collect();
        self.state.lock().policies.insert(
            plugin_id.into(),
            PluginPolicy {
                capabilities,
                token,
            },
        );
    }

    pub fn register_trusted_plugin(
        &self,
        plugin_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = String>,
    ) {
        let capabilities = capabilities
            .into_iter()
            .filter(|capability| capability::ALL.contains(&capability.as_str()))
            .collect();
        self.register_trusted_capabilities(plugin_id, capabilities);
    }

    pub fn register_trusted_web_plugin(
        &self,
        plugin_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = String>,
    ) {
        let mut capabilities = capabilities
            .into_iter()
            .filter(|capability| capability::ALL.contains(&capability.as_str()))
            .collect::<BTreeSet<_>>();
        capabilities.insert(capability::WEB_UI.to_owned());
        self.register_trusted_capabilities(plugin_id, capabilities);
    }

    fn register_trusted_capabilities(
        &self,
        plugin_id: impl Into<String>,
        capabilities: BTreeSet<String>,
    ) {
        self.state.lock().policies.insert(
            plugin_id.into(),
            PluginPolicy {
                capabilities,
                token: None,
            },
        );
    }

    pub fn registered_plugins(&self) -> Vec<RegisteredPlugin> {
        let state = self.state.lock();
        let mut plugins = state
            .policies
            .iter()
            .map(|(plugin_id, policy)| RegisteredPlugin {
                plugin_id: plugin_id.clone(),
                capabilities: policy.capabilities.iter().cloned().collect(),
                enabled: !state.disabled.contains(plugin_id),
                connected: state
                    .sessions
                    .values()
                    .any(|session| &session.plugin_id == plugin_id),
            })
            .collect::<Vec<_>>();
        plugins.sort_by(|left, right| left.plugin_id.cmp(&right.plugin_id));
        plugins
    }

    pub fn set_hosted_managed_plugins(&self, plugins: Vec<PluginManagedPlugin>) {
        self.state.lock().hosted_managed_plugins = Some(plugins);
    }

    pub fn is_plugin_enabled(&self, plugin_id: &str) -> bool {
        !self.state.lock().disabled.contains(plugin_id)
    }

    pub fn set_plugin_enabled(&self, plugin_id: &str, enabled: bool) {
        {
            let mut state = self.state.lock();
            if enabled {
                state.disabled.remove(plugin_id);
            } else {
                state.disabled.insert(plugin_id.to_owned());
            }
        }
        if !enabled {
            log::info!("disabling plugin {plugin_id}; dropping its sessions");
            self.disconnect_plugin_sessions(plugin_id);
        }
    }

    pub fn handle_json(&self, bytes: &[u8]) -> Vec<u8> {
        let request = match serde_json::from_slice::<PluginRequestEnvelope>(bytes) {
            Ok(request) => request,
            Err(error) => {
                return serde_json::to_vec(&PluginResponseEnvelope {
                    request_id: String::new(),
                    session_id: None,
                    ok: false,
                    result: None,
                    error: Some(PluginError {
                        code: "invalidRequest".to_owned(),
                        message: error.to_string(),
                    }),
                })
                .unwrap_or_default();
            }
        };
        serde_json::to_vec(&self.handle(request)).unwrap_or_default()
    }

    pub fn poll_json(&self, session_id: u64) -> Option<Vec<u8>> {
        let network_events = {
            let mut state = self.state.lock();
            let session = state.sessions.get_mut(&session_id)?;
            session.last_seen = now_seconds();
            session.last_seen_at = Instant::now();
            session.network_events.clone()
        };
        if let Some(receiver) = network_events {
            self.network.flush_transport(session_id);
            if let Ok(bytes) = receiver.try_recv() {
                let event = {
                    let mut state = self.state.lock();
                    state.cursor = state.cursor.saturating_add(1);
                    PluginEventEnvelope {
                        cursor: state.cursor,
                        event: PluginEvent::NetworkEnvelope {
                            data_base64: BASE64.encode(bytes),
                        },
                    }
                };
                return serde_json::to_vec(&event).ok();
            }
        }

        let event = {
            let mut state = self.state.lock();
            let session = state.sessions.get_mut(&session_id)?;
            session.events.pop_front()?
        };
        serde_json::to_vec(&event).ok()
    }

    pub fn has_session(&self, session_id: u64) -> bool {
        self.state.lock().sessions.contains_key(&session_id)
    }

    pub fn wait_json(&self, session_id: u64, timeout: std::time::Duration) -> Option<Vec<u8>> {
        let (event_signal, observed) = {
            let mut state = self.state.lock();
            let session = state.sessions.get_mut(&session_id)?;
            session.last_seen = now_seconds();
            session.last_seen_at = Instant::now();
            let signal = session.event_signal.clone();
            let observed = signal.generation();
            (signal, observed)
        };

        if let Some(event) = self.poll_json(session_id) {
            return Some(event);
        }

        if !event_signal.wait_for_change(observed, timeout) {
            return None;
        }

        self.poll_json(session_id)
    }

    pub fn statuses(&self) -> Vec<PluginSessionStatus> {
        self.state
            .lock()
            .sessions
            .iter()
            .map(|(session_id, session)| PluginSessionStatus {
                session_id: *session_id,
                plugin_id: session.plugin_id.clone(),
                capabilities: session.capabilities.iter().cloned().collect(),
                queued_events: session.events.len(),
                connected_at: session.connected_at,
                last_seen: session.last_seen,
                health: if session.last_seen_at.elapsed() > SESSION_UNRESPONSIVE_AFTER {
                    PluginSessionHealth::Unresponsive
                } else {
                    PluginSessionHealth::Healthy
                },
            })
            .collect()
    }

    pub fn disconnect(&self, session_id: u64) {
        self.network.unregister_transport(session_id);
        let session = self.state.lock().sessions.remove(&session_id);
        let Some(session) = session else {
            return;
        };
        session.event_signal.notify();
        let plugin_id = session.plugin_id;
        // Session-owned objects disappear with their session. Persistent plugin
        // objects retain ownership metadata and are intentionally not removed here.
        let session_objects = self
            .state
            .lock()
            .owners
            .iter()
            .filter(|(_, owner)| {
                owner.session_id == session_id
                    && owner.persistence == PluginObjectPersistence::Session
            })
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in session_objects {
            self.state.lock().pending_context.insert(
                id.clone(),
                PluginEventContext {
                    cause: "pluginDisconnected".to_owned(),
                    plugin_id: Some(plugin_id.clone()),
                    request_id: None,
                },
            );
            self.dispatcher
                .dispatch_feature(FeatureInput::Remove { uid: id });
        }
    }

    pub fn disconnect_plugin(&self, plugin_id: &str) {
        self.disconnect_plugin_sessions(plugin_id);
        self.state.lock().policies.remove(plugin_id);
    }

    pub fn disconnect_plugin_sessions(&self, plugin_id: &str) {
        let sessions = self
            .state
            .lock()
            .sessions
            .iter()
            .filter(|(_, session)| session.plugin_id == plugin_id)
            .map(|(session_id, _)| *session_id)
            .collect::<Vec<_>>();
        for session_id in sessions {
            self.disconnect(session_id);
        }
    }
}

fn context(plugin_id: &str, request_id: &str) -> PluginEventContext {
    PluginEventContext {
        cause: "plugin".to_owned(),
        plugin_id: Some(plugin_id.to_owned()),
        request_id: Some(request_id.to_owned()),
    }
}

fn system_context() -> PluginEventContext {
    PluginEventContext {
        cause: "system".to_owned(),
        ..Default::default()
    }
}

fn now_seconds() -> u64 {
    now_ts().seconds.max(0) as u64
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parse_group_id(value: &str) -> Result<GroupId, PluginError> {
    u128::from_str_radix(value.trim_start_matches("0x"), 16).map_err(|_| {
        plugin_error(
            "invalidGroupId",
            "group ID must be 32 hexadecimal characters",
        )
    })
}

fn namespaced_id(plugin_id: &str, local_id: &str) -> Result<String, PluginError> {
    let local_id = local_id.trim();
    if local_id.is_empty() {
        return Err(plugin_error("invalidObjectId", "map object ID is required"));
    }
    let prefix = format!("{plugin_id}:");
    if local_id.contains(':') && !local_id.starts_with(&prefix) {
        return Err(plugin_error(
            "invalidObjectId",
            "plugin map object IDs must use the plugin namespace",
        ));
    }
    Ok(if local_id.starts_with(&prefix) {
        local_id.to_owned()
    } else {
        format!("{prefix}{local_id}")
    })
}

fn namespaced_or_absolute_id(plugin_id: &str, id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("{plugin_id}:{id}")
    }
}
