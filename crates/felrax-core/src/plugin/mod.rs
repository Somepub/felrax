mod geometry;
mod group_commands;
mod map_object_commands;
mod observe;
mod protocol;
mod ui_commands;

use crate::{
    dispatcher::DispatcherHandle,
    felrax_discovery::discovery_packet::Body,
    group::{GroupId, GroupProtocol, GroupProtocolConfig, discovery, presence::PresenceRegistry},
    map::{FeatureInput, MapStateHandle},
    network::bus::{NetworkBus, PublishUpdate},
    notifications::{NotificationCenter, NotificationCenterHandle},
    profile::{LocationMode, ProfileStoreHandle},
    time::{self, now_ts},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use parking_lot::{Condvar, Mutex};
pub use protocol::*;
use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use web_time::{Duration, Instant};

const MAX_SESSION_EVENTS: usize = 4_096;
const SESSION_UNRESPONSIVE_AFTER: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
struct EventSignal {
    generation: AtomicU64,
    wait_lock: Mutex<()>,
    changed: Condvar,
}

impl EventSignal {
    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    fn notify(&self) {
        self.generation.fetch_add(1, Ordering::Release);
        self.changed.notify_all();
    }

    fn wait_for_change(&self, observed: u64, timeout: std::time::Duration) -> bool {
        if self.generation() != observed {
            return true;
        }
        let mut guard = self.wait_lock.lock();
        if self.generation() != observed {
            return true;
        }
        self.changed.wait_for(&mut guard, timeout);
        self.generation() != observed
    }
}

#[derive(Debug, Clone)]
struct PluginPolicy {
    capabilities: BTreeSet<String>,
    token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisteredPlugin {
    pub plugin_id: String,
    pub capabilities: Vec<String>,
    pub enabled: bool,
    pub connected: bool,
}

#[derive(Debug)]
struct Session {
    plugin_id: String,
    capabilities: BTreeSet<String>,
    groups: bool,
    map_objects: bool,
    network: bool,
    presence: bool,
    discovery: bool,
    network_events: Option<crossbeam_channel::Receiver<Vec<u8>>>,
    event_signal: Arc<EventSignal>,
    events: VecDeque<PluginEventEnvelope>,
    dropped: u64,
    connected_at: u64,
    last_seen: u64,
    last_seen_at: Instant,
}

#[derive(Debug, Clone)]
struct OwnedObject {
    plugin_id: String,
    session_id: u64,
    persistence: PluginObjectPersistence,
}

#[derive(Debug)]
struct PublicationOperation {
    context: PluginEventContext,
    pending_groups: BTreeSet<GroupId>,
}

#[derive(Default)]
struct HostState {
    next_session_id: u64,
    cursor: u64,
    policies: HashMap<String, PluginPolicy>,
    disabled: HashSet<String>,
    sessions: HashMap<u64, Session>,
    groups: HashMap<String, PluginGroup>,
    objects: HashMap<String, PluginMapObject>,
    owners: HashMap<String, OwnedObject>,
    pending_context: HashMap<String, PluginEventContext>,
    publication_operations: HashMap<String, PublicationOperation>,
    presence: PresenceRegistry,
    inbound_invites: HashMap<String, discovery::NearbyInviteRequest>,
    nearby_devices: HashMap<String, discovery::NearbyDevice>,
    ui_profile: Option<PluginUiProfile>,
    location_status: Option<crate::platform::gps::LocationStatus>,
    current_gps: Option<crate::platform::gps::GpsLocation>,
    chats: Vec<PluginChatConversation>,
    chats_initialized: bool,
    last_chat_refresh: Option<Instant>,
    notified_chat_messages: HashSet<String>,
    network_monitor_sequence: Option<u64>,
    managed_plugins: Vec<PluginManagedPlugin>,
    hosted_managed_plugins: Option<Vec<PluginManagedPlugin>>,
    plugin_management_checked_at: Option<Instant>,
}

pub struct PluginHost {
    profile_store: ProfileStoreHandle,
    map_state: MapStateHandle,
    dispatcher: DispatcherHandle,
    network: Arc<NetworkBus>,
    notifications: NotificationCenterHandle,
    publication_tx: crossbeam_channel::Sender<PublishUpdate>,
    publication_rx: crossbeam_channel::Receiver<PublishUpdate>,
    local_discovery: AtomicBool,
    default_group_protocol: Mutex<GroupProtocol>,
    group_protocols: Mutex<GroupProtocolConfig>,
    state: Mutex<HostState>,
}

impl PluginHost {
    pub fn new(
        profile_store: ProfileStoreHandle,
        map_state: MapStateHandle,
        dispatcher: DispatcherHandle,
        network: Arc<NetworkBus>,
    ) -> Arc<Self> {
        let (publication_tx, publication_rx) = crossbeam_channel::unbounded();
        let notifications = Arc::new(NotificationCenter::default());
        let host = Arc::new(Self {
            profile_store,
            map_state,
            dispatcher,
            network,
            notifications,
            publication_tx,
            publication_rx,
            local_discovery: AtomicBool::new(true),
            default_group_protocol: Mutex::new(GroupProtocol::Mls),
            group_protocols: Mutex::new(GroupProtocolConfig::default()),
            state: Mutex::new(HostState::default()),
        });
        host.refresh_observed_state();
        host
    }

    pub fn notifications(&self) -> NotificationCenterHandle {
        self.notifications.clone()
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

    pub fn set_group_protocol_config(&self, config: GroupProtocolConfig) {
        *self.group_protocols.lock() = config;
    }

    pub fn group_protocol_config(&self) -> GroupProtocolConfig {
        *self.group_protocols.lock()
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

    pub fn refresh(&self) {
        self.refresh_observed_state();
        self.maintain();
    }

    pub(crate) fn refresh_observed_state(&self) {
        self.refresh_ui_profile();
        self.refresh_location_status();
        self.refresh_groups();
        self.refresh_map_objects();
        self.refresh_chats();
        self.refresh_network_monitor();
        self.refresh_plugin_management();
    }

    pub(crate) fn refresh_chats(&self) {
        if !self.has_web_ui_session() {
            let mut state = self.state.lock();
            if state
                .last_chat_refresh
                .is_some_and(|last| last.elapsed() < Duration::from_millis(500))
            {
                return;
            }
            state.last_chat_refresh = Some(Instant::now());
        }
        let current = self.chat_snapshot();
        let changed = {
            let mut state = self.state.lock();
            let changed = state.chats != current;
            state.chats.clone_from(&current);
            let should_publish = state.chats_initialized && changed;
            state.chats_initialized = true;
            should_publish
        };
        if changed {
            self.publish(PluginEvent::ChatUpdated { chats: current });
        }
    }

    pub(crate) fn refresh_network_monitor(&self) {
        if !self.has_web_ui_session() {
            return;
        }
        let snapshot = self.network.monitor().wire_snapshot();
        let Some(last_sequence) = snapshot.events.last().map(|event| event.sequence) else {
            return;
        };
        let previous = {
            let mut state = self.state.lock();
            let previous = state.network_monitor_sequence;
            state.network_monitor_sequence = Some(last_sequence);
            previous
        };
        for event in snapshot
            .events
            .into_iter()
            .filter(|event| previous.is_none_or(|previous| event.sequence > previous))
        {
            self.publish(PluginEvent::NetworkMonitorEvent {
                event,
                totals: snapshot.totals,
            });
        }
    }

    pub(crate) fn refresh_plugin_management(&self) {
        self.refresh_plugin_management_inner(false);
    }

    pub(crate) fn refresh_plugin_management_now(&self) {
        self.refresh_plugin_management_inner(true);
    }

    fn refresh_plugin_management_inner(&self, force: bool) {
        if !self.has_web_ui_session() {
            return;
        }
        {
            let mut state = self.state.lock();
            if !force
                && state
                    .plugin_management_checked_at
                    .is_some_and(|checked| checked.elapsed() < Duration::from_secs(1))
            {
                return;
            }
            state.plugin_management_checked_at = Some(Instant::now());
        }
        let current = self.managed_plugins();
        let changed = {
            let mut state = self.state.lock();
            let changed = state.managed_plugins != current;
            state.managed_plugins.clone_from(&current);
            changed
        };
        if changed {
            self.publish(PluginEvent::PluginManagementUpdated { plugins: current });
        }
    }

    fn has_web_ui_session(&self) -> bool {
        self.state
            .lock()
            .sessions
            .values()
            .any(|session| session.capabilities.contains(capability::WEB_UI))
    }

    fn refresh_ui_profile(&self) {
        let profile = self.profile_store.profile();
        let profile = profile.read();
        let mut settings = profile.settings.clone();
        settings.apply_platform_location_capabilities();
        let current = PluginUiProfile {
            device_id: profile.identity.uid.clone(),
            callsign: profile.identity.callsign.clone(),
            settings,
            map_camera: profile.map_camera,
        };
        drop(profile);
        let changed = {
            let mut state = self.state.lock();
            let changed = state.ui_profile.as_ref() != Some(&current);
            state.ui_profile = Some(current.clone());
            changed
        };
        if changed {
            self.publish(PluginEvent::UiProfileUpdated { profile: current });
        }
    }

    fn refresh_location_status(&self) {
        if !self.has_web_ui_session() {
            return;
        }
        let (status, current_gps) = {
            let map_state = self.map_state.read();
            (
                map_state.location_status.read().clone(),
                map_state.current_gps.read().clone(),
            )
        };
        let changed = {
            let mut state = self.state.lock();
            let changed =
                state.location_status.as_ref() != Some(&status) || state.current_gps != current_gps;
            state.location_status = Some(status.clone());
            state.current_gps.clone_from(&current_gps);
            changed
        };
        if changed {
            self.publish(PluginEvent::LocationUpdated {
                status,
                current_gps,
            });
        }
    }

    pub(crate) fn maintain(&self) {
        self.refresh_publications();
        self.refresh_inbound_invites();
        self.refresh_nearby_devices();
        let now = time::now_ts().seconds.max(0) as u64;
        #[cfg(not(test))]
        if self.local_discovery.load(Ordering::Acquire) {
            let profile = self.profile_store.profile();
            let profile = profile.read();
            let manual_location = self
                .map_state
                .read()
                .current_gps
                .read()
                .as_ref()
                .is_some_and(|gps| gps.origin == crate::platform::gps::GpsOrigin::Manual);
            discovery::maintain_local(
                &profile.identity,
                &profile.groups,
                profile.settings.location_enabled || manual_location,
                now,
            );
        }
        for request in discovery::retry_key_package_requests(now) {
            discovery::publish_packet(Body::KeyPackageRequest(request));
        }
    }

    fn refresh_nearby_devices(&self) {
        let now = time::now_ts().seconds.max(0) as u64;
        let current = discovery::visible(now)
            .into_iter()
            .map(|device| (device.discovery_id.clone(), device))
            .collect::<HashMap<_, _>>();
        let events = {
            let mut state = self.state.lock();
            let mut events = current
                .iter()
                .filter(|(id, device)| state.nearby_devices.get(*id) != Some(*device))
                .map(|(_, device)| PluginEvent::NearbyDeviceUpdated {
                    device: device.clone(),
                })
                .collect::<Vec<_>>();
            events.extend(
                state
                    .nearby_devices
                    .keys()
                    .filter(|id| !current.contains_key(*id))
                    .map(|discovery_id| PluginEvent::NearbyDeviceRemoved {
                        discovery_id: discovery_id.clone(),
                    }),
            );
            state.nearby_devices = current;
            events
        };
        for event in events {
            self.publish(event);
        }
    }

    fn refresh_inbound_invites(&self) {
        let current = discovery::pending_inbound_invites()
            .into_iter()
            .map(|invite| (invite.request_id.clone(), invite))
            .collect::<HashMap<_, _>>();
        let events = {
            let mut state = self.state.lock();
            let mut events = current
                .iter()
                .filter(|(id, invite)| state.inbound_invites.get(*id) != Some(*invite))
                .map(|(_, invite)| PluginEvent::NearbyInviteUpdated {
                    invite: invite.clone(),
                })
                .collect::<Vec<_>>();
            events.extend(
                state
                    .inbound_invites
                    .keys()
                    .filter(|id| !current.contains_key(*id))
                    .map(|request_id| PluginEvent::NearbyInviteRemoved {
                        request_id: request_id.clone(),
                    }),
            );
            state.inbound_invites = current;
            events
        };
        for event in events {
            self.publish(event);
        }
    }

    fn handle(&self, request: PluginRequestEnvelope) -> PluginResponseEnvelope {
        self.maintain();
        let request_id = request.request_id.clone();
        let session_id = request.session_id;
        let result = match request.command {
            PluginCommand::Connect {
                plugin_id,
                api_version,
                token,
                capabilities,
            } => self.connect(plugin_id, api_version, token, capabilities),
            command => {
                let session_id = session_id.ok_or_else(|| {
                    plugin_error("notConnected", "connect is required before plugin commands")
                });
                session_id
                    .and_then(|session_id| self.handle_session(session_id, &request_id, command))
            }
        };

        match result {
            Ok((response_session_id, result)) => PluginResponseEnvelope {
                request_id,
                session_id: Some(response_session_id),
                ok: true,
                result: Some(result),
                error: None,
            },
            Err(error) => PluginResponseEnvelope {
                request_id,
                session_id,
                ok: false,
                result: None,
                error: Some(error),
            },
        }
    }

    fn connect(
        &self,
        plugin_id: String,
        api_version: u32,
        token: Option<String>,
        requested: Vec<String>,
    ) -> Result<(u64, PluginResult), PluginError> {
        if api_version != PLUGIN_API_VERSION {
            return Err(plugin_error(
                "unsupportedApiVersion",
                format!("host supports plugin API {PLUGIN_API_VERSION}, requested {api_version}"),
            ));
        }

        let policy = self
            .state
            .lock()
            .policies
            .get(&plugin_id)
            .cloned()
            .ok_or_else(|| {
                plugin_error(
                    "pluginNotRegistered",
                    "plugin is not registered with the host",
                )
            })?;
        if self.state.lock().disabled.contains(&plugin_id) {
            return Err(plugin_error(
                "pluginDisabled",
                "plugin is disabled on this device",
            ));
        }
        if policy.token.is_some() && policy.token != token {
            return Err(plugin_error(
                "authenticationFailed",
                "plugin launch token is invalid",
            ));
        }
        let requested = requested.into_iter().collect::<BTreeSet<_>>();
        let granted = requested
            .intersection(&policy.capabilities)
            .cloned()
            .collect::<BTreeSet<_>>();
        self.disconnect_plugin_sessions(&plugin_id);
        let mut state = self.state.lock();
        state.next_session_id = state.next_session_id.saturating_add(1).max(1);
        let session_id = state.next_session_id;
        let connected_at = now_seconds();
        let connected_at_instant = Instant::now();
        state.sessions.insert(
            session_id,
            Session {
                plugin_id: plugin_id.clone(),
                capabilities: granted.clone(),
                groups: false,
                map_objects: false,
                network: false,
                presence: false,
                discovery: false,
                network_events: None,
                event_signal: Arc::new(EventSignal::default()),
                events: VecDeque::new(),
                dropped: 0,
                connected_at,
                last_seen: connected_at,
                last_seen_at: connected_at_instant,
            },
        );
        Ok((
            session_id,
            PluginResult::Welcome {
                api_version: PLUGIN_API_VERSION,
                plugin_id,
                granted_capabilities: granted.into_iter().collect(),
            },
        ))
    }

    fn handle_session(
        &self,
        session_id: u64,
        request_id: &str,
        command: PluginCommand,
    ) -> Result<(u64, PluginResult), PluginError> {
        let (plugin_id, capabilities) = {
            let mut state = self.state.lock();
            let session = state
                .sessions
                .get_mut(&session_id)
                .ok_or_else(|| plugin_error("invalidSession", "plugin session does not exist"))?;
            session.last_seen = now_seconds();
            session.last_seen_at = Instant::now();
            (session.plugin_id.clone(), session.capabilities.clone())
        };

        let result = match command {
            PluginCommand::Subscribe {
                groups,
                map_objects,
                network,
                presence,
                discovery,
                include_snapshot,
            } => {
                if groups {
                    require(&capabilities, capability::GROUPS_READ)?;
                }
                if map_objects {
                    require(&capabilities, capability::MAP_OBJECTS_READ)?;
                }
                if network {
                    require(&capabilities, capability::NETWORK_TRANSPORT)?;
                }
                if presence {
                    require(&capabilities, capability::GROUPS_PRESENCE)?;
                }
                if discovery {
                    require(&capabilities, capability::DISCOVERY)?;
                }
                let mut state = self.state.lock();
                let snapshot_groups = include_snapshot
                    .then(|| state.groups.values().cloned().collect::<Vec<_>>())
                    .filter(|_| groups);
                let snapshot_objects = include_snapshot
                    .then(|| state.objects.values().cloned().collect::<Vec<_>>())
                    .filter(|_| map_objects);
                let cursor = state.cursor;
                let Some(session) = state.sessions.get_mut(&session_id) else {
                    return Err(plugin_error(
                        "sessionNotFound",
                        "plugin session does not exist",
                    ));
                };
                session.groups = groups;
                session.map_objects = map_objects;
                if network && session.network_events.is_none() {
                    let signal = session.event_signal.clone();
                    session.network_events = Some(self.network.register_transport_with_wake(
                        session_id,
                        Some(Arc::new(move || signal.notify())),
                    ));
                } else if !network && session.network_events.take().is_some() {
                    self.network.unregister_transport(session_id);
                }
                session.network = network;
                session.presence = presence;
                session.discovery = discovery;
                session.event_signal.notify();
                PluginResult::Subscribed {
                    cursor,
                    groups: snapshot_groups,
                    map_objects: snapshot_objects,
                }
            }
            PluginCommand::GetUiSnapshot => self.ui_snapshot(&capabilities)?,
            PluginCommand::UpdateUiProfile {
                callsign,
                settings,
                map_camera,
            } => self.update_ui_profile(&capabilities, callsign, settings, map_camera)?,
            PluginCommand::CreateGroupWithMembers {
                name,
                device_ids,
                protocol,
            } => self.create_group_with_members(
                &plugin_id,
                request_id,
                &capabilities,
                name,
                device_ids,
                protocol,
            )?,
            PluginCommand::InviteGroupMember { id, device_id } => {
                self.invite_group_member(&capabilities, id, device_id)?
            }
            PluginCommand::DecideNearbyInvite {
                invite_request_id,
                accepted,
            } => self.decide_nearby_invite(&capabilities, invite_request_id, accepted)?,
            PluginCommand::SendChatMessage { to_uid, text } => {
                self.send_chat_message(&capabilities, to_uid, text)?
            }
            PluginCommand::ClearLocalMapObjects => self.clear_local_map_objects(&capabilities)?,
            PluginCommand::ClearNetworkMonitor => self.clear_network_monitor(&capabilities)?,
            PluginCommand::RefreshManagedPlugins => {
                require(&capabilities, capability::WEB_UI)?;
                self.refresh_plugin_management_now();
                PluginResult::Accepted
            }
            PluginCommand::SetManagedPluginEnabled { plugin_id, enabled } => {
                self.set_managed_plugin_enabled(&capabilities, plugin_id, enabled)?
            }
            PluginCommand::UninstallManagedPlugin { plugin_id } => {
                self.uninstall_managed_plugin(&capabilities, plugin_id)?
            }
            PluginCommand::ListGroups => self.list_groups(&capabilities)?,
            PluginCommand::CreateGroup { name, protocol } => {
                self.create_group(&plugin_id, request_id, &capabilities, name, protocol)?
            }
            PluginCommand::UpdateGroup {
                id,
                name,
                enabled,
                send,
                receive,
                auto_send,
                location_send,
            } => self.update_group(
                &plugin_id,
                request_id,
                &capabilities,
                group_commands::GroupUpdate {
                    id,
                    name,
                    enabled,
                    send,
                    receive,
                    auto_send,
                    location_send,
                },
            )?,
            PluginCommand::RemoveGroup { id } => {
                self.remove_group(&plugin_id, request_id, &capabilities, id)?
            }
            PluginCommand::UpdateGroupEpoch { id } => {
                self.update_group_epoch(&plugin_id, request_id, &capabilities, id)?
            }
            PluginCommand::ListGroupMembers { id } => self.list_group_members(&capabilities, id)?,
            PluginCommand::RemoveGroupMember { id, device_id } => {
                self.remove_group_member(&plugin_id, request_id, &capabilities, id, device_id)?
            }
            PluginCommand::SetGroupMemberRole {
                id,
                device_id,
                role,
            } => self.set_group_member_role(
                &plugin_id,
                request_id,
                &capabilities,
                id,
                device_id,
                role,
            )?,
            PluginCommand::DispatchGps { location } => {
                self.dispatch_gps(&capabilities, location)?
            }
            PluginCommand::ListNearbyDevices => self.list_nearby_devices(&capabilities)?,
            PluginCommand::AnnounceNearbyDevice { device } => {
                self.announce_nearby_device(&capabilities, device)?
            }
            PluginCommand::RemoveNearbyDevice { discovery_id } => {
                self.remove_nearby_device(&capabilities, discovery_id)?
            }
            PluginCommand::AcceptNearbyInvite { request } => {
                self.accept_nearby_invite(&capabilities, request)?
            }
            PluginCommand::StageNearbyInvite { request } => {
                require(&capabilities, capability::DISCOVERY)?;
                if !request.verify() {
                    return Err(plugin_error(
                        "invalidInvite",
                        "nearby invite owner signature is invalid",
                    ));
                }
                let invite_id = request.invite_id.clone();
                discovery::stage_inbound_invite(request);
                if let Some((group_id, accepted)) = discovery::resolved_invite_decision(
                    &invite_id,
                    time::now_ts().seconds.max(0) as u64,
                ) {
                    let identity = self.profile_store.profile().read().identity.clone();
                    discovery::publish_invite_decision(
                        &identity,
                        &invite_id,
                        group_id,
                        accepted,
                        time::now_ts().seconds.max(0) as u64,
                    );
                }
                PluginResult::Accepted
            }
            PluginCommand::ListGroupPresence { id } => {
                self.list_group_presence(&capabilities, id)?
            }
            PluginCommand::ObserveGroupPresence { presence } => {
                self.observe_group_presence(&capabilities, presence)?
            }
            PluginCommand::ListMapObjects => self.list_map_objects(&capabilities)?,
            PluginCommand::CreateMapObject {
                object,
                persistence,
            } => self.create_map_object(
                session_id,
                &plugin_id,
                request_id,
                &capabilities,
                object,
                persistence,
            )?,
            PluginCommand::UpdateMapObject {
                object,
                expected_revision,
            } => self.update_map_object(
                &plugin_id,
                request_id,
                &capabilities,
                object,
                expected_revision,
            )?,
            PluginCommand::RemoveMapObject {
                id,
                expected_revision,
            } => self.remove_map_object(
                &plugin_id,
                request_id,
                &capabilities,
                id,
                expected_revision,
            )?,
            PluginCommand::PublishMapObject { id, groups } => {
                self.publish_map_object(&plugin_id, request_id, &capabilities, id, groups)?
            }
            PluginCommand::SendNetworkEnvelope {
                data_base64,
                source,
            } => {
                require(&capabilities, capability::NETWORK_TRANSPORT)?;
                let data = BASE64
                    .decode(data_base64)
                    .map_err(|error| plugin_error("invalidNetworkEnvelope", error.to_string()))?;
                let ack = self.network.receive_bytes(&data, source);
                PluginResult::NetworkAck {
                    data_base64: BASE64.encode(ack),
                }
            }
            PluginCommand::ReportReplayStatus {
                active,
                scanned,
                total,
            } => {
                require(&capabilities, capability::NETWORK_TRANSPORT)?;
                self.network.report_replay_status(active, scanned, total);
                PluginResult::Accepted
            }
            PluginCommand::Heartbeat => PluginResult::Heartbeat {
                server_time: now_seconds(),
            },
            PluginCommand::Disconnect => {
                self.disconnect(session_id);
                PluginResult::Accepted
            }
            PluginCommand::Connect { .. } => {
                return Err(plugin_error(
                    "alreadyConnected",
                    "session is already connected",
                ));
            }
        };
        Ok((session_id, result))
    }

    pub fn disconnect(&self, session_id: u64) {
        self.network.unregister_transport(session_id);
        let session = self.state.lock().sessions.remove(&session_id);
        let Some(session) = session else {
            return;
        };
        session.event_signal.notify();
        let plugin_id = session.plugin_id;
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

    fn dispatch_gps(
        &self,
        capabilities: &BTreeSet<String>,
        location: crate::platform::gps::GpsLocation,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::LOCATION_WRITE)?;
        if capabilities.contains(capability::WEB_UI) {
            let profile = self.profile_store.profile();
            let profile = profile.read();
            let browser_source_allowed = profile.settings.location_mode == LocationMode::WebNetwork;
            if !profile.settings.location_enabled || !browser_source_allowed {
                return Ok(PluginResult::Accepted);
            }
        }
        if !self.dispatcher.dispatch_gps(location) {
            return Err(plugin_error(
                "invalidLocation",
                "the reported location was rejected",
            ));
        }
        Ok(PluginResult::Accepted)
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

fn require(capabilities: &BTreeSet<String>, capability: &str) -> Result<(), PluginError> {
    capabilities
        .contains(capability)
        .then_some(())
        .ok_or_else(|| {
            plugin_error(
                "capabilityDenied",
                format!("capability `{capability}` was not granted"),
            )
        })
}

fn plugin_error(code: impl Into<String>, message: impl Into<String>) -> PluginError {
    PluginError {
        code: code.into(),
        message: message.into(),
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

#[cfg(test)]
mod tests;
