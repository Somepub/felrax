use crate::{ffi, last_error};
use anyhow::{anyhow, bail, Result};
use std::{
    error::Error,
    ffi::{c_void, CString},
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, RwLock,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub type TransportError = Box<dyn Error + Send + Sync + 'static>;
pub type TransportResult<T = ()> = std::result::Result<T, TransportError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum IngressSource {
    Stream = 0,
    History = 1,
    Cache = 2,
    Control = 3,
}

pub trait Transport: Send + Sync + 'static {
    fn id(&self) -> &str;
    fn start(&self, context: TransportContext) -> TransportResult;
    fn send(&self, envelope: &[u8]) -> TransportResult;
    fn stop(&self);
}

struct RuntimePointer(RwLock<*mut c_void>);

unsafe impl Send for RuntimePointer {}
unsafe impl Sync for RuntimePointer {}

#[derive(Clone)]
pub struct TransportContext {
    runtime: Arc<RuntimePointer>,
}

impl TransportContext {
    pub fn receive(&self, envelope: &[u8], source: IngressSource) -> Result<()> {
        if envelope.is_empty() {
            bail!("inbound envelope is empty");
        }
        self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_deliver_inbound(
                runtime,
                envelope.as_ptr(),
                envelope.len(),
                source as u32,
            )
        })
        .and_then(|accepted| accepted.then_some(()).ok_or_else(|| anyhow!(last_error())))
    }

    pub fn set_connected(&self, connected: bool, detail: &str) -> Result<()> {
        let detail = CString::new(detail)?;
        self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_set_transport_connected(runtime, connected, detail.as_ptr())
        })
        .and_then(|accepted| accepted.then_some(()).ok_or_else(|| anyhow!(last_error())))
    }

    pub fn report_replay(&self, active: bool, scanned: u64, total: u64) -> Result<()> {
        self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_report_replay_status(runtime, active, scanned, total)
        })
        .and_then(|accepted| accepted.then_some(()).ok_or_else(|| anyhow!(last_error())))
    }

    pub fn register_web_ui(&self, web_ui_id: &str, capabilities: &[String]) -> Result<()> {
        let web_ui_id = CString::new(web_ui_id)?;
        let capabilities = CString::new(serde_json::to_string(capabilities)?)?;
        self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_register_web_ui(runtime, web_ui_id.as_ptr(), capabilities.as_ptr())
        })
        .and_then(|accepted| accepted.then_some(()).ok_or_else(|| anyhow!(last_error())))
    }

    pub fn register_plugin(&self, plugin_id: &str, capabilities: &[String]) -> Result<()> {
        let plugin_id = CString::new(plugin_id)?;
        let capabilities = CString::new(serde_json::to_string(capabilities)?)?;
        self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_register_plugin(runtime, plugin_id.as_ptr(), capabilities.as_ptr())
        })
        .and_then(|accepted| accepted.then_some(()).ok_or_else(|| anyhow!(last_error())))
    }

    pub fn request(&self, request: &[u8]) -> Result<Vec<u8>> {
        let buffer = self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_request(runtime, request.as_ptr(), request.len())
        })?;
        take_buffer(buffer)
    }

    pub fn wait_event(&self, session_id: u64, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let buffer = self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_wait_event(
                runtime,
                session_id,
                timeout.as_millis().min(30_000) as u64,
            )
        })?;
        if buffer.data.is_null() {
            return Ok(None);
        }
        take_buffer(buffer).map(Some)
    }

    pub fn envelope_group_id(&self, envelope: &[u8]) -> Result<Option<Vec<u8>>> {
        const GROUP_ID_CAPACITY: usize = 32;
        let mut out = [0_u8; GROUP_ID_CAPACITY];
        let mut out_len = 0_usize;
        let result = unsafe {
            ffi::felrax_envelope_group_id(
                envelope.as_ptr(),
                envelope.len(),
                out.as_mut_ptr(),
                GROUP_ID_CAPACITY,
                &mut out_len,
            )
        };
        if result != 0 {
            bail!("envelope is not a Felrax envelope");
        }
        if out_len == 0 {
            return Ok(None);
        }
        Ok(Some(out[..out_len].to_vec()))
    }

    fn with_runtime<T>(&self, call: impl FnOnce(*mut c_void) -> T) -> Result<T> {
        let guard = self
            .runtime
            .0
            .read()
            .map_err(|_| anyhow!("Felrax runtime lock is poisoned"))?;
        if guard.is_null() {
            bail!("Felrax runtime has stopped");
        }
        Ok(call(*guard))
    }
}

fn take_buffer(buffer: ffi::Buffer) -> Result<Vec<u8>> {
    if buffer.data.is_null() {
        bail!(last_error());
    }
    let bytes = unsafe { std::slice::from_raw_parts(buffer.data, buffer.len).to_vec() };
    unsafe { ffi::felrax_buffer_free(buffer) };
    Ok(bytes)
}

pub(crate) struct RuntimeTransport {
    pointer: Arc<RuntimePointer>,
    binding: Mutex<Option<HostBinding>>,
}

impl RuntimeTransport {
    pub(crate) fn new(runtime: *mut c_void) -> Self {
        Self {
            pointer: Arc::new(RuntimePointer(RwLock::new(runtime))),
            binding: Mutex::new(None),
        }
    }

    pub(crate) fn raw(&self) -> Result<*mut c_void> {
        let guard = self
            .pointer
            .0
            .read()
            .map_err(|_| anyhow!("Felrax runtime lock is poisoned"))?;
        if guard.is_null() {
            bail!("Felrax runtime has stopped");
        }
        Ok(*guard)
    }

    pub(crate) fn attach_custom(&self, transport: Arc<dyn Transport>) -> Result<()> {
        if transport.id().trim().is_empty() {
            bail!("transport ID is empty");
        }
        let id = CString::new(transport.id())?;
        let runtime = self.raw()?;
        if !unsafe { ffi::felrax_runtime_attach_host_transport(runtime, id.as_ptr()) } {
            bail!(last_error());
        }
        let context = TransportContext {
            runtime: self.pointer.clone(),
        };
        if let Err(error) = transport.start(context.clone()) {
            unsafe { ffi::felrax_runtime_detach_host_transport(runtime) };
            return Err(anyhow!(error.to_string()));
        }
        if let Err(error) = context.set_connected(true, "started") {
            transport.stop();
            unsafe { ffi::felrax_runtime_detach_host_transport(runtime) };
            return Err(error);
        }
        let binding = match HostBinding::start(transport.clone(), context) {
            Ok(binding) => binding,
            Err(error) => {
                transport.stop();
                unsafe { ffi::felrax_runtime_detach_host_transport(runtime) };
                return Err(error);
            }
        };
        let mut slot = self
            .binding
            .lock()
            .map_err(|_| anyhow!("Felrax transport lock is poisoned"))?;
        if let Some(previous) = slot.replace(binding) {
            previous.stop();
        }
        Ok(())
    }

    pub(crate) fn stop(&self) {
        if let Ok(mut slot) = self.binding.lock() {
            if let Some(binding) = slot.take() {
                binding.stop();
            }
        }
        if let Ok(mut pointer) = self.pointer.0.write() {
            if !pointer.is_null() {
                unsafe {
                    ffi::felrax_runtime_detach_host_transport(*pointer);
                    ffi::felrax_runtime_stop(*pointer);
                }
                *pointer = ptr::null_mut();
            }
        }
    }
}

struct HostBinding {
    cancel: Arc<AtomicBool>,
    transport: Arc<dyn Transport>,
    worker: Option<JoinHandle<()>>,
}

impl HostBinding {
    fn start(transport: Arc<dyn Transport>, context: TransportContext) -> Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let worker_transport = transport.clone();
        let worker = thread::Builder::new()
            .name(format!("felrax-tauri-transport-{}", transport.id()))
            .spawn(move || outbound_loop(worker_transport, context, worker_cancel))?;
        Ok(Self {
            cancel,
            transport,
            worker: Some(worker),
        })
    }

    fn stop(mut self) {
        self.cancel.store(true, Ordering::Release);
        self.transport.stop();
        if self.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }
}

fn outbound_loop(
    transport: Arc<dyn Transport>,
    context: TransportContext,
    cancel: Arc<AtomicBool>,
) {
    while !cancel.load(Ordering::Acquire) {
        let Some(envelope) = wait_outbound(&context, 250) else {
            thread::sleep(Duration::from_millis(1));
            continue;
        };
        while !cancel.load(Ordering::Acquire) {
            match transport.send(&envelope) {
                Ok(()) => {
                    let _ = context.set_connected(true, "connected");
                    break;
                }
                Err(error) => {
                    log::warn!("Felrax transport {} send failed: {error}", transport.id());
                    let _ = context.set_connected(false, &error.to_string());
                    thread::sleep(Duration::from_millis(250));
                }
            }
        }
    }
}

fn wait_outbound(context: &TransportContext, timeout_ms: u64) -> Option<Vec<u8>> {
    let result = context.with_runtime(|runtime| {
        let mut data = ptr::null_mut();
        let mut len = 0;
        let status =
            unsafe { ffi::felrax_runtime_wait_outbound(runtime, timeout_ms, &mut data, &mut len) };
        (status, data, len)
    });
    let Ok((status, data, len)) = result else {
        return None;
    };
    if status == ffi::NO_MESSAGE {
        return None;
    }
    if status != ffi::OK || data.is_null() {
        log::warn!("Unable to read Felrax outbound envelope: {}", last_error());
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len).to_vec() };
    unsafe { ffi::felrax_free(data, len) };
    Some(bytes)
}
