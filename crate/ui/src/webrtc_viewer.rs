use crossbeam_channel::{Receiver, Sender};
use openh264::formats::YUVSource;
use rtc::peer_connection::configuration::media_engine::{MIME_TYPE_H264, MediaEngine};
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::rtp_transceiver::rtp_sender::RtpCodecKind;
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodecParameters};
use std::io;
use std::net::UdpSocket;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceCandidateInit, RTCIceConnectionState, RTCIceServer, RTCPeerConnectionIceEvent,
    RTCPeerConnectionState,
};
use webrtc::runtime::{AsyncUdpSocket, JoinHandle, Runtime};

// ── Windows UDP socket fix ───────────────────────────────────────────────────

#[derive(Debug)]
struct WindowsRuntime(Arc<dyn Runtime>);

impl Runtime for WindowsRuntime {
    fn wrap_udp_socket(&self, sock: UdpSocket) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::io::AsRawSocket;
            let mut flag: i32 = 0; // FALSE = disable
            let mut ret_bytes: u32 = 0;
            let ret = unsafe {
                windows_sys::Win32::Networking::WinSock::WSAIoctl(
                    sock.as_raw_socket() as _,
                    0x9800000C, // SIO_UDP_CONNRESET
                    &mut flag as *mut _ as _,
                    std::mem::size_of::<i32>() as u32,
                    std::ptr::null_mut(),
                    0,
                    &mut ret_bytes,
                    std::ptr::null_mut(),
                    None,
                )
            };

            log::info!(
                "SIO_UDP_CONNRESET ret={ret} local={}",
                sock.local_addr().unwrap_or_else(|_| "?".parse().unwrap())
            );
        }
        self.0.wrap_udp_socket(sock)
    }

    fn spawn(&self, f: Pin<Box<dyn std::future::Future<Output = ()> + Send>>) -> JoinHandle {
        self.0.spawn(f)
    }
}

// ── Public entry point ───────────────────────────────────────────────────────

pub fn run_viewer(
    sender_uid: String,
    offer_sdp: String,
    plugin_bus: Option<Arc<felrax_core::plugin::bus::PluginBus>>,
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
    ice_rx: Receiver<String>,
    _answer_rx: Receiver<String>,
    external_stop: Arc<AtomicBool>,
) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(async {
        if let Err(e) = run_async(
            &sender_uid,
            &offer_sdp,
            &plugin_bus,
            &frame_tx,
            &ice_rx,
            &external_stop,
        )
        .await
        {
            log::error!("WebRTC: {e}");
        }
    });
}

// ── Async core ───────────────────────────────────────────────────────────────

async fn run_async(
    sender_uid: &str,
    offer_sdp_str: &str,
    plugin_bus: &Option<Arc<felrax_core::plugin::bus::PluginBus>>,
    frame_tx: &Sender<crate::rtp_receiver::RgbaFrame>,
    ice_rx: &Receiver<String>,
    external_stop: &Arc<AtomicBool>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let config = RTCConfigurationBuilder::new()
        .with_ice_servers(vec![RTCIceServer {
            urls: vec!["stun:stun.l.google.com:19302".into()],
            ..Default::default()
        }])
        .build();

    let running = Arc::new(AtomicBool::new(true));
    let h = Arc::new(ViewerHandler {
        frame_tx: frame_tx.clone(),
        sender_uid: sender_uid.to_string(),
        plugin_bus: plugin_bus.clone(),
        running: running.clone(),
    });

    let inner =
        webrtc::runtime::default_runtime().ok_or_else(|| std::io::Error::other("no runtime"))?;
    let rt = Arc::new(WindowsRuntime(inner));

    let mut me = MediaEngine::default();
    me.register_codec(
        RTCRtpCodecParameters {
            rtp_codec: RTCRtpCodec {
                mime_type: MIME_TYPE_H264.to_owned(),
                clock_rate: 90000,
                channels: 0,
                sdp_fmtp_line:
                    "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f"
                        .to_owned(),
                rtcp_feedback: vec![],
            },
            payload_type: 127,
            ..Default::default()
        },
        RtpCodecKind::Video,
    )
    .ok();

    let pc = PeerConnectionBuilder::new()
        .with_configuration(config)
        .with_media_engine(me)
        .with_handler(h)
        .with_runtime(rt)
        .with_udp_addrs(vec!["0.0.0.0:0".to_string()])
        .build()
        .await?;

    let filtered: String = offer_sdp_str
        .lines()
        .filter(|l| {
            if l.starts_with("a=candidate:") {
                !l.contains(" 127.0.0.1 ") && !l.contains(" ::1 ") && !l.contains(" tcptype ")
            } else {
                true
            }
        })
        .map(|l| {
            if l.starts_with("a=candidate:") {
                l.split(" network-id ")
                    .next()
                    .unwrap_or("")
                    .split(" network-cost ")
                    .next()
                    .unwrap_or("")
                    .to_string()
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\r\n");

    let offer: RTCSessionDescription =
        serde_json::from_value(serde_json::json!({"type":"offer","sdp":filtered}))?;
    pc.set_remote_description(offer).await?;
    let answer = pc.create_answer(None).await?;
    pc.set_local_description(answer.clone()).await?;
    // Wait for ICE gathering so answer includes host candidates inline
    tokio::time::sleep(Duration::from_millis(3000)).await;
    let final_answer = pc.local_description().await.unwrap_or(answer);
    publish(plugin_bus, 1, &final_answer.sdp, sender_uid);

    tokio::time::sleep(Duration::from_millis(2000)).await;

    log::info!(
        "ICE loop starting, running={}",
        running.load(Ordering::Relaxed)
    );

    let dl = tokio::time::Instant::now() + Duration::from_secs(30);
    while running.load(Ordering::Relaxed) && !external_stop.load(Ordering::Relaxed) {
        while let Ok(raw) = ice_rx.try_recv() {
            let p: Vec<&str> = raw.lines().collect();
            if p.len() >= 3 {
                if p[2].contains(" 127.0.0.1 ") || p[2].contains(" ::1 ") {
                    continue;
                }
                let cand_str = p[2].to_string();
                let ufrag = cand_str
                    .split(" ufrag ")
                    .nth(1)
                    .and_then(|s| s.split(' ').next())
                    .map(|s| s.to_string());
                let clean_cand = cand_str
                    .split(" ufrag ")
                    .next()
                    .unwrap_or("")
                    .split(" network-id ")
                    .next()
                    .unwrap_or("")
                    .split(" network-cost ")
                    .next()
                    .unwrap_or("")
                    .to_string();
                let init = RTCIceCandidateInit {
                    candidate: clean_cand.clone(),
                    sdp_mid: Some(p[0].into()),
                    sdp_mline_index: Some(p[1].parse().unwrap_or(0)),
                    username_fragment: ufrag,
                    url: None,
                };
                match pc.add_ice_candidate(init).await {
                    Ok(()) => log::info!("ICE remote added: {}", clean_cand),
                    Err(e) => log::warn!("ICE remote FAIL: {e}: {}", clean_cand),
                }
            }
        }
        if tokio::time::Instant::now() > dl {
            log::warn!("ICE timeout");
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    publish(plugin_bus, 3, "", "");
    let _ = pc.close().await;
    Ok(())
}

// ── Event handler ────────────────────────────────────────────────────────────

struct ViewerHandler {
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
    sender_uid: String,
    plugin_bus: Option<Arc<felrax_core::plugin::bus::PluginBus>>,
    running: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for ViewerHandler {
    async fn on_connection_state_change(&self, s: RTCPeerConnectionState) {
        if matches!(s, RTCPeerConnectionState::Closed) {
            self.running.store(false, Ordering::Relaxed);
        }
    }
    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        let ft = self.frame_tx.clone();
        let su = self.sender_uid.clone();
        let r = self.running.clone();
        tokio::spawn(async move {
            let mut d = match openh264::decoder::Decoder::new() {
                Ok(x) => x,
                Err(e) => {
                    log::error!("{e}");
                    return;
                }
            };
            while r.load(Ordering::Relaxed) {
                match track.poll().await {
                    Some(TrackRemoteEvent::OnRtpPacket(pkt)) => {
                        let nal = &pkt.payload;
                        let mut ab = Vec::with_capacity(nal.len() + 4);
                        ab.extend_from_slice(&[0, 0, 0, 1]);
                        ab.extend_from_slice(nal);
                        match d.decode(&ab) {
                            Ok(Some(yuv)) => {
                                let (w, h) = yuv.dimensions();
                                let mut rgba = vec![0u8; w * h * 4];
                                yuv.write_rgba8(&mut rgba);
                                let _ = ft.try_send(crate::rtp_receiver::RgbaFrame {
                                    width: w,
                                    height: h,
                                    rgba,
                                });
                            }
                            Ok(None) => {}
                            Err(e) => log::warn!("{e}"),
                        }
                    }
                    Some(_) => {}
                    None => {
                        log::warn!("track ended");
                        break;
                    }
                }
            }
        });
    }

    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        if let Some(bus) = &self.plugin_bus {
            let c = &event.candidate;
            let payload = format!(
                "candidate:{} {} {} {} {} {} typ {} generation 0",
                c.foundation, c.component, c.protocol, c.priority, c.address, c.port, c.typ
            );
            publish(&Some(bus.clone()), 2, &format!("0\n0\n{payload}"), "");
        }
    }

    async fn on_ice_connection_state_change(&self, s: RTCIceConnectionState) {
        log::info!("WebRTC ICE: {s}");
    }
}

// ── Helpers ──────────────────────────────────────────────────────────────────

fn local_ip() -> String {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    let _ = s.connect("8.8.8.8:80");
    s.local_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "0.0.0.0".into())
}

fn publish(
    bus: &Option<Arc<felrax_core::plugin::bus::PluginBus>>,
    t: i32,
    payload: &str,
    to: &str,
) {
    let Some(bus) = bus else { return };
    use felrax_core::felrax_message::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    bus.publish_event(Envelope {
        version: 1,
        uid: uuid::Uuid::new_v4().to_string(),
        ts: Some(prost_types::Timestamp {
            seconds: d.as_secs() as i64,
            nanos: 0,
        }),
        sender_uid: "desktop".into(),
        group: 0,
        body: Some(envelope::Body::Command(Command {
            cmd: Some(command::Cmd::WebrtcSignal(WebRtcSignal {
                from_uid: "desktop".into(),
                to_uid: to.into(),
                r#type: match t {
                    0 => WebRtcSignalType::Offer,
                    1 => WebRtcSignalType::Answer,
                    2 => WebRtcSignalType::IceCandidate,
                    _ => WebRtcSignalType::Leave,
                } as i32,
                payload: payload.into(),
                ts_ms: d.as_millis() as i64,
            })),
        })),
    });
}
