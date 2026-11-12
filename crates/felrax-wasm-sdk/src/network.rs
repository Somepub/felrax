//! Network event handling for the WebAssembly SDK.

use crate::hosted;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use felrax_core::{
    network::monitor::NetworkIngressSource,
    platform::try_get_platform_context,
    plugin::{
        PLUGIN_API_VERSION, PluginCommand, PluginEvent, PluginEventEnvelope, PluginRequestEnvelope,
        PluginResponseEnvelope,
    },
};
use felrax_network_engine::proto::message::{Envelope, ReplayCache, envelope};
use felrax_network_plugin::{DeliverySource, HistorySyncStats, NetworkRuntime, RuntimeSink};
use prost::Message as _;
use std::sync::Arc;
use wasm_bindgen::prelude::*;

const PLUGIN_ID: &str = "felrax.web.transport";
const CAPABILITY_NETWORK_TRANSPORT: &str = "network.transport";
const POLL_INTERVAL_MS: u32 = 50;

struct WasmNetworkSink {
    session_id: u64,
}

impl RuntimeSink for WasmNetworkSink {
    fn deliver(&self, envelope: Envelope, source: DeliverySource) -> bool {
        if !matches!(
            envelope.body.as_ref(),
            Some(
                envelope::Body::StaticGroup(_)
                    | envelope::Body::Transport(_)
                    | envelope::Body::ReplayStatus(_)
                    | envelope::Body::Discovery(_)
            )
        ) {
            return false;
        }
        let Some(context) = try_get_platform_context() else {
            return false;
        };
        let ingress_source = match source {
            DeliverySource::Stream => NetworkIngressSource::Stream,
            DeliverySource::History => NetworkIngressSource::History,
            DeliverySource::RouteHistory => NetworkIngressSource::RouteHistory,
            DeliverySource::Cache => NetworkIngressSource::Cache,
            DeliverySource::Control => NetworkIngressSource::Control,
            DeliverySource::Snapshot => NetworkIngressSource::Snapshot,
            DeliverySource::Archive => NetworkIngressSource::Archive,
        };
        let data_base64 = BASE64.encode(envelope.encode_to_vec());
        let request = PluginRequestEnvelope {
            request_id: "wasm-network-ingress".to_owned(),
            session_id: Some(self.session_id),
            command: PluginCommand::SendNetworkEnvelope {
                data_base64,
                source: ingress_source,
            },
        };
        let Ok(bytes) = serde_json::to_vec(&request) else {
            log::warn!("failed to encode network ingress request");
            return false;
        };
        let response = context.plugins.handle_json(&bytes);
        if let Ok(response) = serde_json::from_slice::<PluginResponseEnvelope>(&response) {
            if !response.ok {
                log::warn!(
                    "wasm network ingress rejected: {:?}",
                    response.error.map(|error| error.message)
                );
            }
            return response.ok;
        }
        false
    }

    fn stream_connected(&self, generation: u64) {
        log::info!("network channel connected generation={generation}");
    }

    fn stream_disconnected(&self, generation: u64) {
        log::warn!("network channel disconnected generation={generation}");
    }

    fn history_sync_complete(&self, _stats: HistorySyncStats, cache: ReplayCache) {
        if let Some(context) = try_get_platform_context() {
            context
                .network
                .stage_server_checkpoint(PLUGIN_ID.to_owned(), cache.encode_to_vec());
        }
    }
}

#[wasm_bindgen]
pub struct NetworkHandle(NetworkRuntime);

#[wasm_bindgen(js_name = getServerGroupFilter)]
pub fn get_server_group_filter() -> Result<String, JsValue> {
    let context =
        try_get_platform_context().ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;
    let profile = context.profile.read();
    let mut groups = profile
        .groups
        .active_receive_groups()
        .into_iter()
        .map(|group_id| format!("{group_id:032x}"))
        .collect::<Vec<_>>();
    groups.sort();
    serde_json::to_string(&serde_json::json!({
        "groups": groups,
        "deviceKey": hex_id(&profile.identity.signing_public_key()),
    }))
    .map_err(|error| js_error("unable to encode server group filter", error))
}

#[wasm_bindgen]
impl NetworkHandle {
    #[wasm_bindgen(js_name = deliverEnvelope)]
    pub fn deliver_envelope(&self, bytes: &[u8]) {
        self.0.deliver_inbound_bytes(bytes);
    }

    #[wasm_bindgen(js_name = setConnected)]
    pub fn set_connected(&self, generation: u32) {
        self.0.notify_connected(generation as u64);
    }

    #[wasm_bindgen(js_name = setDisconnected)]
    pub fn set_disconnected(&self, generation: u32) {
        self.0.notify_disconnected(generation as u64);
    }

    pub fn stop(&self) {
        self.0.stop();
    }
}

#[wasm_bindgen(js_name = startNetwork)]
pub async fn start_network(transport: JsValue) -> Result<NetworkHandle, JsValue> {
    if hosted::is_installed() {
        return Err(JsValue::from_str(
            "Hosted Felrax uses the native host transport; startNetwork is only available in a standalone browser",
        ));
    }
    let context =
        try_get_platform_context().ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;

    context.plugins.register_trusted_web_plugin(
        PLUGIN_ID.to_owned(),
        vec![CAPABILITY_NETWORK_TRANSPORT.to_owned()],
    );

    let connect_response = context.plugins.handle_json(
        &serde_json::to_vec(&PluginRequestEnvelope {
            request_id: "wasm-network-connect".to_owned(),
            session_id: None,
            command: PluginCommand::Connect {
                plugin_id: PLUGIN_ID.to_owned(),
                api_version: PLUGIN_API_VERSION,
                token: None,
                capabilities: vec![CAPABILITY_NETWORK_TRANSPORT.to_owned()],
            },
        })
        .map_err(|error| js_error("unable to encode connect request", error))?,
    );
    let connect_response: PluginResponseEnvelope = serde_json::from_slice(&connect_response)
        .map_err(|error| js_error("invalid host response", error))?;
    if !connect_response.ok {
        return Err(JsValue::from_str(&plugin_error_message(
            connect_response.error,
            "network plugin connect failed",
        )));
    }
    let session_id = connect_response
        .session_id
        .ok_or_else(|| JsValue::from_str("host did not return a plugin session"))?;

    let subscribe_response = context.plugins.handle_json(
        &serde_json::to_vec(&PluginRequestEnvelope {
            request_id: "wasm-network-subscribe".to_owned(),
            session_id: Some(session_id),
            command: PluginCommand::Subscribe {
                groups: false,
                map_objects: false,
                network: true,
                presence: false,
                discovery: false,
                include_snapshot: false,
            },
        })
        .map_err(|error| js_error("unable to encode subscribe request", error))?,
    );
    let subscribe_response: PluginResponseEnvelope = serde_json::from_slice(&subscribe_response)
        .map_err(|error| js_error("invalid host response", error))?;
    if !subscribe_response.ok {
        return Err(JsValue::from_str(&plugin_error_message(
            subscribe_response.error,
            "network subscribe failed",
        )));
    }

    let initial_cache = context
        .replay_checkpoint(PLUGIN_ID)
        .and_then(|bytes| ReplayCache::decode(bytes.as_slice()).ok());
    let sink: Arc<dyn RuntimeSink> = Arc::new(WasmNetworkSink { session_id });

    let runtime = NetworkRuntime::start_with_cache(transport, None, initial_cache, sink)
        .await
        .map_err(|error| js_error("failed to start wasm network runtime", error))?;
    runtime.host_available();

    wasm_bindgen_futures::spawn_local(poll_outbound_forever(session_id, runtime.clone()));

    Ok(NetworkHandle(runtime))
}

async fn poll_outbound_forever(session_id: u64, runtime: NetworkRuntime) {
    loop {
        gloo_timers::future::TimeoutFuture::new(POLL_INTERVAL_MS).await;
        let Some(context) = try_get_platform_context() else {
            continue;
        };
        while let Some(bytes) = context.plugins.poll_json(session_id) {
            let Ok(event_envelope) = serde_json::from_slice::<PluginEventEnvelope>(&bytes) else {
                continue;
            };
            let PluginEvent::NetworkEnvelope { data_base64 } = event_envelope.event else {
                continue;
            };
            let Ok(raw) = BASE64.decode(data_base64) else {
                continue;
            };
            let Ok(envelope) = Envelope::decode(raw.as_slice()) else {
                continue;
            };
            runtime.send(envelope);
        }
    }
}

#[wasm_bindgen(js_name = envelopeGroupId)]
pub fn envelope_group_id(bytes: &[u8]) -> Option<Vec<u8>> {
    Envelope::decode(bytes)
        .ok()
        .map(|envelope| envelope.group_id)
}

fn hex_id(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn js_error(label: &str, error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&format!("{label}: {error}"))
}

fn plugin_error_message(error: Option<felrax_core::plugin::PluginError>, fallback: &str) -> String {
    error
        .map(|error| format!("{}: {}", error.code, error.message))
        .unwrap_or_else(|| fallback.to_owned())
}
