use super::super::{
    TAK_BROADCAST_GROUP, TakOutboundMessage, add_group, set_chat_recipient_callsign,
    set_chat_sender_identity, set_chatroom, set_feature_sender_uid, set_pli_identity,
};
use super::{MAX_PENDING_COT_PER_SERVER, api::run_group_watcher, connection::run_server};
use crate::{
    dispatcher::DispatcherHandle,
    profile::{
        ProfileHandle, TakServer, TakServerConnectionState, TakServerGroup, TakServerGroupStatus,
        TakServerMissionContent, TakServerStatus,
    },
    time::now_ts,
};
use crossbeam_channel::{Receiver, Sender};
use parking_lot::RwLock;
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Debug, Clone)]
pub(super) enum TakServerApiCommand {
    SetGroups {
        server_id: String,
        groups: Vec<TakServerGroup>,
    },
    SyncMission {
        server_id: String,
        mission_name: String,
    },
    ListMissionFiles {
        server_id: String,
        mission_name: String,
    },
    DownloadMissionFile {
        server_id: String,
        mission_name: String,
        content: TakServerMissionContent,
    },
}

#[derive(Debug, Clone)]
pub(super) struct QueuedCot {
    pub(super) id: u64,
    pub(super) cot: String,
    pub(super) queued_at: Instant,
    pub(super) requires_send_enabled: bool,
}

pub(super) struct TakManagerChannels {
    pub(super) outbound_rx: Receiver<TakOutboundMessage>,
    pub(super) api_rx: Receiver<TakServerApiCommand>,
    pub(super) delivery_ack_rx: Receiver<(String, u64, bool)>,
    pub(super) delivery_ack_tx: Sender<(String, u64, bool)>,
}

pub(super) type ActiveTakServer = (
    TakServer,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
    Sender<QueuedCot>,
    JoinHandle<()>,
);

pub(super) type TakGroupWatcher = (
    TakServer,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
    Sender<TakServerApiCommand>,
    JoinHandle<()>,
);

pub(super) fn run_manager(
    profile: ProfileHandle,
    dispatcher: DispatcherHandle,
    stop: Arc<AtomicBool>,
    status: Arc<RwLock<HashMap<String, TakServerStatus>>>,
    data_dir: Option<PathBuf>,
    channels: TakManagerChannels,
) {
    let TakManagerChannels {
        outbound_rx,
        api_rx,
        delivery_ack_rx,
        delivery_ack_tx,
    } = channels;
    let mut active: HashMap<String, ActiveTakServer> = HashMap::new();
    let mut pending: HashMap<String, VecDeque<QueuedCot>> = HashMap::new();
    let mut in_flight: HashMap<String, u64> = HashMap::new();
    let mut next_delivery_id = 1_u64;
    let mut group_watchers: HashMap<String, TakGroupWatcher> = HashMap::new();
    while !stop.load(Ordering::SeqCst) {
        let configured = profile.read().settings.tak_servers.clone();
        let configured_ids: std::collections::HashSet<&str> =
            configured.iter().map(|server| server.id.as_str()).collect();
        {
            let mut statuses = status.write();
            for server in &configured {
                let entry = statuses.entry(server.id.clone()).or_default();
                if !server.enabled {
                    entry.connection = TakServerConnectionState::Disabled;
                    entry.last_error = None;
                    entry.pending_outbound = pending.get(&server.id).map_or(0, VecDeque::len);
                }
            }
            statuses.retain(|id, _| configured_ids.contains(id.as_str()));
        }

        // A changed active group assignment takes effect on the TLS session's next
        // authentication, so recycle the stream after the watcher sees a change.
        let changed_group_ids: Vec<String> = group_watchers
            .iter()
            .filter(|&(_id, (_, _, changed, _, _))| changed.swap(false, Ordering::SeqCst))
            .map(|(id, (_, _, _changed, _, _))| id.clone())
            .collect();
        for id in changed_group_ids {
            if let Some((_, worker_stop, _, _, worker)) = active.remove(&id) {
                log::info!("TAK server reconnecting after group membership change id={id}");
                worker_stop.store(true, Ordering::SeqCst);
                let _ = worker.join();
                in_flight.remove(&id);
            }
        }

        for server in configured.iter().filter(|server| server.enabled) {
            let restart = active
                .get(&server.id)
                .is_none_or(|(current, _, _, _, _)| current != server);
            if restart {
                if let Some((_, worker_stop, _, _, worker)) = active.remove(&server.id) {
                    worker_stop.store(true, Ordering::SeqCst);
                    let _ = worker.join();
                    in_flight.remove(&server.id);
                }
                let worker_stop = Arc::new(AtomicBool::new(false));
                let worker_connected = Arc::new(AtomicBool::new(false));
                if let Some(current) = status.write().get_mut(&server.id) {
                    current.connection = TakServerConnectionState::Connecting;
                    current.last_error = None;
                }
                let worker_server = server.clone();
                let worker_dispatcher = dispatcher.clone();
                let worker_stop_clone = worker_stop.clone();
                let worker_connected_clone = worker_connected.clone();
                let worker_status = status.clone();
                let (worker_tx, worker_rx) = crossbeam_channel::unbounded();
                let worker_ack_tx = delivery_ack_tx.clone();
                let id = server.id.clone();
                match thread::Builder::new()
                    .name(format!("felrax-tak-{id}"))
                    .spawn(move || {
                        run_server(
                            worker_server,
                            worker_dispatcher,
                            worker_stop_clone,
                            worker_connected_clone,
                            worker_status,
                            worker_ack_tx,
                            worker_rx,
                        )
                    }) {
                    Ok(worker) => {
                        active.insert(
                            server.id.clone(),
                            (
                                server.clone(),
                                worker_stop,
                                worker_connected,
                                worker_tx,
                                worker,
                            ),
                        );
                    }
                    Err(error) => {
                        if let Some(current) = status.write().get_mut(&server.id) {
                            current.connection = TakServerConnectionState::Reconnecting;
                            current.last_error =
                                Some(format!("unable to start TAK connection worker: {error}"));
                        }
                        log::error!(
                            "TAK server worker start failed id={} error={error}",
                            server.id
                        );
                    }
                }
            }

            if server.api_port == 0 {
                if let Some((_, watcher_stop, _, _, watcher)) = group_watchers.remove(&server.id) {
                    watcher_stop.store(true, Ordering::SeqCst);
                    let _ = watcher.join();
                }
                let mut statuses = status.write();
                let current = statuses.entry(server.id.clone()).or_default();
                current.groups = TakServerGroupStatus {
                    checked: true,
                    groups: Vec::new(),
                    error: None,
                };
                current.contacts_checked = true;
                current.contacts.clear();
                current.contacts_error = None;
                current.missions_checked = true;
                current.missions.clear();
                current.missions_error = None;
                current.mission_contents.clear();
            } else {
                let restart_group_watcher = group_watchers
                    .get(&server.id)
                    .is_none_or(|(current, _, _, _, _)| current != server);
                if restart_group_watcher {
                    if let Some((_, watcher_stop, _, _, watcher)) =
                        group_watchers.remove(&server.id)
                    {
                        watcher_stop.store(true, Ordering::SeqCst);
                        let _ = watcher.join();
                    }
                    status.write().entry(server.id.clone()).or_default().groups =
                        TakServerGroupStatus::default();
                    let watcher_stop = Arc::new(AtomicBool::new(false));
                    let groups_changed = Arc::new(AtomicBool::new(false));
                    let watcher_server = server.clone();
                    let watcher_stop_clone = watcher_stop.clone();
                    let watcher_changed_clone = groups_changed.clone();
                    let watcher_status = status.clone();
                    let watcher_dispatcher = dispatcher.clone();
                    let watcher_data_dir = data_dir.clone();
                    let (api_tx, api_rx) = crossbeam_channel::unbounded();
                    let id = server.id.clone();
                    match thread::Builder::new()
                        .name(format!("felrax-tak-groups-{id}"))
                        .spawn(move || {
                            run_group_watcher(
                                watcher_server,
                                watcher_stop_clone,
                                watcher_changed_clone,
                                watcher_status,
                                watcher_dispatcher,
                                api_rx,
                                watcher_data_dir,
                            )
                        }) {
                        Ok(watcher) => {
                            group_watchers.insert(
                                server.id.clone(),
                                (
                                    server.clone(),
                                    watcher_stop,
                                    groups_changed,
                                    api_tx,
                                    watcher,
                                ),
                            );
                        }
                        Err(error) => {
                            status.write().entry(server.id.clone()).or_default().groups =
                                TakServerGroupStatus {
                                    checked: true,
                                    groups: Vec::new(),
                                    error: Some(format!(
                                        "unable to start Marti API worker: {error}"
                                    )),
                                };
                        }
                    }
                }
            }
        }

        while let Ok(command) = api_rx.try_recv() {
            let server_id = match &command {
                TakServerApiCommand::SetGroups { server_id, .. }
                | TakServerApiCommand::SyncMission { server_id, .. }
                | TakServerApiCommand::ListMissionFiles { server_id, .. }
                | TakServerApiCommand::DownloadMissionFile { server_id, .. } => server_id,
            };
            if let Some((_, _, _, api_tx, _)) = group_watchers.get(server_id) {
                if api_tx.send(command.clone()).is_err() {
                    set_api_command_error(&status, &command, "TAK Server API worker stopped");
                }
            } else {
                let message = match configured.iter().find(|server| server.id == *server_id) {
                    Some(server) if !server.enabled => "TAK Server is disabled",
                    Some(server) if server.api_port == 0 => {
                        "Marti API is disabled; set its HTTPS port to use groups and missions"
                    }
                    Some(_) => "Marti API worker is unavailable",
                    None => "TAK Server is disabled",
                };
                set_api_command_error(&status, &command, message);
            }
        }

        while let Ok(message) = outbound_rx.try_recv() {
            for server in configured.iter().filter(|server| {
                server.enabled
                    && server.send_to_tak
                    && message
                        .server_ids
                        .as_ref()
                        .is_none_or(|ids| ids.iter().any(|id| id == &server.id))
            }) {
                let group_names = {
                    let statuses = status.read();
                    let group_status = statuses.get(&server.id).map(|entry| &entry.groups);
                    if message.all_active_groups {
                        group_status
                            .into_iter()
                            .flat_map(|groups| groups.groups.iter())
                            .filter(|group| {
                                group.outbound
                                    && group.active_outbound
                                    && message
                                        .group_name
                                        .as_deref()
                                        .is_none_or(|name| group.name.eq_ignore_ascii_case(name))
                            })
                            .map(|group| group.name.clone())
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .map(Some)
                            .collect::<Vec<_>>()
                    } else {
                        vec![message.group_name.clone()]
                    }
                };
                let group_names = if group_names.is_empty() {
                    vec![Some(TAK_BROADCAST_GROUP.to_owned())]
                } else {
                    group_names
                };
                for group_name in group_names {
                    let mut cot = message.cot.clone();
                    let is_chat = cot.contains("type='b-t-f'") || cot.contains("type=\"b-t-f\"");
                    if message.all_active_groups
                        || cot.contains("<creator uid=")
                        || cot.contains("<__sender")
                        || is_chat
                    {
                        let callsign = server
                            .tak_callsign
                            .clone()
                            .filter(|callsign| !callsign.trim().is_empty())
                            .unwrap_or_else(|| profile.read().identity.callsign.clone());
                        let own_uid = status
                            .read()
                            .get(&server.id)
                            .and_then(|entry| {
                                entry.contacts.iter().find(|contact| {
                                    contact.callsign.eq_ignore_ascii_case(&callsign)
                                })
                            })
                            .map(|contact| contact.uid.clone())
                            .unwrap_or_default();
                        if is_chat {
                            cot = set_chat_sender_identity(&cot, &own_uid, &callsign);
                            let contacts = status
                                .read()
                                .get(&server.id)
                                .map(|entry| entry.contacts.clone())
                                .unwrap_or_default();
                            for contact in contacts {
                                cot = set_chat_recipient_callsign(
                                    &cot,
                                    &contact.uid,
                                    &contact.callsign,
                                );
                            }
                        } else if message.all_active_groups {
                            cot = set_pli_identity(&cot, &own_uid, &callsign);
                        } else {
                            cot = set_feature_sender_uid(&cot, &own_uid);
                        }
                    }
                    if let Some(group_name) = group_name {
                        if is_chat {
                            cot = set_chatroom(&cot, &group_name);
                        }
                        cot = add_group(&cot, &group_name);
                    }
                    if !is_chat && cot_is_expired(&cot, now_ts().seconds.max(0) as u64) {
                        if let Some(current) = status.write().get_mut(&server.id) {
                            current.dropped_outbound = current.dropped_outbound.saturating_add(1);
                        }
                        continue;
                    }
                    let queue = pending.entry(server.id.clone()).or_default();
                    if queue.len() >= MAX_PENDING_COT_PER_SERVER {
                        queue.pop_front();
                        let mut statuses = status.write();
                        if let Some(current) = statuses.get_mut(&server.id) {
                            current.dropped_outbound = current.dropped_outbound.saturating_add(1);
                            current.last_error = Some(
                                "TAK outbound backlog full; oldest unsent CoT was dropped"
                                    .to_owned(),
                            );
                        }
                    }
                    queue.push_back(QueuedCot {
                        id: next_delivery_id,
                        cot,
                        queued_at: Instant::now(),
                        requires_send_enabled: message.server_ids.is_none(),
                    });
                    next_delivery_id = next_delivery_id.wrapping_add(1).max(1);
                }
            }
        }
        while let Ok((server_id, acknowledged_id, delivered)) = delivery_ack_rx.try_recv() {
            if in_flight.get(&server_id) == Some(&acknowledged_id) {
                in_flight.remove(&server_id);
                if delivered
                    && let Some(queue) = pending.get_mut(&server_id)
                    && queue.front().is_some_and(|item| item.id == acknowledged_id)
                {
                    queue.pop_front();
                }
            }
        }
        for (server_id, (_, _, connected, worker_tx, _)) in &active {
            let Some(queue) = pending.get_mut(server_id) else {
                continue;
            };
            while let Some(front) = queue.front() {
                let is_chat =
                    front.cot.contains("type='b-t-f'") || front.cot.contains("type=\"b-t-f\"");
                let is_expired = if is_chat {
                    front.queued_at.elapsed() > Duration::from_secs(7 * 24 * 60 * 60)
                } else {
                    cot_is_expired(&front.cot, now_ts().seconds.max(0) as u64)
                };
                if !is_expired {
                    break;
                }
                let expired_id = front.id;
                queue.pop_front();
                if in_flight.get(server_id) == Some(&expired_id) {
                    in_flight.remove(server_id);
                }
                if let Some(current) = status.write().get_mut(server_id) {
                    current.dropped_outbound = current.dropped_outbound.saturating_add(1);
                }
            }
            if !connected.load(Ordering::SeqCst) {
                continue;
            }
            if in_flight.contains_key(server_id) {
                continue;
            }
            if let Some(front) = queue.front()
                && worker_tx.send(front.clone()).is_ok()
            {
                in_flight.insert(server_id.clone(), front.id);
            }
        }
        let enabled_ids: std::collections::HashSet<&str> = configured
            .iter()
            .filter(|server| server.enabled)
            .map(|server| server.id.as_str())
            .collect();
        let stale_ids: Vec<String> = active
            .keys()
            .filter(|id| !enabled_ids.contains(id.as_str()))
            .cloned()
            .collect();
        for id in stale_ids {
            if let Some((_, worker_stop, _, _, worker)) = active.remove(&id) {
                log::info!("TAK server stopping because it is disabled or removed id={id}");
                worker_stop.store(true, Ordering::SeqCst);
                let _ = worker.join();
            }
            in_flight.remove(&id);
        }
        pending.retain(|id, queue| {
            let Some(server) = configured
                .iter()
                .find(|server| server.enabled && server.id == *id)
            else {
                return false;
            };
            queue.retain(|item| !item.requires_send_enabled || server.send_to_tak);
            !queue.is_empty() || in_flight.contains_key(id)
        });
        let configured_group_ids: std::collections::HashSet<&str> = configured
            .iter()
            .filter(|server| server.enabled)
            .map(|server| server.id.as_str())
            .collect();
        let stale_group_ids: Vec<String> = group_watchers
            .keys()
            .filter(|id| !configured_group_ids.contains(id.as_str()))
            .cloned()
            .collect();
        for id in stale_group_ids {
            if let Some((_, watcher_stop, _, _, watcher)) = group_watchers.remove(&id) {
                watcher_stop.store(true, Ordering::SeqCst);
                let _ = watcher.join();
            }
        }
        {
            let mut statuses = status.write();
            statuses.retain(|id, _| configured_ids.contains(id.as_str()));
            for (id, current) in statuses.iter_mut() {
                current.pending_outbound = pending.get(id).map_or(0, VecDeque::len);
            }
        }
        sleep_or_stop(&stop, Duration::from_millis(500));
    }
    for (id, (_, worker_stop, _, _, worker)) in active {
        log::info!("TAK server stopping id={id}");
        worker_stop.store(true, Ordering::SeqCst);
        let _ = worker.join();
    }
    for (_, watcher_stop, _, _, _) in group_watchers.values() {
        watcher_stop.store(true, Ordering::SeqCst);
    }
    for (_, _, _, _, watcher) in group_watchers.into_values() {
        let _ = watcher.join();
    }
}

fn cot_is_expired(cot: &str, now: u64) -> bool {
    let Some(event_start) = cot.find("<event") else {
        return false;
    };
    let Some(relative_end) = cot[event_start..].find('>') else {
        return false;
    };
    let tag = &cot[event_start..event_start + relative_end + 1];
    let Some(stale) = xml_attribute(tag, "stale") else {
        return false;
    };
    chrono::DateTime::parse_from_rfc3339(&stale)
        .ok()
        .is_some_and(|timestamp| timestamp.timestamp().max(0) as u64 <= now)
}

fn xml_attribute(tag: &str, name: &str) -> Option<String> {
    let mut offset = 0;
    while let Some(relative) = tag[offset..].find(name) {
        let start = offset + relative;
        if tag[..start]
            .chars()
            .next_back()
            .is_none_or(|character| character.is_ascii_whitespace())
        {
            let value = tag[start + name.len()..]
                .trim_start()
                .strip_prefix('=')?
                .trim_start();
            let quote = value.chars().next()?;
            if quote != '\'' && quote != '"' {
                return None;
            }
            let value = &value[quote.len_utf8()..];
            return Some(value[..value.find(quote)?].to_owned());
        }
        offset = start + name.len();
    }
    None
}

fn set_api_command_error(
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
    command: &TakServerApiCommand,
    error: &str,
) {
    let (server_id, group_update, mission_sync) = match command {
        TakServerApiCommand::SetGroups { server_id, .. } => (server_id, true, false),
        TakServerApiCommand::SyncMission { server_id, .. }
        | TakServerApiCommand::ListMissionFiles { server_id, .. }
        | TakServerApiCommand::DownloadMissionFile { server_id, .. } => (server_id, false, true),
    };
    if let Some(current) = status.write().get_mut(server_id) {
        if group_update {
            current.groups.error = Some(error.to_owned());
        }
        if mission_sync {
            current.missions_error = Some(error.to_owned());
        }
    }
}

pub(super) fn sleep_or_stop(stop: &Arc<AtomicBool>, duration: Duration) {
    let started = std::time::Instant::now();
    while started.elapsed() < duration && !stop.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(100));
    }
}
