use super::super::{av1::SequenceHeader, iroh::camera_endpoint, vp8::Vp8Frame};
use super::{OfferPublisher, RTP_PAYLOAD_MAX, RTP_PORT, ViewerAuthorizer};
use crate::{
    camera::{
        VideoCodec,
        rtp::{SrtpCredentials, multicast_group_for, new_srtp_sender},
    },
    felrax_message::StreamTransport,
    profile::Identity,
};
use base64::Engine as _;
use crossbeam_channel::{Receiver, Sender, bounded};
use iroh::Watcher as _;
use rand::RngExt as _;
use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use zeroize::Zeroize;
pub(super) struct DesktopTransportSender {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl DesktopTransportSender {
    pub(super) fn start(
        transport: StreamTransport,
        codec: VideoCodec,
        fps: u32,
        identity: Identity,
        viewer_authorizer: ViewerAuthorizer,
        publish_offer: OfferPublisher,
        unit_rx: Receiver<Vec<u8>>,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let worker = thread::Builder::new()
            .name("felrax-camera-transport".to_owned())
            .spawn(move || match transport {
                StreamTransport::Iroh => run_iroh_sender(
                    codec,
                    identity,
                    viewer_authorizer,
                    publish_offer,
                    unit_rx,
                    worker_stop,
                    ready_tx,
                ),
                StreamTransport::RtpUdp => run_rtp_sender(
                    codec,
                    fps,
                    identity,
                    publish_offer,
                    unit_rx,
                    worker_stop,
                    ready_tx,
                ),
            })
            .map_err(|error| format!("Unable to start camera transport: {error}"))?;
        match ready_rx.recv_timeout(Duration::from_secs(30)) {
            Ok(Ok(())) => Ok(Self {
                stop,
                worker: Some(worker),
            }),
            Ok(Err(error)) => {
                stop.store(true, Ordering::Release);
                let _ = worker.join();
                Err(error)
            }
            Err(error) => {
                stop.store(true, Ordering::Release);
                let _ = worker.join();
                Err(format!("Camera transport startup timed out: {error}"))
            }
        }
    }

    pub(super) fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    pub(super) fn has_stopped(&self) -> bool {
        !self.stop.load(Ordering::Acquire)
            && self.worker.as_ref().is_some_and(JoinHandle::is_finished)
    }
}

impl Drop for DesktopTransportSender {
    fn drop(&mut self) {
        self.stop();
    }
}

struct IrohViewer {
    id: u64,
    remote_id: [u8; 32],
    connection: iroh::endpoint::Connection,
    tx: Sender<Vec<u8>>,
    rx: Receiver<Vec<u8>>,
    waiting_for_keyframe: bool,
}

struct IrohSenderState {
    viewers: Vec<IrohViewer>,
    codec: VideoCodec,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    av1_config: Option<Vec<u8>>,
}

impl Default for IrohSenderState {
    fn default() -> Self {
        Self {
            viewers: Vec::new(),
            codec: VideoCodec::default_codec(),
            sps: None,
            pps: None,
            av1_config: None,
        }
    }
}

fn run_iroh_sender(
    codec: VideoCodec,
    identity: Identity,
    viewer_authorizer: ViewerAuthorizer,
    publish_offer: OfferPublisher,
    unit_rx: Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    ready_tx: mpsc::SyncSender<Result<(), String>>,
) {
    let async_ready_tx = ready_tx.clone();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = ready_tx.send(Err(format!("Unable to start Iroh camera runtime: {error}")));
            return;
        }
    };
    let endpoint = match camera_endpoint(&identity) {
        Ok(endpoint) => endpoint,
        Err(error) => {
            let _ = ready_tx.send(Err(format!(
                "Unable to initialize Iroh camera endpoint: {error:#}"
            )));
            return;
        }
    };
    let result = runtime.block_on(async move {
        let addr = tokio::time::timeout(Duration::from_secs(8), async {
            let mut watcher = endpoint.watch_addr();
            loop {
                let addr = watcher.get();
                if addr.relay_urls().next().is_some() {
                    break addr;
                }
                if watcher.updated().await.is_err() {
                    break addr;
                }
            }
        })
        .await
        .unwrap_or_else(|_| endpoint.addr());
        let address = serde_json::to_vec(&addr)?;
        let address = base64::engine::general_purpose::STANDARD.encode(address);
        publish_offer(address);
        let _ = async_ready_tx.send(Ok(()));

        let state = Arc::new(Mutex::new(IrohSenderState {
            codec,
            ..IrohSenderState::default()
        }));
        let nal_state = state.clone();
        let nal_stop = stop.clone();
        let nal_worker = thread::Builder::new()
            .name("felrax-camera-nal-dispatch".to_owned())
            .spawn(move || {
                while !nal_stop.load(Ordering::Acquire) {
                    match unit_rx.recv_timeout(Duration::from_millis(50)) {
                        Ok(unit) => dispatch_iroh_unit(&nal_state, unit),
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                        Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        let mut offer_refresh = tokio::time::interval(Duration::from_secs(15));
        let mut authorization_refresh = tokio::time::interval(Duration::from_secs(1));
        let mut next_viewer_id = 0u64;

        while !stop.load(Ordering::Acquire) {
            tokio::select! {
                _ = offer_refresh.tick() => {
                    if let Ok(address) = serde_json::to_vec(&endpoint.addr()) {
                        publish_offer(base64::engine::general_purpose::STANDARD.encode(address));
                    }
                }
                _ = authorization_refresh.tick() => {
                    let allowed = viewer_authorizer();
                    if let Ok(mut state) = state.lock() {
                        state.viewers.retain(|viewer| {
                            if allowed.iter().any(|member| member == &viewer.remote_id) {
                                true
                            } else {
                                viewer.connection.close(0u32.into(), b"Felrax group access revoked");
                                false
                            }
                        });
                    }
                }
                incoming = endpoint.accept() => {
                    let Some(incoming) = incoming else {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    };
                    let connection = match incoming.await {
                        Ok(connection) => connection,
                        Err(error) => {
                            log::warn!("Desktop camera Iroh connection failed: {error}");
                            continue;
                        }
                    };
                    let remote_id = *connection.remote_id().as_bytes();
                    if !viewer_authorizer().iter().any(|member| member == &remote_id) {
                        connection.close(0u32.into(), b"not an active member of a selected Felrax group");
                        continue;
                    }
                    if state.lock().map(|state| state.viewers.len() >= 4).unwrap_or(true) {
                        connection.close(0u32.into(), b"camera viewer limit reached");
                        continue;
                    }
                    let (mut send, _) = match connection.open_bi().await {
                        Ok(streams) => streams,
                        Err(error) => {
                            log::warn!("Desktop camera Iroh stream open failed: {error}");
                            continue;
                        }
                    };
                    let (viewer_tx, viewer_rx) = bounded(8);
                    let id = next_viewer_id;
                    next_viewer_id = next_viewer_id.wrapping_add(1);
                    if let Ok(mut state) = state.lock() {
                        let config = if state.codec.is_av1() {
                            state.av1_config.clone()
                        } else {
                            None
                        };
                        state.viewers.push(IrohViewer {
                            id,
                            remote_id,
                            connection: connection.clone(),
                            tx: viewer_tx,
                            rx: viewer_rx.clone(),
                            waiting_for_keyframe: true,
                        });
                        if let Some(config) = config
                            && let Some(viewer) = state.viewers.last()
                        {
                            let _ = viewer.tx.try_send(config);
                        }
                    }
                    let writer_state = state.clone();
                    let writer_stop = stop.clone();
                    tokio::spawn(async move {
                        loop {
                            if writer_stop.load(Ordering::Acquire) {
                                break;
                            }
                            match viewer_rx.try_recv() {
                                Ok(unit) => {
                                    let mut packet = Vec::with_capacity(unit.len() + 4);
                                    packet.extend_from_slice(&(unit.len() as u32).to_be_bytes());
                                    packet.extend_from_slice(&unit);
                                    if send.write_all(&packet).await.is_err() {
                                        break;
                                    }
                                }
                                Err(crossbeam_channel::TryRecvError::Empty) => {
                                    tokio::time::sleep(Duration::from_millis(3)).await;
                                }
                                Err(crossbeam_channel::TryRecvError::Disconnected) => break,
                            }
                        }
                        if let Ok(mut state) = writer_state.lock() {
                            state.viewers.retain(|viewer| viewer.id != id);
                        }
                    });
                    log::info!("Desktop camera Iroh viewer connected id={}", connection.remote_id().fmt_short());
                }
            }
        }

        stop.store(true, Ordering::Release);
        if let Ok(state) = state.lock() {
            for viewer in &state.viewers {
                viewer.connection.close(0u32.into(), b"camera stream stopped");
            }
        }
        if let Ok(worker) = nal_worker {
            let _ = worker.join();
        }
        Ok::<(), anyhow::Error>(())
    });
    if let Err(error) = result {
        let message = format!("Unable to start desktop Iroh camera sender: {error:#}");
        let _ = ready_tx.send(Err(message.clone()));
        log::error!("{message}");
    }
}

fn dispatch_iroh_unit(state: &Arc<Mutex<IrohSenderState>>, unit: Vec<u8>) {
    let Ok(mut state) = state.lock() else {
        return;
    };
    if state.codec.is_av1() {
        if let Some(sequence_header) = SequenceHeader::find(&unit) {
            state.av1_config = Some(sequence_header.as_temporal_unit());
        }
        let config = state.av1_config.clone();
        state.viewers.retain_mut(|viewer| {
            if viewer.waiting_for_keyframe {
                clear_queue(&viewer.rx);
                let queued = config
                    .as_deref()
                    .is_none_or(|header| viewer.tx.try_send(header.to_vec()).is_ok())
                    && viewer.tx.try_send(unit.clone()).is_ok();
                viewer.waiting_for_keyframe = !queued;
                if !queued {
                    clear_queue(&viewer.rx);
                }
            } else if viewer.tx.try_send(unit.clone()).is_err() {
                clear_queue(&viewer.rx);
                viewer.waiting_for_keyframe = true;
            }
            true
        });
        return;
    }
    if state.codec.is_vp8() {
        let keyframe = Vp8Frame::new(&unit).is_keyframe();
        state.viewers.retain_mut(|viewer| {
            if viewer.waiting_for_keyframe {
                if !keyframe {
                    return true;
                }
                clear_queue(&viewer.rx);
                let queued = viewer.tx.try_send(unit.clone()).is_ok();
                viewer.waiting_for_keyframe = !queued;
                if !queued {
                    clear_queue(&viewer.rx);
                }
            } else if viewer.tx.try_send(unit.clone()).is_err() {
                clear_queue(&viewer.rx);
                viewer.waiting_for_keyframe = true;
            }
            true
        });
        return;
    }
    let Some(kind) = unit.first().map(|byte| byte & 0x1f) else {
        return;
    };
    match kind {
        7 => state.sps = Some(unit.clone()),
        8 => state.pps = Some(unit.clone()),
        _ => {}
    }
    let sps = state.sps.clone();
    let pps = state.pps.clone();
    state.viewers.retain_mut(|viewer| {
        if viewer.waiting_for_keyframe {
            if kind != 5 {
                return true;
            }
            clear_queue(&viewer.rx);
            let queued = sps
                .as_deref()
                .is_none_or(|unit| viewer.tx.try_send(unit.to_vec()).is_ok())
                && pps
                    .as_deref()
                    .is_none_or(|unit| viewer.tx.try_send(unit.to_vec()).is_ok())
                && viewer.tx.try_send(unit.clone()).is_ok();
            viewer.waiting_for_keyframe = !queued;
            if !queued {
                clear_queue(&viewer.rx);
            }
        } else if viewer.tx.try_send(unit.clone()).is_err() {
            clear_queue(&viewer.rx);
            viewer.waiting_for_keyframe = true;
        }
        true
    });
}

fn clear_queue(rx: &Receiver<Vec<u8>>) {
    while rx.try_recv().is_ok() {}
}

fn run_rtp_sender(
    codec: VideoCodec,
    fps: u32,
    identity: Identity,
    publish_offer: OfferPublisher,
    unit_rx: Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    ready_tx: mpsc::SyncSender<Result<(), String>>,
) {
    let group = multicast_group_for(&identity.uid);
    let destination = match group.parse::<Ipv4Addr>() {
        Ok(group) => SocketAddr::new(group.into(), RTP_PORT),
        Err(error) => {
            let _ = ready_tx.send(Err(format!("Invalid RTP multicast group: {error}")));
            return;
        }
    };
    let socket = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
        Ok(socket) => socket,
        Err(error) => {
            let _ = ready_tx.send(Err(format!("Unable to bind RTP camera socket: {error}")));
            return;
        }
    };
    let _ = socket.set_multicast_ttl_v4(4);
    let _ = socket.set_multicast_loop_v4(true);

    let mut key = [0u8; 16];
    let mut salt = [0u8; 12];
    let mut rng = rand::rng();
    rng.fill(&mut key);
    rng.fill(&mut salt);
    let ssrc = rng.random::<u32>();
    let credentials = SrtpCredentials::new(key, salt, ssrc, 0);
    let mut srtp = match new_srtp_sender(&key, &salt, ssrc) {
        Ok(sender) => sender,
        Err(error) => {
            key.zeroize();
            salt.zeroize();
            let _ = ready_tx.send(Err(error));
            return;
        }
    };
    let mut seq = rng.random::<u16>();
    let mut roc = 0u32;
    let mut timestamp = rng.random::<u32>();
    let frame_step = 90_000u32 / fps.max(1);
    publish_offer(rtp_offer_payload(&credentials, roc));
    let _ = ready_tx.send(Ok(()));
    let mut last_offer = std::time::Instant::now();

    while !stop.load(Ordering::Acquire) {
        match unit_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(unit) => {
                if unit.is_empty() {
                    continue;
                }
                timestamp = timestamp.wrapping_add(frame_step);
                let packets = if codec.is_av1() {
                    packetize_av1_unit(&unit, seq, timestamp, ssrc)
                } else if codec.is_vp8() {
                    packetize_vp8_frame(&unit, seq, timestamp, ssrc)
                } else {
                    packetize_h264_nal(&unit, seq, timestamp, ssrc)
                };
                for packet in packets {
                    match srtp.rtp_protect(packet) {
                        Ok(protected) => {
                            if let Err(error) = socket.send_to(&protected, destination) {
                                log::warn!("Desktop SRTP camera send failed: {error}");
                            }
                        }
                        Err(error) => log::warn!("Desktop SRTP packet protection failed: {error}"),
                    }
                    if seq == u16::MAX {
                        seq = 0;
                        roc = roc.saturating_add(1);
                    } else {
                        seq = seq.wrapping_add(1);
                    }
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
        if last_offer.elapsed() >= Duration::from_secs(15) {
            publish_offer(rtp_offer_payload(&credentials, roc));
            last_offer = std::time::Instant::now();
        }
    }
    key.zeroize();
    salt.zeroize();
}

fn rtp_offer_payload(credentials: &SrtpCredentials, roc: u32) -> String {
    let mut material = Vec::with_capacity(36);
    material.extend_from_slice(credentials.key());
    material.extend_from_slice(credentials.salt());
    material.extend_from_slice(&credentials.ssrc().to_be_bytes());
    material.extend_from_slice(&roc.to_be_bytes());
    let payload = format!(
        "SRTP1:{}",
        base64::engine::general_purpose::STANDARD.encode(&material)
    );
    material.zeroize();
    payload
}

fn packetize_h264_nal(nal: &[u8], seq: u16, timestamp: u32, ssrc: u32) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    if nal.len() <= RTP_PAYLOAD_MAX {
        packets.push(rtp_packet(nal, seq, timestamp, ssrc, true));
        return packets;
    }
    if nal.is_empty() {
        return packets;
    }
    let indicator = (nal[0] & 0xe0) | 28;
    let kind = nal[0] & 0x1f;
    let mut offset = 1;
    let mut sequence = seq;
    while offset < nal.len() {
        let end = (offset + RTP_PAYLOAD_MAX - 2).min(nal.len());
        let first = offset == 1;
        let last = end == nal.len();
        let fragment_header = (if first { 0x80 } else { 0 }) | (if last { 0x40 } else { 0 }) | kind;
        let mut payload = Vec::with_capacity(2 + end - offset);
        payload.push(indicator);
        payload.push(fragment_header);
        payload.extend_from_slice(&nal[offset..end]);
        packets.push(rtp_packet(&payload, sequence, timestamp, ssrc, last));
        sequence = sequence.wrapping_add(1);
        offset = end;
    }
    packets
}

fn packetize_av1_unit(unit: &[u8], seq: u16, timestamp: u32, ssrc: u32) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    if unit.is_empty() {
        return packets;
    }
    let mut offset = 0;
    let mut sequence = seq;
    while offset < unit.len() {
        let length = (RTP_PAYLOAD_MAX - 2).min(unit.len() - offset);
        let first = offset == 0;
        let last = offset + length == unit.len();
        let mut payload = Vec::with_capacity(2 + length);
        payload.push(0xA1);
        payload.push((if first { 0x80 } else { 0 }) | (if last { 0x40 } else { 0 }));
        payload.extend_from_slice(&unit[offset..offset + length]);
        packets.push(rtp_packet(&payload, sequence, timestamp, ssrc, last));
        sequence = sequence.wrapping_add(1);
        offset += length;
    }
    packets
}

fn packetize_vp8_frame(frame: &[u8], seq: u16, timestamp: u32, ssrc: u32) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    if frame.is_empty() {
        return packets;
    }
    let mut offset = 0;
    let mut sequence = seq;
    while offset < frame.len() {
        let length = (RTP_PAYLOAD_MAX - 1).min(frame.len() - offset);
        let first = offset == 0;
        let last = offset + length == frame.len();
        let mut payload = Vec::with_capacity(1 + length);
        payload.push(if first { 0x10 } else { 0x00 });
        payload.extend_from_slice(&frame[offset..offset + length]);
        packets.push(rtp_packet(&payload, sequence, timestamp, ssrc, last));
        sequence = sequence.wrapping_add(1);
        offset += length;
    }
    packets
}

fn rtp_packet(payload: &[u8], seq: u16, timestamp: u32, ssrc: u32, marker: bool) -> Vec<u8> {
    let mut packet = vec![0; 12 + payload.len()];
    packet[0] = 0x80;
    packet[1] = (if marker { 0x80 } else { 0 }) | 96;
    packet[2..4].copy_from_slice(&seq.to_be_bytes());
    packet[4..8].copy_from_slice(&timestamp.to_be_bytes());
    packet[8..12].copy_from_slice(&ssrc.to_be_bytes());
    packet[12..].copy_from_slice(payload);
    packet
}
