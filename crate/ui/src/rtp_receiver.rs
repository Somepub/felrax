/// H.264 RTP/UDP multicast receiver.
/// Feeds NALs into the shared decode loop (FFmpeg/MediaCodec/software).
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

pub struct RecvStats {
    pub udp_packets: AtomicU64,
    pub rtp_nalus: AtomicU64,
}

impl RecvStats {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            udp_packets: AtomicU64::new(0),
            rtp_nalus: AtomicU64::new(0),
        })
    }
}

pub struct RtpReceiver {
    pub frames: Receiver<RgbaFrame>,
    pub stats: Arc<RecvStats>,
    running: Arc<AtomicBool>,
}

impl RtpReceiver {
    pub fn start(multicast_group: &str, port: u16) -> Result<Self, String> {
        let group: Ipv4Addr = multicast_group
            .parse()
            .map_err(|e| format!("bad multicast addr: {e}"))?;

        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
            .map_err(|e| format!("socket: {e}"))?;
        socket
            .set_reuse_address(true)
            .map_err(|e| format!("reuse: {e}"))?;
        socket
            .bind(&SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), port).into())
            .map_err(|e| format!("bind: {e}"))?;
        socket
            .join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED)
            .map_err(|e| format!("join: {e}"))?;
        socket
            .set_read_timeout(Some(Duration::from_millis(200)))
            .map_err(|e| format!("timeout: {e}"))?;
        socket.set_recv_buffer_size(512 * 1024).ok();

        let sock: UdpSocket = socket.into();

        let (ft, fr) = crossbeam_channel::bounded::<RgbaFrame>(240);
        let (nal_tx, nal_rx) = crossbeam_channel::unbounded::<Vec<u8>>();
        let running = Arc::new(AtomicBool::new(true));
        let stats = RecvStats::new();

        let run = running.clone();
        let st = stats.clone();
        let group_copy = group;
        std::thread::spawn(move || {
            recv_loop(sock, group_copy, port, nal_tx, run, st);
        });

        // Spawn the shared decode loop (FFmpeg/MediaCodec/software)
        let stop = Arc::new(AtomicBool::new(false));
        let uid = format!("rtp-{group}-{port}");
        let st = stop.clone();
        let ft_clone = ft.clone();
        std::thread::spawn(move || crate::decode::decode_loop(nal_rx, ft_clone, &uid, st));

        Ok(RtpReceiver {
            frames: fr,
            stats: stats.clone(),
            running,
        })
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

fn recv_loop(
    socket: UdpSocket,
    group: Ipv4Addr,
    port: u16,
    nal_tx: Sender<Vec<u8>>,
    running: Arc<AtomicBool>,
    stats: Arc<RecvStats>,
) {
    let mut buf = vec![0u8; 65536];
    let mut fu_buf: Vec<u8> = Vec::new();
    let mut fu_active = false;

    log::info!("RTP recv_loop running on {group}:{port}");
    let mut nal_sent: u64 = 0;
    let mut last_log = std::time::Instant::now();
    let mut type_counts: [u64; 32] = [0; 32];

    while running.load(Ordering::Relaxed) {
        let len = match socket.recv(&mut buf) {
            Ok(n) => n,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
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
        if (nal_type as usize) < 32 {
            type_counts[nal_type as usize] += 1;
        }

        match nal_type {
            1..=23 => {
                stats.rtp_nalus.fetch_add(1, Ordering::Relaxed);
                let nal = &buf[12..len];
                let mut pkt = Vec::with_capacity(4 + nal.len());
                pkt.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                pkt.extend_from_slice(nal);
                let _ = nal_tx.send(pkt);
                nal_sent += 1;
            }
            24 => {
                // STAP-A: multiple NALs in one packet
                let mut off = 13usize;
                while off + 2 <= len {
                    let nalu_len = ((buf[off] as usize) << 8) | (buf[off + 1] as usize);
                    off += 2;
                    if off + nalu_len > len {
                        break;
                    }
                    stats.rtp_nalus.fetch_add(1, Ordering::Relaxed);
                    let nal = &buf[off..off + nalu_len];
                    let mut pkt = Vec::with_capacity(4 + nal.len());
                    pkt.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                    pkt.extend_from_slice(nal);
                    let _ = nal_tx.send(pkt);
                    nal_sent += 1;
                    off += nalu_len;
                }
            }
            28 => {
                // FU-A: fragmented NAL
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
                    // Safety: discard if buffer exceeds reasonable frame size (~200KB)
                    if fu_buf.len() > 200_000 {
                        fu_active = false;
                        fu_buf.clear();
                    }
                    if end {
                        stats.rtp_nalus.fetch_add(1, Ordering::Relaxed);
                        let mut pkt = Vec::with_capacity(4 + fu_buf.len());
                        pkt.extend_from_slice(&(fu_buf.len() as u32).to_be_bytes());
                        pkt.extend_from_slice(&fu_buf);
                        let _ = nal_tx.send(pkt);
                        nal_sent += 1;
                        fu_active = false;
                    }
                }
            }
            0 | 25..=27 | 29..=31 => {}
            _ => {}
        }

        if last_log.elapsed().as_secs() >= 2 {
            let top_types: Vec<String> = (0..32)
                .filter(|&i| type_counts[i as usize] > 0)
                .map(|i| format!("t{i}:{}", type_counts[i as usize]))
                .collect();
            log::info!(
                "RTP [{group}:{port}] udp={} nal_sent={nal_sent} types=[{}]",
                stats.udp_packets.load(Ordering::Relaxed),
                top_types.join(" ")
            );
            last_log = std::time::Instant::now();
        }
    }

    let _ = socket.leave_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED);
    log::info!("RTP recv_loop stopped [{group}:{port}]");
}
