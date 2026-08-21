#[allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]
pub mod felrax_sdk {
    include!(concat!(env!("OUT_DIR"), "/felrax_sdk.rs"));
}

use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use crossbeam_channel::bounded;
#[cfg(test)]
use felrax_network_engine::proto::discovery::{
    DeviceAnnouncement, DiscoveryPacket, GroupPresence, discovery_packet,
};
use felrax_network_engine::proto::message::{Envelope, envelope};
use felrax_network_plugin::{NetworkRuntime, RuntimeSink};
use felrax_sdk::{
    FelraxResult_FELRAX_NO_MSG as FELRAX_NO_MSG, FelraxResult_FELRAX_OK as FELRAX_OK,
};
use prost::Message;
#[cfg(test)]
use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::collections::HashSet;
use std::ptr;
use std::sync::Arc;
#[cfg(test)]
use std::sync::{LazyLock, Mutex};
use std::thread;
use std::time::Duration;
#[cfg(test)]
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone)]
struct SdkIngress {
    normal: crossbeam_channel::Sender<Envelope>,
    priority: crossbeam_channel::Sender<Envelope>,
}

fn process_envelope(env: Envelope, to_sdk: &SdkIngress) {
    match env.body.as_ref() {
        Some(
            envelope::Body::Mls(_) | envelope::Body::ReplayStatus(_) | envelope::Body::Discovery(_),
        ) => {
            let sender = if matches!(env.body.as_ref(), Some(envelope::Body::Discovery(_))) {
                &to_sdk.priority
            } else {
                &to_sdk.normal
            };
            if sender.send(env).is_err() {
                log::error!("sdk receiver dropped");
            }
        }
        _ => {
            log::warn!(
                "dropping unsupported inbound message={}; network traffic must be encrypted",
                short_message_id(&env.transport_uid)
            );
        }
    }
}

fn short_message_id(bytes: &[u8]) -> String {
    const EDGE_BYTES: usize = 4;
    if bytes.len() <= EDGE_BYTES * 2 {
        return bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    }
    format!(
        "{}…{}",
        bytes[..EDGE_BYTES]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        bytes[bytes.len() - EDGE_BYTES..]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn envelope_summary(env: &Envelope) -> String {
    let (kind, payload_bytes) = match env.body.as_ref() {
        Some(envelope::Body::Mls(value)) => ("mls", value.encoded_len()),
        Some(envelope::Body::Discovery(value)) => ("discovery", value.encoded_len()),
        Some(envelope::Body::ReplayStatus(value)) => ("replay-status", value.encoded_len()),
        Some(envelope::Body::Ack(value)) => ("ack", value.encoded_len()),
        None => ("none", 0),
    };
    format!(
        "id={} group={} type={} payload={}B env={}B",
        short_message_id(&env.transport_uid),
        short_message_id(&env.group_id),
        kind,
        payload_bytes,
        env.encoded_len()
    )
}

struct DesktopSink(SdkIngress);

impl RuntimeSink for DesktopSink {
    fn deliver(&self, envelope: Envelope) {
        log::debug!("GRPC→PLUGIN {}", envelope_summary(&envelope));
        process_envelope(envelope, &self.0);
    }

    fn stream_connected(&self, generation: u64) {
        log::info!("gRPC stream connected generation={generation}");
    }

    fn stream_disconnected(&self, generation: u64) {
        log::warn!("gRPC stream disconnected generation={generation}");
    }
}

pub struct Sdk {
    handle: *mut std::ffi::c_void,
    session_id: u64,
}

enum SdkEvent {
    Network(Envelope),
    Other,
}

#[cfg(test)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginNearbyDevice {
    discovery_id: String,
    device_id: String,
    display_name: String,
    signing_public_key: [u8; 32],
    encryption_public_key: [u8; 32],
    capabilities: Vec<String>,
    expires_at: u64,
    signature: Vec<u8>,
}

#[cfg(test)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginGroupPresence {
    #[serde(with = "group_id_serde")]
    group_id: u128,
    device_id: String,
    display_name: String,
    capabilities: Vec<String>,
    app_version: String,
    observed_at: u64,
    expires_at: u64,
    invite_id: Option<String>,
    signing_public_key: [u8; 32],
    encryption_public_key: [u8; 32],
    signature: Vec<u8>,
}

#[cfg(test)]
mod group_id_serde {
    use serde::{Deserialize as _, Deserializer, Serializer, de::Error as _};

    pub fn serialize<S>(group_id: &u128, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&format!("{group_id:032x}"))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<u128, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        u128::from_str_radix(value.trim_start_matches("0x"), 16)
            .map_err(|_| D::Error::custom("invalid hexadecimal group ID"))
    }
}

#[cfg(test)]
impl From<PluginNearbyDevice> for DeviceAnnouncement {
    fn from(device: PluginNearbyDevice) -> Self {
        Self {
            discovery_id: device.discovery_id,
            device_id: device.device_id,
            display_name: device.display_name,
            signing_public_key: device.signing_public_key.to_vec(),
            encryption_public_key: device.encryption_public_key.to_vec(),
            capabilities: device.capabilities,
            expires_at: device.expires_at,
            signature: device.signature,
        }
    }
}

#[cfg(test)]
impl TryFrom<DeviceAnnouncement> for PluginNearbyDevice {
    type Error = anyhow::Error;

    fn try_from(device: DeviceAnnouncement) -> Result<Self> {
        Ok(Self {
            discovery_id: device.discovery_id,
            device_id: device.device_id,
            display_name: device.display_name,
            signing_public_key: fixed_bytes(device.signing_public_key, "signing public key")?,
            encryption_public_key: fixed_bytes(
                device.encryption_public_key,
                "encryption public key",
            )?,
            capabilities: device.capabilities,
            expires_at: device.expires_at,
            signature: device.signature,
        })
    }
}

#[cfg(test)]
impl From<PluginGroupPresence> for GroupPresence {
    fn from(presence: PluginGroupPresence) -> Self {
        Self {
            group_id: presence.group_id.to_be_bytes().to_vec(),
            device_id: presence.device_id,
            display_name: presence.display_name,
            capabilities: presence.capabilities,
            app_version: presence.app_version,
            observed_at: presence.observed_at,
            expires_at: presence.expires_at,
            invite_id: presence.invite_id,
            signing_public_key: presence.signing_public_key.to_vec(),
            encryption_public_key: presence.encryption_public_key.to_vec(),
            signature: presence.signature,
        }
    }
}

#[cfg(test)]
impl TryFrom<GroupPresence> for PluginGroupPresence {
    type Error = anyhow::Error;

    fn try_from(presence: GroupPresence) -> Result<Self> {
        Ok(Self {
            group_id: u128::from_be_bytes(fixed_bytes(presence.group_id, "group ID")?),
            device_id: presence.device_id,
            display_name: presence.display_name,
            capabilities: presence.capabilities,
            app_version: presence.app_version,
            observed_at: presence.observed_at,
            expires_at: presence.expires_at,
            invite_id: presence.invite_id,
            signing_public_key: fixed_bytes(presence.signing_public_key, "signing public key")?,
            encryption_public_key: fixed_bytes(
                presence.encryption_public_key,
                "encryption public key",
            )?,
            signature: presence.signature,
        })
    }
}

#[cfg(test)]
fn fixed_bytes<const N: usize>(bytes: Vec<u8>, label: &str) -> Result<[u8; N]> {
    bytes
        .try_into()
        .map_err(|_| anyhow!("invalid {label} length; expected {N} bytes"))
}

#[cfg(test)]
struct DiscoveryPublisher {
    discovery_id: String,
    last_announcement: Option<Instant>,
    seen_discovery_ids: HashSet<String>,
    response_pending: bool,
}

#[cfg(test)]
impl DiscoveryPublisher {
    fn new() -> Self {
        Self {
            discovery_id: uuid::Uuid::new_v4().to_string(),
            last_announcement: None,
            seen_discovery_ids: HashSet::new(),
            response_pending: false,
        }
    }

    fn tick(&mut self, sdk: &mut Sdk) {
        let observed = std::mem::take(&mut *OBSERVED_DISCOVERY_IDS.lock().unwrap());
        for discovery_id in observed {
            if discovery_id != self.discovery_id && self.seen_discovery_ids.insert(discovery_id) {
                self.response_pending = true;
            }
        }
        let periodic_due = self
            .last_announcement
            .is_none_or(|last| last.elapsed() >= Duration::from_secs(360));
        let response_due = self.response_pending
            && self
                .last_announcement
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(30));
        if periodic_due || response_due {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            if let Ok(response) = sdk.request(serde_json::json!({
                "requestId": format!("discovery-{}", now),
                "sessionId": sdk.session_id,
                "type": "createDiscoveryAnnouncement",
                "discoveryId": self.discovery_id,
                "capabilities": ["network", "presence"],
                "expiresAt": now + 600
            })) {
                if let Some(device) = response
                    .get("result")
                    .and_then(|result| result.get("device"))
                {
                    match serde_json::from_value::<PluginNearbyDevice>(device.clone()) {
                        Ok(device) => {
                            self.publish(sdk, discovery_packet::Body::Announcement(device.into()))
                        }
                        Err(error) => {
                            log::warn!("invalid discovery announcement from core: {error}")
                        }
                    }
                    self.last_announcement = Some(Instant::now());
                    self.response_pending = false;
                }
            }
            if periodic_due {
                if let Ok(groups) = sdk.request(serde_json::json!({
                    "requestId": format!("presence-groups-{}", now),
                    "sessionId": sdk.session_id,
                    "type": "listGroups"
                })) {
                    for group in groups["result"]["groups"].as_array().into_iter().flatten() {
                        let Some(id) = group["id"].as_str() else {
                            continue;
                        };
                        if let Ok(response) = sdk.request(serde_json::json!({
                            "requestId": format!("presence-{}-{}", id, now),
                            "sessionId": sdk.session_id,
                            "type": "createGroupPresence",
                            "id": id,
                            "appVersion": env!("CARGO_PKG_VERSION"),
                            "capabilities": ["network"],
                            "ttlSecs": 75
                        })) {
                            for presence in response["result"]["presence"]
                                .as_array()
                                .into_iter()
                                .flatten()
                            {
                                match serde_json::from_value::<PluginGroupPresence>(
                                    presence.clone(),
                                ) {
                                    Ok(presence) => self.publish(
                                        sdk,
                                        discovery_packet::Body::Presence(presence.into()),
                                    ),
                                    Err(error) => {
                                        log::warn!("invalid Group presence from core: {error}")
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn publish(&self, sdk: &mut Sdk, body: discovery_packet::Body) {
        let packet = DiscoveryPacket {
            version: 1,
            packet_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
            body: Some(body),
        };
        let bytes = packet.encode_to_vec();
        let _ = sdk.request(serde_json::json!({
            "requestId": format!("publish-discovery-{}", uuid::Uuid::new_v4()),
            "sessionId": sdk.session_id,
            "type": "publishDiscoveryPacket",
            "packetBase64": BASE64.encode(bytes),
        }));
    }
}

unsafe impl Send for Sdk {}

impl Drop for Sdk {
    fn drop(&mut self) {
        unsafe { felrax_sdk::felrax_client_close(self.handle) }
    }
}

impl Sdk {
    pub fn connect() -> Result<Self> {
        let connection = unsafe { felrax_sdk::felrax_client_connect() };
        if connection.is_null() {
            return Err(anyhow!("failed to connect to felrax host at"));
        }

        let mut sdk = Self {
            handle: connection,
            session_id: 0,
        };
        let plugin_id = std::env::var("FELRAX_PLUGIN_ID").unwrap_or_else(|_| "network".to_owned());
        let token = std::env::var("FELRAX_PLUGIN_TOKEN").context("missing plugin launch token")?;
        let welcome = sdk.request(serde_json::json!({
            "requestId": "connect",
            "type": "connect",
            "pluginId": plugin_id,
            "apiVersion": 1,
            "token": token,
            "capabilities": ["network.transport", "discovery.nearby", "groups.presence", "groups.read"]
        }))?;
        sdk.session_id = welcome["sessionId"]
            .as_u64()
            .ok_or_else(|| anyhow!("host returned no plugin session"))?;
        sdk.request(serde_json::json!({
            "requestId": "subscribe",
            "sessionId": sdk.session_id,
            "type": "subscribe",
            "network": true,
            "presence": true,
            "discovery": true,
            "includeSnapshot": false
        }))?;
        Ok(sdk)
    }

    pub fn send(&mut self, env: &Envelope) -> Result<Envelope> {
        log::debug!("PLUGIN→APP {}", envelope_summary(env));
        let mut buf = Vec::with_capacity(env.encoded_len());
        env.encode(&mut buf).context("failed to encode envelope")?;

        let session_id = self.session_id;
        let response = self.request(serde_json::json!({
            "requestId": format!("inbound-{}", short_message_id(&env.transport_uid)),
            "sessionId": session_id,
            "type": "sendNetworkEnvelope",
            "dataBase64": BASE64.encode(buf)
        }))?;
        let ack = response["result"]["dataBase64"]
            .as_str()
            .ok_or_else(|| anyhow!("host returned no network acknowledgement"))?;
        let bytes = BASE64
            .decode(ack)
            .context("invalid acknowledgement encoding")?;
        Envelope::decode(bytes.as_slice()).context("failed to decode response envelope")
    }

    fn poll(&mut self) -> Result<Option<SdkEvent>> {
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;

        let poll_res = unsafe {
            felrax_sdk::felrax_plugin_poll_event(self.handle, &mut out_ptr, &mut out_len)
        };

        match poll_res {
            FELRAX_OK => {
                let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
                unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };
                let event: serde_json::Value =
                    serde_json::from_slice(&bytes).context("invalid plugin event")?;
                if event["type"].as_str() != Some("networkEnvelope") {
                    return Ok(Some(SdkEvent::Other));
                }
                let encoded = event["dataBase64"]
                    .as_str()
                    .ok_or_else(|| anyhow!("network event contains no envelope"))?;
                let bytes = BASE64
                    .decode(encoded)
                    .context("invalid network event encoding")?;
                Ok(Some(SdkEvent::Network(
                    Envelope::decode(bytes.as_slice())
                        .context("failed to decode event envelope")?,
                )))
            }
            FELRAX_NO_MSG => Ok(None),
            other => Err(anyhow!("sdk poll failed with code {}", other)),
        }
    }

    fn request(&mut self, request: serde_json::Value) -> Result<serde_json::Value> {
        let bytes = serde_json::to_vec(&request)?;
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len = 0usize;
        let result = unsafe {
            felrax_sdk::felrax_plugin_request(
                self.handle,
                bytes.as_ptr(),
                bytes.len(),
                &mut out_ptr,
                &mut out_len,
            )
        };
        if result != FELRAX_OK {
            return Err(anyhow!("plugin request failed with code {result}"));
        }
        let response = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };
        let response: serde_json::Value = serde_json::from_slice(&response)?;
        if response["ok"].as_bool() != Some(true) {
            return Err(anyhow!("plugin request rejected: {}", response));
        }
        Ok(response)
    }
}

fn start_sdk_thread(
    cmd_rx: crossbeam_channel::Receiver<Envelope>,
    priority_rx: crossbeam_channel::Receiver<Envelope>,
    network: NetworkRuntime,
) {
    use std::collections::VecDeque;

    thread::Builder::new()
        .name("sdk-thread".into())
        .spawn(move || {
            log::debug!("sdk thread started");
            let mut sdk: Option<Sdk> = None;
            let mut pending: VecDeque<Envelope> = VecDeque::new();
            let mut priority_pending: VecDeque<Envelope> = VecDeque::new();

            let mut backoff = Duration::from_millis(200);
            let backoff_max = Duration::from_secs(5);
            let mut reconnect_attempts = 0u32;

            loop {
                while let Ok(cmd) = priority_rx.try_recv() {
                    priority_pending.push_back(cmd);
                }
                while let Ok(cmd) = cmd_rx.try_recv() {
                    pending.push_back(cmd);
                }

                if sdk.is_none() {
                    match Sdk::connect() {
                        Ok(s) => {
                            log::info!("sdk connected");
                            sdk = Some(s);
                            network.host_available();
                            backoff = Duration::from_millis(200);
                            reconnect_attempts = 0;
                        }
                        Err(e) => {
                            reconnect_attempts += 1;
                            if reconnect_attempts == 1 || reconnect_attempts % 10 == 0 {
                                log::error!(
                                    "sdk connection failed (attempt {}): {:#}",
                                    reconnect_attempts,
                                    e
                                );
                            }
                            thread::sleep(backoff);
                            backoff = (backoff * 2).min(backoff_max);
                            continue;
                        }
                    }
                }

                let mut did_work = false;

                if let Some(s) = sdk.as_mut() {
                    while let Some(cmd) = priority_pending.pop_front() {
                        match s.send(&cmd) {
                            Ok(_) => {
                                did_work = true;
                            }
                            Err(e) => {
                                log::error!("sdk send failed: {:#}", e);
                                priority_pending.push_front(cmd);
                                sdk = None;
                                break;
                            }
                        }
                    }
                }

                if let Some(s) = sdk.as_mut() {
                    for _ in 0..32 {
                        let Some(cmd) = pending.pop_front() else {
                            break;
                        };
                        match s.send(&cmd) {
                            Ok(_) => did_work = true,
                            Err(e) => {
                                log::error!("sdk send failed: {:#}", e);
                                pending.push_front(cmd);
                                sdk = None;
                                break;
                            }
                        }
                    }
                }

                if let Some(s) = sdk.as_mut() {
                    match s.poll() {
                        Ok(Some(SdkEvent::Network(evt))) => {
                            log::debug!("APP→PLUGIN {}", envelope_summary(&evt));
                            network.send(evt);
                            did_work = true;
                        }
                        Ok(Some(SdkEvent::Other)) => did_work = true,
                        Ok(None) => {}
                        Err(e) => {
                            log::error!("sdk poll failed: {:#}", e);
                            sdk = None;
                        }
                    }
                }

                if !did_work {
                    thread::sleep(Duration::from_millis(10));
                }
            }
        })
        .expect("failed to spawn sdk-thread");
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,felrax_desktop_network_plugin=debug"),
    )
    .init();

    log::info!("desktop_network_plugin starting");

    if std::env::var_os("FELRAX_PLUGIN_TOKEN").is_none() {
        return Err(anyhow!(
            "FELRAX_PLUGIN_TOKEN is missing; start this plugin through the Felrax plugin manager so the host can supply its launch credentials"
        ));
    }

    let (to_sdk_tx, to_sdk_rx) = bounded::<Envelope>(2_000);
    let (priority_to_sdk_tx, priority_to_sdk_rx) = bounded::<Envelope>(256);
    let sdk_ingress = SdkIngress {
        normal: to_sdk_tx,
        priority: priority_to_sdk_tx,
    };

    //let server_addr = "192.168.3.11:50051";
    let server_addr = "212.227.39.208:50051";
    let network = NetworkRuntime::start(
        server_addr,
        felrax_network_engine::grpc::default_replay_cache_store(),
        Arc::new(DesktopSink(sdk_ingress)),
    )
    .await
    .context("failed to start shared network runtime")?;
    start_sdk_thread(to_sdk_rx, priority_to_sdk_rx, network.clone());

    log::info!("plugin running");
    if let Err(error) = tokio::signal::ctrl_c().await {
        log::warn!("failed to listen for shutdown signal: {error}");
    }
    log::info!("shutdown requested");
    network.stop();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_protobuf_preserves_typed_announcement() {
        let expected = PluginNearbyDevice {
            discovery_id: "discovery-1".to_owned(),
            device_id: "device-1".to_owned(),
            display_name: "Alpha".to_owned(),
            signing_public_key: [1; 32],
            encryption_public_key: [2; 32],
            capabilities: vec!["network".to_owned()],
            expires_at: 42,
            signature: vec![3; 64],
        };
        let packet = DiscoveryPacket {
            version: 1,
            packet_id: vec![4; 16],
            body: Some(discovery_packet::Body::Announcement(
                expected.clone().into(),
            )),
        };

        let decoded = DiscoveryPacket::decode(packet.encode_to_vec().as_slice()).unwrap();
        let Some(discovery_packet::Body::Announcement(decoded)) = decoded.body else {
            panic!("announcement body missing");
        };
        let decoded = PluginNearbyDevice::try_from(decoded).unwrap();

        assert_eq!(decoded.discovery_id, expected.discovery_id);
        assert_eq!(decoded.signing_public_key, expected.signing_public_key);
        assert_eq!(decoded.signature, expected.signature);
    }
}
