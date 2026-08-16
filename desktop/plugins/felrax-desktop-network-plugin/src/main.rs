mod grpc;

pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

#[allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]
pub mod felrax_sdk {
    include!(concat!(env!("OUT_DIR"), "/felrax_sdk.rs"));
}

use crate::felrax_message::{Envelope, ReplayStatus, Version, envelope};
use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use crossbeam_channel::bounded;
use felrax_sdk::{
    FelraxResult_FELRAX_NO_MSG as FELRAX_NO_MSG, FelraxResult_FELRAX_OK as FELRAX_OK,
};
use prost::Message;
use std::ptr;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread;
use std::time::Duration;
use tokio::sync::mpsc;

fn process_envelope(env: Envelope, to_sdk: &crossbeam_channel::Sender<Envelope>) {
    match env.body.as_ref() {
        Some(envelope::Body::Encrypted(_) | envelope::Body::ReplayStatus(_)) => {
            if to_sdk.send(env).is_err() {
                log::error!("sdk receiver dropped");
            }
        }
        _ => {
            log::warn!(
                "dropping unsupported inbound message={}; network traffic must be encrypted",
                short_message_id(&env.transport_uid)
            );
        }
    }
}

fn short_message_id(bytes: &[u8]) -> String {
    const EDGE_BYTES: usize = 4;
    if bytes.len() <= EDGE_BYTES * 2 {
        return bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    }
    format!(
        "{}…{}",
        bytes[..EDGE_BYTES]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        bytes[bytes.len() - EDGE_BYTES..]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn replay_status(active: bool, scanned: usize) -> Envelope {
    Envelope {
        version: Version::Version1 as i32,
        transport_uid: uuid::Uuid::new_v4().as_bytes().to_vec(),
        group_id: vec![0; 16],
        body: Some(envelope::Body::ReplayStatus(ReplayStatus {
            active,
            scanned: scanned as u64,
        })),
    }
}

pub struct Sdk {
    handle: *mut std::ffi::c_void,
    session_id: u64,
}

unsafe impl Send for Sdk {}

impl Drop for Sdk {
    fn drop(&mut self) {
        unsafe { felrax_sdk::felrax_client_close(self.handle) }
    }
}

impl Sdk {
    pub fn connect() -> Result<Self> {
        let connection = unsafe { felrax_sdk::felrax_client_connect() };
        if connection.is_null() {
            return Err(anyhow!("failed to connect to felrax host at"));
        }

        let mut sdk = Self {
            handle: connection,
            session_id: 0,
        };
        let plugin_id = std::env::var("FELRAX_PLUGIN_ID").unwrap_or_else(|_| "network".to_owned());
        let token = std::env::var("FELRAX_PLUGIN_TOKEN").context("missing plugin launch token")?;
        let welcome = sdk.request(serde_json::json!({
            "requestId": "connect",
            "type": "connect",
            "pluginId": plugin_id,
            "apiVersion": 1,
            "token": token,
            "capabilities": ["network.transport"]
        }))?;
        sdk.session_id = welcome["sessionId"]
            .as_u64()
            .ok_or_else(|| anyhow!("host returned no plugin session"))?;
        sdk.request(serde_json::json!({
            "requestId": "subscribe",
            "sessionId": sdk.session_id,
            "type": "subscribe",
            "network": true,
            "includeSnapshot": false
        }))?;
        Ok(sdk)
    }

    pub fn send(&mut self, env: &Envelope) -> Result<Envelope> {
        let mut buf = Vec::with_capacity(env.encoded_len());
        env.encode(&mut buf).context("failed to encode envelope")?;

        let session_id = self.session_id;
        let response = self.request(serde_json::json!({
            "requestId": format!("inbound-{}", short_message_id(&env.transport_uid)),
            "sessionId": session_id,
            "type": "sendNetworkEnvelope",
            "dataBase64": BASE64.encode(buf)
        }))?;
        let ack = response["result"]["dataBase64"]
            .as_str()
            .ok_or_else(|| anyhow!("host returned no network acknowledgement"))?;
        let bytes = BASE64
            .decode(ack)
            .context("invalid acknowledgement encoding")?;
        Envelope::decode(bytes.as_slice()).context("failed to decode response envelope")
    }

    pub fn poll(&mut self) -> Result<Option<Envelope>> {
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;

        let poll_res = unsafe {
            felrax_sdk::felrax_plugin_poll_event(self.handle, &mut out_ptr, &mut out_len)
        };

        match poll_res {
            FELRAX_OK => {
                let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
                unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };
                let event: serde_json::Value =
                    serde_json::from_slice(&bytes).context("invalid plugin event")?;
                if event["type"].as_str() != Some("networkEnvelope") {
                    return Ok(None);
                }
                let encoded = event["dataBase64"]
                    .as_str()
                    .ok_or_else(|| anyhow!("network event contains no envelope"))?;
                let bytes = BASE64
                    .decode(encoded)
                    .context("invalid network event encoding")?;
                Ok(Some(
                    Envelope::decode(bytes.as_slice())
                        .context("failed to decode event envelope")?,
                ))
            }
            FELRAX_NO_MSG => Ok(None),
            other => Err(anyhow!("sdk poll failed with code {}", other)),
        }
    }

    fn request(&mut self, request: serde_json::Value) -> Result<serde_json::Value> {
        let bytes = serde_json::to_vec(&request)?;
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len = 0usize;
        let result = unsafe {
            felrax_sdk::felrax_plugin_request(
                self.handle,
                bytes.as_ptr(),
                bytes.len(),
                &mut out_ptr,
                &mut out_len,
            )
        };
        if result != FELRAX_OK {
            return Err(anyhow!("plugin request failed with code {result}"));
        }
        let response = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };
        let response: serde_json::Value = serde_json::from_slice(&response)?;
        if response["ok"].as_bool() != Some(true) {
            return Err(anyhow!("plugin request rejected: {}", response));
        }
        Ok(response)
    }
}

fn start_sdk_thread(
    cmd_rx: crossbeam_channel::Receiver<Envelope>,
    to_grpc_tx: mpsc::UnboundedSender<Envelope>,
    connected_tx: mpsc::UnboundedSender<()>,
) {
    use std::collections::VecDeque;

    thread::Builder::new()
        .name("sdk-thread".into())
        .spawn(move || {
            log::info!("sdk thread started");
            let mut sdk: Option<Sdk> = None;
            let mut pending: VecDeque<Envelope> = VecDeque::new();

            let mut backoff = Duration::from_millis(200);
            let backoff_max = Duration::from_secs(5);
            let mut reconnect_attempts = 0u32;

            loop {
                while let Ok(cmd) = cmd_rx.try_recv() {
                    pending.push_back(cmd);
                }

                if sdk.is_none() {
                    match Sdk::connect() {
                        Ok(s) => {
                            log::info!("sdk connected");
                            sdk = Some(s);
                            let _ = connected_tx.send(());
                            backoff = Duration::from_millis(200);
                            reconnect_attempts = 0;
                        }
                        Err(e) => {
                            reconnect_attempts += 1;
                            if reconnect_attempts == 1 || reconnect_attempts % 10 == 0 {
                                log::error!(
                                    "sdk connection failed (attempt {}): {:#}",
                                    reconnect_attempts,
                                    e
                                );
                            }
                            thread::sleep(backoff);
                            backoff = (backoff * 2).min(backoff_max);
                            continue;
                        }
                    }
                }

                let mut did_work = false;

                if let Some(s) = sdk.as_mut() {
                    while let Some(cmd) = pending.pop_front() {
                        match s.send(&cmd) {
                            Ok(_) => {
                                did_work = true;
                            }
                            Err(e) => {
                                log::error!("sdk send failed: {:#}", e);
                                pending.push_front(cmd);
                                sdk = None;
                                break;
                            }
                        }
                    }
                }

                if let Some(s) = sdk.as_mut() {
                    match s.poll() {
                        Ok(Some(evt)) => {
                            if to_grpc_tx.send(evt).is_err() {
                                log::error!("grpc receiver dropped");
                            }
                            did_work = true;
                        }
                        Ok(None) => {}
                        Err(e) => {
                            log::error!("sdk poll failed: {:#}", e);
                            sdk = None;
                        }
                    }
                }

                if !did_work {
                    thread::sleep(Duration::from_millis(10));
                }
            }
        })
        .expect("failed to spawn sdk-thread");
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    log::info!("desktop_network_plugin starting");

    let (to_sdk_tx, to_sdk_rx) = bounded::<Envelope>(2_000);
    let (from_sdk_tx, mut from_sdk_rx) = mpsc::unbounded_channel::<Envelope>();
    let (sdk_connected_tx, mut sdk_connected_rx) = mpsc::unbounded_channel::<()>();
    let (grpc_connected_tx, mut grpc_connected_rx) = mpsc::unbounded_channel::<u64>();
    let history_syncing = Arc::new(AtomicBool::new(false));
    let pending_live = Arc::new(Mutex::new(std::collections::VecDeque::<Envelope>::new()));

    start_sdk_thread(to_sdk_rx, from_sdk_tx, sdk_connected_tx);

    //let server_addr = "192.168.3.11:50051";
    let server_addr = "212.227.39.208:50051";

    let grpc = grpc::GrpcClient::start(
        server_addr,
        {
            let to_sdk_tx = to_sdk_tx.clone();
            let history_syncing = history_syncing.clone();
            let pending_live = pending_live.clone();
            move |env| {
                if history_syncing.load(Ordering::SeqCst) {
                    pending_live.lock().unwrap().push_back(env);
                } else {
                    process_envelope(env, &to_sdk_tx);
                }
            }
        },
        {
            let history_syncing = history_syncing.clone();
            move |generation| {
                history_syncing.store(true, Ordering::SeqCst);
                let _ = grpc_connected_tx.send(generation);
            }
        },
    )
    .await
    .context("failed to start grpc client")?;

    log::info!("plugin running");

    let mut sdk_generation = 0_u64;
    let mut grpc_generation = 0_u64;
    let mut fetched_pair = None;
    let replay_epoch = Arc::new(AtomicU64::new(0));
    let mut replay_cache = grpc::load_replay_cache();
    let mut cache_replayed_sdk_generation = 0_u64;

    loop {
        let mut connection_changed = false;
        tokio::select! {
            connected = sdk_connected_rx.recv() => {
                let Some(()) = connected else {
                    log::warn!("sdk connection notification channel closed");
                    break;
                };
                sdk_generation = sdk_generation.saturating_add(1);
                connection_changed = true;
            }
            connected = grpc_connected_rx.recv() => {
                let Some(generation) = connected else {
                    log::warn!("grpc connection notification channel closed");
                    break;
                };
                grpc_generation = generation;
                connection_changed = true;
            }
            event = from_sdk_rx.recv() => {
                let Some(evt) = event else {
                    log::warn!("sdk event channel closed");
                    break;
                };
                log::debug!(
                    "Host outbound message={} body={}",
                    short_message_id(&evt.transport_uid),
                    match evt.body.as_ref() {
                        Some(envelope::Body::Encrypted(_)) => "encrypted",
                        Some(envelope::Body::ReplayStatus(_)) => "replay-status",
                        Some(envelope::Body::Ack(_)) => "ack",
                        None => "none",
                    }
                );
                grpc.send(evt).await;
            }
        }

        let connection_pair = (sdk_generation, grpc_generation);
        if connection_changed
            && sdk_generation > 0
            && grpc_generation > 0
            && fetched_pair != Some(connection_pair)
        {
            let replay_id = replay_epoch.fetch_add(1, Ordering::SeqCst) + 1;
            process_envelope(replay_status(true, 0), &to_sdk_tx);
            if cache_replayed_sdk_generation != sdk_generation {
                if let Some(cache) = replay_cache.as_ref() {
                    replay_history(
                        grpc::ordered_replay(cache.snapshot.clone()),
                        replay_id,
                        replay_epoch.clone(),
                        to_sdk_tx.clone(),
                    )
                    .await;
                }
                cache_replayed_sdk_generation = sdk_generation;
            }
            log::info!(
                "connections ready; syncing paged history (sdk={}, grpc={})",
                sdk_generation,
                grpc_generation
            );
            match grpc::sync_history(server_addr, replay_cache.clone()).await {
                Ok(sync) => {
                    fetched_pair = Some(connection_pair);
                    grpc::save_replay_cache(&sync.cache);
                    replay_cache = Some(sync.cache);
                    log::info!("history sync scanned {} messages", sync.scanned);
                    replay_history(
                        sync.replay,
                        replay_id,
                        replay_epoch.clone(),
                        to_sdk_tx.clone(),
                    )
                    .await;
                    finish_history_sync(&history_syncing, &pending_live, &to_sdk_tx);
                    process_envelope(replay_status(false, sync.scanned), &to_sdk_tx);
                }
                Err(e) => {
                    log::warn!("history refetch failed: {:#}", e);
                    finish_history_sync(&history_syncing, &pending_live, &to_sdk_tx);
                    process_envelope(replay_status(false, 0), &to_sdk_tx);
                }
            }
        }
    }
    Ok(())
}

fn finish_history_sync(
    history_syncing: &AtomicBool,
    pending_live: &Mutex<std::collections::VecDeque<Envelope>>,
    to_sdk_tx: &crossbeam_channel::Sender<Envelope>,
) {
    history_syncing.store(false, Ordering::SeqCst);
    let mut pending = pending_live.lock().unwrap();
    while let Some(envelope) = pending.pop_front() {
        process_envelope(envelope, to_sdk_tx);
    }
}

async fn replay_history(
    messages: Vec<Envelope>,
    replay_id: u64,
    replay_epoch: Arc<AtomicU64>,
    to_sdk_tx: crossbeam_channel::Sender<Envelope>,
) {
    for page in messages.chunks(100) {
        if replay_epoch.load(Ordering::SeqCst) != replay_id {
            log::info!("superseded history replay stopped");
            return;
        }
        for envelope in page {
            process_envelope(envelope.clone(), &to_sdk_tx);
        }
        tokio::task::yield_now().await;
    }
    log::info!("history replay completed");
}
