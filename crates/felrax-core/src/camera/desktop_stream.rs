use crate::{
    camera::{
        RgbaFrame, VideoCodec,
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
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use zeroize::Zeroize;

const VIDEO_ALPN: &[u8] = b"felrax-video";
const RTP_PORT: u16 = 5004;
const RTP_PAYLOAD_MAX: usize = 1200;
const CAMERA_UNIT_QUEUE: usize = 64;

pub(crate) type OfferPublisher = Arc<dyn Fn(String) + Send + Sync + 'static>;
pub(crate) type ViewerAuthorizer = Arc<dyn Fn() -> Vec<[u8; 32]> + Send + Sync + 'static>;
pub(crate) type StreamStartedPublisher = Arc<dyn Fn() + Send + Sync + 'static>;

pub(crate) struct DesktopStreamConfig {
    pub camera_index: usize,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub iframe_interval: u32,
    pub transport: StreamTransport,
    pub codec: VideoCodec,
    pub identity: Identity,
    pub viewer_authorizer: ViewerAuthorizer,
    pub publish_offer: OfferPublisher,
    pub publish_started: StreamStartedPublisher,
}

pub(crate) fn validate_iroh_identity(identity: &Identity) -> Result<(), String> {
    let secret_key = iroh::SecretKey::from_bytes(&identity.signing_secret);
    if secret_key.public().as_bytes() == &identity.signing_public_key() {
        Ok(())
    } else {
        Err("Iroh camera identity does not match the Felrax identity".to_owned())
    }
}

pub struct DesktopVideoStream {
    frame_tx: Sender<RgbaFrame>,
    encoder: Option<FfmpegEncoder>,
    transport: Option<DesktopTransportSender>,
}

impl DesktopVideoStream {
    pub fn start(
        input_width: u32,
        input_height: u32,
        config: DesktopStreamConfig,
    ) -> Result<Self, String> {
        if config.transport == StreamTransport::Iroh {
            validate_iroh_identity(&config.identity)?;
        }

        let (unit_tx, unit_rx) = bounded::<Vec<u8>>(CAMERA_UNIT_QUEUE);
        let encoder_config = EncoderConfig {
            input_width,
            input_height,
            output_width: config.width,
            output_height: config.height,
            fps: config.fps,
            bitrate: config.bitrate,
            iframe_interval: config.iframe_interval,
            codec: config.codec,
        };
        let encoder = FfmpegEncoder::start(encoder_config, unit_tx)?;
        let sender = DesktopTransportSender::start(
            config.transport,
            config.codec,
            config.fps,
            config.identity,
            config.viewer_authorizer,
            config.publish_offer,
            unit_rx,
        )?;
        Ok(Self {
            frame_tx: encoder.frame_tx.clone(),
            encoder: Some(encoder),
            transport: Some(sender),
        })
    }

    pub fn frame_sender(&self) -> Sender<RgbaFrame> {
        self.frame_tx.clone()
    }

    pub fn failure(&self) -> Option<String> {
        if let Some(sender) = self.transport.as_ref()
            && sender.has_stopped()
        {
            return Some("Desktop camera transport stopped unexpectedly.".to_owned());
        }
        self.encoder.as_ref().and_then(FfmpegEncoder::failure)
    }

    pub fn stop(&mut self) {
        if let Some(mut encoder) = self.encoder.take() {
            encoder.stop();
        }
        if let Some(mut transport) = self.transport.take() {
            transport.stop();
        }
    }
}

impl Drop for DesktopVideoStream {
    fn drop(&mut self) {
        self.stop();
    }
}

struct DesktopTransportSender {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl DesktopTransportSender {
    fn start(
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

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    fn has_stopped(&self) -> bool {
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
    let result = runtime.block_on(async move {
        let mut identity = identity;
        let expected_public_key = identity.signing_public_key();
        let secret_key = iroh::SecretKey::from_bytes(&identity.signing_secret);
        identity.signing_secret.zeroize();
        if secret_key.public().as_bytes() != &expected_public_key {
            anyhow::bail!("Iroh camera identity does not match the Felrax identity");
        }
        let endpoint = tokio::time::timeout(Duration::from_secs(15), async {
            iroh::Endpoint::builder(iroh::endpoint::presets::N0)
                .secret_key(secret_key)
                .clear_address_lookup()
                .alpns(vec![VIDEO_ALPN.to_vec()])
                .bind()
                .await
        })
        .await
        .map_err(|_| anyhow::anyhow!("Iroh camera endpoint bind timed out"))??;

        if endpoint.id().as_bytes() != &expected_public_key {
            endpoint.close().await;
            anyhow::bail!("Iroh camera endpoint does not match the Felrax identity");
        }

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
        endpoint.close().await;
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
        if let Some(sequence_header) = super::av1::SequenceHeader::find(&unit) {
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
        let keyframe = super::vp8::Vp8Frame::new(&unit).is_keyframe();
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

struct EncoderSpec {
    name: &'static str,
    vaapi_device: Option<PathBuf>,
}

struct FfmpegEncoder {
    frame_tx: Sender<RgbaFrame>,
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Child>>,
    workers: Vec<JoinHandle<()>>,
}

struct EncoderConfig {
    input_width: u32,
    input_height: u32,
    output_width: u32,
    output_height: u32,
    fps: u32,
    bitrate: u32,
    iframe_interval: u32,
    codec: VideoCodec,
}

impl FfmpegEncoder {
    fn start(config: EncoderConfig, nal_tx: Sender<Vec<u8>>) -> Result<Self, String> {
        let EncoderConfig {
            input_width,
            input_height,
            output_width,
            output_height,
            fps,
            bitrate,
            iframe_interval,
            codec,
        } = config;
        let path = find_ffmpeg().ok_or_else(|| {
            "Desktop camera sending requires FFmpeg. Install FFmpeg and ensure it is on PATH, then restart Felrax.".to_owned()
        })?;
        let spec = select_encoder(&path, codec, output_width, output_height, bitrate, fps)?;
        let mut command = Command::new(&path);
        command
            .args(["-hide_banner", "-loglevel", "warning", "-nostdin", "-y"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(device) = &spec.vaapi_device {
            command.arg("-vaapi_device").arg(device);
        }
        let input_size = format!("{input_width}x{input_height}");
        command.args([
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
            "-video_size",
            &input_size,
            "-framerate",
            &fps.max(1).to_string(),
            "-i",
            "pipe:0",
            "-an",
        ]);
        if spec.vaapi_device.is_some() {
            command.args([
                "-vf",
                &format!("scale={output_width}:{output_height},format=nv12,hwupload"),
            ]);
        } else {
            command.args([
                "-vf",
                &format!("scale={output_width}:{output_height},format=yuv420p"),
            ]);
        }
        let gop = fps.max(1).saturating_mul(iframe_interval.clamp(1, 5));
        command.args(["-c:v", spec.name]);
        if spec.name == "h264_videotoolbox" {
            command.args(["-allow_sw", "0"]);
        }
        if spec.name == "libvpx" {
            command.args([
                "-deadline",
                "realtime",
                "-cpu-used",
                "8",
                "-lag-in-frames",
                "0",
                "-auto-alt-ref",
                "0",
            ]);
        }
        if !codec.is_av1() && !codec.is_vp8() {
            command.args(["-profile:v", encoder_profile(spec.name)]);
        }
        command
            .args(["-bf", "0"])
            .args(["-b:v", &bitrate.max(250_000).to_string()])
            .args(["-maxrate", &bitrate.max(250_000).to_string()])
            .args([
                "-bufsize",
                &bitrate.max(250_000).saturating_mul(2).to_string(),
            ])
            .args(["-g", &gop.to_string()]);
        let output_format = if codec.is_av1() {
            "obu"
        } else if codec.is_vp8() {
            "ivf"
        } else {
            "h264"
        };
        command.args(["-f", output_format, "pipe:1"]);
        let mut child = command.spawn().map_err(|error| {
            format!("Unable to start FFmpeg {} encoder: {error}", codec.label())
        })?;
        let Some(stdin) = child.stdin.take() else {
            terminate_child(&mut child);
            return Err("FFmpeg encoder stdin is unavailable".to_owned());
        };
        let Some(stdout) = child.stdout.take() else {
            terminate_child(&mut child);
            return Err("FFmpeg encoder stdout is unavailable".to_owned());
        };
        let Some(stderr) = child.stderr.take() else {
            terminate_child(&mut child);
            return Err("FFmpeg encoder stderr is unavailable".to_owned());
        };
        let child = Arc::new(Mutex::new(child));
        let stop = Arc::new(AtomicBool::new(false));
        let (frame_tx, frame_rx) = bounded::<RgbaFrame>(2);
        let feeder_stop = stop.clone();
        let feeder = thread::Builder::new()
            .name("felrax-camera-encoder-input".to_owned())
            .spawn(move || {
                let mut stdin = stdin;
                while !feeder_stop.load(Ordering::Acquire) {
                    match frame_rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(frame) => {
                            if stdin.write_all(&frame.rgba).is_err() {
                                break;
                            }
                        }
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                        Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        let feeder = match feeder {
            Ok(worker) => worker,
            Err(error) => {
                stop.store(true, Ordering::Release);
                terminate_shared_child(&child);
                return Err(format!(
                    "Unable to start FFmpeg camera input worker: {error}"
                ));
            }
        };
        let output_stop = stop.clone();
        let output_codec = codec;
        let output = thread::Builder::new()
            .name("felrax-camera-encoder-output".to_owned())
            .spawn(move || {
                if output_codec.is_av1() {
                    read_av1_obus(stdout, nal_tx, output_stop)
                } else if output_codec.is_vp8() {
                    read_vp8_ivf_frames(stdout, nal_tx, output_stop)
                } else {
                    read_annex_b(stdout, nal_tx, output_stop)
                }
            });
        let output = match output {
            Ok(worker) => worker,
            Err(error) => {
                stop.store(true, Ordering::Release);
                terminate_shared_child(&child);
                let _ = feeder.join();
                return Err(format!(
                    "Unable to start FFmpeg camera output worker: {error}"
                ));
            }
        };
        let stderr_stop = stop.clone();
        let stderr_worker = thread::Builder::new()
            .name("felrax-camera-encoder-log".to_owned())
            .spawn(move || {
                let mut reader = std::io::BufReader::new(stderr);
                let mut line = String::new();
                while !stderr_stop.load(Ordering::Acquire) {
                    line.clear();
                    match std::io::BufRead::read_line(&mut reader, &mut line) {
                        Ok(0) => break,
                        Ok(_) => log::warn!("Desktop FFmpeg camera encoder: {}", line.trim()),
                        Err(_) => break,
                    }
                }
            });
        let stderr_worker = match stderr_worker {
            Ok(worker) => worker,
            Err(error) => {
                stop.store(true, Ordering::Release);
                terminate_shared_child(&child);
                let _ = feeder.join();
                let _ = output.join();
                return Err(format!("Unable to start FFmpeg camera log worker: {error}"));
            }
        };
        log::info!(
            "Desktop camera {} encoder started encoder={} input={}x{} output={}x{} fps={} bitrate={}",
            codec.label(),
            spec.name,
            input_width,
            input_height,
            output_width,
            output_height,
            fps,
            bitrate
        );
        Ok(Self {
            frame_tx,
            stop,
            child,
            workers: vec![feeder, output, stderr_worker],
        })
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }

    fn failure(&self) -> Option<String> {
        if self.stop.load(Ordering::Acquire) {
            return None;
        }
        let mut child = self.child.lock().ok()?;
        match child.try_wait() {
            Ok(Some(status)) => Some(format!(
                "Desktop FFmpeg camera encoder exited unexpectedly with {status}."
            )),
            Ok(None) => None,
            Err(error) => Some(format!("Unable to check desktop FFmpeg encoder: {error}")),
        }
    }
}

impl Drop for FfmpegEncoder {
    fn drop(&mut self) {
        self.stop();
    }
}

fn terminate_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn terminate_shared_child(child: &Arc<Mutex<Child>>) {
    if let Ok(mut child) = child.lock() {
        terminate_child(&mut child);
    }
}

fn select_encoder(
    ffmpeg: &PathBuf,
    codec: VideoCodec,
    width: u32,
    height: u32,
    bitrate: u32,
    fps: u32,
) -> Result<EncoderSpec, String> {
    let output = Command::new(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
        .map_err(|error| format!("Unable to inspect FFmpeg encoders: {error}"))?;
    let encoders = String::from_utf8_lossy(&output.stdout);
    let mut candidates = Vec::new();
    #[cfg(target_os = "linux")]
    {
        let vaapi_encoder = if codec.is_av1() {
            "av1_vaapi"
        } else if codec.is_vp8() {
            "vp8_vaapi"
        } else {
            "h264_vaapi"
        };
        if let Some(device) = ["/dev/dri/renderD128", "/dev/dri/renderD129"]
            .iter()
            .map(PathBuf::from)
            .find(|device| device.exists())
            && encoders.contains(vaapi_encoder)
        {
            candidates.push(EncoderSpec {
                name: vaapi_encoder,
                vaapi_device: Some(device),
            });
        }
    }
    #[cfg(target_os = "windows")]
    let hardware_encoders = if codec.is_vp8() {
        ["", "", ""]
    } else if codec.is_av1() {
        ["av1_nvenc", "av1_qsv", "av1_amf"]
    } else {
        ["h264_nvenc", "h264_qsv", "h264_amf"]
    };
    #[cfg(target_os = "linux")]
    let hardware_encoders = if codec.is_vp8() {
        ["", "", ""]
    } else if codec.is_av1() {
        ["av1_nvenc", "av1_qsv", "av1_vaapi"]
    } else {
        ["h264_nvenc", "h264_qsv", ""]
    };
    #[cfg(target_os = "macos")]
    let hardware_encoders = if codec.is_vp8() {
        ["", "", ""]
    } else if codec.is_av1() {
        ["", "", ""]
    } else {
        ["h264_videotoolbox", "", ""]
    };
    for name in hardware_encoders {
        if name.is_empty() {
            continue;
        }
        if encoders.contains(name) {
            candidates.push(EncoderSpec {
                name,
                vaapi_device: None,
            });
        }
    }
    if codec.is_vp8() && encoders.contains("libvpx") {
        candidates.push(EncoderSpec {
            name: "libvpx",
            vaapi_device: None,
        });
    }
    for candidate in candidates {
        let mut probe = Command::new(ffmpeg);
        probe.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
        if let Some(device) = &candidate.vaapi_device {
            probe.arg("-vaapi_device").arg(device);
        }
        probe.args([
            "-f",
            "lavfi",
            "-i",
            &format!("color=c=black:s={width}x{height}:r={}", fps.max(1)),
            "-frames:v",
            "1",
        ]);
        if candidate.vaapi_device.is_some() {
            probe.args(["-vf", "format=nv12,hwupload"]);
        }
        probe.args(["-c:v", candidate.name]);
        if candidate.name == "h264_videotoolbox" {
            probe.args(["-allow_sw", "0"]);
        }
        if !codec.is_av1() && !codec.is_vp8() {
            probe.args(["-profile:v", encoder_profile(candidate.name)]);
        }
        if candidate.name == "libvpx" {
            probe.args([
                "-deadline",
                "realtime",
                "-cpu-used",
                "8",
                "-lag-in-frames",
                "0",
                "-auto-alt-ref",
                "0",
            ]);
        }
        let status = probe
            .args(["-b:v", &bitrate.max(250_000).to_string(), "-f", "null", "-"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_ok_and(|status| status.success()) {
            return Ok(candidate);
        }
    }
    if codec.is_av1() {
        Err("No working hardware AV1 encoder was found. This GPU or FFmpeg build may not support AV1 encoding.".to_owned())
    } else if codec.is_vp8() {
        Err("No working VP8 encoder was found. Install FFmpeg with libvpx support or a VP8 hardware encoder.".to_owned())
    } else {
        Err("No working hardware H.264 encoder was found. Install FFmpeg with GPU encoder support (VAAPI, NVENC, QSV, AMF, or VideoToolbox) and ensure the GPU driver is available.".to_owned())
    }
}

fn encoder_profile(encoder: &str) -> &'static str {
    if encoder == "h264_vaapi" {
        "constrained_baseline"
    } else {
        "baseline"
    }
}

fn find_ffmpeg() -> Option<PathBuf> {
    let adjacent = std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.parent().map(|parent| {
                parent.join(if cfg!(target_os = "windows") {
                    "ffmpeg.exe"
                } else {
                    "ffmpeg"
                })
            })
        })
        .filter(|path| path.is_file());
    adjacent.or_else(|| {
        let candidates: &[&str] = if cfg!(target_os = "linux") {
            &["/usr/bin/ffmpeg", "/usr/local/bin/ffmpeg"]
        } else if cfg!(target_os = "windows") {
            &["C:\\ffmpeg\\bin\\ffmpeg.exe"]
        } else {
            &[]
        };
        candidates
            .iter()
            .map(PathBuf::from)
            .find(|path| path.is_file())
            .or_else(|| {
                Command::new(if cfg!(target_os = "windows") {
                    "ffmpeg.exe"
                } else {
                    "ffmpeg"
                })
                .arg("-version")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .ok()
                .filter(|status| status.success())
                .map(|_| {
                    PathBuf::from(if cfg!(target_os = "windows") {
                        "ffmpeg.exe"
                    } else {
                        "ffmpeg"
                    })
                })
            })
    })
}

fn read_annex_b(mut stdout: impl Read, nal_tx: Sender<Vec<u8>>, stop: Arc<AtomicBool>) {
    let mut buffer = Vec::with_capacity(64 * 1024);
    let mut chunk = [0u8; 32 * 1024];
    while !stop.load(Ordering::Acquire) {
        let read = match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                log::warn!("Desktop FFmpeg camera output failed: {error}");
                break;
            }
        };
        buffer.extend_from_slice(&chunk[..read]);
        while let Some(nal) = take_annex_b_nal(&mut buffer, false) {
            let _ = nal_tx.try_send(nal);
        }
        if buffer.len() > 2 * 1024 * 1024 {
            log::warn!("Desktop FFmpeg camera NAL buffer exceeded limit");
            buffer.clear();
        }
    }
    while let Some(nal) = take_annex_b_nal(&mut buffer, true) {
        let _ = nal_tx.try_send(nal);
    }
}

fn read_av1_obus(mut stdout: impl Read, unit_tx: Sender<Vec<u8>>, stop: Arc<AtomicBool>) {
    let mut buffer = super::av1::TemporalUnitBuffer::default();
    let mut chunk = [0u8; 32 * 1024];
    let mut sequence_header = None;
    while !stop.load(Ordering::Acquire) {
        let read = match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                log::warn!("Desktop FFmpeg AV1 output failed: {error}");
                break;
            }
        };
        buffer.push(&chunk[..read]);
        while let Some(unit) = buffer.take(false) {
            if !unit.is_empty() {
                if let Some(header) = super::av1::SequenceHeader::find(&unit) {
                    sequence_header = Some(header);
                }
                let unit = super::av1::TemporalUnit::normalize(&unit, sequence_header.as_ref());
                let _ = unit_tx.try_send(unit);
            }
        }
        if buffer.exceeds_limit() {
            log::warn!("Desktop FFmpeg AV1 temporal unit buffer exceeded limit");
            buffer.clear();
        }
    }
    if let Some(unit) = buffer.take(true)
        && !unit.is_empty()
    {
        if let Some(header) = super::av1::SequenceHeader::find(&unit) {
            sequence_header = Some(header);
        }
        let unit = super::av1::TemporalUnit::normalize(&unit, sequence_header.as_ref());
        let _ = unit_tx.try_send(unit);
    }
}

fn read_vp8_ivf_frames(mut stdout: impl Read, unit_tx: Sender<Vec<u8>>, stop: Arc<AtomicBool>) {
    let mut buffer = Vec::with_capacity(64 * 1024);
    let mut chunk = [0u8; 32 * 1024];
    let mut header_read = false;
    while !stop.load(Ordering::Acquire) {
        let read = match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                log::warn!("Desktop FFmpeg VP8 output failed: {error}");
                break;
            }
        };
        buffer.extend_from_slice(&chunk[..read]);
        if !header_read {
            if buffer.len() < 32 {
                continue;
            }
            if &buffer[..4] != b"DKIF" || &buffer[8..12] != b"VP80" {
                log::warn!("Desktop FFmpeg emitted an invalid VP8 IVF header");
                return;
            }
            buffer.drain(..32);
            header_read = true;
        }
        loop {
            if buffer.len() < 12 {
                break;
            }
            let frame_size =
                u32::from_le_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
            if frame_size == 0 || frame_size > 1024 * 1024 {
                log::warn!("Desktop FFmpeg emitted an invalid VP8 frame size: {frame_size}");
                return;
            }
            let Some(packet_size) = 12usize.checked_add(frame_size) else {
                return;
            };
            if buffer.len() < packet_size {
                break;
            }
            let frame = buffer[12..packet_size].to_vec();
            buffer.drain(..packet_size);
            let _ = unit_tx.try_send(frame);
        }
        if buffer.len() > 2 * 1024 * 1024 {
            log::warn!("Desktop FFmpeg VP8 frame buffer exceeded limit");
            buffer.clear();
            header_read = false;
        }
    }
}

fn take_annex_b_nal(buffer: &mut Vec<u8>, eof: bool) -> Option<Vec<u8>> {
    let (first, first_len) = find_start_code(buffer, 0)?;
    let (next, _) = match find_start_code(buffer, first + first_len) {
        Some(next) => next,
        None if eof => (buffer.len(), 0),
        None => return None,
    };
    let mut start = first + first_len;
    let mut end = next;
    while start < end && buffer[start] == 0 {
        start += 1;
    }
    while end > start && buffer[end - 1] == 0 {
        end -= 1;
    }
    let nal = if start < end {
        Some(buffer[start..end].to_vec())
    } else {
        None
    };
    buffer.drain(..next);
    nal
}

fn find_start_code(bytes: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut index = from;
    while index + 3 <= bytes.len() {
        if index + 4 <= bytes.len() && bytes[index..index + 4] == [0, 0, 0, 1] {
            return Some((index, 4));
        }
        if bytes[index..index + 3] == [0, 0, 1] {
            return Some((index, 3));
        }
        index += 1;
    }
    None
}
