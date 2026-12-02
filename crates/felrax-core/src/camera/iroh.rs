//! Iroh handling for Felrax core camera.

use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, TrySendError};
use iroh::Watcher as _;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use web_time::Duration;

use super::vp8::Vp8Frame;
use super::{StreamReceiver, StreamTransportState, viewer::set_transport_state};
use crate::camera::VideoCodec;
use crate::profile::{Identity, uid_for_public_key};

const ALPN: &[u8] = b"felrax-video";
const MAX_NAL_SIZE: usize = 1024 * 1024;
const MAX_BUFFER_SIZE: usize = MAX_NAL_SIZE + 65_536;
#[cfg(target_os = "android")]
const NETWORK_CHANGE_SETTLE_TIMEOUT: Duration = Duration::from_secs(3);

struct SharedEndpoint {
    runtime: tokio::runtime::Runtime,
    endpoint: iroh::Endpoint,
    network_changes: tokio::sync::watch::Sender<u64>,
}

static ENDPOINTS: OnceLock<Mutex<HashMap<String, Arc<SharedEndpoint>>>> = OnceLock::new();

#[cfg(target_os = "android")]
pub(crate) fn notify_network_change() {
    let shared_endpoints = ENDPOINTS
        .get()
        .and_then(|endpoints| endpoints.lock().ok())
        .map(|endpoints| endpoints.values().cloned().collect::<Vec<_>>())
        .unwrap_or_default();

    for shared in shared_endpoints {
        let runtime = shared.runtime.handle().clone();
        runtime.spawn(async move {
            notify_endpoint_network_change(&shared.endpoint).await;
            shared.network_changes.send_modify(|generation| {
                *generation = generation.wrapping_add(1);
            });
        });
    }
}

#[cfg(target_os = "android")]
pub(crate) async fn notify_endpoint_network_change(
    endpoint: &iroh::Endpoint,
) -> iroh::EndpointAddr {
    let mut addresses = endpoint.watch_addr();
    let previous = addresses.get();
    endpoint.network_change().await;

    let updated = tokio::time::timeout(NETWORK_CHANGE_SETTLE_TIMEOUT, async {
        loop {
            match addresses.updated().await {
                Ok(address) if address != previous => return Some(address),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten();

    let address_updated = updated.is_some();
    let address = updated.unwrap_or_else(|| endpoint.addr());
    log::info!(
        "Iroh network change settled address_updated={} relay_count={} direct_count={}",
        address_updated,
        address.relay_urls().count(),
        address.ip_addrs().count()
    );
    address
}

pub(crate) fn camera_endpoint(identity: &Identity) -> Result<iroh::Endpoint> {
    Ok(shared_endpoint(identity, &identity.uid)?.endpoint.clone())
}

fn shared_endpoint(identity: &Identity, sender_uid: &str) -> Result<Arc<SharedEndpoint>> {
    let endpoints = ENDPOINTS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut endpoints = endpoints
        .lock()
        .map_err(|_| anyhow::anyhow!("Iroh endpoint cache was poisoned"))?;
    if let Some(endpoint) = endpoints.get(&identity.uid) {
        return Ok(endpoint.clone());
    }

    let secret_key = iroh::SecretKey::from_bytes(&identity.signing_secret);
    if secret_key.public().as_bytes() != &identity.signing_public_key() {
        anyhow::bail!("[{sender_uid}] local Iroh identity does not match the Felrax profile");
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("unable to start shared Iroh runtime")?;
    let endpoint = runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(15),
            iroh::Endpoint::builder(iroh::endpoint::presets::N0)
                .secret_key(secret_key)
                .clear_address_lookup()
                .alpns(vec![ALPN.to_vec()])
                .bind(),
        )
        .await
        .map_err(|_| anyhow::anyhow!("shared Iroh endpoint bind timed out"))?
        .context("unable to bind shared Iroh endpoint")
    })?;
    if uid_for_public_key(endpoint.id().as_bytes()) != identity.uid {
        runtime.block_on(endpoint.close());
        anyhow::bail!(
            "[{sender_uid}] local Iroh endpoint identity does not match the Felrax profile"
        );
    }

    let relay_endpoint = endpoint.clone();
    runtime.spawn(async move {
        let mut watcher = relay_endpoint.home_relay_status();
        let mut statuses = watcher.get();
        loop {
            for relay in &statuses {
                log::info!(
                    "Camera Iroh relay status endpoint={} relay={} connected={} error={:?}",
                    relay_endpoint.id().fmt_short(),
                    relay.url(),
                    relay.is_connected(),
                    relay.last_error()
                );
            }
            match watcher.updated().await {
                Ok(updated) => statuses = updated,
                Err(_) => break,
            }
        }
    });

    let (network_changes, _) = tokio::sync::watch::channel(0);
    let shared = Arc::new(SharedEndpoint {
        runtime,
        endpoint,
        network_changes,
    });
    endpoints.insert(identity.uid.clone(), shared.clone());
    Ok(shared)
}

pub struct IrohStream {
    ticket_bytes: Vec<u8>,
    sender_uid: String,
    identity: Identity,
    codec: VideoCodec,
}

impl IrohStream {
    pub fn new(
        ticket_bytes: Vec<u8>,
        sender_uid: String,
        identity: Identity,
        codec: VideoCodec,
    ) -> Self {
        Self {
            ticket_bytes,
            sender_uid,
            identity,
            codec,
        }
    }
}

impl StreamReceiver for IrohStream {
    fn run(
        self: Box<Self>,
        nal_tx: Sender<Vec<u8>>,
        nal_rx: Receiver<Vec<u8>>,
        keep_running: Arc<AtomicBool>,
        state: Arc<Mutex<StreamTransportState>>,
    ) {
        let sender_uid = self.sender_uid;
        let identity = self.identity;
        let codec = self.codec;
        let addr = match serde_json::from_slice::<iroh::EndpointAddr>(&self.ticket_bytes) {
            Ok(addr) => addr,
            Err(error) => {
                log::error!("[{sender_uid}] invalid Iroh camera address: {error}");
                set_transport_state(
                    &state,
                    StreamTransportState::Failed(format!("invalid Iroh camera address: {error}")),
                );
                return;
            }
        };
        if uid_for_public_key(addr.id.as_bytes()) != sender_uid {
            log::error!(
                "[{sender_uid}] Iroh camera offer identity does not match its Felrax sender"
            );
            set_transport_state(
                &state,
                StreamTransportState::Failed(
                    "Iroh camera offer identity does not match its Felrax sender".to_owned(),
                ),
            );
            return;
        }

        set_transport_state(&state, StreamTransportState::Connecting);
        let shared = match shared_endpoint(&identity, &sender_uid) {
            Ok(shared) => shared,
            Err(error) => {
                let message = format!("{error:#}");
                log::error!("[{sender_uid}] unable to initialize Iroh receiver: {message}");
                set_transport_state(&state, StreamTransportState::Failed(message));
                return;
            }
        };
        let endpoint = shared.endpoint.clone();
        let mut network_changes = shared.network_changes.subscribe();
        shared.runtime.block_on(async move {

            log::info!(
                "[{sender_uid}] Iroh receiver ready target={} relay_count={} direct_count={}",
                addr.id.fmt_short(),
                addr.relay_urls().count(),
                addr.ip_addrs().count()
            );

            while keep_running.load(Ordering::Acquire) {
                let connection = tokio::select! {
                    _ = wait_until_stopped(&keep_running) => break,
                    changed = network_changes.changed() => {
                        if changed.is_ok() {
                            log::info!("[{sender_uid}] Android network changed during Iroh connect; retrying immediately");
                            set_transport_state(&state, StreamTransportState::Reconnecting("network changed".to_owned()));
                        }
                        continue;
                    }
                    result = tokio::time::timeout(
                        Duration::from_secs(30),
                        endpoint.connect(addr.clone(), ALPN),
                    ) => match result {
                        Ok(Ok(connection)) => connection,
                        Ok(Err(error)) => {
                            log::warn!("[{sender_uid}] Iroh connect failed: {error}");
                            set_transport_state(&state, StreamTransportState::Reconnecting(error.to_string()));
                            tokio::time::sleep(Duration::from_secs(1)).await;
                            continue;
                        }
                        Err(_) => {
                            log::warn!("[{sender_uid}] Iroh connect timed out");
                            set_transport_state(&state, StreamTransportState::Reconnecting("connection attempt timed out".to_owned()));
                            tokio::time::sleep(Duration::from_secs(1)).await;
                            continue;
                        }
                    }
                };

                log::info!(
                    "[{sender_uid}] Iroh camera connected remote={}",
                    connection.remote_id().fmt_short()
                );
                set_transport_state(&state, StreamTransportState::Connected);

                let result = tokio::select! {
                    _ = wait_until_stopped(&keep_running) => break,
                    changed = network_changes.changed() => {
                        if changed.is_ok() {
                            log::info!("[{sender_uid}] Android network changed during Iroh stream; reconnecting immediately");
                            set_transport_state(&state, StreamTransportState::Reconnecting("network changed".to_owned()));
                            continue;
                        }
                        Err(anyhow::anyhow!("Iroh network change watcher stopped"))
                    }
                    result = receive_stream(
                        &connection,
                        &nal_tx,
                        &nal_rx,
                        &keep_running,
                        &sender_uid,
                        codec,
                        &state,
                    ) => result,
                };
                if let Err(error) = result
                    && keep_running.load(Ordering::Acquire)
                {
                    log::warn!("[{sender_uid}] Iroh stream ended: {error:#}");
                    set_transport_state(&state, StreamTransportState::Reconnecting(format!("{error:#}")));
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }

            set_transport_state(&state, StreamTransportState::Stopped);
            log::info!("[{sender_uid}] Iroh receiver stopped; shared endpoint remains available");
        });
    }

    fn label(&self) -> &str {
        "Iroh"
    }
}

async fn receive_stream(
    connection: &iroh::endpoint::Connection,
    nal_tx: &Sender<Vec<u8>>,
    nal_rx: &Receiver<Vec<u8>>,
    keep_running: &Arc<AtomicBool>,
    sender_uid: &str,
    codec: VideoCodec,
    state: &Arc<Mutex<StreamTransportState>>,
) -> Result<()> {
    let (_send, mut recv) = tokio::select! {
        _ = wait_until_stopped(keep_running) => anyhow::bail!("stream stopped"),
        result = tokio::time::timeout(Duration::from_secs(30), connection.accept_bi()) => {
            result.context("timed out waiting for sender stream")??
        }
    };
    set_transport_state(state, StreamTransportState::WaitingForKeyframe);

    let mut buffer = Vec::with_capacity(64 * 1024);
    let mut read_buffer = vec![0; 64 * 1024];
    let mut sps: Option<Vec<u8>> = None;
    let mut pps: Option<Vec<u8>> = None;
    let mut waiting_for_keyframe = true;
    let mut first_read = true;
    let mut total_bytes = 0_u64;

    loop {
        let read_result = tokio::select! {
            _ = wait_until_stopped(keep_running) => return Ok(()),
            _ = connection.closed() => anyhow::bail!("Iroh connection closed"),
            result = tokio::time::timeout(
                if first_read { Duration::from_secs(15) } else { Duration::from_secs(30) },
                recv.read(&mut read_buffer),
            ) => result.context("camera stream read timed out")??,
        };
        first_read = false;

        let Some(read) = read_result else {
            anyhow::bail!("sender closed the video stream");
        };
        if read == 0 {
            continue;
        }
        total_bytes = total_bytes.saturating_add(read as u64);
        buffer.extend_from_slice(&read_buffer[..read]);
        if buffer.len() > MAX_BUFFER_SIZE {
            anyhow::bail!("camera stream framing buffer exceeded its limit");
        }

        let mut offset = 0;
        while buffer.len().saturating_sub(offset) >= 4 {
            let length = u32::from_be_bytes([
                buffer[offset],
                buffer[offset + 1],
                buffer[offset + 2],
                buffer[offset + 3],
            ]) as usize;
            if length == 0 || length > MAX_NAL_SIZE {
                anyhow::bail!("invalid camera NAL size: {length}");
            }
            let packet_end = offset + 4 + length;
            if packet_end > buffer.len() {
                break;
            }
            let nal = buffer[offset + 4..packet_end].to_vec();
            offset = packet_end;

            if codec.is_av1() {
                if try_send_nal(nal_tx, &nal).is_err() {
                    clear_nal_queue(nal_rx);
                }
                set_transport_state(state, StreamTransportState::Receiving);
                continue;
            }

            if codec.is_vp8() {
                if waiting_for_keyframe {
                    if !Vp8Frame::new(&nal).is_keyframe() {
                        continue;
                    }
                    clear_nal_queue(nal_rx);
                    if try_send_nal(nal_tx, &nal).is_err() {
                        clear_nal_queue(nal_rx);
                        continue;
                    }
                    waiting_for_keyframe = false;
                    set_transport_state(state, StreamTransportState::Receiving);
                } else if try_send_nal(nal_tx, &nal).is_err() {
                    clear_nal_queue(nal_rx);
                    waiting_for_keyframe = true;
                }
                continue;
            }

            if let Some(kind) = nal.first().map(|byte| byte & 0x1f) {
                match kind {
                    7 => sps = Some(nal.clone()),
                    8 => pps = Some(nal.clone()),
                    _ => {}
                }
                if waiting_for_keyframe {
                    if kind != 5 {
                        continue;
                    }
                    clear_nal_queue(nal_rx);
                    let config_sent = sps
                        .as_deref()
                        .is_none_or(|unit| try_send_nal(nal_tx, unit).is_ok())
                        && pps
                            .as_deref()
                            .is_none_or(|unit| try_send_nal(nal_tx, unit).is_ok());
                    if !config_sent || try_send_nal(nal_tx, &nal).is_err() {
                        waiting_for_keyframe = true;
                        clear_nal_queue(nal_rx);
                        continue;
                    }
                    waiting_for_keyframe = false;
                    set_transport_state(state, StreamTransportState::Receiving);
                } else if try_send_nal(nal_tx, &nal).is_err() {
                    clear_nal_queue(nal_rx);
                    waiting_for_keyframe = true;
                }
            }
        }

        if offset > 0 {
            buffer.drain(..offset);
        }
        if total_bytes > 0 && total_bytes % (8 * 1024 * 1024) < read as u64 {
            log::debug!("[{sender_uid}] received {total_bytes} camera bytes");
        }
    }
}

fn try_send_nal(tx: &Sender<Vec<u8>>, nal: &[u8]) -> Result<(), TrySendError<Vec<u8>>> {
    let mut packet = Vec::with_capacity(4 + nal.len());
    packet.extend_from_slice(&(nal.len() as u32).to_be_bytes());
    packet.extend_from_slice(nal);
    tx.try_send(packet)
}

fn clear_nal_queue(rx: &Receiver<Vec<u8>>) {
    while rx.try_recv().is_ok() {}
}

async fn wait_until_stopped(keep_running: &AtomicBool) {
    while keep_running.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
