#[allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]
pub mod felrax_sdk {
    include!(concat!(env!("OUT_DIR"), "/felrax_sdk.rs"));
}

use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use crossbeam_channel::bounded;
use felrax_network_engine::proto::message::{Envelope, envelope};
use felrax_network_plugin::{DeliverySource, NetworkRuntime, RuntimeSink};
use felrax_sdk::{
    FelraxResult_FELRAX_NO_MSG as FELRAX_NO_MSG, FelraxResult_FELRAX_OK as FELRAX_OK,
};
use prost::Message;
use std::ptr;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Clone)]
struct SdkIngress {
    normal: crossbeam_channel::Sender<InboundDelivery>,
    priority: crossbeam_channel::Sender<InboundDelivery>,
}

#[derive(Clone)]
struct InboundDelivery {
    envelope: Envelope,
    source: DeliverySource,
}

fn process_envelope(envelope: Envelope, source: DeliverySource, to_sdk: &SdkIngress) -> bool {
    match envelope.body.as_ref() {
        Some(
            envelope::Body::Mls(_)
            | envelope::Body::StaticGroup(_)
            | envelope::Body::Transport(_)
            | envelope::Body::ReplayStatus(_)
            | envelope::Body::Discovery(_),
        ) => {
            let sender = if matches!(envelope.body.as_ref(), Some(envelope::Body::Discovery(_))) {
                &to_sdk.priority
            } else {
                &to_sdk.normal
            };
            if sender.send(InboundDelivery { envelope, source }).is_err() {
                log::error!("sdk receiver dropped");
                return false;
            }
            true
        }
        _ => {
            log::warn!(
                "dropping unsupported inbound message={}; network traffic must be encrypted",
                short_message_id(&envelope.transport_uid)
            );
            false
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
        Some(envelope::Body::StaticGroup(value)) => ("static-group", value.encoded_len()),
        Some(envelope::Body::Transport(value)) => ("transport-only", value.encoded_len()),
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
    fn deliver(&self, envelope: Envelope, source: DeliverySource) -> bool {
        log::debug!(
            "GRPC→PLUGIN source={} {}",
            source.wire_name(),
            envelope_summary(&envelope)
        );
        process_envelope(envelope, source, &self.0)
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

    pub fn send(&mut self, env: &Envelope, source: DeliverySource) -> Result<Envelope> {
        log::debug!(
            "PLUGIN→APP source={} {}",
            source.wire_name(),
            envelope_summary(env)
        );
        let mut buf = Vec::with_capacity(env.encoded_len());
        env.encode(&mut buf).context("failed to encode envelope")?;

        let session_id = self.session_id;
        let response = self.request(serde_json::json!({
            "requestId": format!("inbound-{}", short_message_id(&env.transport_uid)),
            "sessionId": session_id,
            "type": "sendNetworkEnvelope",
            "dataBase64": BASE64.encode(buf),
            "source": source.wire_name()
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
    cmd_rx: crossbeam_channel::Receiver<InboundDelivery>,
    priority_rx: crossbeam_channel::Receiver<InboundDelivery>,
    network: NetworkRuntime,
) -> anyhow::Result<()> {
    use std::collections::VecDeque;

    thread::Builder::new()
        .name("sdk-thread".into())
        .spawn(move || {
            log::debug!("sdk thread started");
            let mut sdk: Option<Sdk> = None;
            let mut pending: VecDeque<InboundDelivery> = VecDeque::new();
            let mut priority_pending: VecDeque<InboundDelivery> = VecDeque::new();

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
                        match s.send(&cmd.envelope, cmd.source) {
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
                        match s.send(&cmd.envelope, cmd.source) {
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
        .map(|_| ())
        .map_err(|error| anyhow!("failed to spawn sdk-thread: {error}"))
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

    let (to_sdk_tx, to_sdk_rx) = bounded::<InboundDelivery>(2_000);
    let (priority_to_sdk_tx, priority_to_sdk_rx) = bounded::<InboundDelivery>(256);
    let sdk_ingress = SdkIngress {
        normal: to_sdk_tx,
        priority: priority_to_sdk_tx,
    };

    let endpoint = std::env::var("FELRAX_SERVER_ENDPOINT")
        .unwrap_or_else(|_| "http://127.0.0.1:50051".to_owned());
    let access_token = std::env::var("FELRAX_SERVER_ACCESS_TOKEN").unwrap_or_default();
    let config = felrax_network_engine::transport::TransportConfig::new(endpoint)
        .with_access_token(access_token);
    let network = NetworkRuntime::start_with_config(
        config,
        felrax_network_engine::transport::default_replay_cache_store(),
        Arc::new(DesktopSink(sdk_ingress)),
    )
    .await
    .context("failed to start shared network runtime")?;
    start_sdk_thread(to_sdk_rx, priority_to_sdk_rx, network.clone())?;

    log::info!("plugin running");
    if let Err(error) = tokio::signal::ctrl_c().await {
        log::warn!("failed to listen for shutdown signal: {error}");
    }
    log::info!("shutdown requested");
    network.stop();
    Ok(())
}
