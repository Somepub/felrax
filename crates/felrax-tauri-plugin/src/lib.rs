//! Tauri integration that connects an application window to the Felrax desktop SDK.

mod egui_plugin;
mod ffi;
mod transport;

#[cfg(target_os = "linux")]
mod gtk_view;
mod surface;

use crate::egui_plugin::{
    AppHandleExt as EguiAppHandleExt, Builder as EguiBuilder, EguiInitializeFn, EguiUiFn,
};
use anyhow::{Result, anyhow, bail};
use felrax_native_ui_abi::{NATIVE_UI_ABI_FINGERPRINT, NATIVE_UI_ABI_VERSION};
use std::{
    ffi::{CStr, CString, c_void},
    path::PathBuf,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use surface::{FelraxSurface, FelraxSurfaceConfig};
use tauri::{App, AppHandle, Manager, PhysicalPosition, PhysicalSize, Window, Wry};
use transport::RuntimeTransport;
pub use transport::{IngressSource, Transport, TransportContext, TransportError, TransportResult};
use {
    naga as _, naga_types as _, wgpu_core as _, wgpu_hal as _, wgpu_naga_bridge as _,
    wgpu_types as _,
};

#[cfg(target_os = "linux")]
use gtk::prelude::WidgetExt;
#[cfg(target_os = "linux")]
use gtk_view::EmbeddedMapView;

#[cfg(any(target_os = "linux", windows))]
use wgpu_core_deps_windows_linux_android as _;

const SDK_ABI_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
/// Group encryption and delivery mode used by the embedded Felrax runtime.
pub enum GroupProtocol {
    /// Encrypt group messages with the group's shared key.
    StaticGroupKey,
    /// Rely on the configured transport for confidentiality.
    TransportOnly,
}

impl GroupProtocol {
    const fn code(self) -> u32 {
        // Match desktop SDK protocol_from_code, not the core/protobuf enum values.
        match self {
            Self::StaticGroupKey => 2,
            Self::TransportOnly => 3,
        }
    }

    /// Return whether the selected protocol was included in this plugin build.
    pub const fn is_available(self) -> bool {
        match self {
            Self::StaticGroupKey => true,
            Self::TransportOnly => cfg!(feature = "transport-only"),
        }
    }
}

enum TransportSelection {
    Custom(Arc<dyn Transport>),
    Disabled,
}

/// Configures and installs the Felrax UI and runtime in a Tauri application.
pub struct Builder {
    data_dir: Option<PathBuf>,
    window_label: String,
    top_inset: f32,
    default_protocol: GroupProtocol,
    visible: bool,
    transport: TransportSelection,
    overlay_host_label: Option<String>,
    #[cfg(target_os = "linux")]
    embedded_in_host: bool,
}

impl Default for Builder {
    fn default() -> Self {
        Self {
            data_dir: None,
            window_label: "main".to_owned(),
            top_inset: 0.0,
            default_protocol: GroupProtocol::StaticGroupKey,
            visible: true,
            transport: TransportSelection::Disabled,
            overlay_host_label: None,
            #[cfg(target_os = "linux")]
            embedded_in_host: false,
        }
    }
}

impl Builder {
    /// Create a builder with default data storage, GPS, protocol, and visibility settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the directory used for Felrax profile and cache data.
    pub fn data_dir(mut self, data_dir: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(data_dir.into());
        self
    }

    /// Select the Tauri window that hosts the Felrax UI.
    pub fn window(mut self, label: impl Into<String>) -> Self {
        self.window_label = label.into();
        self
    }

    /// Set the top inset in logical points reserved above the embedded UI.
    pub fn top_inset(mut self, points: f32) -> Self {
        self.top_inset = points.max(0.0);
        self
    }

    /// Select the default group protocol. The matching Cargo feature must be enabled.
    pub fn default_protocol(mut self, protocol: GroupProtocol) -> Self {
        self.default_protocol = protocol;
        self
    }

    /// Set the initial visibility of the Felrax surface.
    pub fn initially_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Use a second Tauri window as the host for the Felrax overlay.
    pub fn overlay_window(mut self, host_label: impl Into<String>) -> Self {
        self.overlay_host_label = Some(host_label.into());
        self
    }

    #[cfg(target_os = "linux")]
    /// Embed the native GTK view into the host window on Linux.
    pub fn embedded_in_host(mut self) -> Self {
        self.embedded_in_host = true;
        self
    }

    /// Use a transport implementation owned by the Felrax runtime.
    pub fn custom_transport<T: Transport>(mut self, transport: T) -> Self {
        self.transport = TransportSelection::Custom(Arc::new(transport));
        self
    }

    /// Alias for [`Builder::custom_transport`].
    pub fn transport<T: Transport>(self, transport: T) -> Self {
        self.custom_transport(transport)
    }

    /// Share a transport implementation with the application.
    pub fn shared_transport(mut self, transport: Arc<dyn Transport>) -> Self {
        self.transport = TransportSelection::Custom(transport);
        self
    }

    /// Disable transport startup until the application attaches one later.
    pub fn without_transport(mut self) -> Self {
        self.transport = TransportSelection::Disabled;
        self
    }

    /// Start the Felrax runtime and install its UI into the Tauri application. Returns an error if
    /// the runtime, transport, or native UI cannot be started.
    pub fn install(self, app: &mut App<Wry>) -> Result<FelraxHandle> {
        if app.try_state::<FelraxHandle>().is_some() {
            bail!("felrax-tauri-plugin is already installed");
        }
        let data_dir = match self.data_dir {
            Some(path) => path,
            None => app.path().app_local_data_dir()?,
        };
        std::fs::create_dir_all(&data_dir)?;
        #[cfg(target_os = "linux")]
        if self.embedded_in_host && self.overlay_host_label.is_some() {
            bail!("Felrax cannot use an embedded GTK view and a Tauri overlay window together");
        }
        let runtime = Arc::new(FelraxRuntime::start(data_dir, self.default_protocol)?);

        app.wry_plugin(EguiBuilder::new(app.handle().clone()));
        let ui_top_inset = if self.overlay_host_label.is_some() || {
            #[cfg(target_os = "linux")]
            {
                self.embedded_in_host
            }
            #[cfg(not(target_os = "linux"))]
            {
                false
            }
        } {
            0.0
        } else {
            self.top_inset
        };
        let surface = FelraxSurface::start(
            app.handle(),
            FelraxSurfaceConfig {
                label: &self.window_label,
                runtime: runtime.clone(),
                overlay_inset: self.top_inset,
                ui_top_inset,
                overlay_host_label: self.overlay_host_label.as_deref(),
                #[cfg(target_os = "linux")]
                embedded_in_host: self.embedded_in_host,
                visible: self.visible,
            },
        )?;
        runtime.attach(self.transport)?;
        let handle = FelraxHandle { runtime, surface };
        app.manage(handle.clone());
        Ok(handle)
    }
}

#[derive(Clone)]
/// Handle for controlling the Felrax UI and runtime after plugin setup.
pub struct FelraxHandle {
    runtime: Arc<FelraxRuntime>,
    surface: FelraxSurface,
}

impl FelraxHandle {
    /// Show or hide the embedded Felrax surface.
    pub fn set_visible(&self, visible: bool) {
        self.surface.set_visible(visible);
    }

    /// Return whether the Felrax surface is currently visible.
    pub fn is_visible(&self) -> bool {
        self.surface.is_visible()
    }

    /// Read the current platform power state snapshot.
    pub fn power_snapshot(&self) -> Result<serde_json::Value> {
        self.runtime.power_snapshot()
    }

    /// Wait for a notification, returning `None` when `timeout` expires.
    pub fn wait_notification(&self, timeout: Duration) -> Result<Option<serde_json::Value>> {
        self.runtime.wait_notification(timeout)
    }

    /// Deliver a TAK CoT message to the runtime and return the number of accepted recipients.
    pub fn receive_tak_cot(&self, cot: &str) -> Result<usize> {
        self.runtime.receive_tak_cot(cot)
    }
}

/// Extension trait for retrieving the Felrax handle from a configured Tauri app.
pub trait FelraxAppExt {
    /// Return the Felrax handle or an error if the plugin was not installed.
    fn felrax(&self) -> Result<FelraxHandle>;
}

impl FelraxAppExt for AppHandle<Wry> {
    fn felrax(&self) -> Result<FelraxHandle> {
        self.try_state::<FelraxHandle>()
            .map(|state| state.inner().clone())
            .ok_or_else(|| anyhow!("felrax-tauri-plugin is not installed"))
    }
}

struct FelraxRuntime {
    transport: RuntimeTransport,
}

unsafe impl Send for FelraxRuntime {}
unsafe impl Sync for FelraxRuntime {}

impl FelraxRuntime {
    fn start(data_dir: PathBuf, default_protocol: GroupProtocol) -> Result<Self> {
        let sdk_version = unsafe { ffi::felrax_sdk_abi_version() };
        if sdk_version != SDK_ABI_VERSION {
            bail!("incompatible Felrax SDK ABI: expected {SDK_ABI_VERSION}, got {sdk_version}");
        }
        let ui_version = unsafe { ffi::felrax_native_ui_abi_version() };
        if ui_version != NATIVE_UI_ABI_VERSION {
            bail!(
                "incompatible Felrax native UI ABI: expected {NATIVE_UI_ABI_VERSION}, got {ui_version}"
            );
        }
        // The SDK dereferences host egui/wgpu objects, so the Rust dependency graph must match.
        let ui_fingerprint = unsafe { ffi::felrax_native_ui_abi_fingerprint() };
        if ui_fingerprint.is_null() {
            bail!("Felrax SDK does not expose the native UI ABI fingerprint");
        }
        let ui_fingerprint = unsafe { CStr::from_ptr(ui_fingerprint) }
            .to_str()
            .map_err(|error| anyhow!("Felrax SDK native UI ABI fingerprint is invalid: {error}"))?;
        if ui_fingerprint != NATIVE_UI_ABI_FINGERPRINT {
            bail!(
                "incompatible Felrax native UI dependency graph: expected {NATIVE_UI_ABI_FINGERPRINT}, got {ui_fingerprint}"
            );
        }
        let data_dir = CString::new(data_dir.to_string_lossy().as_bytes())?;
        let ipc_namespace = CString::new("default")?;
        let raw = unsafe {
            ffi::felrax_runtime_start_with_protocol(
                data_dir.as_ptr(),
                ipc_namespace.as_ptr(),
                true,
                default_protocol.code(),
            )
        };
        if raw.is_null() {
            bail!(last_error());
        }
        Ok(Self {
            transport: RuntimeTransport::new(raw),
        })
    }

    fn attach(&self, selection: TransportSelection) -> Result<()> {
        match selection {
            TransportSelection::Custom(transport) => self.transport.attach_custom(transport),
            TransportSelection::Disabled => Ok(()),
        }
    }

    fn raw(&self) -> Result<*mut c_void> {
        self.transport.raw()
    }

    fn power_snapshot(&self) -> Result<serde_json::Value> {
        let buffer = unsafe { ffi::felrax_runtime_power_snapshot(self.raw()?) };
        if buffer.data.is_null() {
            bail!(last_error());
        }
        let bytes = unsafe { std::slice::from_raw_parts(buffer.data, buffer.len).to_vec() };
        unsafe { ffi::felrax_buffer_free(buffer) };
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn wait_notification(&self, timeout: Duration) -> Result<Option<serde_json::Value>> {
        self.transport
            .context()
            .wait_notification(timeout)?
            .map(|bytes| serde_json::from_slice(&bytes).map_err(|error| anyhow!(error)))
            .transpose()
    }

    fn receive_tak_cot(&self, cot: &str) -> Result<usize> {
        let raw = self.raw()?;
        if cot.is_empty() {
            bail!("cot is required");
        }
        let count = unsafe { ffi::felrax_runtime_deliver_tak_cot(raw, cot.as_ptr(), cot.len()) };
        if count >= 0 {
            Ok(count as usize)
        } else {
            bail!(last_error())
        }
    }
}

impl Drop for FelraxRuntime {
    fn drop(&mut self) {
        self.transport.stop();
    }
}

fn set_overlay_visibility(overlay: &Window<Wry>, visible: bool) -> Result<()> {
    let currently_visible = overlay.is_visible().unwrap_or(!visible);
    if currently_visible != visible {
        if visible {
            overlay.show()?;
        } else {
            overlay.hide()?;
        }
    }
    overlay.set_ignore_cursor_events(!visible)?;
    Ok(())
}

fn sync_overlay_geometry(
    host: &Window<Wry>,
    overlay: &Window<Wry>,
    top_inset: f32,
    requested_visible: bool,
) -> Result<bool> {
    let host_visible = host.is_visible().unwrap_or(true);
    let host_minimized = host.is_minimized().unwrap_or(false);
    let effective_visible = requested_visible && host_visible && !host_minimized;
    if !effective_visible {
        set_overlay_visibility(overlay, false)?;
        return Ok(true);
    }

    let position = host.inner_position()?;
    let size = host.inner_size()?;
    let scale_factor = host.scale_factor()? as f32;
    let inset = (top_inset * scale_factor).ceil().max(0.0) as u32;
    let target_position = PhysicalPosition::new(position.x, position.y + inset as i32);
    let target_size =
        PhysicalSize::new(size.width.max(1), size.height.saturating_sub(inset).max(1));

    let overlay_was_visible = overlay.is_visible().unwrap_or(false);
    let position_matches = overlay.outer_position().ok() == Some(target_position);
    let size_matches = overlay.inner_size().ok() == Some(target_size);
    if (!position_matches || !size_matches) && !overlay_was_visible {
        set_overlay_visibility(overlay, false)?;
    }
    if !position_matches || !size_matches {
        #[cfg(target_os = "linux")]
        {
            let gtk_window = overlay.gtk_window()?;
            if let Some(gdk_window) = gtk_window.window() {
                gdk_window.move_resize(
                    target_position.x,
                    target_position.y,
                    target_size.width.min(i32::MAX as u32) as i32,
                    target_size.height.min(i32::MAX as u32) as i32,
                );
            } else {
                overlay.set_position(target_position)?;
                overlay.set_size(target_size)?;
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            if !position_matches {
                overlay.set_position(target_position)?;
            }
            if !size_matches {
                overlay.set_size(target_size)?;
            }
        }
    }
    if (!position_matches || !size_matches) && !overlay_was_visible {
        return Ok(false);
    }
    set_overlay_visibility(overlay, true)?;
    Ok(true)
}

fn schedule_overlay_geometry_sync(
    host: &Window<Wry>,
    overlay: &Window<Wry>,
    top_inset: f32,
    visibility: Arc<AtomicBool>,
    pending: Arc<AtomicBool>,
) {
    let scheduled_at = Instant::now();
    let host_for_task = host.clone();
    let overlay_for_call = overlay.clone();
    let overlay_for_task = overlay.clone();
    let visibility_for_call = visibility.clone();
    if let Err(error) = overlay_for_call.run_on_main_thread(move || {
        let requested_visible = visibility_for_call.load(Ordering::Acquire);
        let queue_ms = scheduled_at.elapsed().as_millis();
        let sync_started = Instant::now();
        let result = sync_overlay_geometry(
            &host_for_task,
            &overlay_for_task,
            top_inset,
            requested_visible,
        );
        let geometry_ready = match result {
            Ok(ready) => ready,
            Err(error) => {
                log::error!("Unable to synchronize Felrax overlay geometry: {error}");
                false
            }
        };
        let effective_visible = overlay_for_task.is_visible().unwrap_or(false);
        log::info!(
            "Felrax overlay visibility applied requested={} effective={} geometry_ready={} queue_ms={} sync_ms={}",
            requested_visible,
            effective_visible,
            geometry_ready,
            queue_ms,
            sync_started.elapsed().as_millis()
        );
    }) {
        log::error!("Unable to schedule Felrax overlay geometry: {error}");
    }
    schedule_overlay_geometry_recheck(host, overlay, top_inset, visibility, pending, 0);
}

fn schedule_overlay_geometry_recheck(
    host: &Window<Wry>,
    overlay: &Window<Wry>,
    top_inset: f32,
    visibility: Arc<AtomicBool>,
    pending: Arc<AtomicBool>,
    attempt: u8,
) {
    if pending.swap(true, Ordering::AcqRel) {
        return;
    }

    let host = host.clone();
    let overlay = overlay.clone();
    let pending_for_worker = pending.clone();
    let worker = std::thread::Builder::new()
        .name("felrax-overlay-geometry".to_owned())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            let pending_for_main = pending_for_worker.clone();
            let visibility_for_main = visibility.clone();
            let overlay_for_call = overlay.clone();
            let overlay_for_task = overlay.clone();
            let host_for_task = host.clone();
            let visibility_for_retry = visibility.clone();
            let pending_for_retry = pending_for_worker.clone();
            let host_for_retry = host.clone();
            let overlay_for_retry = overlay.clone();
            if let Err(error) = overlay_for_call.run_on_main_thread(move || {
                let requested_visible = visibility_for_main.load(Ordering::Acquire);
                let geometry_ready = match sync_overlay_geometry(
                    &host_for_task,
                    &overlay_for_task,
                    top_inset,
                    requested_visible,
                ) {
                    Ok(ready) => ready,
                    Err(error) => {
                        log::debug!("Unable to re-synchronize Felrax overlay geometry: {error}");
                        false
                    }
                };
                pending_for_main.store(false, Ordering::Release);
                if !geometry_ready && attempt < 20 {
                    schedule_overlay_geometry_recheck(
                        &host_for_retry,
                        &overlay_for_retry,
                        top_inset,
                        visibility_for_retry,
                        pending_for_retry,
                        attempt + 1,
                    );
                } else if !geometry_ready && requested_visible {
                    log::warn!("Felrax overlay geometry did not settle before reveal");
                    if let Err(error) = set_overlay_visibility(&overlay_for_retry, true) {
                        log::error!(
                            "Unable to reveal Felrax overlay after geometry retries: {error}"
                        );
                    }
                }
            }) {
                pending_for_worker.store(false, Ordering::Release);
                log::debug!("Unable to schedule Felrax overlay geometry recheck: {error}");
            }
        });
    if let Err(error) = worker {
        pending.store(false, Ordering::Release);
        log::debug!("Unable to start Felrax overlay geometry recheck: {error}");
    }
}

struct NativeUi(*mut c_void);

impl Drop for NativeUi {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ffi::felrax_native_ui_destroy(self.0) };
            self.0 = ptr::null_mut();
        }
    }
}

struct NativeSession {
    ui: Option<NativeUi>,
    runtime: Arc<FelraxRuntime>,
    top_inset: f32,
    async_runtime: tauri::async_runtime::RuntimeHandle,
    first_native_render_pending: bool,
    last_native_perf_log_at: Instant,
}

impl NativeSession {
    fn initialize(&mut self, egui_context: &egui::Context, render_state: &egui_wgpu::RenderState) {
        if self.ui.is_some() {
            return;
        }
        let _runtime_guard = self.async_runtime.inner().enter();
        let Ok(runtime) = self.runtime.raw() else {
            return;
        };
        let started_at = Instant::now();
        let raw = unsafe {
            ffi::felrax_native_ui_create(
                runtime,
                (egui_context as *const egui::Context).cast(),
                (render_state as *const egui_wgpu::RenderState).cast(),
                self.top_inset,
            )
        };
        if raw.is_null() {
            log::error!("Unable to create Felrax native UI: {}", last_error());
            return;
        }
        self.ui = Some(NativeUi(raw));
        log::info!(
            "Felrax native UI initialized duration_ms={}",
            started_at.elapsed().as_millis()
        );
    }

    fn render(&mut self, ui: &mut egui::Ui, render_state: &egui_wgpu::RenderState) {
        let _runtime_guard = self.async_runtime.inner().enter();
        if self.ui.is_none() {
            let Ok(runtime) = self.runtime.raw() else {
                return;
            };
            let started_at = Instant::now();
            let raw = unsafe {
                ffi::felrax_native_ui_create(
                    runtime,
                    (ui.ctx() as *const egui::Context).cast(),
                    (render_state as *const egui_wgpu::RenderState).cast(),
                    self.top_inset,
                )
            };
            if raw.is_null() {
                log::error!("Unable to create Felrax native UI: {}", last_error());
                return;
            }
            self.ui = Some(NativeUi(raw));
            log::info!(
                "Felrax native UI initialized during render duration_ms={}",
                started_at.elapsed().as_millis()
            );
        }
        if let Some(native_ui) = self.ui.as_ref() {
            let started_at = Instant::now();
            let rendered =
                unsafe { ffi::felrax_native_ui_render(native_ui.0, (ui as *mut egui::Ui).cast()) };
            let duration = started_at.elapsed();
            if !rendered {
                log::error!("Unable to render Felrax native UI: {}", last_error());
            }
            if self.first_native_render_pending {
                log::info!(
                    "Felrax native render first_frame duration_ms={}",
                    duration.as_millis()
                );
                self.first_native_render_pending = false;
            }
            if duration >= Duration::from_millis(100)
                && self.last_native_perf_log_at.elapsed() >= Duration::from_secs(5)
            {
                log::warn!(
                    "Felrax native render slow duration_ms={}",
                    duration.as_millis()
                );
                self.last_native_perf_log_at = Instant::now();
            }
        }
    }
}

fn last_error() -> String {
    let pointer = unsafe { ffi::felrax_runtime_last_error() };
    if pointer.is_null() {
        return "Felrax SDK error".to_owned();
    }
    unsafe { CStr::from_ptr(pointer) }
        .to_string_lossy()
        .into_owned()
}
