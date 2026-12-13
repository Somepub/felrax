//! Network event handling for the WebAssembly SDK.

use crate::hosted;
use felrax_core::{
    network::{
        bus::{NetworkBus, ServerConnectionState, ServerReplayDiagnostics},
        monitor::NetworkIngressSource,
    },
    notifications::NotificationEvent,
    platform::try_get_platform_context,
    profile::{DEVICE_AUTH_SECONDS, FelraxServer, LocalProfile},
};
use felrax_network_engine::{
    proto::message::{Envelope, ReplayCache, envelope},
    transport::replay_cache_is_current,
};
use felrax_network_plugin::{DeliverySource, HistorySyncStats, NetworkRuntime, RuntimeSink};
use js_sys::{Date, Function};
use prost::Message as _;
use serde::Serialize;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex as StdMutex},
};
use tokio::sync::Notify;
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

thread_local! {
    static NEXT_TRANSPORT_ID: Cell<u64> = const { Cell::new(1) };
    static BROWSER_PROFILE_CHANGED: RefCell<Option<Function>> = const { RefCell::new(None) };
    static PROFILE_CHANGE_PENDING: Cell<bool> = const { Cell::new(false) };
}

struct WasmNetworkSink {
    network: Arc<NetworkBus>,
    checkpoint_id: StdMutex<String>,
    server_id: String,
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
        let response = self.network.receive_server_bytes(
            self.server_id.as_str(),
            &envelope.encode_to_vec(),
            ingress_source,
        );
        Envelope::decode(response.as_slice())
            .is_ok_and(|response| matches!(response.body, Some(envelope::Body::Ack(ack)) if ack.ok))
    }

    fn stream_connected(&self, generation: u64) {
        if let Some(context) = try_get_platform_context() {
            context.discovery.request_local_announcement();
        }
        log::info!("network channel connected generation={generation}");
    }

    fn stream_disconnected(&self, generation: u64) {
        log::warn!("network channel disconnected generation={generation}");
    }

    fn history_sync_complete(&self, stats: HistorySyncStats, cache: ReplayCache) {
        self.network.update_server_replay(
            self.server_id.clone(),
            ServerReplayDiagnostics {
                scanned: stats.scanned,
                total: stats.total,
                server_total: stats.server_total,
                cursor: stats.cursor,
                cached_delivered: stats.cached_delivered,
                replay_delivered: stats.replay_delivered,
                filtered: stats.filtered,
                decrypt_failed: 0,
            },
        );
        let checkpoint_id = self
            .checkpoint_id
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        self.network
            .stage_server_checkpoint(checkpoint_id, cache.encode_to_vec());
        felrax_egui::request_repaint();
    }

    fn replay_checkpoint_scope_changed(&self, scope: &str) {
        *self
            .checkpoint_id
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = scope.to_owned();
    }
}

#[wasm_bindgen]
pub struct NetworkHandle {
    runtime: NetworkRuntime,
    network: Arc<NetworkBus>,
    transport_id: u64,
    stopped: Rc<Cell<bool>>,
    outbound_wake: Arc<Notify>,
    server_id: String,
}

#[wasm_bindgen(js_name = setBrowserProfileChangeHandler)]
pub fn set_browser_profile_change_handler(handler: Option<Function>) {
    if let Some(context) = try_get_platform_context() {
        context
            .profile_store
            .set_browser_save_hook(handler.as_ref().map(|_| queue_profile_change as fn()));
    }
    BROWSER_PROFILE_CHANGED.with(|slot| *slot.borrow_mut() = handler);
}

fn queue_profile_change() {
    if PROFILE_CHANGE_PENDING.with(|pending| pending.replace(true)) {
        return;
    }
    wasm_bindgen_futures::spawn_local(async {
        PROFILE_CHANGE_PENDING.with(|pending| pending.set(false));
        let callback = BROWSER_PROFILE_CHANGED.with(|slot| slot.borrow().clone());
        if let Some(callback) = callback
            && let Err(error) = callback.call0(&JsValue::NULL)
        {
            log::warn!("Browser profile change handler failed: {error:?}");
        }
    });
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

#[derive(Serialize)]
struct BrowserServer {
    id: String,
    endpoint: String,
    scope: String,
    #[serde(rename = "subscriptionScope")]
    subscription_scope: String,
    #[serde(rename = "replayScope")]
    replay_scope: String,
}

struct BrowserAccess {
    groups: Vec<Vec<u8>>,
    fingerprint: Vec<u8>,
    group_claims: Vec<String>,
    device_key: [u8; 32],
}

impl BrowserAccess {
    fn new(profile: &LocalProfile) -> Self {
        let mut groups = profile
            .groups
            .active_receive_groups()
            .into_iter()
            .map(|id| id.to_be_bytes().to_vec())
            .collect::<Vec<_>>();
        groups.sort_unstable();
        Self {
            groups,
            fingerprint: profile.groups.server_replay_fingerprint(),
            group_claims: profile.groups.server_claims(),
            device_key: profile.identity.signing_public_key(),
        }
    }

    fn connection_scope(&self, server: &FelraxServer) -> String {
        server.connection_scope(&self.device_key)
    }

    fn subscription_scope(&self, server: &FelraxServer) -> String {
        server.subscription_scope(&self.group_claims)
    }

    fn replay_scope(&self, server: &FelraxServer) -> String {
        server.replay_checkpoint_scope(&self.groups, &self.fingerprint, &self.device_key)
    }
}

#[wasm_bindgen(js_name = getBrowserServers)]
pub fn get_browser_servers() -> Result<JsValue, JsValue> {
    let context =
        try_get_platform_context().ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;
    let profile = context.profile.read();
    let access = BrowserAccess::new(&profile);
    let servers = profile
        .settings
        .felrax_servers
        .iter()
        .filter(|server| server.enabled)
        .filter_map(|server| {
            Some(BrowserServer {
                id: server.id.clone(),
                endpoint: FelraxServer::websocket_endpoint(&server.endpoint)?,
                scope: access.connection_scope(server),
                subscription_scope: access.subscription_scope(server),
                replay_scope: access.replay_scope(server),
            })
        })
        .collect::<Vec<_>>();
    serde_wasm_bindgen::to_value(&servers)
        .map_err(|error| js_error("unable to encode relay settings", error))
}

#[wasm_bindgen]
pub struct BrowserNotifications(crossbeam_channel::Receiver<NotificationEvent>);

#[wasm_bindgen(js_name = subscribeBrowserNotifications)]
pub fn subscribe_browser_notifications() -> Result<BrowserNotifications, JsValue> {
    let context =
        try_get_platform_context().ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;
    Ok(BrowserNotifications(context.notifications.subscribe()))
}

#[wasm_bindgen]
impl BrowserNotifications {
    pub fn drain(&self) -> Result<JsValue, JsValue> {
        let notifications = self.0.try_iter().take(128).collect::<Vec<_>>();
        serde_wasm_bindgen::to_value(&notifications)
            .map_err(|error| js_error("unable to encode browser notifications", error))
    }
}

#[wasm_bindgen]
impl NetworkHandle {
    #[wasm_bindgen(js_name = deliverEnvelope)]
    pub fn deliver_envelope(&self, bytes: &[u8]) {
        self.runtime.deliver_inbound_bytes(bytes);
    }

    #[wasm_bindgen(js_name = setConnected)]
    pub fn set_connected(&self, generation: u32) {
        self.update_connection(ServerConnectionState::Connected);
        self.runtime.notify_connected(generation as u64);
    }

    #[wasm_bindgen(js_name = setDisconnected)]
    pub fn set_disconnected(&self, generation: u32) {
        self.update_connection(ServerConnectionState::Reconnecting);
        self.runtime.notify_disconnected(generation as u64);
    }

    #[wasm_bindgen(js_name = setRetrying)]
    pub fn set_retrying(&self) {
        self.update_connection(ServerConnectionState::Reconnecting);
    }

    #[wasm_bindgen(js_name = refreshHistory)]
    pub fn refresh_history(&self) -> Result<(), JsValue> {
        if self.stopped.get() {
            return Err(JsValue::from_str("Felrax network handle is stopped"));
        }
        let context = try_get_platform_context()
            .ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;
        let checkpoint_id = {
            let profile = context.profile.read();
            let server = profile
                .settings
                .felrax_servers
                .iter()
                .find(|server| server.id == self.server_id && server.enabled)
                .ok_or_else(|| JsValue::from_str("Felrax server is disabled or missing"))?;
            BrowserAccess::new(&profile).replay_scope(server)
        };
        let cache = context
            .replay_checkpoint(&checkpoint_id)
            .and_then(|bytes| ReplayCache::decode(bytes.as_slice()).ok())
            .filter(replay_cache_is_current);
        self.runtime.refresh_history(checkpoint_id, cache);
        Ok(())
    }

    pub fn stop(&self) {
        self.stop_runtime();
    }
}

impl NetworkHandle {
    fn update_connection(&self, state: ServerConnectionState) {
        self.network
            .update_server_connection(self.server_id.as_str(), state);
        felrax_egui::request_repaint();
    }

    fn stop_runtime(&self) {
        if self.stopped.replace(true) {
            return;
        }
        self.update_connection(ServerConnectionState::Disconnected);
        self.runtime.stop();
        self.network.unregister_transport(self.transport_id);
        self.outbound_wake.notify_one();
    }
}

impl Drop for NetworkHandle {
    fn drop(&mut self) {
        self.stop_runtime();
    }
}

#[wasm_bindgen(js_name = startNetwork)]
pub async fn start_network(
    transport: JsValue,
    server_id: String,
) -> Result<NetworkHandle, JsValue> {
    if hosted::is_installed() {
        return Err(JsValue::from_str(
            "Hosted Felrax uses the native host transport; startNetwork is only available in a standalone browser",
        ));
    }
    let context =
        try_get_platform_context().ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;
    let network = context.network.clone();
    let checkpoint_id = {
        let profile = context.profile.read();
        let server = profile
            .settings
            .felrax_servers
            .iter()
            .find(|server| server.id == server_id && server.enabled)
            .ok_or_else(|| JsValue::from_str("Felrax server is disabled or missing"))?;
        BrowserAccess::new(&profile).replay_scope(server)
    };
    let initial_cache = context
        .replay_checkpoint(&checkpoint_id)
        .and_then(|bytes| ReplayCache::decode(bytes.as_slice()).ok())
        .filter(replay_cache_is_current);
    let sink: Arc<dyn RuntimeSink> = Arc::new(WasmNetworkSink {
        network: network.clone(),
        checkpoint_id: StdMutex::new(checkpoint_id),
        server_id: server_id.clone(),
    });

    let runtime = NetworkRuntime::start_with_cache(transport, None, initial_cache, sink)
        .await
        .map_err(|error| js_error("failed to start wasm network runtime", error))?;
    let transport_id = next_transport_id();
    network.update_server_connection(server_id.clone(), ServerConnectionState::Connecting);
    let outbound_wake = Arc::new(Notify::new());
    let wake = outbound_wake.clone();
    let outbound = network
        .register_transport_with_wake(transport_id, Some(Arc::new(move || wake.notify_one())));
    let stopped = Rc::new(Cell::new(false));
    runtime.host_available();

    wasm_bindgen_futures::spawn_local(drain_outbound(
        transport_id,
        outbound,
        network.clone(),
        runtime.clone(),
        stopped.clone(),
        outbound_wake.clone(),
    ));

    Ok(NetworkHandle {
        runtime,
        network,
        transport_id,
        stopped,
        outbound_wake,
        server_id,
    })
}

async fn drain_outbound(
    transport_id: u64,
    outbound: crossbeam_channel::Receiver<Vec<u8>>,
    network: Arc<NetworkBus>,
    runtime: NetworkRuntime,
    stopped: Rc<Cell<bool>>,
    wake: Arc<Notify>,
) {
    while !stopped.get() {
        while let Ok(bytes) = outbound.try_recv() {
            let Ok(envelope) = Envelope::decode(bytes.as_slice()) else {
                continue;
            };
            if stopped.get() {
                return;
            }
            match runtime.publish(&envelope).await {
                Ok(Some(ack)) => {
                    network.monitor().mark_acknowledged(&ack.uid, ack.ok);
                }
                Err(error) if !stopped.get() => log::warn!("Browser publish failed: {error:#}"),
                _ => {}
            }
        }
        if network.transport_status().pending_envelopes == 0 {
            wake.notified().await;
        } else {
            // Only schedule a retry while the shared outbox has work.
            gloo_timers::future::TimeoutFuture::new(1000).await;
            if !stopped.get() {
                network.flush_transport(transport_id);
            }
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
