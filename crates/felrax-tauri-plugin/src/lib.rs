mod ffi;
mod transport;

#[cfg(all(feature = "bundled-sdk", feature = "system-sdk"))]
compile_error!("bundled-sdk and system-sdk cannot be enabled together");
#[cfg(not(any(feature = "bundled-sdk", feature = "system-sdk")))]
compile_error!("enable either bundled-sdk or system-sdk");
#[cfg(feature = "bundled-sdk")]
extern crate felrax_desktop_sdk;

pub use transport::{IngressSource, Transport, TransportContext, TransportError, TransportResult};

use anyhow::{Result, anyhow, bail};
use felrax_tauri_egui_host::{AppHandleExt as EguiAppHandleExt, Builder as EguiBuilder};
use std::{
    ffi::{CStr, CString, c_void},
    path::PathBuf,
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::{App, AppHandle, Manager, Wry};
use transport::RuntimeTransport;

const SDK_ABI_VERSION: u32 = 1;
const NATIVE_UI_ABI_VERSION: u32 = 2;
const DEFAULT_ENDPOINT: &str = "http://212.227.39.208:8080";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum GroupProtocol {
    #[default]
    Mls = 0,
    StaticGroupKey = 1,
    TransportOnly = 2,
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
    protocol: GroupProtocol,
    visible: bool,
    transport: TransportSelection,
}

impl Default for Builder {
    fn default() -> Self {
        Self {
            data_dir: None,
            namespace: None,
            window_label: "main".to_owned(),
            top_inset: 0.0,
            gps: true,
            protocol: GroupProtocol::Mls,
            visible: true,
            transport: TransportSelection::Rest(DEFAULT_ENDPOINT.to_owned()),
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

    pub fn group_protocol(mut self, protocol: GroupProtocol) -> Self {
        self.protocol = protocol;
        self
    }

    pub fn initially_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    #[cfg(feature = "rest-transport")]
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
            self.protocol,
        )?);
        runtime.attach(self.transport)?;

        app.wry_plugin(EguiBuilder::new(app.handle().clone()));
        let surface = FelraxSurface::start(
            app.handle(),
            &self.window_label,
            runtime.clone(),
            self.top_inset,
            self.visible,
        )?;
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
        protocol: GroupProtocol,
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
                protocol as u32,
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
                #[cfg(feature = "rest-transport")]
                {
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
                #[cfg(not(feature = "rest-transport"))]
                {
                    let _ = endpoint;
                    bail!("REST transport support is disabled")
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
}

impl FelraxSurface {
    fn start(
        app: &AppHandle<Wry>,
        label: &str,
        runtime: Arc<FelraxRuntime>,
        top_inset: f32,
        visible: bool,
    ) -> Result<Self> {
        let visibility = Arc::new(AtomicBool::new(visible));
        let context = Arc::new(Mutex::new(None));
        let surface = Self {
            visible: visibility.clone(),
            context: context.clone(),
        };
        let mut session = NativeSession {
            ui: None,
            runtime,
            top_inset,
        };
        app.start_controlled_egui_for_window_with_render_state(
            label,
            visibility.clone(),
            top_inset,
            Box::new(move |egui_ui, render_state| {
                if let Ok(mut slot) = context.lock() {
                    *slot = Some(egui_ui.ctx().clone());
                }
                if visibility.load(Ordering::Acquire) {
                    session.render(egui_ui, render_state);
                }
            }),
        )?;
        Ok(surface)
    }

    fn set_visible(&self, visible: bool) {
        self.visible.store(visible, Ordering::Release);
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
}

impl NativeSession {
    fn render(&mut self, ui: &mut egui::Ui, render_state: &egui_wgpu::RenderState) {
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
