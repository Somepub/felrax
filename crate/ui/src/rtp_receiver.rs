/// H.264 RTP/UDP multicast receiver — works on desktop and Android.
///
/// Runs a background thread that:
///   1. Joins multicast group 239.1.1.100 on 0.0.0.0:5004
///   2. Depacketises RFC 6184 RTP (Single NAL + FU-A + STAP-A)
///   3. Decodes H.264 via openh264
///   4. Pushes RGBA frames to a crossbeam channel for the UI to consume
use crossbeam_channel::{Receiver, Sender, bounded};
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

        let (tx, rx) = bounded::<RgbaFrame>(120);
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
    use rust_h264::decoder::Decoder;
    use rust_h264::nal::{NalUnit, NalUnitType};
    use std::borrow::Cow;

    let group = group.to_string();
    let group = group.as_str();
    let mut decoder = Decoder::new();

    let mut buf = vec![0u8; 65536];
    let mut fu_buf: Vec<u8> = Vec::new();
    let mut fu_active = false;
    let mut log_countdown = 0u64;

    let start = std::time::Instant::now();
    let mut last_fps_log = start;
    let mut last_fps_count: u64 = 0;

    log::info!("RTP recv_loop running on {group}:{port}");

    while running.load(Ordering::Relaxed) {
        let len = match socket.recv(&mut buf) {
            Ok(n) => n,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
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

        stats.udp_packets.fetch_add(1, Ordering::Relaxed);

        if len < 13 {
            continue;
        }

        let nal_byte = buf[12];
        let nal_type = nal_byte & 0x1F;

        match nal_type {
            1..=23 => {
                stats.rtp_nalus.fetch_add(1, Ordering::Relaxed);
                let nal = &buf[12..len];
                rtp_decode_nal(&mut decoder, nal, &tx, &stats);
            }
            24 => {
                let mut off = 13usize;
                while off + 2 <= len {
                    let nalu_len = ((buf[off] as usize) << 8) | (buf[off + 1] as usize);
                    off += 2;
                    if off + nalu_len > len {
                        break;
                    }
                    stats.rtp_nalus.fetch_add(1, Ordering::Relaxed);
                    let nal = &buf[off..off + nalu_len];
                    rtp_decode_nal(&mut decoder, nal, &tx, &stats);
                    off += nalu_len;
                }
            }
            28 => {
                if len < 14 {
                    continue;
                }
                let fu_hdr = buf[13];
                let start = fu_hdr & 0x80 != 0;
                let end = fu_hdr & 0x40 != 0;
                let ftype = fu_hdr & 0x1F;

                if start {
                    fu_buf.clear();
                    fu_buf.push((nal_byte & 0xE0) | ftype);
                    fu_active = true;
                }
                if fu_active {
                    fu_buf.extend_from_slice(&buf[14..len]);
                    if end {
                        stats.rtp_nalus.fetch_add(1, Ordering::Relaxed);
                        let nal = fu_buf.as_slice();
                        rtp_decode_nal(&mut decoder, nal, &tx, &stats);
                        fu_active = false;
                    }
                }
            }
            0 | 25..=27 | 29..=31 => {}
            _ => {}
        }

        let now = std::time::Instant::now();
        let elapsed = now.duration_since(last_fps_log).as_secs_f64();
        if elapsed >= 2.0 {
            let frames = stats.decoded_frames.load(Ordering::Relaxed);
            let fps = (frames - last_fps_count) as f64 / elapsed;
            log::info!(
                "RTP [{group}:{port}] frames={frames} fps={fps:.1} udp={} nalus={} errs={}",
                stats.udp_packets.load(Ordering::Relaxed),
                stats.rtp_nalus.load(Ordering::Relaxed),
                stats.decode_errors.load(Ordering::Relaxed),
            );
            last_fps_log = now;
            last_fps_count = frames;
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

fn rtp_decode_nal(
    decoder: &mut rust_h264::decoder::Decoder,
    nal: &[u8],
    tx: &Sender<RgbaFrame>,
    stats: &RecvStats,
) {
    use rust_h264::nal::{NalUnit, NalUnitType};
    use std::borrow::Cow;
    if nal.is_empty() {
        return;
    }
    let header = nal[0];
    let nal_ref_idc = (header >> 5) & 0x3;
    let nal_unit_type = NalUnitType::from(header & 0x1F);
    let payload = &nal[1..];
    let rbsp = remove_epb(payload);
    let unit = NalUnit {
        nal_ref_idc,
        nal_unit_type,
        rbsp: Cow::Owned(rbsp),
    };
    match decoder.decode_nal(&unit) {
        Ok(Some(frame)) => {
            stats.decoded_frames.fetch_add(1, Ordering::Relaxed);
            let w = frame.width as usize;
            let h = frame.height as usize;
            let rgba = yuv_to_rgba(&frame.y, &frame.u, &frame.v, w, h);
            let _ = tx.try_send(RgbaFrame {
                width: w,
                height: h,
                rgba,
            });
        }
        Ok(None) => {
            stats.decode_buffered.fetch_add(1, Ordering::Relaxed);
        }
        Err(_e) => {
            stats.decode_errors.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn remove_epb(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if i + 2 < data.len() && data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 3 {
            out.push(0);
            out.push(0);
            i += 3;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

fn yuv_to_rgba(y: &[u8], u: &[u8], v: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; width * height * 4];
    let cw = width / 2;
    for row in 0..height {
        for col in 0..width {
            let y_val = y[row * width + col] as i32;
            let u_val = u[(row / 2) * cw + col / 2] as i32 - 128;
            let v_val = v[(row / 2) * cw + col / 2] as i32 - 128;
            let r = (y_val + ((409 * v_val + 128) >> 8)).clamp(0, 255) as u8;
            let g = (y_val - ((100 * u_val + 208 * v_val + 128) >> 8)).clamp(0, 255) as u8;
            let b = (y_val + ((516 * u_val + 128) >> 8)).clamp(0, 255) as u8;
            let idx = (row * width + col) * 4;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 255;
        }
    }
    rgba
}
