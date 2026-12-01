//! Transport integration for TAK integration.

use super::groups::{
    download_mission_file, query_mission_contents, query_mission_cot, query_server_contacts,
    query_server_group_contacts, query_server_groups, query_server_missions, set_server_groups,
};
use super::{TAK_BROADCAST_GROUP, TakOutboundMessage};
use crate::{
    dispatcher::DispatcherHandle,
    profile::{
        ProfileHandle, TakServer, TakServerConnectionState, TakServerGroupStatus,
        TakServerProtocol, TakServerStatus,
    },
    time::now_ts,
};
use crossbeam_channel::{Receiver, Sender};
use parking_lot::{Mutex, RwLock};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject};
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tokio::io::AsyncWriteExt;

const MAX_COT_BUFFER: usize = 8 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(1);
const SERVER_API_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
const MAX_PENDING_COT_PER_SERVER: usize = 512;
const TAK_EVENT_SUBSCRIPTION: &[u8] = b"<takserver><subscribe>event</subscribe></takserver>";

#[derive(Debug, Clone)]
enum TakServerApiCommand {
    SetGroups {
        server_id: String,
        groups: Vec<crate::profile::TakServerGroup>,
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
        content: crate::profile::TakServerMissionContent,
    },
}

#[derive(Debug, Clone)]
struct QueuedCot {
    id: u64,
    cot: String,
    queued_at: Instant,
    requires_send_enabled: bool,
}

struct TakManagerChannels {
    outbound_rx: Receiver<TakOutboundMessage>,
    api_rx: Receiver<TakServerApiCommand>,
    delivery_ack_rx: Receiver<(String, u64, bool)>,
    delivery_ack_tx: Sender<(String, u64, bool)>,
}

type ActiveTakServer = (
    TakServer,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
    Sender<QueuedCot>,
    JoinHandle<()>,
);

type TakGroupWatcher = (
    TakServer,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
    Sender<TakServerApiCommand>,
    JoinHandle<()>,
);

pub struct TakServerManager {
    stop: Arc<AtomicBool>,
    outbound_tx: Sender<TakOutboundMessage>,
    api_tx: Sender<TakServerApiCommand>,
    status: Arc<RwLock<HashMap<String, TakServerStatus>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl TakServerManager {
    pub fn start(
        profile: ProfileHandle,
        dispatcher: DispatcherHandle,
        data_dir: Option<PathBuf>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (outbound_tx, outbound_rx) = crossbeam_channel::unbounded();
        let (api_tx, api_rx) = crossbeam_channel::unbounded();
        let (delivery_ack_tx, delivery_ack_rx) =
            crossbeam_channel::unbounded::<(String, u64, bool)>();
        let thread_stop = stop.clone();
        let status = Arc::new(RwLock::new(HashMap::new()));
        let thread_status = status.clone();
        let thread = thread::Builder::new()
            .name("felrax-tak-servers".to_owned())
            .spawn(move || {
                run_manager(
                    profile,
                    dispatcher,
                    thread_stop,
                    thread_status,
                    data_dir,
                    TakManagerChannels {
                        outbound_rx,
                        api_rx,
                        delivery_ack_rx,
                        delivery_ack_tx,
                    },
                )
            })
            .expect("failed to start TAK server manager");
        Self {
            stop,
            outbound_tx,
            api_tx,
            status,
            thread: Mutex::new(Some(thread)),
        }
    }

    pub fn outbound_sender(&self) -> Sender<TakOutboundMessage> {
        self.outbound_tx.clone()
    }

    pub fn status(&self, server_id: &str) -> Option<TakServerStatus> {
        self.status.read().get(server_id).cloned()
    }

    pub fn set_groups(&self, server_id: &str, groups: Vec<crate::profile::TakServerGroup>) -> bool {
        self.api_tx
            .send(TakServerApiCommand::SetGroups {
                server_id: server_id.to_owned(),
                groups,
            })
            .is_ok()
    }

    pub fn sync_mission(&self, server_id: &str, mission_name: String) -> bool {
        self.api_tx
            .send(TakServerApiCommand::SyncMission {
                server_id: server_id.to_owned(),
                mission_name,
            })
            .is_ok()
    }

    pub fn list_mission_files(&self, server_id: &str, mission_name: String) -> bool {
        self.api_tx
            .send(TakServerApiCommand::ListMissionFiles {
                server_id: server_id.to_owned(),
                mission_name,
            })
            .is_ok()
    }

    pub fn download_mission_file(
        &self,
        server_id: &str,
        mission_name: String,
        content: crate::profile::TakServerMissionContent,
    ) -> bool {
        self.api_tx
            .send(TakServerApiCommand::DownloadMissionFile {
                server_id: server_id.to_owned(),
                mission_name,
                content,
            })
            .is_ok()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.lock().take() {
            let _ = thread.join();
        }
    }
}

impl Drop for TakServerManager {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_manager(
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
                            cot = super::set_chat_sender_identity(&cot, &own_uid, &callsign);
                            let contacts = status
                                .read()
                                .get(&server.id)
                                .map(|entry| entry.contacts.clone())
                                .unwrap_or_default();
                            for contact in contacts {
                                cot = super::set_chat_recipient_callsign(
                                    &cot,
                                    &contact.uid,
                                    &contact.callsign,
                                );
                            }
                        } else if message.all_active_groups {
                            cot = super::set_pli_identity(&cot, &own_uid, &callsign);
                        } else {
                            cot = super::set_feature_sender_uid(&cot, &own_uid);
                        }
                    }
                    if let Some(group_name) = group_name {
                        if is_chat {
                            cot = super::set_chatroom(&cot, &group_name);
                        }
                        cot = super::add_group(&cot, &group_name);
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

fn run_group_watcher(
    server: TakServer,
    stop: Arc<AtomicBool>,
    changed: Arc<AtomicBool>,
    status: Arc<RwLock<HashMap<String, TakServerStatus>>>,
    dispatcher: DispatcherHandle,
    commands: Receiver<TakServerApiCommand>,
    data_dir: Option<PathBuf>,
) {
    let mut fingerprint: Option<String> = None;
    while !stop.load(Ordering::SeqCst) {
        refresh_server_api(&server, &status, &mut fingerprint, &changed);
        let started = std::time::Instant::now();
        while !stop.load(Ordering::SeqCst) && started.elapsed() < SERVER_API_REFRESH_INTERVAL {
            match commands.recv_timeout(Duration::from_millis(250)) {
                Ok(TakServerApiCommand::SetGroups { server_id, groups })
                    if server_id == server.id =>
                {
                    match set_server_groups(&server, &groups) {
                        Ok(()) => {
                            changed.store(true, Ordering::SeqCst);
                            refresh_server_api(&server, &status, &mut fingerprint, &changed);
                        }
                        Err(error) => {
                            let mut statuses = status.write();
                            statuses.entry(server.id.clone()).or_default().groups.error =
                                Some(error);
                        }
                    }
                }
                Ok(TakServerApiCommand::SyncMission {
                    server_id,
                    mission_name,
                }) if server_id == server.id => {
                    match query_mission_cot(&server, &mission_name).and_then(|cot| {
                        dispatcher.dispatch_tak_cot(&cot, now_ts().seconds.max(0) as u64)
                    }) {
                        Ok(count) => log::info!(
                            "TAK mission synchronized server={} mission={} objects={count}",
                            server.id,
                            mission_name
                        ),
                        Err(error) => {
                            let mut statuses = status.write();
                            statuses
                                .entry(server.id.clone())
                                .or_default()
                                .missions_error = Some(error);
                        }
                    }
                }
                Ok(TakServerApiCommand::ListMissionFiles {
                    server_id,
                    mission_name,
                }) if server_id == server.id => {
                    match query_mission_contents(&server, &mission_name) {
                        Ok(contents) => {
                            let mut statuses = status.write();
                            let current = statuses.entry(server.id.clone()).or_default();
                            current.mission_contents.insert(mission_name, contents);
                            current.missions_error = None;
                        }
                        Err(error) => {
                            let mut statuses = status.write();
                            statuses
                                .entry(server.id.clone())
                                .or_default()
                                .missions_error = Some(error);
                        }
                    }
                }
                Ok(TakServerApiCommand::DownloadMissionFile {
                    server_id,
                    mission_name,
                    content,
                }) if server_id == server.id => {
                    match download_mission_file(&server, &content.hash).and_then(|bytes| {
                        save_mission_file(
                            data_dir.as_deref(),
                            &server.id,
                            &mission_name,
                            &content.name,
                            &bytes,
                        )
                    }) {
                        Ok(path) => {
                            let path_text = path.to_string_lossy().into_owned();
                            if let Some(current) = status.write().get_mut(&server.id) {
                                current.package_directory = path
                                    .parent()
                                    .map(|value| value.to_string_lossy().into_owned());
                                current.missions_error = None;
                            }
                            let imported = import_package_cot(&path, &dispatcher);
                            log::info!(
                                "TAK mission file downloaded server={} mission={} file={} path={} imported_cot={}",
                                server.id,
                                mission_name,
                                content.name,
                                path_text,
                                imported
                            );
                        }
                        Err(error) => {
                            let mut statuses = status.write();
                            statuses
                                .entry(server.id.clone())
                                .or_default()
                                .missions_error = Some(error);
                        }
                    }
                }
                Ok(_) | Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

fn refresh_server_api(
    server: &TakServer,
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
    fingerprint: &mut Option<String>,
    changed: &Arc<AtomicBool>,
) {
    match query_server_groups(server) {
        Ok(mut groups) => {
            match query_server_group_contacts(server, &groups) {
                Ok(contacts) => {
                    for group in &mut groups {
                        group.members = contacts
                            .iter()
                            .filter(|contact| {
                                contact
                                    .groups
                                    .iter()
                                    .any(|name| name.eq_ignore_ascii_case(&group.name))
                            })
                            .cloned()
                            .collect();
                        group.members_checked = true;
                        group.members_error = None;
                    }
                }
                Err(error) => {
                    for group in &mut groups {
                        group.members_checked = true;
                        group.members_error = Some(error.clone());
                    }
                }
            }
            let next_fingerprint = group_fingerprint(&groups);
            if fingerprint
                .as_ref()
                .is_some_and(|previous| previous != &next_fingerprint)
            {
                changed.store(true, Ordering::SeqCst);
            }
            *fingerprint = Some(next_fingerprint);
            let mut statuses = status.write();
            let current = statuses.entry(server.id.clone()).or_default();
            current.groups = TakServerGroupStatus {
                checked: true,
                groups,
                error: None,
            };
        }
        Err(error) => {
            let mut statuses = status.write();
            let current = statuses.entry(server.id.clone()).or_default();
            current.groups.checked = true;
            current.groups.error = Some(error);
        }
    }
    match query_server_contacts(server) {
        Ok(contacts) => {
            let mut statuses = status.write();
            let current = statuses.entry(server.id.clone()).or_default();
            current.contacts_checked = true;
            current.contacts = contacts;
            current.contacts_error = None;
        }
        Err(error) => {
            let mut statuses = status.write();
            let current = statuses.entry(server.id.clone()).or_default();
            current.contacts_checked = true;
            current.contacts_error = Some(error);
        }
    }
    match query_server_missions(server) {
        Ok(missions) => {
            let mut statuses = status.write();
            let current = statuses.entry(server.id.clone()).or_default();
            current.missions_checked = true;
            current.missions = missions;
            current.missions_error = None;
        }
        Err(error) => {
            let mut statuses = status.write();
            let current = statuses.entry(server.id.clone()).or_default();
            current.missions_checked = true;
            current.missions_error = Some(error);
        }
    }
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

fn save_mission_file(
    data_dir: Option<&std::path::Path>,
    server_id: &str,
    mission_name: &str,
    filename: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let root = data_dir
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| std::env::temp_dir().join("felrax-tak"));
    let directory = root
        .join("tak-server-packages")
        .join(safe_path_component(server_id))
        .join(safe_path_component(mission_name));
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("create TAK mission download directory: {error}"))?;
    let filename = safe_path_component(filename);
    let path = directory.join(filename);
    let temporary = path.with_extension("download.tmp");
    std::fs::write(&temporary, bytes)
        .map_err(|error| format!("write downloaded TAK mission file: {error}"))?;
    if let Err(error) = std::fs::rename(&temporary, &path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("install downloaded TAK mission file: {error}"));
    }
    Ok(path)
}

fn safe_path_component(value: &str) -> String {
    let value: String = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .take(160)
        .collect();
    if value.is_empty() || value == "." || value == ".." {
        "unnamed".to_owned()
    } else {
        value
    }
}

fn import_package_cot(path: &std::path::Path, dispatcher: &DispatcherHandle) -> usize {
    let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
        return 0;
    };
    if extension.eq_ignore_ascii_case("cot") || extension.eq_ignore_ascii_case("xml") {
        return std::fs::read(path)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|xml| {
                dispatcher
                    .dispatch_tak_cot(&xml, now_ts().seconds.max(0) as u64)
                    .ok()
            })
            .unwrap_or_default();
    }
    if !extension.eq_ignore_ascii_case("zip") {
        return 0;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return 0;
    };
    import_cot_from_zip(&bytes, dispatcher, 0)
}

fn import_cot_from_zip(bytes: &[u8], dispatcher: &DispatcherHandle, depth: usize) -> usize {
    if depth > 2 {
        return 0;
    }
    let Ok(mut archive) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else {
        return 0;
    };
    let mut imported = 0;
    let mut total_read = 0usize;
    for index in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(index) else {
            continue;
        };
        if entry.is_dir() || entry.size() > 8 * 1024 * 1024 {
            continue;
        }
        let Ok(name) = entry.name() else {
            continue;
        };
        let name = name.to_ascii_lowercase();
        if name.ends_with(".zip") && depth < 2 {
            let mut nested = Vec::new();
            if entry
                .by_ref()
                .take((32 * 1024 * 1024) as u64)
                .read_to_end(&mut nested)
                .is_ok()
            {
                imported += import_cot_from_zip(&nested, dispatcher, depth + 1);
            }
            continue;
        }
        if !(name.ends_with(".cot") || name.ends_with(".xml")) {
            continue;
        }
        let mut content = Vec::new();
        if entry
            .by_ref()
            .take((8 * 1024 * 1024 + 1) as u64)
            .read_to_end(&mut content)
            .is_err()
            || content.len() > 8 * 1024 * 1024
        {
            continue;
        }
        total_read = total_read.saturating_add(content.len());
        if total_read > 64 * 1024 * 1024 {
            break;
        }
        if let Ok(xml) = std::str::from_utf8(&content)
            && xml.contains("<event")
            && let Ok(count) = dispatcher.dispatch_tak_cot(xml, now_ts().seconds.max(0) as u64)
        {
            imported += count;
        }
    }
    imported
}

fn group_fingerprint(groups: &[crate::profile::TakServerGroup]) -> String {
    groups
        .iter()
        .filter(|group| group.active)
        .map(|group| {
            format!(
                "{}:{}{}:{}{}",
                group.name,
                group.inbound as u8,
                group.outbound as u8,
                group.active_inbound as u8,
                group.active_outbound as u8
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn run_server(
    server: TakServer,
    dispatcher: DispatcherHandle,
    stop: Arc<AtomicBool>,
    connected: Arc<AtomicBool>,
    status: Arc<RwLock<HashMap<String, TakServerStatus>>>,
    delivery_ack_tx: Sender<(String, u64, bool)>,
    outbound_rx: Receiver<QueuedCot>,
) {
    let mut retry_delay = Duration::from_secs(1);
    while !stop.load(Ordering::SeqCst) {
        if let Some(current) = status.write().get_mut(&server.id) {
            current.connection = if retry_delay == Duration::from_secs(1) {
                TakServerConnectionState::Connecting
            } else {
                TakServerConnectionState::Reconnecting
            };
        }
        log::info!(
            "TAK server connecting id={} address={} protocol={}",
            server.id,
            server.address(),
            server.protocol.label()
        );
        let result = match server.protocol {
            TakServerProtocol::Tcp => connect_tcp(&server).and_then(|mut stream| {
                (|| {
                    send_event_subscription(&mut stream, &server)?;
                    note_connection_up(&status, &server.id);
                    connected.store(true, Ordering::SeqCst);
                    dispatcher.dispatch(crate::dispatcher::DispatcherEvent::TakConnected {
                        server_id: server.id.clone(),
                    });
                    read_cot_stream(
                        stream,
                        CotReadContext {
                            server: &server,
                            dispatcher: &dispatcher,
                            stop: &stop,
                            delivery_ack_tx: &delivery_ack_tx,
                            outbound_rx: &outbound_rx,
                            status: &status,
                            receive_from_tak: server.receive_from_tak,
                        },
                    )
                })()
            }),
            TakServerProtocol::Ssl => connect_tls(&server).and_then(|mut stream| {
                (|| {
                    send_event_subscription(&mut stream, &server)?;
                    note_connection_up(&status, &server.id);
                    connected.store(true, Ordering::SeqCst);
                    dispatcher.dispatch(crate::dispatcher::DispatcherEvent::TakConnected {
                        server_id: server.id.clone(),
                    });
                    read_cot_stream(
                        stream,
                        CotReadContext {
                            server: &server,
                            dispatcher: &dispatcher,
                            stop: &stop,
                            delivery_ack_tx: &delivery_ack_tx,
                            outbound_rx: &outbound_rx,
                            status: &status,
                            receive_from_tak: server.receive_from_tak,
                        },
                    )
                })()
            }),
            TakServerProtocol::Quic => run_quic(
                &server,
                &dispatcher,
                &stop,
                &connected,
                &status,
                &delivery_ack_tx,
                &outbound_rx,
            ),
        };
        if connected.swap(false, Ordering::SeqCst) {
            dispatcher.dispatch(crate::dispatcher::DispatcherEvent::TakDisconnected {
                server_id: server.id.clone(),
            });
        }
        while let Ok(delivery) = outbound_rx.try_recv() {
            let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, false));
        }
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match result {
            Ok(()) => {
                if let Some(current) = status.write().get_mut(&server.id) {
                    current.last_error = Some("TAK Server closed the connection".to_owned());
                }
                log::warn!(
                    "TAK server disconnected id={} reason=connection closed",
                    server.id
                );
                retry_delay = Duration::from_secs(1);
            }
            Err(error) => {
                if let Some(current) = status.write().get_mut(&server.id) {
                    current.last_error = Some(error.clone());
                }
                log::warn!(
                    "TAK server connection failed id={} error={error}",
                    server.id
                );
            }
        }
        if let Some(current) = status.write().get_mut(&server.id) {
            current.connection = TakServerConnectionState::Reconnecting;
        }
        log::info!(
            "TAK server reconnect scheduled id={} delay_ms={}",
            server.id,
            retry_delay.as_millis()
        );
        sleep_or_stop(&stop, retry_delay);
        retry_delay = (retry_delay * 2).min(Duration::from_secs(60));
    }
    connected.store(false, Ordering::SeqCst);
    if let Some(current) = status.write().get_mut(&server.id) {
        current.connection = TakServerConnectionState::Disabled;
    }
    log::info!("TAK server worker stopped id={}", server.id);
}

fn note_connection_up(status: &Arc<RwLock<HashMap<String, TakServerStatus>>>, server_id: &str) {
    if let Some(current) = status.write().get_mut(server_id) {
        current.connection = TakServerConnectionState::Connected;
        current.connected_at = Some(now_ts().seconds.max(0) as u64);
        current.last_error = None;
    }
}

fn connect_tcp(server: &TakServer) -> Result<TcpStream, String> {
    let addresses = resolve_addresses(server)?;
    let mut failures = Vec::with_capacity(addresses.len());
    let mut connected = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => match configure_stream(&stream) {
                Ok(()) => {
                    connected = Some((stream, address));
                    break;
                }
                Err(error) => failures.push(format!("{address}: {error}")),
            },
            Err(error) => failures.push(format!("{address}: {error}")),
        }
    }
    let Some((stream, address)) = connected else {
        return Err(format!(
            "TCP connect to {} failed for all resolved addresses: {}",
            server.address(),
            failures.join("; ")
        ));
    };
    log::info!(
        "TAK server connected id={} address={} resolved={} protocol=TCP",
        server.id,
        server.address(),
        address
    );
    Ok(stream)
}

fn connect_tls(server: &TakServer) -> Result<TlsStream, String> {
    let tcp = connect_tcp(server)?;
    let config = tls_config(server)?;
    let verify_name = server
        .verify_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&server.host);
    let server_name = server_name(verify_name)?;
    let connection = rustls::ClientConnection::new(Arc::new(config), server_name)
        .map_err(|error| format!("TLS setup failed: {error}"))?;
    let stream = TlsStream {
        stream: rustls::StreamOwned::new(connection, tcp),
    };
    log::info!(
        "TAK server connected id={} address={} protocol=SSL/TLS",
        server.id,
        server.address()
    );
    Ok(stream)
}

struct TlsStream {
    stream: rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
}

impl Read for TlsStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buffer)
    }
}

impl Write for TlsStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.stream.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

enum TakStream {
    Tcp(TcpStream),
    Tls(Box<TlsStream>),
}

impl Read for TakStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.read(buffer),
            Self::Tls(stream) => stream.read(buffer),
        }
    }
}

impl Write for TakStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.write(buffer),
            Self::Tls(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Tcp(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}

struct CotReadContext<'a> {
    server: &'a TakServer,
    dispatcher: &'a DispatcherHandle,
    stop: &'a Arc<AtomicBool>,
    delivery_ack_tx: &'a Sender<(String, u64, bool)>,
    outbound_rx: &'a Receiver<QueuedCot>,
    status: &'a Arc<RwLock<HashMap<String, TakServerStatus>>>,
    receive_from_tak: bool,
}

fn read_cot_stream<S: Into<TakStream>>(
    stream: S,
    context: CotReadContext<'_>,
) -> Result<(), String> {
    let CotReadContext {
        server,
        dispatcher,
        stop,
        delivery_ack_tx,
        outbound_rx,
        status,
        receive_from_tak,
    } = context;
    let mut stream = stream.into();
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut logged_data = false;
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        flush_outbound(&mut stream, server, outbound_rx, delivery_ack_tx, status)?;
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                if let Some(current) = status.write().get_mut(&server.id) {
                    current.last_received_at = Some(now_ts().seconds.max(0) as u64);
                }
                if !logged_data && receive_from_tak {
                    log::debug!("TAK server data received id={} bytes={count}", server.id);
                    logged_data = true;
                }
                if receive_from_tak {
                    buffer.extend_from_slice(&chunk[..count]);
                    if buffer.len() > MAX_COT_BUFFER {
                        return Err("CoT receive buffer exceeded 8 MiB".to_owned());
                    }
                    dispatch_complete_events(&mut buffer, server, dispatcher, status)?;
                }
            }
            Err(error)
                if error.kind() == io::ErrorKind::TimedOut
                    || error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(format!("CoT read failed: {error}")),
        }
    }
}

fn send_event_subscription<S: Write>(stream: &mut S, server: &TakServer) -> Result<(), String> {
    stream
        .write_all(TAK_EVENT_SUBSCRIPTION)
        .map_err(|error| format!("TAK event subscription failed: {error}"))?;
    stream
        .flush()
        .map_err(|error| format!("TAK event subscription flush failed: {error}"))?;
    log::debug!(
        "TAK server event subscription sent id={} mode=event",
        server.id
    );
    Ok(())
}

fn flush_outbound(
    stream: &mut TakStream,
    server: &TakServer,
    outbound_rx: &Receiver<QueuedCot>,
    delivery_ack_tx: &Sender<(String, u64, bool)>,
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
) -> Result<(), String> {
    while let Ok(delivery) = outbound_rx.try_recv() {
        let cot = cot_for_server(server, &delivery.cot);
        if let Err(error) = stream.write_all(cot.as_bytes()) {
            let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, false));
            return Err(format!("TAK CoT send failed: {error}"));
        }
        if let Err(error) = stream.flush() {
            let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, false));
            return Err(format!("TAK CoT flush failed: {error}"));
        }
        let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, true));
        if let Some(current) = status.write().get_mut(&server.id) {
            current.last_sent_at = Some(now_ts().seconds.max(0) as u64);
        }
        log::debug!("TAK outbound CoT sent id={} bytes={}", server.id, cot.len());
    }
    Ok(())
}

fn dispatch_complete_events(
    buffer: &mut Vec<u8>,
    server: &TakServer,
    dispatcher: &DispatcherHandle,
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
) -> Result<(), String> {
    while let Some(relative_end) = buffer
        .windows(b"</event>".len())
        .position(|window| window == b"</event>")
    {
        let end = relative_end + b"</event>".len();
        let event = String::from_utf8(buffer[..end].to_vec())
            .map_err(|error| format!("TAK server {} sent non-UTF-8 CoT: {error}", server.id))?;
        buffer.drain(..end);
        let contacts = status
            .read()
            .get(&server.id)
            .map(|current| current.contacts.clone())
            .unwrap_or_default();
        match dispatcher.dispatch_tak_cot_from_server(
            &server.id,
            &event,
            now_ts().seconds.max(0) as u64,
            &contacts,
        ) {
            Ok(count) => {
                log::debug!("TAK server CoT dispatched id={} objects={count}", server.id);
            }
            Err(error) => {
                log::warn!(
                    "TAK server sent unsupported or malformed CoT; keeping stream open id={} error={error}",
                    server.id
                );
            }
        }
    }
    Ok(())
}

fn cot_for_server<'a>(server: &TakServer, cot: &'a str) -> std::borrow::Cow<'a, str> {
    let Some(callsign) = server
        .tak_callsign
        .as_deref()
        .filter(|callsign| !callsign.trim().is_empty())
    else {
        return std::borrow::Cow::Borrowed(cot);
    };
    let has_pli_uid = cot.contains("<uid Droid='") || cot.contains("<uid Droid=\"");
    let has_sender_callsign = cot.contains("senderCallsign='") || cot.contains("senderCallsign=\"");
    let has_creator_callsign =
        cot.contains("<creator callsign='") || cot.contains("<creator callsign=\"");
    if !has_pli_uid && !has_sender_callsign && !has_creator_callsign {
        return std::borrow::Cow::Borrowed(cot);
    }
    let escaped = callsign
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;");
    let cot = if has_pli_uid {
        replace_xml_attribute(cot, "<contact callsign='", &escaped)
    } else {
        cot.to_owned()
    };
    let cot = replace_xml_attribute(&cot, "<uid Droid='", &escaped);
    let cot = replace_xml_attribute(&cot, "senderCallsign='", &escaped);
    let cot = replace_xml_attribute(&cot, "<creator callsign='", &escaped);
    std::borrow::Cow::Owned(cot)
}

fn replace_xml_attribute(xml: &str, marker: &str, replacement: &str) -> String {
    let Some(start) = xml.find(marker).map(|start| start + marker.len()) else {
        return xml.to_owned();
    };
    let Some(relative_end) = xml[start..].find('\'') else {
        return xml.to_owned();
    };
    let end = start + relative_end;
    format!("{}{}{}", &xml[..start], replacement, &xml[end..])
}

impl From<TcpStream> for TakStream {
    fn from(stream: TcpStream) -> Self {
        Self::Tcp(stream)
    }
}

impl From<TlsStream> for TakStream {
    fn from(stream: TlsStream) -> Self {
        Self::Tls(Box::new(stream))
    }
}

fn resolve_addresses(server: &TakServer) -> Result<Vec<SocketAddr>, String> {
    let addresses = server
        .address()
        .to_socket_addrs()
        .map_err(|error| format!("resolve {} failed: {error}", server.address()))?
        .collect::<Vec<_>>();
    if addresses.is_empty() {
        return Err(format!("no address resolved for {}", server.address()));
    }
    Ok(addresses)
}

fn resolve_address(server: &TakServer) -> Result<SocketAddr, String> {
    resolve_addresses(server)?
        .into_iter()
        .next()
        .ok_or_else(|| format!("no address resolved for {}", server.address()))
}

fn configure_stream(stream: &TcpStream) -> Result<(), String> {
    stream
        .set_read_timeout(Some(READ_TIMEOUT))
        .map_err(|error| format!("set TAK read timeout failed: {error}"))?;
    stream
        .set_write_timeout(Some(READ_TIMEOUT))
        .map_err(|error| format!("set TAK write timeout failed: {error}"))
}

fn server_name(host: &str) -> Result<ServerName<'static>, String> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return Ok(ServerName::IpAddress(address.into()));
    }
    ServerName::try_from(host.to_owned())
        .map_err(|error| format!("invalid TLS server name: {error}"))
}

fn tls_config(server: &TakServer) -> Result<rustls::ClientConfig, String> {
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    for certificate in native.certs {
        let _ = roots.add(certificate);
    }

    // Older profiles stored the whole imported package. Decode those on the
    // fly so profiles created before the PEM fields were added keep working.
    let imported = server
        .certificate_package
        .as_deref()
        .and_then(|package| {
            crate::tak::import_tak_file(
                package,
                server
                    .certificate_package_name
                    .as_deref()
                    .unwrap_or("certificate.zip"),
                "atakatak",
            )
            .ok()
        })
        .and_then(|imports| imports.into_iter().next());

    let ca_pem = server
        .ca_certificate_pem
        .as_deref()
        .or_else(|| imported.as_ref()?.ca_certificate_pem.as_deref());
    if let Some(ca_pem) = ca_pem {
        let certificates = CertificateDer::pem_slice_iter(ca_pem.as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("invalid TAK server CA certificate: {error}"))?;
        for certificate in certificates {
            roots
                .add(certificate)
                .map_err(|error| format!("invalid TAK server CA certificate: {error}"))?;
        }
    }

    let certificate_pem = server
        .client_certificate_pem
        .as_deref()
        .or_else(|| imported.as_ref()?.client_certificate_pem.as_deref());
    let private_key_pem = server
        .client_private_key_pem
        .as_deref()
        .or_else(|| imported.as_ref()?.client_private_key_pem.as_deref());
    let client_certificates = if let Some(pem) = certificate_pem {
        CertificateDer::pem_slice_iter(pem.as_bytes())
            .collect::<Result<Vec<CertificateDer<'static>>, _>>()
            .map_err(|error| format!("invalid TAK client certificate: {error}"))?
    } else {
        Vec::new()
    };
    let private_key = if let Some(pem) = private_key_pem {
        PrivateKeyDer::pem_slice_iter(pem.as_bytes())
            .next()
            .transpose()
            .map_err(|error| format!("invalid TAK client private key: {error}"))?
    } else {
        None
    };
    let builder = rustls::ClientConfig::builder().with_root_certificates(roots);
    match (client_certificates.is_empty(), private_key) {
        (false, Some(key)) => builder
            .with_client_auth_cert(client_certificates, key)
            .map_err(|error| format!("invalid TAK client certificate: {error}")),
        (true, None) => Ok(builder.with_no_client_auth()),
        (false, None) => {
            Err("TAK package contains a client certificate but no private key".to_owned())
        }
        (true, Some(_)) => {
            Err("TAK package contains a private key but no client certificate".to_owned())
        }
    }
}

fn run_quic(
    server: &TakServer,
    dispatcher: &DispatcherHandle,
    stop: &Arc<AtomicBool>,
    connected: &Arc<AtomicBool>,
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
    delivery_ack_tx: &Sender<(String, u64, bool)>,
    outbound_rx: &Receiver<QueuedCot>,
) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("create QUIC runtime failed: {error}"))?;

    runtime.block_on(run_quic_async(
        server,
        dispatcher,
        stop,
        connected,
        status,
        delivery_ack_tx,
        outbound_rx,
    ))
}

async fn run_quic_async(
    server: &TakServer,
    dispatcher: &DispatcherHandle,
    stop: &Arc<AtomicBool>,
    connected: &Arc<AtomicBool>,
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
    delivery_ack_tx: &Sender<(String, u64, bool)>,
    outbound_rx: &Receiver<QueuedCot>,
) -> Result<(), String> {
    let address = resolve_address(server)?;
    let bind_address = if address.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let mut endpoint = quinn::Endpoint::client(
        bind_address
            .parse()
            .map_err(|error| format!("QUIC bind address failed: {error}"))?,
    )
    .map_err(|error| format!("QUIC endpoint failed: {error}"))?;
    let mut config = tls_config(server)?;
    config.alpn_protocols = vec![b"takstream".to_vec()];
    let quic_config = quinn::crypto::rustls::QuicClientConfig::try_from(Arc::new(config))
        .map_err(|error| format!("QUIC TLS setup failed: {error:?}"))?;
    endpoint.set_default_client_config(quinn::ClientConfig::new(Arc::new(quic_config)));
    let verify_name = server
        .verify_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&server.host);
    let connection = endpoint
        .connect(address, verify_name)
        .map_err(|error| format!("QUIC connect setup failed: {error}"))?
        .await
        .map_err(|error| format!("QUIC connect failed: {error}"))?;
    log::info!(
        "TAK server connected id={} address={} protocol=QUIC",
        server.id,
        server.address()
    );
    let (mut send, mut receive) = connection
        .open_bi()
        .await
        .map_err(|error| format!("QUIC stream open failed: {error}"))?;
    send.write_all(TAK_EVENT_SUBSCRIPTION)
        .await
        .map_err(|error| format!("QUIC event subscription failed: {error}"))?;
    send.flush()
        .await
        .map_err(|error| format!("QUIC event subscription flush failed: {error}"))?;
    note_connection_up(status, &server.id);
    connected.store(true, Ordering::SeqCst);
    dispatcher.dispatch(crate::dispatcher::DispatcherEvent::TakConnected {
        server_id: server.id.clone(),
    });
    log::debug!(
        "TAK server event subscription sent id={} mode=event",
        server.id
    );
    let mut buffer = Vec::new();
    let mut logged_data = false;
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        while let Ok(delivery) = outbound_rx.try_recv() {
            let cot = cot_for_server(server, &delivery.cot);
            if let Err(error) = send.write_all(cot.as_bytes()).await {
                let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, false));
                return Err(format!("QUIC CoT send failed: {error}"));
            }
            if let Err(error) = send.flush().await {
                let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, false));
                return Err(format!("QUIC CoT flush failed: {error}"));
            }
            let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, true));
            if let Some(current) = status.write().get_mut(&server.id) {
                current.last_sent_at = Some(now_ts().seconds.max(0) as u64);
            }
            log::debug!("TAK outbound CoT sent id={} bytes={}", server.id, cot.len());
        }
        let chunk = match tokio::time::timeout(
            Duration::from_millis(500),
            receive.read_chunk(16 * 1024, true),
        )
        .await
        {
            Ok(chunk) => chunk.map_err(|error| format!("QUIC CoT read failed: {error}"))?,
            Err(_) => continue,
        };
        let Some(chunk) = chunk else {
            return Ok(());
        };
        if let Some(current) = status.write().get_mut(&server.id) {
            current.last_received_at = Some(now_ts().seconds.max(0) as u64);
        }
        if !logged_data {
            log::debug!(
                "TAK server data received id={} bytes={}",
                server.id,
                chunk.bytes.len()
            );
            logged_data = true;
        }
        buffer.extend_from_slice(&chunk.bytes);
        if buffer.len() > MAX_COT_BUFFER {
            return Err("CoT receive buffer exceeded 8 MiB".to_owned());
        }
        dispatch_complete_events(&mut buffer, server, dispatcher, status)?;
    }
}

fn sleep_or_stop(stop: &Arc<AtomicBool>, duration: Duration) {
    let started = std::time::Instant::now();
    while started.elapsed() < duration && !stop.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(100));
    }
}
