use super::{
    MAX_SESSION_ID, PluginHost, group_commands, hex, now_seconds,
    permissions::{plugin_error, require},
    protocol::{
        PLUGIN_API_VERSION, PluginCommand, PluginError, PluginRequestEnvelope,
        PluginResponseEnvelope, PluginResult, capability,
    },
    session::{EventSignal, Session},
};
use crate::{
    platform::location::GpsLocation,
    profile::{DEVICE_AUTH_SECONDS, LocationMode},
    time,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};
use web_time::Instant;

impl PluginHost {
    pub(super) fn handle(&self, request: PluginRequestEnvelope) -> PluginResponseEnvelope {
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
        // Registration is host policy; a client's request can reduce its grant
        // but cannot add capabilities missing from that policy.
        let granted = requested
            .intersection(&policy.capabilities)
            .cloned()
            .collect::<BTreeSet<_>>();
        self.disconnect_plugin_sessions(&plugin_id);
        let mut state = self.state.lock();
        let session_id = loop {
            let candidate = (uuid::Uuid::new_v4().as_u128() as u64) & MAX_SESSION_ID;
            if candidate != 0 && !state.sessions.contains_key(&candidate) {
                break candidate;
            }
        };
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
            } => self.update_ui_profile(&capabilities, callsign, *settings, map_camera)?,
            PluginCommand::CreateGroupWithMembers { name, device_ids } => self
                .create_group_with_members(
                    &plugin_id,
                    request_id,
                    &capabilities,
                    name,
                    device_ids,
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
            PluginCommand::SendGroupChatMessage { group_id, text } => {
                self.send_group_chat_message(&capabilities, group_id, text)?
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
            PluginCommand::CreateGroup { name } => {
                self.create_group(&plugin_id, request_id, &capabilities, name)?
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
            PluginCommand::ListGroupMembers { id } => self.list_group_members(&capabilities, id)?,
            PluginCommand::ListGroupAudit { id } => self.list_group_audit(&capabilities, id)?,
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
                self.accept_nearby_invite(&capabilities, *request)?
            }
            PluginCommand::StageNearbyInvite { request } => {
                let request = *request;
                require(&capabilities, capability::DISCOVERY)?;
                if !request.verify() {
                    return Err(plugin_error(
                        "invalidInvite",
                        "nearby invite owner signature is invalid",
                    ));
                }
                let invite_id = request.invite_id.clone();
                let inviter = request.sender_signing_public_key;
                self.discovery
                    .stage_inbound_invite(request, time::now_ts().seconds.max(0) as u64);
                if let Some((group_id, accepted)) = self
                    .discovery
                    .resolved_invite_decision(&invite_id, time::now_ts().seconds.max(0) as u64)
                {
                    let identity = self.profile_store.profile().read().identity.clone();
                    self.discovery.publish_invite_decision(
                        &identity,
                        &invite_id,
                        group_id,
                        accepted,
                        &inviter,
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
            PluginCommand::ListDroneFeeds => self.list_drone_feeds(&plugin_id, &capabilities)?,
            PluginCommand::UpsertDroneFeed { feed } => self.sync_drone_feed_changes(
                session_id,
                &plugin_id,
                request_id,
                &capabilities,
                vec![feed],
                false,
            )?,
            PluginCommand::RemoveDroneFeed { id } => {
                self.remove_drone_feed(&plugin_id, request_id, &capabilities, &id)?
            }
            PluginCommand::SyncDroneFeeds { feeds } => self.sync_drone_feed_changes(
                session_id,
                &plugin_id,
                request_id,
                &capabilities,
                feeds,
                true,
            )?,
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
            PluginCommand::SendNetworkEnvelopes {
                data_base64,
                source,
            } => {
                require(&capabilities, capability::NETWORK_TRANSPORT)?;
                let envelopes = data_base64
                    .iter()
                    .map(|data| BASE64.decode(data))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|error| plugin_error("invalidNetworkEnvelope", error.to_string()))?;
                for data in envelopes {
                    self.network.receive_bytes(&data, source);
                }
                PluginResult::Accepted
            }
            PluginCommand::ReportReplayStatus {
                active,
                scanned,
                total,
                server_total,
            } => {
                require(&capabilities, capability::NETWORK_TRANSPORT)?;
                self.network.report_replay_status_with_server_total(
                    active,
                    scanned,
                    total,
                    server_total,
                );
                PluginResult::Accepted
            }
            PluginCommand::ServerAccess => {
                require(&capabilities, capability::NETWORK_TRANSPORT)?;
                let profile = self.profile_store.profile();
                let profile = profile.read();
                let expires_at = now_seconds().saturating_add(DEVICE_AUTH_SECONDS);
                PluginResult::ServerAccess {
                    groups: profile.groups.server_claims(),
                    device_key: hex(&profile.identity.signing_public_key()),
                    device_auth: hex(&profile.identity.device_auth(expires_at)),
                }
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

    fn dispatch_gps(
        &self,
        capabilities: &BTreeSet<String>,
        location: GpsLocation,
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
}
