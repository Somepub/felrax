use super::{
    PluginHost,
    protocol::{PluginEvent, PluginUiProfile, capability},
};
use crate::time;
use std::collections::HashMap;
use web_time::{Duration, Instant};

#[cfg(not(test))]
use crate::platform::location::GpsOrigin;

#[cfg(not(test))]
use std::sync::atomic::Ordering;

impl PluginHost {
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

    pub(super) fn refresh_ui_profile(&self) {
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
            self.publish(PluginEvent::UiProfileUpdated {
                profile: Box::new(current),
            });
        }
    }

    pub(super) fn refresh_location_status(&self) {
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
        #[cfg(not(test))]
        {
            let now = time::now_ts().seconds.max(0) as u64;
            if self.local_discovery.load(Ordering::Acquire) {
                let profile = self.profile_store.profile();
                if let Some(profile) = profile.try_read() {
                    let identity = profile.identity.clone();
                    let groups = profile.groups.clone();
                    let location_enabled = profile.settings.location_enabled;
                    drop(profile);
                    let manual_location = self.map_state.try_read().and_then(|map_state| {
                        map_state.current_gps.try_read().map(|location| {
                            location
                                .as_ref()
                                .is_some_and(|gps| gps.origin == GpsOrigin::Manual)
                        })
                    });
                    if let Some(manual_location) = manual_location {
                        self.discovery.maintain_local(
                            &identity,
                            &groups,
                            location_enabled || manual_location,
                            now,
                        );
                    }
                }
            }
        }
    }

    fn refresh_nearby_devices(&self) {
        let now = time::now_ts().seconds.max(0) as u64;
        let current = self
            .discovery
            .visible(now)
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

    pub(super) fn refresh_inbound_invites(&self) {
        let current = self
            .discovery
            .pending_inbound_invites()
            .into_iter()
            .map(|invite| (invite.request_id.clone(), invite))
            .collect::<HashMap<_, _>>();
        let events = {
            let mut state = self.state.lock();
            let mut events = current
                .iter()
                .filter(|(id, invite)| state.inbound_invites.get(*id) != Some(*invite))
                .map(|(_, invite)| PluginEvent::NearbyInviteUpdated {
                    invite: Box::new(invite.clone()),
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
}
