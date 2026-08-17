mod grpc;

pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

pub mod felrax_discovery {
    include!(concat!(env!("OUT_DIR"), "/felrax_discovery.rs"));
}

#[allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]
pub mod felrax_sdk {
    include!(concat!(env!("OUT_DIR"), "/felrax_sdk.rs"));
}

use crate::felrax_discovery::{
    DeviceAnnouncement, DiscoveryGroupMember, DiscoveryPacket, GroupPresence, NearbyInvite,
    discovery_packet,
};
use crate::felrax_message::{Envelope, ReplayStatus, Version, envelope};
use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use crossbeam_channel::bounded;
use felrax_sdk::{
    FelraxResult_FELRAX_NO_MSG as FELRAX_NO_MSG, FelraxResult_FELRAX_OK as FELRAX_OK,
};
use prost::Message;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::ptr;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread;
use std::time::Duration;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

fn process_envelope(env: Envelope, to_sdk: &crossbeam_channel::Sender<Envelope>) {
    match env.body.as_ref() {
        Some(envelope::Body::Mls(_) | envelope::Body::ReplayStatus(_)) => {
            if to_sdk.send(env).is_err() {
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

fn replay_status(active: bool, scanned: usize) -> Envelope {
    Envelope {
        version: Version::Version1 as i32,
        transport_uid: uuid::Uuid::new_v4().as_bytes().to_vec(),
        group_id: vec![0; 16],
        body: Some(envelope::Body::ReplayStatus(ReplayStatus {
            active,
            scanned: scanned as u64,
        })),
    }
}

pub struct Sdk {
    handle: *mut std::ffi::c_void,
    session_id: u64,
}

enum SdkEvent {
    Network(Envelope),
    NearbyInvite(PluginNearbyInvite),
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginNearbyDevice {
    discovery_id: String,
    device_id: String,
    display_name: String,
    signing_public_key: [u8; 32],
    encryption_public_key: [u8; 32],
    capabilities: Vec<String>,
    mls_key_package: Vec<u8>,
    expires_at: u64,
    signature: Vec<u8>,
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginNearbyInvite {
    request_id: String,
    discovery_id: String,
    #[serde(with = "group_id_serde")]
    group_id: u128,
    commit: Vec<u8>,
    welcome: Vec<u8>,
    group_name: String,
    owner_device_id: String,
    members: std::collections::BTreeMap<String, PluginGroupMember>,
    sender_device_id: String,
    sender_signing_public_key: [u8; 32],
    signature: Vec<u8>,
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginGroupMember {
    device_id: String,
    display_name: String,
    signing_public_key: [u8; 32],
    encryption_public_key: [u8; 32],
    role: String,
    joined_at: u64,
    #[serde(default)]
    revoked_at: Option<u64>,
    #[serde(default)]
    last_seen: Option<u64>,
    status: String,
}

impl From<PluginNearbyDevice> for DeviceAnnouncement {
    fn from(device: PluginNearbyDevice) -> Self {
        Self {
            discovery_id: device.discovery_id,
            device_id: device.device_id,
            display_name: device.display_name,
            signing_public_key: device.signing_public_key.to_vec(),
            encryption_public_key: device.encryption_public_key.to_vec(),
            capabilities: device.capabilities,
            mls_key_package: device.mls_key_package,
            expires_at: device.expires_at,
            signature: device.signature,
        }
    }
}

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
            mls_key_package: device.mls_key_package,
            expires_at: device.expires_at,
            signature: device.signature,
        })
    }
}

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

fn invite_to_proto(invite: PluginNearbyInvite) -> NearbyInvite {
    NearbyInvite {
        discovery_id: invite.discovery_id,
        group_id: invite.group_id.to_be_bytes().to_vec(),
        commit: invite.commit,
        welcome: invite.welcome,
        group_name: invite.group_name,
        owner_device_id: invite.owner_device_id,
        members: invite
            .members
            .into_values()
            .map(|member| DiscoveryGroupMember {
                device_id: member.device_id,
                display_name: member.display_name,
                signing_public_key: member.signing_public_key.to_vec(),
                encryption_public_key: member.encryption_public_key.to_vec(),
                role: match member.role.as_str() {
                    "owner" => 1,
                    "admin" => 2,
                    "observer" => 4,
                    _ => 3,
                },
                joined_at: member.joined_at,
            })
            .collect(),
        sender_device_id: invite.sender_device_id,
        sender_signing_public_key: invite.sender_signing_public_key.to_vec(),
        signature: invite.signature,
    }
}

fn invite_from_proto(invite: NearbyInvite) -> Result<PluginNearbyInvite> {
    let members = invite
        .members
        .into_iter()
        .map(|member| {
            let device_id = member.device_id.clone();
            Ok((
                device_id,
                PluginGroupMember {
                    device_id: member.device_id,
                    display_name: member.display_name,
                    signing_public_key: fixed_bytes(
                        member.signing_public_key,
                        "signing public key",
                    )?,
                    encryption_public_key: fixed_bytes(
                        member.encryption_public_key,
                        "encryption public key",
                    )?,
                    role: match member.role {
                        1 => "owner",
                        2 => "admin",
                        4 => "observer",
                        _ => "member",
                    }
                    .to_owned(),
                    joined_at: member.joined_at,
                    revoked_at: None,
                    last_seen: None,
                    status: "active".to_owned(),
                },
            ))
        })
        .collect::<Result<std::collections::BTreeMap<_, _>>>()?;
    Ok(PluginNearbyInvite {
        request_id: format!("lan-invite-{}", uuid::Uuid::new_v4()),
        discovery_id: invite.discovery_id,
        group_id: u128::from_be_bytes(fixed_bytes(invite.group_id, "group ID")?),
        commit: invite.commit,
        welcome: invite.welcome,
        group_name: invite.group_name,
        owner_device_id: invite.owner_device_id,
        members,
        sender_device_id: invite.sender_device_id,
        sender_signing_public_key: fixed_bytes(
            invite.sender_signing_public_key,
            "invite sender signing public key",
        )?,
        signature: invite.signature,
    })
}

fn fixed_bytes<const N: usize>(bytes: Vec<u8>, label: &str) -> Result<[u8; N]> {
    bytes
        .try_into()
        .map_err(|_| anyhow!("invalid {label} length; expected {N} bytes"))
}

struct LanDiscovery {
    socket: UdpSocket,
    discovery_id: String,
    last_announcement: Option<Instant>,
}

impl LanDiscovery {
    const PORT: u16 = 43_991;
    const MULTICAST: Ipv4Addr = Ipv4Addr::new(239, 255, 42, 99);

    fn new() -> Result<Self> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        socket.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, Self::PORT).into())?;
        socket.join_multicast_v4(&Self::MULTICAST, &Ipv4Addr::UNSPECIFIED)?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket: socket.into(),
            discovery_id: uuid::Uuid::new_v4().to_string(),
            last_announcement: None,
        })
    }

    fn tick(&mut self, sdk: &mut Sdk) {
        if self
            .last_announcement
            .is_none_or(|last| last.elapsed() >= Duration::from_secs(60))
        {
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
                "expiresAt": now + 75
            })) && let Some(device) = response
                .get("result")
                .and_then(|result| result.get("device"))
            {
                match serde_json::from_value::<PluginNearbyDevice>(device.clone()) {
                    Ok(device) => {
                        self.broadcast(discovery_packet::Body::Announcement(device.into()))
                    }
                    Err(error) => log::warn!("invalid discovery announcement from core: {error}"),
                }
                self.last_announcement = Some(Instant::now());
            }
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
                            match serde_json::from_value::<PluginGroupPresence>(presence.clone()) {
                                Ok(presence) => self
                                    .broadcast(discovery_packet::Body::Presence(presence.into())),
                                Err(error) => {
                                    log::warn!("invalid Group presence from core: {error}")
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut buffer = [0u8; 65_507];
        loop {
            match self.socket.recv_from(&mut buffer) {
                Ok((length, _)) => match DiscoveryPacket::decode(&buffer[..length]) {
                    Ok(packet) if packet.version == 1 => self.handle_packet(sdk, packet),
                    Ok(packet) => {
                        log::debug!("ignoring discovery packet version {}", packet.version)
                    }
                    Err(error) => log::debug!("invalid discovery protobuf packet: {error}"),
                },
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => {
                    log::warn!("LAN discovery receive failed: {error}");
                    break;
                }
            }
        }
    }

    fn handle_packet(&self, sdk: &mut Sdk, packet: DiscoveryPacket) {
        match packet.body {
            Some(discovery_packet::Body::Announcement(device))
                if device.discovery_id != self.discovery_id =>
            {
                match PluginNearbyDevice::try_from(device).and_then(|device| {
                    serde_json::to_value(device).context("failed to encode nearby device")
                }) {
                    Ok(device) => {
                        let _ = sdk.request(serde_json::json!({
                            "requestId": format!("nearby-{}", uuid::Uuid::new_v4()),
                            "sessionId": sdk.session_id,
                            "type": "announceNearbyDevice",
                            "device": device
                        }));
                    }
                    Err(error) => log::debug!("invalid nearby device packet: {error}"),
                }
            }
            Some(discovery_packet::Body::Invite(invite))
                if invite.discovery_id == self.discovery_id =>
            {
                match invite_from_proto(invite).and_then(|request| {
                    serde_json::to_value(request).context("failed to encode MLS invite")
                }) {
                    Ok(request) => {
                        let _ = sdk.request(serde_json::json!({
                            "requestId": format!("accept-invite-{}", uuid::Uuid::new_v4()),
                            "sessionId": sdk.session_id,
                            "type": "stageNearbyInvite",
                            "request": request
                        }));
                    }
                    Err(error) => log::debug!("invalid MLS nearby invite: {error}"),
                }
            }
            Some(discovery_packet::Body::Presence(presence)) => {
                match PluginGroupPresence::try_from(presence).and_then(|presence| {
                    serde_json::to_value(presence).context("failed to encode Group presence")
                }) {
                    Ok(presence) => {
                        let _ = sdk.request(serde_json::json!({
                            "requestId": format!("observe-presence-{}", uuid::Uuid::new_v4()),
                            "sessionId": sdk.session_id,
                            "type": "observeGroupPresence",
                            "presence": presence
                        }));
                    }
                    Err(error) => log::debug!("invalid Group presence packet: {error}"),
                }
            }
            _ => {}
        }
    }

    fn broadcast(&self, body: discovery_packet::Body) {
        let packet = DiscoveryPacket {
            version: 1,
            packet_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
            body: Some(body),
        };
        let bytes = packet.encode_to_vec();
        let _ = self
            .socket
            .send_to(&bytes, SocketAddrV4::new(Self::MULTICAST, Self::PORT));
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
                if event["type"].as_str() == Some("nearbyInviteRequested") {
                    let invite = serde_json::from_value(event["request"].clone())
                        .context("invalid MLS nearby invite event")?;
                    return Ok(Some(SdkEvent::NearbyInvite(invite)));
                }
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
    to_grpc_tx: mpsc::UnboundedSender<Envelope>,
    connected_tx: mpsc::UnboundedSender<()>,
) {
    use std::collections::VecDeque;

    thread::Builder::new()
        .name("sdk-thread".into())
        .spawn(move || {
            log::info!("sdk thread started");
            let mut sdk: Option<Sdk> = None;
            let mut pending: VecDeque<Envelope> = VecDeque::new();

            let mut backoff = Duration::from_millis(200);
            let backoff_max = Duration::from_secs(5);
            let mut reconnect_attempts = 0u32;
            let mut lan = LanDiscovery::new()
                .map_err(|error| {
                    log::warn!("LAN discovery unavailable: {error}");
                    error
                })
                .ok();

            loop {
                while let Ok(cmd) = cmd_rx.try_recv() {
                    pending.push_back(cmd);
                }

                if sdk.is_none() {
                    match Sdk::connect() {
                        Ok(s) => {
                            log::info!("sdk connected");
                            sdk = Some(s);
                            let _ = connected_tx.send(());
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
                    while let Some(cmd) = pending.pop_front() {
                        match s.send(&cmd) {
                            Ok(_) => {
                                did_work = true;
                            }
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
                    if let Some(lan) = lan.as_mut() {
                        lan.tick(s);
                    }
                    match s.poll() {
                        Ok(Some(SdkEvent::Network(evt))) => {
                            if to_grpc_tx.send(evt).is_err() {
                                log::error!("grpc receiver dropped");
                            }
                            did_work = true;
                        }
                        Ok(Some(SdkEvent::NearbyInvite(invite))) => {
                            if let Some(lan) = lan.as_ref() {
                                lan.broadcast(discovery_packet::Body::Invite(invite_to_proto(
                                    invite,
                                )));
                            }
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
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    log::info!("desktop_network_plugin starting");

    if std::env::var_os("FELRAX_PLUGIN_TOKEN").is_none() {
        return Err(anyhow!(
            "FELRAX_PLUGIN_TOKEN is missing; start this plugin through the Felrax plugin manager so the host can supply its launch credentials"
        ));
    }

    let (to_sdk_tx, to_sdk_rx) = bounded::<Envelope>(2_000);
    let (from_sdk_tx, mut from_sdk_rx) = mpsc::unbounded_channel::<Envelope>();
    let (sdk_connected_tx, mut sdk_connected_rx) = mpsc::unbounded_channel::<()>();
    let (grpc_connected_tx, mut grpc_connected_rx) = mpsc::unbounded_channel::<u64>();
    let history_syncing = Arc::new(AtomicBool::new(false));
    let pending_live = Arc::new(Mutex::new(std::collections::VecDeque::<Envelope>::new()));

    start_sdk_thread(to_sdk_rx, from_sdk_tx, sdk_connected_tx);

    //let server_addr = "192.168.3.11:50051";
    let server_addr = "212.227.39.208:50051";

    let grpc = grpc::GrpcClient::start(
        server_addr,
        {
            let to_sdk_tx = to_sdk_tx.clone();
            let history_syncing = history_syncing.clone();
            let pending_live = pending_live.clone();
            move |env| {
                if history_syncing.load(Ordering::SeqCst) {
                    pending_live.lock().unwrap().push_back(env);
                } else {
                    process_envelope(env, &to_sdk_tx);
                }
            }
        },
        {
            let history_syncing = history_syncing.clone();
            move |generation| {
                history_syncing.store(true, Ordering::SeqCst);
                let _ = grpc_connected_tx.send(generation);
            }
        },
    )
    .await
    .context("failed to start grpc client")?;

    log::info!("plugin running");

    let mut sdk_generation = 0_u64;
    let mut grpc_generation = 0_u64;
    let mut fetched_pair = None;
    let replay_epoch = Arc::new(AtomicU64::new(0));
    let mut replay_cache = grpc::load_replay_cache();
    let mut cache_replayed_sdk_generation = 0_u64;

    loop {
        let mut connection_changed = false;
        tokio::select! {
            signal = tokio::signal::ctrl_c() => {
                match signal {
                    Ok(()) => log::info!("shutdown requested"),
                    Err(error) => log::warn!("failed to listen for shutdown signal: {error}"),
                }
                break;
            }
            connected = sdk_connected_rx.recv() => {
                let Some(()) = connected else {
                    log::warn!("sdk connection notification channel closed");
                    break;
                };
                sdk_generation = sdk_generation.saturating_add(1);
                connection_changed = true;
            }
            connected = grpc_connected_rx.recv() => {
                let Some(generation) = connected else {
                    log::warn!("grpc connection notification channel closed");
                    break;
                };
                grpc_generation = generation;
                connection_changed = true;
            }
            event = from_sdk_rx.recv() => {
                let Some(evt) = event else {
                    log::warn!("sdk event channel closed");
                    break;
                };
                log::debug!(
                    "Host outbound message={} body={}",
                    short_message_id(&evt.transport_uid),
                    match evt.body.as_ref() {
                        Some(envelope::Body::Mls(_)) => "mls",
                        Some(envelope::Body::ReplayStatus(_)) => "replay-status",
                        Some(envelope::Body::Ack(_)) => "ack",
                        None => "none",
                    }
                );
                grpc.send(evt).await;
            }
        }

        let connection_pair = (sdk_generation, grpc_generation);
        if connection_changed
            && sdk_generation > 0
            && grpc_generation > 0
            && fetched_pair != Some(connection_pair)
        {
            let replay_id = replay_epoch.fetch_add(1, Ordering::SeqCst) + 1;
            process_envelope(replay_status(true, 0), &to_sdk_tx);
            if cache_replayed_sdk_generation != sdk_generation {
                if let Some(cache) = replay_cache.as_ref() {
                    replay_history(
                        grpc::ordered_replay(cache.snapshot.clone()),
                        replay_id,
                        replay_epoch.clone(),
                        to_sdk_tx.clone(),
                    )
                    .await;
                }
                cache_replayed_sdk_generation = sdk_generation;
            }
            log::info!(
                "connections ready; syncing paged history (sdk={}, grpc={})",
                sdk_generation,
                grpc_generation
            );
            match grpc::sync_history(server_addr, replay_cache.clone()).await {
                Ok(sync) => {
                    fetched_pair = Some(connection_pair);
                    grpc::save_replay_cache(&sync.cache);
                    replay_cache = Some(sync.cache);
                    log::info!("history sync scanned {} messages", sync.scanned);
                    replay_history(
                        sync.replay,
                        replay_id,
                        replay_epoch.clone(),
                        to_sdk_tx.clone(),
                    )
                    .await;
                    finish_history_sync(&history_syncing, &pending_live, &to_sdk_tx);
                    process_envelope(replay_status(false, sync.scanned), &to_sdk_tx);
                }
                Err(e) => {
                    log::warn!("history refetch failed: {:#}", e);
                    finish_history_sync(&history_syncing, &pending_live, &to_sdk_tx);
                    process_envelope(replay_status(false, 0), &to_sdk_tx);
                }
            }
        }
    }
    Ok(())
}

fn finish_history_sync(
    history_syncing: &AtomicBool,
    pending_live: &Mutex<std::collections::VecDeque<Envelope>>,
    to_sdk_tx: &crossbeam_channel::Sender<Envelope>,
) {
    history_syncing.store(false, Ordering::SeqCst);
    let mut pending = pending_live.lock().unwrap();
    while let Some(envelope) = pending.pop_front() {
        process_envelope(envelope, to_sdk_tx);
    }
}

async fn replay_history(
    messages: Vec<Envelope>,
    replay_id: u64,
    replay_epoch: Arc<AtomicU64>,
    to_sdk_tx: crossbeam_channel::Sender<Envelope>,
) {
    for page in messages.chunks(100) {
        if replay_epoch.load(Ordering::SeqCst) != replay_id {
            log::info!("superseded history replay stopped");
            return;
        }
        for envelope in page {
            process_envelope(envelope.clone(), &to_sdk_tx);
        }
        tokio::task::yield_now().await;
    }
    log::info!("history replay completed");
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
            mls_key_package: vec![9, 8, 7],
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
