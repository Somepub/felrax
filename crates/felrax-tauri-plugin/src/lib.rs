mod egui_plugin;
mod ffi;
mod transport;

use crate::egui_plugin::{AppHandleExt as EguiAppHandleExt, Builder as EguiBuilder};
use anyhow::{Result, anyhow, bail};
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_void},
    path::PathBuf,
    ptr,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tauri::{App, AppHandle, Manager, PhysicalPosition, PhysicalSize, Window, WindowEvent, Wry};
use transport::RuntimeTransport;
pub use transport::{IngressSource, Transport, TransportContext, TransportError, TransportResult};

const SDK_ABI_VERSION: u32 = 1;
const NATIVE_UI_ABI_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupProtocol {
    StaticGroupKey,
    TransportOnly,
}

impl GroupProtocol {
    const fn code(self) -> u32 {
        match self {
            Self::StaticGroupKey => 2,
            Self::TransportOnly => 3,
        }
    }

    pub const fn is_available(self) -> bool {
        match self {
            Self::StaticGroupKey => true,
            Self::TransportOnly => cfg!(feature = "transport-only"),
        }
    }
}

enum TransportSelection {
    Rest(String),
    Custom(Arc<dyn Transport>),
    Disabled,
}

pub struct Builder {
    data_dir: Option<PathBuf>,
    namespace: Option<String>,
    window_label: String,
    top_inset: f32,
    gps: bool,
    default_protocol: GroupProtocol,
    visible: bool,
    transport: TransportSelection,
    overlay_host_label: Option<String>,
}

impl Default for Builder {
    fn default() -> Self {
        Self {
            data_dir: None,
            namespace: None,
            window_label: "main".to_owned(),
            top_inset: 0.0,
            gps: true,
            default_protocol: GroupProtocol::StaticGroupKey,
            visible: true,
            transport: TransportSelection::Disabled,
            overlay_host_label: None,
        }
    }
}

impl Builder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn data_dir(mut self, data_dir: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(data_dir.into());
        self
    }

    pub fn namespace(mut self, namespace: impl Into<String>) -> Self {
        self.namespace = Some(namespace.into());
        self
    }

    pub fn window(mut self, label: impl Into<String>) -> Self {
        self.window_label = label.into();
        self
    }

    pub fn top_inset(mut self, points: f32) -> Self {
        self.top_inset = points.max(0.0);
        self
    }

    pub fn gps(mut self, enabled: bool) -> Self {
        self.gps = enabled;
        self
    }

    pub fn default_protocol(mut self, protocol: GroupProtocol) -> Self {
        self.default_protocol = protocol;
        self
    }

    pub fn initially_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub fn overlay_window(mut self, host_label: impl Into<String>) -> Self {
        self.overlay_host_label = Some(host_label.into());
        self
    }

    pub fn rest_transport(mut self, endpoint: impl Into<String>) -> Self {
        self.transport = TransportSelection::Rest(endpoint.into());
        self
    }

    pub fn custom_transport<T: Transport>(mut self, transport: T) -> Self {
        self.transport = TransportSelection::Custom(Arc::new(transport));
        self
    }

    pub fn transport<T: Transport>(self, transport: T) -> Self {
        self.custom_transport(transport)
    }

    pub fn shared_transport(mut self, transport: Arc<dyn Transport>) -> Self {
        self.transport = TransportSelection::Custom(transport);
        self
    }

    pub fn without_transport(mut self) -> Self {
        self.transport = TransportSelection::Disabled;
        self
    }

    pub fn install(self, app: &mut App<Wry>) -> Result<FelraxHandle> {
        if app.try_state::<FelraxHandle>().is_some() {
            bail!("felrax-tauri-plugin is already installed");
        }
        let data_dir = match self.data_dir {
            Some(path) => path,
            None => app.path().app_local_data_dir()?,
        };
        std::fs::create_dir_all(&data_dir)?;
        let namespace = self
            .namespace
            .unwrap_or_else(|| app.config().identifier.clone());
        let runtime = Arc::new(FelraxRuntime::start(
            data_dir,
            namespace,
            self.gps,
            self.default_protocol,
        )?);

        app.wry_plugin(EguiBuilder::new(app.handle().clone()));
        let ui_top_inset = if self.overlay_host_label.is_some() {
            0.0
        } else {
            self.top_inset
        };
        let surface = FelraxSurface::start(
            app.handle(),
            &self.window_label,
            runtime.clone(),
            self.top_inset,
            ui_top_inset,
            self.overlay_host_label.as_deref(),
            self.visible,
        )?;
        runtime.attach(self.transport)?;
        let handle = FelraxHandle { runtime, surface };
        app.manage(handle.clone());
        Ok(handle)
    }
}

#[derive(Clone)]
pub struct FelraxHandle {
    runtime: Arc<FelraxRuntime>,
    surface: FelraxSurface,
}

impl FelraxHandle {
    pub fn set_visible(&self, visible: bool) {
        self.surface.set_visible(visible);
    }

    pub fn is_visible(&self) -> bool {
        self.surface.is_visible()
    }

    pub fn power_snapshot(&self) -> Result<serde_json::Value> {
        self.runtime.power_snapshot()
    }

    pub fn receive_tak_cot(&self, cot: &str) -> Result<usize> {
        self.runtime.receive_tak_cot(cot)
    }
}

pub trait FelraxAppExt {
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
    fn start(
        data_dir: PathBuf,
        namespace: String,
        gps: bool,
        default_protocol: GroupProtocol,
    ) -> Result<Self> {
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
        let data_dir = CString::new(data_dir.to_string_lossy().as_bytes())?;
        let namespace = CString::new(namespace)?;
        let raw = unsafe {
            ffi::felrax_runtime_start_with_protocol(
                data_dir.as_ptr(),
                namespace.as_ptr(),
                gps,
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
            TransportSelection::Rest(endpoint) => {
                let endpoint = CString::new(endpoint)?;
                if unsafe {
                    ffi::felrax_runtime_attach_rest_transport(
                        self.transport.raw()?,
                        endpoint.as_ptr(),
                    )
                } {
                    Ok(())
                } else {
                    bail!(last_error())
                }
            }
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

#[derive(Clone)]
struct FelraxSurface {
    visible: Arc<AtomicBool>,
    context: Arc<Mutex<Option<egui::Context>>>,
    overlay_sync: Arc<OverlaySyncState>,
    overlay_window: Option<Window<Wry>>,
    host_window: Option<Window<Wry>>,
    overlay_inset: f32,
    app: AppHandle<Wry>,
    window_label: String,
}

#[derive(Default)]
struct OverlaySyncState {
    pending: AtomicBool,
    generation: AtomicU64,
}

impl FelraxSurface {
    fn start(
        app: &AppHandle<Wry>,
        label: &str,
        runtime: Arc<FelraxRuntime>,
        overlay_inset: f32,
        ui_top_inset: f32,
        overlay_host_label: Option<&str>,
        visible: bool,
    ) -> Result<Self> {
        let visibility = Arc::new(AtomicBool::new(visible));
        let context = Arc::new(Mutex::new(None));
        let overlay_sync = Arc::new(OverlaySyncState::default());
        let overlay_window = overlay_host_label
            .map(|_| {
                app.get_window(label)
                    .ok_or_else(|| anyhow!("No overlay window found with label {label}"))
            })
            .transpose()?;
        let host_window = overlay_host_label
            .map(|host_label| {
                app.get_window(host_label)
                    .ok_or_else(|| anyhow!("No host window found with label {host_label}"))
            })
            .transpose()?;
        if let (Some(host), Some(overlay)) = (host_window.as_ref(), overlay_window.as_ref()) {
            let overlay_for_events = overlay.clone();
            let host_for_events = host.clone();
            let visibility_for_events = visibility.clone();
            let overlay_sync_for_events = overlay_sync.clone();
            host.on_window_event(move |event| {
                if matches!(
                    event,
                    WindowEvent::Resized(_)
                        | WindowEvent::ScaleFactorChanged { .. }
                        | WindowEvent::Moved(_)
                        | WindowEvent::Focused(_)
                ) {
                    schedule_overlay_geometry_sync(
                        &host_for_events,
                        &overlay_for_events,
                        overlay_inset,
                        &visibility_for_events,
                        &overlay_sync_for_events,
                    );
                }
            });
        }
        let surface = Self {
            visible: visibility.clone(),
            context: context.clone(),
            overlay_sync: overlay_sync.clone(),
            overlay_window: overlay_window.clone(),
            host_window: host_window.clone(),
            overlay_inset,
            app: app.clone(),
            window_label: label.to_owned(),
        };
        let session = Rc::new(RefCell::new(NativeSession {
            ui: None,
            runtime,
            top_inset: ui_top_inset,
            async_runtime: tauri::async_runtime::handle(),
        }));
        let session_for_init = session.clone();
        let session_for_render = session.clone();
        let renderer_active = Arc::new(AtomicBool::new(true));
        if std::env::var_os("FELRAX_DISABLE_NATIVE_UI").is_none() {
            app.start_controlled_egui_for_window_with_render_state_and_init(
                label,
                renderer_active,
                ui_top_inset,
                Some(Box::new(move |egui_context, render_state| {
                    session_for_init
                        .borrow_mut()
                        .initialize(egui_context, render_state);
                })),
                Box::new(move |egui_ui, render_state| {
                    if let Ok(mut slot) = context.lock() {
                        *slot = Some(egui_ui.ctx().clone());
                    }
                    if visibility.load(Ordering::Acquire) {
                        session_for_render
                            .borrow_mut()
                            .render(egui_ui, render_state);
                    } else {
                        let clip_rect = egui_ui.clip_rect();
                        egui_ui.set_clip_rect(egui::Rect::NOTHING);
                        session_for_render
                            .borrow_mut()
                            .render(egui_ui, render_state);
                        egui_ui.set_clip_rect(clip_rect);
                    }
                }),
            )?;
        }
        if let Some(overlay) = overlay_window {
            if let Some(host) = host_window.as_ref() {
                sync_overlay_geometry(host, &overlay, overlay_inset, visible)?;
            } else {
                set_overlay_visibility(&overlay, visible)?;
            }
        }
        Ok(surface)
    }

    fn set_visible(&self, visible: bool) {
        let previous = self.visible.swap(visible, Ordering::AcqRel);
        log::debug!(
            "Felrax visibility changed label={} previous={} requested={}",
            self.window_label,
            previous,
            visible
        );
        if let Err(error) = self.app.request_egui_redraw(&self.window_label) {
            log::error!("Unable to request Felrax redraw: {error}");
        }
        if let Some(overlay) = self.overlay_window.as_ref() {
            if let Some(host) = self.host_window.as_ref() {
                if let Err(error) =
                    sync_overlay_geometry(host, overlay, self.overlay_inset, visible)
                {
                    log::error!("Unable to update Felrax overlay geometry: {error}");
                }
                schedule_overlay_geometry_sync(
                    host,
                    overlay,
                    self.overlay_inset,
                    &self.visible,
                    &self.overlay_sync,
                );
            } else {
                if let Err(error) = set_overlay_visibility(overlay, visible) {
                    log::error!("Unable to update Felrax overlay visibility: {error}");
                }
            }
            if visible {
                if let Err(error) = self.app.request_egui_redraw(&self.window_label) {
                    log::error!("Unable to request Felrax redraw after showing overlay: {error}");
                }
            }
        }
        if let Ok(context) = self.context.lock() {
            if let Some(context) = context.as_ref() {
                context.request_repaint();
            }
        }
    }

    fn is_visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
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
) -> Result<()> {
    let host_visible = host.is_visible().unwrap_or(true);
    let host_minimized = host.is_minimized().unwrap_or(false);
    let effective_visible = requested_visible && host_visible && !host_minimized;
    if !effective_visible {
        return set_overlay_visibility(overlay, false);
    }

    let position = host.outer_position()?;
    let size = host.inner_size()?;
    let scale_factor = host.scale_factor()? as f32;
    let inset = (top_inset * scale_factor).round().max(0.0) as u32;
    let target_position = PhysicalPosition::new(position.x, position.y + inset as i32);
    let target_size =
        PhysicalSize::new(size.width.max(1), size.height.saturating_sub(inset).max(1));

    if overlay.outer_position().ok() != Some(target_position) {
        overlay.set_position(target_position)?;
    }
    if overlay.inner_size().ok() != Some(target_size) {
        overlay.set_size(target_size)?;
    }
    set_overlay_visibility(overlay, true)?;
    Ok(())
}

fn schedule_overlay_geometry_sync(
    host: &Window<Wry>,
    overlay: &Window<Wry>,
    top_inset: f32,
    visibility: &Arc<AtomicBool>,
    state: &Arc<OverlaySyncState>,
) {
    state.generation.fetch_add(1, Ordering::AcqRel);
    if state.pending.swap(true, Ordering::AcqRel) {
        return;
    }

    let host = host.clone();
    let overlay = overlay.clone();
    let visibility = visibility.clone();
    let state = state.clone();
    tauri::async_runtime::spawn_blocking(move || {
        loop {
            let generation = state.generation.load(Ordering::Acquire);
            std::thread::sleep(Duration::from_millis(16));
            let _ = sync_overlay_geometry(
                &host,
                &overlay,
                top_inset,
                visibility.load(Ordering::Acquire),
            );

            if state.generation.load(Ordering::Acquire) != generation {
                continue;
            }

            state.pending.store(false, Ordering::Release);
            if state.generation.load(Ordering::Acquire) == generation {
                break;
            }
            if state.pending.swap(true, Ordering::AcqRel) {
                break;
            }
        }
    });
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
    }

    fn render(&mut self, ui: &mut egui::Ui, render_state: &egui_wgpu::RenderState) {
        let _runtime_guard = self.async_runtime.inner().enter();
        if self.ui.is_none() {
            let Ok(runtime) = self.runtime.raw() else {
                return;
            };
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
        }
        if let Some(native_ui) = self.ui.as_ref() {
            if !unsafe { ffi::felrax_native_ui_render(native_ui.0, (ui as *mut egui::Ui).cast()) } {
                log::error!("Unable to render Felrax native UI: {}", last_error());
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
