use super::transport::StreamReceiver;
use crossbeam_channel::Sender;
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::Duration;

pub struct RtpStream {
    multicast_group: String,
    port: u16,
}

impl RtpStream {
    pub fn new(multicast_group: &str, port: u16) -> Self {
        Self {
            multicast_group: multicast_group.to_string(),
            port,
        }
    }
}

impl StreamReceiver for RtpStream {
    fn start(self: Box<Self>, nal_tx: Sender<Vec<u8>>, keep_running: Arc<AtomicBool>) {
        let group: Ipv4Addr = match self.multicast_group.parse() {
            Ok(group) => group,
            Err(error) => {
                log::error!(
                    "invalid RTP multicast address {:?}: {error}",
                    self.multicast_group
                );
                return;
            }
        };
        let port = self.port;

        std::thread::spawn(move || {
            let socket = match Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) {
                Ok(socket) => socket,
                Err(error) => {
                    log::error!("unable to create RTP socket: {error}");
                    return;
                }
            };
            socket.set_reuse_address(true).ok();
            if let Err(error) =
                socket.bind(&SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), port).into())
            {
                log::error!("unable to bind RTP socket on {group}:{port}: {error}");
                return;
            }
            if let Err(error) = socket.join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED) {
                log::error!("unable to join RTP multicast {group}: {error}");
                return;
            }
            socket
                .set_read_timeout(Some(Duration::from_millis(200)))
                .ok();
            socket.set_recv_buffer_size(512 * 1024).ok();

            let sock: UdpSocket = socket.into();
            let mut buf = vec![0u8; 65536];
            let mut fu_buf: Vec<u8> = Vec::new();
            let mut fu_active = false;
            let mut type_counts: [u64; 32] = [0; 32];

            log::info!("RTP recv_loop running on {}:{}", group, port);
            let mut nal_sent: u64 = 0;
            let mut last_log = web_time::Instant::now();

            while keep_running.load(Ordering::Relaxed) {
                let len = match sock.recv(&mut buf) {
                    Ok(n) => n,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        continue;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        log::warn!("RTP recv error on {}:{}: {}", group, port, e);
                        break;
                    }
                };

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
                        let nal = &buf[12..len];
                        let mut pkt = Vec::with_capacity(4 + nal.len());
                        pkt.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                        pkt.extend_from_slice(nal);
                        if !keep_running.load(Ordering::Relaxed) {
                            break;
                        }
                        let _ = nal_tx.send(pkt);
                        nal_sent += 1;
                    }
                    24 => {
                        let mut off = 13usize;
                        while off + 2 <= len {
                            let nalu_len = ((buf[off] as usize) << 8) | (buf[off + 1] as usize);
                            off += 2;
                            if off + nalu_len > len {
                                break;
                            }
                            let nal = &buf[off..off + nalu_len];
                            let mut pkt = Vec::with_capacity(4 + nal.len());
                            pkt.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                            pkt.extend_from_slice(nal);
                            if !keep_running.load(Ordering::Relaxed) {
                                break;
                            }
                            let _ = nal_tx.send(pkt);
                            nal_sent += 1;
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
                            if fu_buf.len() > 200_000 {
                                fu_active = false;
                                fu_buf.clear();
                            }
                            if end {
                                let mut pkt = Vec::with_capacity(4 + fu_buf.len());
                                pkt.extend_from_slice(&(fu_buf.len() as u32).to_be_bytes());
                                pkt.extend_from_slice(&fu_buf);
                                if !keep_running.load(Ordering::Relaxed) {
                                    break;
                                }
                                let _ = nal_tx.send(pkt);
                                nal_sent += 1;
                                fu_active = false;
                            }
                        }
                    }
                    _ => {}
                }

                if last_log.elapsed().as_secs() >= 2 {
                    let top_types: Vec<String> = (0..32)
                        .filter(|&i| type_counts[i as usize] > 0)
                        .map(|i| format!("t{i}:{}", type_counts[i as usize]))
                        .collect();
                    log::info!(
                        "RTP [{}:{}] udp={} nal_sent={nal_sent} types=[{}]",
                        group,
                        port,
                        nal_sent,
                        top_types.join(" ")
                    );
                    last_log = web_time::Instant::now();
                }
            }
            let _ = sock.leave_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED);
            log::info!("RTP recv_loop stopped [{}:{}]", group, port);
        });
    }

    fn label(&self) -> &str {
        "RTP"
    }
}
