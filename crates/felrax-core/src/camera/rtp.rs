//! Receive RTP multicast packets and assemble video frames.
//! Media is carried directly over UDP, outside the encrypted group envelope.
//! After a packet discontinuity, decoding resumes at the next keyframe.

use super::vp8::Vp8Frame;
use super::{StreamReceiver, StreamTransportState, VideoCodec, viewer::set_transport_state};
use crossbeam_channel::{Receiver, Sender};
use libsrtp::{MasterKey, ProtectionProfile, RecvSession, SendSession, StreamConfig};
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::Duration;
use zeroize::{Zeroize, ZeroizeOnDrop};

const MAX_NAL_SIZE: usize = 1024 * 1024;

pub fn multicast_group_for(stream_uid: &str) -> String {
    use sha2::{Digest as _, Sha256};

    let digest = Sha256::digest(stream_uid.as_bytes());
    format!(
        "239.{}.{}.{}",
        192 + (digest[0] & 0x3f),
        digest[1],
        digest[2]
    )
}

pub struct RtpStream {
    multicast_group: String,
    port: u16,
    credentials: SrtpCredentials,
    codec: VideoCodec,
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SrtpCredentials {
    key: [u8; 16],
    salt: [u8; 12],
    ssrc: u32,
    rollover_counter: u32,
}

impl SrtpCredentials {
    pub fn new(key: [u8; 16], salt: [u8; 12], ssrc: u32, rollover_counter: u32) -> Self {
        Self {
            key,
            salt,
            ssrc,
            rollover_counter,
        }
    }

    pub fn key(&self) -> &[u8; 16] {
        &self.key
    }

    pub fn salt(&self) -> &[u8; 12] {
        &self.salt
    }

    pub fn ssrc(&self) -> u32 {
        self.ssrc
    }

    pub fn rollover_counter(&self) -> u32 {
        self.rollover_counter
    }

    pub fn same_media_key(&self, other: &Self) -> bool {
        self.key == other.key && self.salt == other.salt && self.ssrc == other.ssrc
    }
}

impl RtpStream {
    pub fn new(
        multicast_group: &str,
        port: u16,
        credentials: SrtpCredentials,
        codec: VideoCodec,
    ) -> Self {
        Self {
            multicast_group: multicast_group.to_owned(),
            port,
            credentials,
            codec,
        }
    }
}

pub fn srtp_config(master_key: &[u8], master_salt: &[u8]) -> Result<StreamConfig, String> {
    if master_key.len() != 16 || master_salt.len() != 12 {
        return Err("invalid SRTP AES-128-GCM key or salt length".to_owned());
    }
    let key = MasterKey::new(master_key, master_salt, &None);
    let profile = ProtectionProfile::AeadAes128Gcm;
    let config = StreamConfig::new(vec![key], &profile, &profile);
    config
        .validate()
        .map_err(|error| format!("invalid SRTP configuration: {error}"))?;
    Ok(config)
}

pub fn new_srtp_sender(
    master_key: &[u8],
    master_salt: &[u8],
    ssrc: u32,
) -> Result<SendSession, String> {
    let config = srtp_config(master_key, master_salt)?;
    let mut session = SendSession::new();
    session
        .add_stream(Some(ssrc), &config)
        .map_err(|error| format!("unable to initialize SRTP sender: {error}"))?;
    Ok(session)
}

impl StreamReceiver for RtpStream {
    fn run(
        self: Box<Self>,
        nal_tx: Sender<Vec<u8>>,
        nal_rx: Receiver<Vec<u8>>,
        keep_running: Arc<AtomicBool>,
        state: Arc<std::sync::Mutex<StreamTransportState>>,
    ) {
        set_transport_state(&state, StreamTransportState::Starting);
        let config = match srtp_config(self.credentials.key(), self.credentials.salt()) {
            Ok(config) => config,
            Err(error) => {
                log::error!("unable to initialize SRTP receiver: {error}");
                set_transport_state(&state, StreamTransportState::Failed(error.to_string()));
                return;
            }
        };
        let mut srtp = RecvSession::new();
        if let Err(error) = srtp.add_stream(Some(self.credentials.ssrc()), &config) {
            log::error!("unable to configure SRTP receiver: {error}");
            set_transport_state(&state, StreamTransportState::Failed(error.to_string()));
            return;
        }
        if let Err(error) =
            srtp.set_roc(self.credentials.ssrc(), self.credentials.rollover_counter())
        {
            log::error!("unable to initialize SRTP packet index: {error}");
            set_transport_state(&state, StreamTransportState::Failed(error.to_string()));
            return;
        }
        let group: Ipv4Addr = match self.multicast_group.parse::<Ipv4Addr>() {
            Ok(group) if group.is_multicast() => group,
            Ok(_) => {
                log::error!("RTP address is not multicast: {}", self.multicast_group);
                set_transport_state(
                    &state,
                    StreamTransportState::Failed("RTP address is not multicast".to_owned()),
                );
                return;
            }
            Err(error) => {
                log::error!(
                    "invalid RTP multicast address {:?}: {error}",
                    self.multicast_group
                );
                set_transport_state(&state, StreamTransportState::Failed(error.to_string()));
                return;
            }
        };
        let port = self.port;
        let codec = self.codec;
        let socket = match Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) {
            Ok(socket) => socket,
            Err(error) => {
                log::error!("unable to create RTP socket: {error}");
                set_transport_state(&state, StreamTransportState::Failed(error.to_string()));
                return;
            }
        };
        if let Err(error) = socket.set_reuse_address(true) {
            log::warn!("unable to enable RTP socket reuse: {error}");
        }
        if let Err(error) = socket.bind(&SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), port).into())
        {
            log::error!("unable to bind RTP socket on {group}:{port}: {error}");
            set_transport_state(&state, StreamTransportState::Failed(error.to_string()));
            return;
        }
        if let Err(error) = socket.join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED) {
            log::error!("unable to join RTP multicast {group}: {error}");
            set_transport_state(&state, StreamTransportState::Failed(error.to_string()));
            return;
        }
        if let Err(error) = socket.set_read_timeout(Some(Duration::from_millis(200))) {
            log::warn!("unable to set RTP socket read timeout: {error}");
        }
        if let Err(error) = socket.set_recv_buffer_size(512 * 1024) {
            log::warn!("unable to increase RTP receive buffer: {error}");
        }

        let sock: UdpSocket = socket.into();
        let mut packet_buffer = vec![0u8; 65_536];
        let mut fragment_buffer = Vec::new();
        let mut fragment_active = false;
        let mut expected_sequence = None;
        let mut current_ssrc = None;
        let mut waiting_for_keyframe = true;
        let mut sps = None;
        let mut pps = None;
        let mut type_counts = [0_u64; 32];
        let mut nal_count = 0_u64;
        let mut last_log = web_time::Instant::now();

        log::info!("RTP receiver started group={group} port={port}");
        set_transport_state(&state, StreamTransportState::WaitingForKeyframe);
        while keep_running.load(Ordering::Acquire) {
            let length = match sock.recv(&mut packet_buffer) {
                Ok(length) => length,
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    log::warn!("RTP receive failed group={group} port={port}: {error}");
                    set_transport_state(
                        &state,
                        StreamTransportState::Reconnecting(error.to_string()),
                    );
                    break;
                }
            };
            let Ok(plain_packet) = srtp.rtp_unprotect(packet_buffer[..length].to_vec()) else {
                continue;
            };
            let Some(packet) = parse_rtp_packet(&plain_packet) else {
                continue;
            };
            if packet.payload_type != 96 {
                continue;
            }
            set_transport_state(&state, StreamTransportState::Receiving);

            if current_ssrc.is_some_and(|ssrc| ssrc != packet.ssrc) {
                fragment_buffer.clear();
                fragment_active = false;
                expected_sequence = None;
                waiting_for_keyframe = true;
                clear_nal_queue(&nal_rx);
            }
            current_ssrc = Some(packet.ssrc);
            if expected_sequence.is_some_and(|expected| expected != packet.sequence) {
                // A partial NAL or dependent frame after packet loss can corrupt
                // decoder state. Recover at an IDR instead of feeding the suffix.
                fragment_buffer.clear();
                fragment_active = false;
                waiting_for_keyframe = true;
                clear_nal_queue(&nal_rx);
            }
            expected_sequence = Some(packet.sequence.wrapping_add(1));

            let payload = packet.payload;
            if codec.is_vp8() {
                let Some((starts_partition, frame_data)) = parse_vp8_payload(payload) else {
                    continue;
                };
                if starts_partition {
                    fragment_buffer.clear();
                    fragment_active = true;
                } else if !fragment_active {
                    continue;
                }
                if fragment_buffer.len().saturating_add(frame_data.len()) > MAX_NAL_SIZE {
                    fragment_buffer.clear();
                    fragment_active = false;
                    continue;
                }
                fragment_buffer.extend_from_slice(frame_data);
                if packet.marker && fragment_active {
                    if waiting_for_keyframe {
                        if !Vp8Frame::new(&fragment_buffer).is_keyframe() {
                            fragment_buffer.clear();
                            fragment_active = false;
                            continue;
                        }
                        clear_nal_queue(&nal_rx);
                        if send_video_unit(&nal_tx, &fragment_buffer) {
                            waiting_for_keyframe = false;
                            nal_count = nal_count.saturating_add(1);
                        } else {
                            clear_nal_queue(&nal_rx);
                        }
                    } else if send_video_unit(&nal_tx, &fragment_buffer) {
                        nal_count = nal_count.saturating_add(1);
                    } else {
                        clear_nal_queue(&nal_rx);
                        waiting_for_keyframe = true;
                    }
                    fragment_buffer.clear();
                    fragment_active = false;
                }
                continue;
            }
            if codec.is_av1() {
                if payload.len() < 3 || payload[0] != 0xA1 {
                    continue;
                }
                let flags = payload[1];
                let starts = flags & 0x80 != 0;
                let ends = flags & 0x40 != 0;
                if starts {
                    fragment_buffer.clear();
                    fragment_active = true;
                } else if !fragment_active {
                    continue;
                }
                if fragment_buffer.len().saturating_add(payload.len() - 2) > MAX_NAL_SIZE {
                    fragment_buffer.clear();
                    fragment_active = false;
                    continue;
                }
                fragment_buffer.extend_from_slice(&payload[2..]);
                if ends {
                    if send_video_unit(&nal_tx, &fragment_buffer) {
                        nal_count = nal_count.saturating_add(1);
                    } else {
                        clear_nal_queue(&nal_rx);
                    }
                    fragment_buffer.clear();
                    fragment_active = false;
                }
                continue;
            }
            let Some(&nal_header) = payload.first() else {
                continue;
            };
            let nal_type = nal_header & 0x1f;
            type_counts[nal_type as usize] = type_counts[nal_type as usize].saturating_add(1);

            match nal_type {
                1..=23 => {
                    if submit_nal(
                        payload,
                        &nal_tx,
                        &nal_rx,
                        &mut waiting_for_keyframe,
                        &mut sps,
                        &mut pps,
                    ) {
                        nal_count += 1;
                    }
                }
                24 => {
                    let mut offset = 1;
                    while offset + 2 <= payload.len() {
                        let nal_length =
                            u16::from_be_bytes([payload[offset], payload[offset + 1]]) as usize;
                        offset += 2;
                        if nal_length == 0
                            || nal_length > MAX_NAL_SIZE
                            || offset + nal_length > payload.len()
                        {
                            break;
                        }
                        if submit_nal(
                            &payload[offset..offset + nal_length],
                            &nal_tx,
                            &nal_rx,
                            &mut waiting_for_keyframe,
                            &mut sps,
                            &mut pps,
                        ) {
                            nal_count += 1;
                        }
                        offset += nal_length;
                    }
                }
                28 if payload.len() >= 3 => {
                    let fragment_header = payload[1];
                    let starts = fragment_header & 0x80 != 0;
                    let ends = fragment_header & 0x40 != 0;
                    if starts {
                        fragment_buffer.clear();
                        fragment_buffer.push((nal_header & 0xe0) | (fragment_header & 0x1f));
                        fragment_active = true;
                    } else if !fragment_active {
                        continue;
                    }
                    fragment_buffer.extend_from_slice(&payload[2..]);
                    if fragment_buffer.len() > MAX_NAL_SIZE {
                        fragment_buffer.clear();
                        fragment_active = false;
                        continue;
                    }
                    if ends && fragment_active {
                        if submit_nal(
                            &fragment_buffer,
                            &nal_tx,
                            &nal_rx,
                            &mut waiting_for_keyframe,
                            &mut sps,
                            &mut pps,
                        ) {
                            nal_count += 1;
                        }
                        fragment_buffer.clear();
                        fragment_active = false;
                    }
                }
                _ => {}
            }

            if last_log.elapsed().as_secs() >= 2 {
                let received_types = type_counts
                    .iter()
                    .enumerate()
                    .filter(|(_, count)| **count > 0)
                    .map(|(kind, count)| format!("{kind}:{count}"))
                    .collect::<Vec<_>>()
                    .join(",");
                log::debug!(
                    "RTP receiver group={group} port={port} nals={nal_count} types={received_types}"
                );
                last_log = web_time::Instant::now();
            }
        }
        if !keep_running.load(Ordering::Acquire) {
            set_transport_state(&state, StreamTransportState::Stopped);
        }

        let _ = sock.leave_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED);
        log::info!("RTP receiver stopped group={group} port={port}");
    }

    fn label(&self) -> &str {
        "RTP"
    }
}

struct RtpPacket<'a> {
    sequence: u16,
    ssrc: u32,
    payload_type: u8,
    marker: bool,
    payload: &'a [u8],
}

fn parse_rtp_packet(packet: &[u8]) -> Option<RtpPacket<'_>> {
    if packet.len() < 12 || packet[0] >> 6 != 2 {
        return None;
    }
    let csrc_count = (packet[0] & 0x0f) as usize;
    let mut payload_start = 12usize.checked_add(csrc_count.checked_mul(4)?)?;
    if payload_start > packet.len() {
        return None;
    }
    if packet[0] & 0x10 != 0 {
        let extension_end = payload_start.checked_add(4)?;
        if extension_end > packet.len() {
            return None;
        }
        let words =
            u16::from_be_bytes([packet[payload_start + 2], packet[payload_start + 3]]) as usize;
        payload_start = extension_end.checked_add(words.checked_mul(4)?)?;
        if payload_start > packet.len() {
            return None;
        }
    }
    let mut payload_end = packet.len();
    if packet[0] & 0x20 != 0 {
        let padding = *packet.last()? as usize;
        if padding == 0 || padding > payload_end.saturating_sub(payload_start) {
            return None;
        }
        payload_end -= padding;
    }
    if payload_start >= payload_end {
        return None;
    }
    Some(RtpPacket {
        sequence: u16::from_be_bytes([packet[2], packet[3]]),
        ssrc: u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]),
        payload_type: packet[1] & 0x7f,
        marker: packet[1] & 0x80 != 0,
        payload: &packet[payload_start..payload_end],
    })
}

fn parse_vp8_payload(payload: &[u8]) -> Option<(bool, &[u8])> {
    let descriptor = *payload.first()?;
    let mut offset = 1;
    let starts_partition = descriptor & 0x10 != 0 && descriptor & 0x0f == 0;

    if descriptor & 0x80 != 0 {
        let extension = *payload.get(offset)?;
        offset += 1;
        if extension & 0x80 != 0 {
            let picture_id = *payload.get(offset)?;
            offset += 1;
            if picture_id & 0x80 != 0 {
                offset += 1;
            }
        }
        if extension & 0x40 != 0 {
            offset += 1;
        }
        if extension & 0x30 != 0 {
            offset += 1;
        }
    }

    Some((starts_partition, payload.get(offset..)?))
}

fn submit_nal(
    nal: &[u8],
    tx: &Sender<Vec<u8>>,
    rx: &Receiver<Vec<u8>>,
    waiting_for_keyframe: &mut bool,
    sps: &mut Option<Vec<u8>>,
    pps: &mut Option<Vec<u8>>,
) -> bool {
    let Some(kind) = nal.first().map(|byte| byte & 0x1f) else {
        return false;
    };
    match kind {
        7 => *sps = Some(nal.to_vec()),
        8 => *pps = Some(nal.to_vec()),
        _ => {}
    }

    if *waiting_for_keyframe {
        if kind != 5 {
            return false;
        }
        clear_nal_queue(rx);
        let config_queued = sps.as_deref().is_none_or(|unit| send_nal(tx, unit))
            && pps.as_deref().is_none_or(|unit| send_nal(tx, unit));
        if config_queued && send_nal(tx, nal) {
            *waiting_for_keyframe = false;
            return true;
        }
        clear_nal_queue(rx);
        return false;
    }

    if send_nal(tx, nal) {
        true
    } else {
        clear_nal_queue(rx);
        *waiting_for_keyframe = true;
        false
    }
}

fn clear_nal_queue(rx: &Receiver<Vec<u8>>) {
    while rx.try_recv().is_ok() {}
}

fn send_nal(tx: &Sender<Vec<u8>>, nal: &[u8]) -> bool {
    send_video_unit(tx, nal)
}

fn send_video_unit(tx: &Sender<Vec<u8>>, unit: &[u8]) -> bool {
    if unit.is_empty() || unit.len() > MAX_NAL_SIZE {
        return false;
    }
    let mut framed = Vec::with_capacity(4 + unit.len());
    framed.extend_from_slice(&(unit.len() as u32).to_be_bytes());
    framed.extend_from_slice(unit);
    tx.try_send(framed).is_ok()
}

#[cfg(test)]
mod tests {
    use super::{parse_rtp_packet, submit_nal};
    use crossbeam_channel::bounded;

    #[test]
    fn parses_rtp_header_and_payload() {
        let packet = [0x80, 96, 0x12, 0x34, 0, 0, 0, 1, 0, 0, 0, 7, 0x65, 1, 2];

        let parsed = parse_rtp_packet(&packet).expect("valid RTP packet");

        assert_eq!(parsed.sequence, 0x1234);
        assert_eq!(parsed.ssrc, 7);
        assert_eq!(parsed.payload_type, 96);
        assert_eq!(parsed.payload, &[0x65, 1, 2]);
    }

    #[test]
    fn parses_rtp_extensions_and_padding() {
        let packet = [
            0xb0, 96, 0, 1, 0, 0, 0, 1, 0, 0, 0, 7, 0xbe, 0xde, 0, 1, 0xaa, 0xbb, 0xcc, 0xdd, 0x65,
            1, 2, 0, 2,
        ];

        let parsed = parse_rtp_packet(&packet).expect("valid extended RTP packet");

        assert_eq!(parsed.payload, &[0x65, 1, 2]);
    }

    #[test]
    fn rejects_invalid_rtp_headers_and_padding() {
        assert!(parse_rtp_packet(&[0; 11]).is_none());
        assert!(parse_rtp_packet(&[0x40, 96, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x65]).is_none());

        let invalid_padding = [0xa0, 96, 0, 1, 0, 0, 0, 1, 0, 0, 0, 7, 0x65, 1, 0];
        assert!(parse_rtp_packet(&invalid_padding).is_none());
    }

    #[test]
    fn waits_for_idr_and_sends_cached_parameter_sets() {
        let (tx, rx) = bounded(4);
        let mut waiting_for_keyframe = true;
        let mut sps = None;
        let mut pps = None;

        assert!(!submit_nal(
            &[0x67, 1],
            &tx,
            &rx,
            &mut waiting_for_keyframe,
            &mut sps,
            &mut pps
        ));
        assert!(!submit_nal(
            &[0x68, 2],
            &tx,
            &rx,
            &mut waiting_for_keyframe,
            &mut sps,
            &mut pps
        ));
        assert!(!submit_nal(
            &[0x41, 3],
            &tx,
            &rx,
            &mut waiting_for_keyframe,
            &mut sps,
            &mut pps
        ));
        assert!(rx.is_empty());

        assert!(submit_nal(
            &[0x65, 4],
            &tx,
            &rx,
            &mut waiting_for_keyframe,
            &mut sps,
            &mut pps
        ));

        let packets = rx.try_iter().collect::<Vec<_>>();
        let nals = packets
            .iter()
            .map(|packet| {
                let length =
                    u32::from_be_bytes(packet[..4].try_into().expect("length prefix")) as usize;
                assert_eq!(packet.len(), length + 4);
                packet[4..].to_vec()
            })
            .collect::<Vec<_>>();
        assert_eq!(nals, vec![vec![0x67, 1], vec![0x68, 2], vec![0x65, 4]]);
        assert!(!waiting_for_keyframe);
    }
}
