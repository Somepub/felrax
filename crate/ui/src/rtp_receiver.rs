/// H.264 RTP/UDP multicast receiver — works on desktop and Android.
///
/// Runs a background thread that:
///   1. Joins multicast group 239.1.1.100 on 0.0.0.0:5004
///   2. Depacketises RFC 6184 RTP (Single NAL + FU-A + STAP-A)
///   3. Decodes H.264 via openh264
///   4. Pushes RGBA frames to a crossbeam channel for the UI to consume
use crossbeam_channel::{Receiver, Sender, bounded};
use openh264::formats::YUVSource;
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

pub struct RgbaFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Diagnostic counters — readable from the UI thread at any time.
pub struct RecvStats {
    /// Raw UDP packets received (any size).
    pub udp_packets: AtomicU64,
    /// RTP packets whose NAL type we recognised (1-23, 24, 28).
    pub rtp_nalus: AtomicU64,
    /// Calls to openh264::decode that returned Ok(Some(_)) — i.e. a frame came out.
    pub decoded_frames: AtomicU64,
    /// Calls to openh264::decode that returned Ok(None) — buffering / SPS / PPS.
    pub decode_buffered: AtomicU64,
    /// Calls to openh264::decode that returned Err(_).
    pub decode_errors: AtomicU64,
}

impl RecvStats {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            udp_packets: AtomicU64::new(0),
            rtp_nalus: AtomicU64::new(0),
            decoded_frames: AtomicU64::new(0),
            decode_buffered: AtomicU64::new(0),
            decode_errors: AtomicU64::new(0),
        })
    }
}

pub struct RtpReceiver {
    pub frames: Receiver<RgbaFrame>,
    pub stats: Arc<RecvStats>,
    running: Arc<AtomicBool>,
}

impl RtpReceiver {
    /// Start receiving broadcast RTP on `0.0.0.0:port` in a background thread.
    /// The `_group` parameter is kept for API compatibility but is no longer used
    pub fn start(multicast_group: &str, port: u16) -> Result<Self, String> {
        let group: Ipv4Addr = multicast_group
            .parse()
            .map_err(|e| format!("bad multicast addr: {e}"))?;

        let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
            .map_err(|e| format!("socket create: {e}"))?;
        sock.set_reuse_address(true)
            .map_err(|e| format!("set_reuse_address: {e}"))?;
        let bind_addr: SocketAddr = format!("0.0.0.0:{port}")
            .parse()
            .map_err(|e| format!("parse bind addr: {e}"))?;
        sock.bind(&bind_addr.into())
            .map_err(|e| format!("bind failed: {e}"))?;
        let socket: UdpSocket = sock.into();
        socket
            .set_read_timeout(Some(Duration::from_millis(200)))
            .map_err(|e| format!("set_read_timeout: {e}"))?;
        socket
            .join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED)
            .map_err(|e| format!("join_multicast_v4: {e}"))?;

        let (tx, rx) = bounded::<RgbaFrame>(4);
        let running = Arc::new(AtomicBool::new(true));
        let stats = RecvStats::new();
        let running2 = running.clone();
        let stats2 = stats.clone();
        std::thread::Builder::new()
            .name("rtp-recv".into())
            .spawn(move || recv_loop(socket, group, port, tx, running2, stats2))
            .map_err(|e| format!("spawn: {e}"))?;

        log::info!("RTP receiver joined multicast {group}:{port}");
        Ok(Self {
            frames: rx,
            stats,
            running,
        })
    }
}

impl Drop for RtpReceiver {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

// ─── background thread ───────────────────────────────────────────────────────

fn recv_loop(
    socket: UdpSocket,
    group: Ipv4Addr,
    port: u16,
    tx: Sender<RgbaFrame>,
    running: Arc<AtomicBool>,
    stats: Arc<RecvStats>,
) {
    let group = group.to_string();
    let group = group.as_str();
    let mut decoder = match openh264::decoder::Decoder::new() {
        Ok(d) => d,
        Err(e) => {
            log::error!("openh264 Decoder::new failed: {e}");
            return;
        }
    };

    let mut buf = vec![0u8; 65536];
    let mut fu_buf: Vec<u8> = Vec::new();
    let mut fu_active = false;

    // Diagnostic: log a summary every N packets so we can see what's happening
    // without drowning the log.
    let mut log_countdown = 0u64;

    log::info!("RTP recv_loop running on {group}:{port}");

    while running.load(Ordering::Relaxed) {
        let len = match socket.recv(&mut buf) {
            Ok(n) => n,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                // Every ~5 s log a debug heartbeat; after ~30 s of silence
                // escalate to WARN with actionable firewall/network hints.
                log_countdown += 1;
                if log_countdown % 25 == 0 {
                    let udp = stats.udp_packets.load(Ordering::Relaxed);
                    if udp == 0 && log_countdown >= 150 {
                        log::warn!(
                            "RTP {group}:{port} — no packets received after {}s.",
                            log_countdown / 5
                        );
                    } else {
                        log::debug!("RTP {group}:{port} — still waiting… udp_rx={udp}");
                    }
                }
                continue;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {
                continue;
            }
            Err(e) => {
                log::warn!("RTP recv error on {group}:{port}: {e}");
                break;
            }
        };

        let total = stats.udp_packets.fetch_add(1, Ordering::Relaxed) + 1;

        // Periodic summary log (every 100 UDP packets).
        if total % 100 == 1 {
            log::info!(
                "RTP stats [{group}:{port}] udp={} nalus={} decoded={} buffered={} errors={}",
                total,
                stats.rtp_nalus.load(Ordering::Relaxed),
                stats.decoded_frames.load(Ordering::Relaxed),
                stats.decode_buffered.load(Ordering::Relaxed),
                stats.decode_errors.load(Ordering::Relaxed),
            );
        }

        // Minimum RTP header is 12 bytes; we need at least one NAL byte after it.
        if len < 13 {
            log::debug!("RTP: short packet ({len} bytes), skipping");
            continue;
        }

        let nal_byte = buf[12];
        let nal_type = nal_byte & 0x1F;

        match nal_type {
            1..=23 => {
                // Single NAL unit packet.
                stats.rtp_nalus.fetch_add(1, Ordering::Relaxed);
                let mut nal = Vec::with_capacity(4 + len - 12);
                nal.extend_from_slice(&[0, 0, 0, 1]);
                nal.extend_from_slice(&buf[12..len]);
                decode_and_send(&mut decoder, &nal, &tx, &stats);
            }
            24 => {
                // STAP-A: several NAL units concatenated with 2-byte length prefixes.
                let mut off = 13usize;
                while off + 2 <= len {
                    let nalu_len = ((buf[off] as usize) << 8) | (buf[off + 1] as usize);
                    off += 2;
                    if off + nalu_len > len {
                        log::debug!("STAP-A: nalu_len {nalu_len} overruns packet, stopping");
                        break;
                    }
                    stats.rtp_nalus.fetch_add(1, Ordering::Relaxed);
                    let mut nal = Vec::with_capacity(4 + nalu_len);
                    nal.extend_from_slice(&[0, 0, 0, 1]);
                    nal.extend_from_slice(&buf[off..off + nalu_len]);
                    decode_and_send(&mut decoder, &nal, &tx, &stats);
                    off += nalu_len;
                }
            }
            28 => {
                // FU-A fragmentation unit.
                if len < 14 {
                    continue;
                }
                let fu_hdr = buf[13];
                let start = fu_hdr & 0x80 != 0;
                let end = fu_hdr & 0x40 != 0;
                let ftype = fu_hdr & 0x1F;

                if start {
                    fu_buf.clear();
                    fu_buf.extend_from_slice(&[0, 0, 0, 1]);
                    // Reconstruct the original NAL header byte.
                    fu_buf.push((nal_byte & 0xE0) | ftype);
                    fu_active = true;
                }
                if fu_active {
                    fu_buf.extend_from_slice(&buf[14..len]);
                    if end {
                        stats.rtp_nalus.fetch_add(1, Ordering::Relaxed);
                        decode_and_send(&mut decoder, &fu_buf, &tx, &stats);
                        fu_active = false;
                    }
                }
            }
            0 | 25..=27 | 29..=31 => {
                log::debug!("RTP: unhandled NAL type {nal_type}, ignoring");
            }
            _ => {}
        }
    }

    let _ = socket.leave_multicast_v4(
        &group.parse::<Ipv4Addr>().unwrap_or(Ipv4Addr::UNSPECIFIED),
        &Ipv4Addr::UNSPECIFIED,
    );
    log::info!(
        "RTP receiver stopped [{group}:{port}] — final stats: udp={} nalus={} decoded={} buffered={} errors={}",
        stats.udp_packets.load(Ordering::Relaxed),
        stats.rtp_nalus.load(Ordering::Relaxed),
        stats.decoded_frames.load(Ordering::Relaxed),
        stats.decode_buffered.load(Ordering::Relaxed),
        stats.decode_errors.load(Ordering::Relaxed),
    );
}

fn decode_and_send(
    decoder: &mut openh264::decoder::Decoder,
    nal: &[u8],
    tx: &Sender<RgbaFrame>,
    stats: &RecvStats,
) {
    match decoder.decode(nal) {
        Ok(Some(yuv)) => {
            stats.decoded_frames.fetch_add(1, Ordering::Relaxed);
            let (w, h) = yuv.dimensions();
            let mut rgba = vec![0u8; w * h * 4];
            yuv.write_rgba8(&mut rgba);
            // If the channel is full just drop the frame — the UI is too slow.
            let _ = tx.try_send(RgbaFrame {
                width: w,
                height: h,
                rgba,
            });
        }
        Ok(None) => {
            // Decoder is buffering (SPS/PPS/non-IDR) — not an error.
            stats.decode_buffered.fetch_add(1, Ordering::Relaxed);
        }
        Err(e) => {
            stats.decode_errors.fetch_add(1, Ordering::Relaxed);
            log::warn!("openh264 decode error: {e}");
        }
    }
}
