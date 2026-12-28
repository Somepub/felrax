//! Runtime lifecycle and access for the desktop SDK.

mod ffi;

use crate::{
    DesktopTransport, DesktopTransportStatus, HostTransport, HostTransportHandle,
    PluginSessionClient, transport::DesktopTransportBinding,
};
use crossbeam_channel::Receiver;
use felrax_core::network::monitor::NetworkIngressSource;
use felrax_core::platform::{activity_state, battery_percent};
use felrax_core::time::now_ts;
use felrax_core::{
    group::GroupProtocol,
    notifications::NotificationEvent,
    platform::{init_platform_for_desktop_sdk, plugins::PluginManager},
    plugin::PluginHost,
    profile::DEVICE_AUTH_SECONDS,
    runtime::{RuntimeHandle, RuntimeHost, RuntimeOptions},
};
use galileo::{
    MapBuilder,
    layer::{data_provider::remove_parameters_modifier, raster_tile_layer::RasterTileLayerBuilder},
};
use parking_lot::Mutex;
use std::{path::PathBuf, sync::Arc, time::Duration};
use sysinfo::{Pid, ProcessesToUpdate, System};

pub(crate) use ffi::set_last_error;
pub use ffi::{FelraxBuffer, felrax_sdk_abi_version};

static POWER_SYSTEM: std::sync::OnceLock<Mutex<Option<System>>> = std::sync::OnceLock::new();

fn hex_id(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn protocol_from_code(code: u32) -> Result<GroupProtocol, String> {
    match code {
        2 => Ok(GroupProtocol::StaticGroupKey),
        3 => Ok(GroupProtocol::TransportOnly),
        _ => Err(format!("unsupported group protocol code {code}")),
    }
}

fn protocol_storage_namespace(protocol: GroupProtocol) -> &'static str {
    match protocol {
        GroupProtocol::StaticGroupKey => "static-group-key",
        GroupProtocol::TransportOnly => "transport-only",
    }
}

pub struct DesktopRuntimeConfig {
    pub data_dir: PathBuf,
    pub transport: Option<Box<dyn DesktopTransport>>,
    pub default_protocol: GroupProtocol,
}

pub struct DesktopRuntime {
    runtime: RuntimeHandle,
    plugins: Arc<PluginHost>,
    data_dir: PathBuf,
    default_protocol: GroupProtocol,
    transport: Mutex<Option<DesktopTransportBinding>>,
    host_transport: Mutex<Option<HostTransportHandle>>,
    notification_rx: Receiver<NotificationEvent>,
}

impl DesktopRuntime {
    /// Return a handle for reading and updating the shared runtime state.
    pub fn runtime_handle(&self) -> RuntimeHandle {
        self.runtime.clone()
    }

    /// Return short-lived credentials for a host-managed Felrax server transport.
    pub fn server_credentials_json(&self) -> Result<Vec<u8>, String> {
        let profile = self.runtime.profile();
        let profile = profile.read();
        let expires_at = (now_ts().seconds.max(0) as u64).saturating_add(DEVICE_AUTH_SECONDS);
        let credentials = serde_json::json!({
            "groups": profile.groups.server_claims(),
            "deviceKey": hex_id(&profile.identity.signing_public_key()),
            "deviceAuth": hex_id(&profile.identity.device_auth(expires_at)),
        });
        serde_json::to_vec(&credentials).map_err(|error| error.to_string())
    }

    pub(crate) fn data_dir(&self) -> &PathBuf {
        &self.data_dir
    }

    /// Start Felrax services and initialize its profile, map, and configured transport.
    pub fn start(config: DesktopRuntimeConfig) -> Result<Self, String> {
        if !config.default_protocol.is_available() {
            return Err("selected Felrax group protocol is not compiled in".to_owned());
        }
        let data_dir = config
            .data_dir
            .join("protocols")
            .join(protocol_storage_namespace(config.default_protocol));
        std::fs::create_dir_all(&data_dir).map_err(|error| error.to_string())?;
        PluginManager::init()?;
        let platform = init_platform_for_desktop_sdk(data_dir.clone(), config.default_protocol)?;
        let plugins = platform.context.plugins.clone();
        let notification_rx = platform.context.notifications.subscribe();
        let tile_cache = data_dir.join("tile_cache");
        let tile_layer = RasterTileLayerBuilder::new_osm()
            .with_file_cache_modifier_checked(tile_cache, Box::new(remove_parameters_modifier))
            .build()
            .map_err(|error| format!("failed to create map tile layer: {error}"))?;
        let map = MapBuilder::default()
            .with_latlon(20.0, 0.0)
            .with_z_level(2)
            .with_layer(tile_layer)
            .build();
        let runtime = RuntimeHost::start(RuntimeOptions::desktop(), platform, map)?;
        let transport = config
            .transport
            .map(|transport| {
                DesktopTransportBinding::start(runtime.context().network.clone(), transport)
            })
            .transpose()?;
        Ok(Self {
            runtime,
            plugins,
            data_dir,
            default_protocol: config.default_protocol,
            transport: Mutex::new(transport),
            host_transport: Mutex::new(None),
            notification_rx,
        })
    }

    /// Register a trusted web UI and the capabilities it may request.
    pub fn register_web_ui(
        &self,
        web_ui_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = String>,
    ) {
        self.plugins
            .register_trusted_web_plugin(web_ui_id, capabilities);
    }

    /// Register a trusted native plugin and the capabilities it may request.
    pub fn register_plugin(
        &self,
        plugin_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = String>,
    ) {
        self.plugins
            .register_trusted_plugin(plugin_id, capabilities);
    }

    /// Connect a plugin session directly to this runtime's host.
    ///
    /// Register the plugin with [`Self::register_plugin`] first. The connection is in-process and
    /// cannot accidentally address a separate Felrax instance through the default IPC endpoint.
    pub fn connect_plugin_session(
        &self,
        plugin_id: impl Into<String>,
        capabilities: Vec<String>,
        token: Option<String>,
    ) -> Result<PluginSessionClient, String> {
        PluginSessionClient::connect_with_host(self.plugins.clone(), plugin_id, capabilities, token)
    }

    /// Handle one JSON command from a registered plugin.
    pub fn request(&self, request: &[u8]) -> Vec<u8> {
        self.plugins.handle_json(request)
    }

    /// Wait for a plugin event for at most `timeout`.
    pub fn wait_event(&self, session_id: u64, timeout: Duration) -> Option<Vec<u8>> {
        self.plugins.wait_json(session_id, timeout)
    }

    /// Wait for a runtime notification for at most `timeout`.
    pub fn wait_notification(&self, timeout: Duration) -> Option<NotificationEvent> {
        self.notification_rx.recv_timeout(timeout).ok()
    }

    /// Detach host transports and stop the runtime.
    pub fn stop(&self) {
        self.host_transport.lock().take();
        if let Some(transport) = self.transport.lock().take() {
            transport.stop();
        }
        self.runtime.stop();
    }

    /// Return the host used to register plugins and handle their requests.
    pub fn plugins(&self) -> &Arc<PluginHost> {
        &self.plugins
    }

    /// Return the protocol selected for groups created by this runtime.
    pub fn default_protocol(&self) -> GroupProtocol {
        self.default_protocol
    }

    /// Return connection state for the attached transport, if one is active.
    pub fn transport_status(&self) -> Option<DesktopTransportStatus> {
        self.transport
            .lock()
            .as_ref()
            .map(DesktopTransportBinding::status)
    }

    /// Attach a host transport, replacing and stopping the previous transport.
    pub fn attach_transport(&self, transport: Box<dyn DesktopTransport>) -> Result<(), String> {
        let binding =
            DesktopTransportBinding::start(self.runtime.context().network.clone(), transport)?;
        if let Some(previous) = self.transport.lock().replace(binding) {
            previous.stop();
        }
        self.host_transport.lock().take();
        Ok(())
    }

    /// Attach a queue-backed transport for a host that performs its own networking.
    pub fn attach_host_transport(&self, transport_id: impl Into<String>) -> Result<(), String> {
        let (transport, handle) = HostTransport::new(transport_id);
        let binding = DesktopTransportBinding::start(
            self.runtime.context().network.clone(),
            Box::new(transport),
        )?;
        if let Some(previous) = self.transport.lock().replace(binding) {
            previous.stop();
        }
        *self.host_transport.lock() = Some(handle);
        Ok(())
    }

    /// Wait for the next queued outbound envelope from a host-managed transport.
    pub fn wait_host_outbound(&self, timeout: Duration) -> Option<Vec<u8>> {
        self.host_transport
            .lock()
            .as_ref()
            .and_then(|transport| transport.wait_outbound(timeout))
    }

    /// Update the connection state of an attached host-managed transport.
    pub fn set_host_transport_connected(
        &self,
        connected: bool,
        detail: &str,
    ) -> Result<(), String> {
        let transport = self
            .host_transport
            .lock()
            .as_ref()
            .cloned()
            .ok_or_else(|| "host transport is not attached".to_owned())?;
        transport.set_connected(connected, detail);
        Ok(())
    }

    /// Detach and stop the active transport, if present.
    pub fn detach_transport(&self) {
        self.host_transport.lock().take();
        if let Some(transport) = self.transport.lock().take() {
            transport.stop();
        }
    }

    /// Deliver an encoded inbound envelope from a host-managed transport.
    pub fn receive_transport_envelope(&self, envelope: &[u8], source: NetworkIngressSource) {
        self.runtime
            .context()
            .network
            .receive_bytes(envelope, source);
    }

    /// Dispatch a TAK CoT XML message and return the number of accepted recipients.
    pub fn receive_tak_cot(&self, xml: &str) -> Result<usize, String> {
        self.runtime
            .dispatcher()
            .dispatch_tak_cot(xml, now_ts().seconds.max(0) as u64)
    }

    /// Report retained-history replay progress to the runtime.
    pub fn report_replay_status(&self, active: bool, scanned: u64, total: u64) {
        self.runtime
            .context()
            .network
            .report_replay_status(active, scanned, total);
    }

    /// Report replay progress together with the server's total record count.
    pub fn report_replay_status_with_server_total(
        &self,
        active: bool,
        scanned: u64,
        total: u64,
        server_total: u64,
    ) {
        self.runtime
            .context()
            .network
            .report_replay_status_with_server_total(active, scanned, total, server_total);
    }

    /// Return CPU, memory, battery, and activity state as a JSON object.
    pub fn power_snapshot(&self) -> serde_json::Value {
        let system = POWER_SYSTEM.get_or_init(|| Mutex::new(System::new().ok()));
        let mut system = system.lock();
        let pid = Pid::from_u32(std::process::id());
        let (cpu, memory) = if let Some(system) = system.as_mut() {
            system.refresh_cpu_usage();
            system.refresh_memory();
            system.refresh_processes(ProcessesToUpdate::Some(&[pid]), false);
            (
                system
                    .process(pid)
                    .map(|process| process.cpu_usage().clamp(0.0, 100.0)),
                system.process(pid).map(|process| process.memory()),
            )
        } else {
            (None, None)
        };
        serde_json::json!({
            "cpuPercent": cpu,
            "memoryBytes": memory,
            "batteryPercent": battery_percent(),
            "activity": activity_state().label(),
        })
    }
}
