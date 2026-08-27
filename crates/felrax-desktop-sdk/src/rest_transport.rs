use crate::{DesktopTransport, DesktopTransportSession};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use felrax_core::{
    felrax_discovery::{DiscoveryPacket, discovery_packet},
    felrax_message::{Envelope, envelope::Body},
    network::monitor::NetworkIngressSource,
};
use parking_lot::Mutex;
use prost::Message as _;
use serde::Deserialize;
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

const OUTBOUND_ID_CAPACITY: usize = 4_096;

pub struct RestTransport {
    server_url: String,
    client: reqwest::blocking::Client,
    active: AtomicBool,
    outbound_ids: Mutex<OutboundIds>,
}

#[derive(Default)]
struct OutboundIds {
    order: VecDeque<Vec<u8>>,
    values: HashSet<Vec<u8>>,
}

impl OutboundIds {
    fn insert(&mut self, id: Vec<u8>) {
        if !self.values.insert(id.clone()) {
            return;
        }
        self.order.push_back(id);
        while self.order.len() > OUTBOUND_ID_CAPACITY {
            if let Some(oldest) = self.order.pop_front() {
                self.values.remove(&oldest);
            }
        }
    }

    fn remove(&mut self, id: &[u8]) -> bool {
        if !self.values.remove(id) {
            return false;
        }
        if let Some(index) = self.order.iter().position(|candidate| candidate == id) {
            self.order.remove(index);
        }
        true
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchPage {
    store_id: String,
    high_watermark: u64,
    items: Vec<StoredEnvelope>,
    has_more: bool,
}

#[derive(Deserialize)]
struct StoredEnvelope {
    cursor: u64,
    bytes: String,
}

impl RestTransport {
    pub fn new(server_url: impl Into<String>) -> Result<Self, String> {
        let server_url = server_url.into().trim().trim_end_matches('/').to_owned();
        if !(server_url.starts_with("http://") || server_url.starts_with("https://")) {
            return Err(format!("invalid Felrax REST server URL: {server_url}"));
        }
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(35))
            .build()
            .map_err(|error| format!("failed to create REST client: {error}"))?;
        Ok(Self {
            server_url,
            client,
            active: AtomicBool::new(false),
            outbound_ids: Mutex::new(OutboundIds::default()),
        })
    }

    fn receive_loop(self: Arc<Self>, session: DesktopTransportSession) {
        let mut cursor = 0_u64;
        let mut store_id = String::new();
        let mut history = true;
        while self.active.load(Ordering::SeqCst) {
            let route = if history { "v1/envelopes" } else { "v1/live" };
            let response = self
                .client
                .get(format!("{}/{route}", self.server_url))
                .query(&[
                    ("afterCursor", cursor.to_string()),
                    ("limit", "1000".to_owned()),
                    ("maxBytes", (256 * 1024).to_string()),
                    ("waitMs", "25000".to_owned()),
                ])
                .send()
                .and_then(reqwest::blocking::Response::error_for_status)
                .and_then(reqwest::blocking::Response::json::<FetchPage>);
            let page = match response {
                Ok(page) => {
                    session.connected();
                    page
                }
                Err(error) => {
                    session.disconnected(&error.to_string());
                    log::debug!("Felrax REST connection unavailable: {error}");
                    sleep_interruptibly(&self.active, Duration::from_secs(1));
                    continue;
                }
            };

            if !store_id.is_empty() && store_id != page.store_id {
                log::info!("Felrax REST store changed; restarting history sync");
                cursor = 0;
                history = true;
                store_id = page.store_id;
                continue;
            }
            store_id = page.store_id;
            for item in page.items {
                cursor = cursor.max(item.cursor);
                let Ok(bytes) = BASE64.decode(item.bytes) else {
                    log::warn!("Felrax REST returned invalid base64");
                    continue;
                };
                let Ok(envelope) = Envelope::decode(bytes.as_slice()) else {
                    log::warn!("Felrax REST returned invalid protobuf");
                    continue;
                };
                if history && !is_live_history_envelope(&envelope) {
                    continue;
                }
                if self.outbound_ids.lock().remove(&envelope.transport_uid) {
                    continue;
                }
                log::debug!(
                    "REST RX message={} group={} type={} env={}B source={}",
                    short_id(&envelope.transport_uid),
                    short_id(&envelope.group_id),
                    envelope_kind(&envelope),
                    bytes.len(),
                    if history { "history" } else { "stream" }
                );
                session.receive(
                    &bytes,
                    if history {
                        NetworkIngressSource::History
                    } else {
                        NetworkIngressSource::Stream
                    },
                );
            }
            if history && (!page.has_more || cursor >= page.high_watermark) {
                history = false;
                log::info!("Felrax REST history sync complete cursor={cursor}");
            }
        }
    }
}

impl DesktopTransport for RestTransport {
    fn id(&self) -> &str {
        "rest"
    }

    fn start(self: Arc<Self>, session: DesktopTransportSession) -> Result<(), String> {
        if self.active.swap(true, Ordering::SeqCst) {
            return Err("Felrax REST transport is already active".to_owned());
        }
        log::info!(
            "Felrax REST transport starting endpoint={}",
            self.server_url
        );
        let receiver = self.clone();
        if let Err(error) = thread::Builder::new()
            .name("felrax-rest-rx".to_owned())
            .spawn(move || receiver.receive_loop(session))
        {
            self.active.store(false, Ordering::SeqCst);
            return Err(format!("failed to start Felrax REST receiver: {error}"));
        }
        Ok(())
    }

    fn send(&self, bytes: &[u8]) -> Result<(), String> {
        if let Ok(envelope) = Envelope::decode(bytes) {
            self.outbound_ids.lock().insert(envelope.transport_uid);
        }
        while self.active.load(Ordering::SeqCst) {
            match self
                .client
                .post(format!("{}/v1/envelopes", self.server_url))
                .header("content-type", "application/x-protobuf")
                .body(bytes.to_vec())
                .send()
                .and_then(reqwest::blocking::Response::error_for_status)
            {
                Ok(_) => {
                    if let Ok(envelope) = Envelope::decode(bytes) {
                        log::debug!(
                            "REST TX message={} group={} type={} env={}B",
                            short_id(&envelope.transport_uid),
                            short_id(&envelope.group_id),
                            envelope_kind(&envelope),
                            bytes.len()
                        );
                    }
                    return Ok(());
                }
                Err(error) => {
                    log::debug!("Felrax REST send unavailable: {error}");
                    sleep_interruptibly(&self.active, Duration::from_secs(1));
                }
            }
        }
        Err("Felrax REST transport stopped".to_owned())
    }

    fn stop(&self) {
        self.active.store(false, Ordering::SeqCst);
    }
}

fn envelope_kind(envelope: &Envelope) -> &'static str {
    match envelope.body.as_ref() {
        Some(Body::Mls(_)) => "mls",
        Some(Body::Discovery(_)) => "discovery",
        Some(Body::ReplayStatus(_)) => "replay-status",
        Some(Body::Ack(_)) => "ack",
        None => "none",
    }
}

fn is_live_history_envelope(envelope: &Envelope) -> bool {
    let Some(Body::Discovery(payload)) = envelope.body.as_ref() else {
        return true;
    };
    let Ok(packet) = DiscoveryPacket::decode(payload.packet.as_slice()) else {
        return false;
    };
    let expires_at = match packet.body {
        Some(discovery_packet::Body::Announcement(value)) => value.expires_at,
        Some(discovery_packet::Body::Presence(value)) => value.expires_at,
        Some(discovery_packet::Body::KeyPackageRequest(value)) => value.expires_at,
        Some(discovery_packet::Body::KeyPackageResponse(value)) => value.expires_at,
        Some(discovery_packet::Body::Invite(value)) => value.expires_at,
        Some(discovery_packet::Body::InviteDecision(value)) => value.expires_at,
        None => return false,
    };
    expires_at
        >= std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
}

fn short_id(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn sleep_interruptibly(active: &AtomicBool, duration: Duration) {
    let steps = duration.as_millis().div_ceil(100) as usize;
    for _ in 0..steps {
        if !active.load(Ordering::SeqCst) {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}
