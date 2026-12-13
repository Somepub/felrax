use super::super::{
    groups::{
        download_mission_file, query_mission_contents, query_mission_cot, query_server_contacts,
        query_server_group_contacts, query_server_groups, query_server_missions, set_server_groups,
    },
    package_import::import_package_cot,
};
use super::SERVER_API_REFRESH_INTERVAL;
use super::manager::TakServerApiCommand;
use crate::{
    dispatcher::DispatcherHandle,
    profile::{TakServer, TakServerGroup, TakServerGroupStatus, TakServerStatus},
    time::now_ts,
};
use crossbeam_channel::Receiver;
use parking_lot::RwLock;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) fn run_group_watcher(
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
                            match import_package_cot(&path, &dispatcher) {
                                Ok(imported) => log::info!(
                                    "TAK mission file downloaded server={} mission={} file={} path={} imported_cot={imported}",
                                    server.id,
                                    mission_name,
                                    content.name,
                                    path_text
                                ),
                                Err(error) => log::warn!(
                                    "TAK mission file saved but CoT import failed server={} mission={} file={} path={} error={}",
                                    server.id,
                                    mission_name,
                                    content.name,
                                    path_text,
                                    error
                                ),
                            }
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

fn group_fingerprint(groups: &[TakServerGroup]) -> String {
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
