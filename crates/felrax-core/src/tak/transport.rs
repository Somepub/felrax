//! Transport integration for TAK integration.

mod api;
mod connection;
mod io;
mod manager;

use super::TakOutboundMessage;
use crate::{
    dispatcher::DispatcherHandle,
    profile::{ProfileHandle, TakServerGroup, TakServerMissionContent, TakServerStatus},
};
use crossbeam_channel::Sender;
use manager::{TakManagerChannels, TakServerApiCommand, run_manager};
use parking_lot::{Mutex, RwLock};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

const MAX_COT_BUFFER: usize = 8 * 1024 * 1024;
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);
const SERVER_API_REFRESH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);
const MAX_PENDING_COT_PER_SERVER: usize = 512;
const TAK_EVENT_SUBSCRIPTION: &[u8] = b"<takserver><subscribe>event</subscribe></takserver>";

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

    pub fn set_groups(&self, server_id: &str, groups: Vec<TakServerGroup>) -> bool {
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
        content: TakServerMissionContent,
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
