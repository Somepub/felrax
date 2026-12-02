//! Network event handling for the WebAssembly SDK.

use crate::hosted;
use felrax_core::{
    network::{
        bus::{NetworkBus, ServerConnectionState},
        monitor::NetworkIngressSource,
    },
    notifications::NotificationEvent,
    platform::try_get_platform_context,
    profile::DEVICE_AUTH_SECONDS,
};
use felrax_network_engine::proto::message::{Envelope, ReplayCache, envelope};
use felrax_network_plugin::{DeliverySource, HistorySyncStats, NetworkRuntime, RuntimeSink};
use js_sys::Date;
use prost::Message as _;
use std::{cell::Cell, rc::Rc, sync::Arc};
use wasm_bindgen::prelude::*;

const SERVER_CHECKPOINT_ID: &str = "felrax-wasm-server";
const POLL_INTERVAL_MS: u32 = 50;

thread_local! {
    static NEXT_TRANSPORT_ID: Cell<u64> = const { Cell::new(1) };
}

struct WasmNetworkSink {
    network: Arc<NetworkBus>,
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
        let ingress_source = match source {
            DeliverySource::Stream => NetworkIngressSource::Stream,
            DeliverySource::History => NetworkIngressSource::History,
            DeliverySource::RouteHistory => NetworkIngressSource::RouteHistory,
            DeliverySource::Cache => NetworkIngressSource::Cache,
            DeliverySource::Control => NetworkIngressSource::Control,
            DeliverySource::Snapshot => NetworkIngressSource::Snapshot,
            DeliverySource::Archive => NetworkIngressSource::Archive,
        };
        let response = self
            .network
            .receive_bytes(&envelope.encode_to_vec(), ingress_source);
        Envelope::decode(response.as_slice())
            .is_ok_and(|response| matches!(response.body, Some(envelope::Body::Ack(ack)) if ack.ok))
    }

    fn stream_connected(&self, generation: u64) {
        log::info!("network channel connected generation={generation}");
    }

    fn stream_disconnected(&self, generation: u64) {
        log::warn!("network channel disconnected generation={generation}");
    }

    fn history_sync_complete(&self, _stats: HistorySyncStats, cache: ReplayCache) {
        self.network
            .stage_server_checkpoint(SERVER_CHECKPOINT_ID.to_owned(), cache.encode_to_vec());
    }
}

#[wasm_bindgen]
pub struct NetworkHandle {
    runtime: NetworkRuntime,
    network: Arc<NetworkBus>,
    transport_id: u64,
    stopped: Rc<Cell<bool>>,
    notifications: crossbeam_channel::Receiver<NotificationEvent>,
}

#[wasm_bindgen(js_name = configureBrowserServer)]
pub fn configure_browser_server(name: &str, endpoint: &str) -> Result<(), JsValue> {
    let name = name.trim();
    let endpoint = endpoint.trim();
    if name.is_empty() || !(endpoint.starts_with("https://") || endpoint.starts_with("http://")) {
        return Err(JsValue::from_str("invalid browser server name or endpoint"));
    }
    let context =
        try_get_platform_context().ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;
    context.profile_store.edit(|profile| {
        profile.settings.ensure_public_felrax_server();
        if let Some(server) = profile
            .settings
            .felrax_servers
            .iter_mut()
            .find(|server| server.is_public_server())
        {
            server.name = name.to_owned();
            server.endpoint = endpoint.to_owned();
        }
    });
    Ok(())
}

#[wasm_bindgen(js_name = getServerGroupFilter)]
pub fn get_server_group_filter() -> Result<String, JsValue> {
    let context =
        try_get_platform_context().ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;
    let profile = context.profile.read();
    let expires_at = (Date::now() / 1000.0) as u64 + DEVICE_AUTH_SECONDS;
    serde_json::to_string(&serde_json::json!({
        "groups": profile.groups.server_claims(),
        "deviceKey": hex_id(&profile.identity.signing_public_key()),
        "deviceAuth": hex_id(&profile.identity.device_auth(expires_at)),
    }))
    .map_err(|error| js_error("unable to encode server group filter", error))
}

#[wasm_bindgen(js_name = isPublicServerEnabled)]
pub fn is_public_server_enabled() -> bool {
    try_get_platform_context().is_some_and(|context| {
        context
            .profile
            .read()
            .settings
            .felrax_servers
            .iter()
            .any(|server| server.is_public_server() && server.enabled)
    })
}

#[wasm_bindgen]
impl NetworkHandle {
    #[wasm_bindgen(js_name = drainNotifications)]
    pub fn drain_notifications(&self) -> Result<JsValue, JsValue> {
        let notifications = self.notifications.try_iter().take(128).collect::<Vec<_>>();
        serde_wasm_bindgen::to_value(&notifications)
            .map_err(|error| js_error("unable to encode browser notifications", error))
    }

    #[wasm_bindgen(js_name = deliverEnvelope)]
    pub fn deliver_envelope(&self, bytes: &[u8]) {
        self.runtime.deliver_inbound_bytes(bytes);
    }

    #[wasm_bindgen(js_name = setConnected)]
    pub fn set_connected(&self, generation: u32) {
        self.network
            .update_server_connection(SERVER_CHECKPOINT_ID, ServerConnectionState::Connected);
        self.runtime.notify_connected(generation as u64);
    }

    #[wasm_bindgen(js_name = setDisconnected)]
    pub fn set_disconnected(&self, generation: u32) {
        self.network
            .update_server_connection(SERVER_CHECKPOINT_ID, ServerConnectionState::Reconnecting);
        self.runtime.notify_disconnected(generation as u64);
    }

    #[wasm_bindgen(js_name = setRetrying)]
    pub fn set_retrying(&self) {
        self.network
            .update_server_connection(SERVER_CHECKPOINT_ID, ServerConnectionState::Reconnecting);
    }

    pub fn stop(&self) {
        self.stop_runtime();
    }
}

impl NetworkHandle {
    fn stop_runtime(&self) {
        if self.stopped.replace(true) {
            return;
        }
        self.network
            .update_server_connection(SERVER_CHECKPOINT_ID, ServerConnectionState::Disconnected);
        self.runtime.stop();
        self.network.unregister_transport(self.transport_id);
    }
}

impl Drop for NetworkHandle {
    fn drop(&mut self) {
        self.stop_runtime();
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
    let network = context.network.clone();
    let notifications = context.notifications.subscribe();
    let initial_cache = context
        .replay_checkpoint(SERVER_CHECKPOINT_ID)
        .and_then(|bytes| ReplayCache::decode(bytes.as_slice()).ok());
    let sink: Arc<dyn RuntimeSink> = Arc::new(WasmNetworkSink {
        network: network.clone(),
    });

    let runtime = NetworkRuntime::start_with_cache(transport, None, initial_cache, sink)
        .await
        .map_err(|error| js_error("failed to start wasm network runtime", error))?;
    let transport_id = next_transport_id();
    network.update_server_connection(SERVER_CHECKPOINT_ID, ServerConnectionState::Connecting);
    let outbound = network.register_transport(transport_id);
    let stopped = Rc::new(Cell::new(false));
    runtime.host_available();

    wasm_bindgen_futures::spawn_local(poll_outbound_forever(
        transport_id,
        outbound,
        network.clone(),
        runtime.clone(),
        stopped.clone(),
    ));

    Ok(NetworkHandle {
        runtime,
        network,
        transport_id,
        stopped,
        notifications,
    })
}

async fn poll_outbound_forever(
    transport_id: u64,
    outbound: crossbeam_channel::Receiver<Vec<u8>>,
    network: Arc<NetworkBus>,
    runtime: NetworkRuntime,
    stopped: Rc<Cell<bool>>,
) {
    while !stopped.get() {
        gloo_timers::future::TimeoutFuture::new(POLL_INTERVAL_MS).await;
        if stopped.get() {
            break;
        }
        network.flush_transport(transport_id);
        while let Ok(bytes) = outbound.try_recv() {
            let Ok(envelope) = Envelope::decode(bytes.as_slice()) else {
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

fn next_transport_id() -> u64 {
    NEXT_TRANSPORT_ID.with(|next| {
        let id = next.get();
        next.set(id.saturating_add(1));
        id
    })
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
