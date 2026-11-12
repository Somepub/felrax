//! Transport integration for the Tauri plugin.

use crate::{ffi, last_error};
use anyhow::{Result, anyhow, bail};
use std::{
    collections::VecDeque,
    error::Error,
    ffi::{CString, c_void},
    ptr,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Error returned by a custom Tauri transport.
pub type TransportError = Box<dyn Error + Send + Sync + 'static>;
/// Result returned by custom Tauri transport operations.
pub type TransportResult<T = ()> = std::result::Result<T, TransportError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
/// Describes where an inbound envelope came from.
pub enum IngressSource {
    /// Received from the live stream.
    Stream = 0,
    /// Read from retained server history.
    History = 1,
    /// Restored from the local replay cache.
    Cache = 2,
    /// Transport or replay control data.
    Control = 3,
}

/// Transport contract used by the Tauri plugin to exchange envelopes with a server.
pub trait Transport: Send + Sync + 'static {
    /// Return the stable identifier for this transport instance.
    fn id(&self) -> &str;
    /// Start the transport and retain the runtime context for callbacks.
    fn start(&self, context: TransportContext) -> TransportResult;
    /// Send an encoded envelope to the remote transport endpoint.
    ///
    /// Retry scheduling may interleave other envelopes, so callers must not
    /// assume strict FIFO ordering across failed sends.
    fn send(&self, envelope: &[u8]) -> TransportResult;

    /// Decide whether a failed send should be retried. Defaults to `true`.
    fn is_retryable(&self, _error: &TransportError) -> bool {
        true
    }

    /// Stop the transport and release resources acquired by [`Transport::start`].
    ///
    /// Unblock active sends so the host can join its worker during shutdown.
    fn stop(&self);
}

struct RuntimePointer(RwLock<*mut c_void>);

unsafe impl Send for RuntimePointer {}
unsafe impl Sync for RuntimePointer {}

#[derive(Clone)]
/// Callbacks a custom transport uses to deliver data and status to Felrax.
pub struct TransportContext {
    runtime: Arc<RuntimePointer>,
}

impl TransportContext {
    /// Deliver an encoded envelope to Felrax with its source metadata.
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

    /// Update connection state and provide a human-readable status detail.
    pub fn set_connected(&self, connected: bool, detail: &str) -> Result<()> {
        let detail = CString::new(detail)?;
        self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_set_transport_connected(runtime, connected, detail.as_ptr())
        })
        .and_then(|accepted| accepted.then_some(()).ok_or_else(|| anyhow!(last_error())))
    }

    /// Report progress for retained history replay.
    pub fn report_replay(&self, active: bool, scanned: u64, total: u64) -> Result<()> {
        self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_report_replay_status(runtime, active, scanned, total)
        })
        .and_then(|accepted| accepted.then_some(()).ok_or_else(|| anyhow!(last_error())))
    }

    /// Register a trusted web UI and the capabilities it may request.
    pub fn register_web_ui(&self, web_ui_id: &str, capabilities: &[String]) -> Result<()> {
        let web_ui_id = CString::new(web_ui_id)?;
        let capabilities = CString::new(serde_json::to_string(capabilities)?)?;
        self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_register_web_ui(runtime, web_ui_id.as_ptr(), capabilities.as_ptr())
        })
        .and_then(|accepted| accepted.then_some(()).ok_or_else(|| anyhow!(last_error())))
    }

    /// Register a trusted plugin and the capabilities it may request.
    pub fn register_plugin(&self, plugin_id: &str, capabilities: &[String]) -> Result<()> {
        let plugin_id = CString::new(plugin_id)?;
        let capabilities = CString::new(serde_json::to_string(capabilities)?)?;
        self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_register_plugin(runtime, plugin_id.as_ptr(), capabilities.as_ptr())
        })
        .and_then(|accepted| accepted.then_some(()).ok_or_else(|| anyhow!(last_error())))
    }

    /// Send a JSON command to Felrax and return its JSON response.
    pub fn request(&self, request: &[u8]) -> Result<Vec<u8>> {
        let buffer = self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_request(runtime, request.as_ptr(), request.len())
        })?;
        take_buffer(buffer)
    }

    /// Wait for a plugin event for at most `timeout`.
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

    /// Wait for a notification for at most `timeout`.
    pub fn wait_notification(&self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let buffer = self.with_runtime(|runtime| unsafe {
            ffi::felrax_runtime_wait_notification(runtime, timeout.as_millis().min(30_000) as u64)
        })?;
        if buffer.data.is_null() {
            return Ok(None);
        }
        take_buffer(buffer).map(Some)
    }

    /// Read the group identifier from an encoded Felrax envelope.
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

    pub(crate) fn context(&self) -> TransportContext {
        TransportContext {
            runtime: self.pointer.clone(),
        }
    }

    /// Read the pointer without retaining its lock guard beyond this call.
    ///
    /// Callers must coordinate runtime teardown themselves. Prefer context
    /// operations that retain the read guard for the duration of the SDK call.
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
        let context = self.context();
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
        if let Ok(mut slot) = self.binding.lock()
            && let Some(binding) = slot.take()
        {
            binding.stop();
        }
        if let Ok(mut pointer) = self.pointer.0.write()
            && !pointer.is_null()
        {
            unsafe {
                ffi::felrax_runtime_detach_host_transport(*pointer);
                ffi::felrax_runtime_stop(*pointer);
            }
            *pointer = ptr::null_mut();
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
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

const OUTBOUND_POLL: Duration = Duration::from_millis(100);
const INITIAL_RETRY_DELAY: Duration = Duration::from_millis(250);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(10);
const MAX_PENDING_OUTBOUND: usize = 1_024;

struct PendingOutbound {
    envelope: Vec<u8>,
    attempts: u32,
    retry_at: Instant,
}

fn outbound_loop(
    transport: Arc<dyn Transport>,
    context: TransportContext,
    cancel: Arc<AtomicBool>,
) {
    let mut pending: VecDeque<PendingOutbound> = VecDeque::new();
    let mut connected = true;

    while !cancel.load(Ordering::Acquire) {
        if let Some(index) = pending
            .iter()
            .position(|item| item.retry_at <= Instant::now())
        {
            let mut item = pending
                .remove(index)
                .expect("pending outbound index must remain valid");
            match transport.send(&item.envelope) {
                Ok(()) => {
                    set_connection_state(&context, &mut connected, true, "connected");
                }
                Err(error) if transport.is_retryable(&error) => {
                    item.attempts = item.attempts.saturating_add(1);
                    item.retry_at = Instant::now() + retry_delay(item.attempts);
                    log_retry_failure(&*transport, &error, item.attempts);
                    set_connection_state(&context, &mut connected, false, &error.to_string());
                    pending.push_back(item);
                }
                Err(error) => {
                    log::error!(
                        "Felrax transport {} dropped an outbound envelope after a permanent send failure: {error}",
                        transport.id()
                    );
                    set_connection_state(&context, &mut connected, false, &error.to_string());
                }
            }
            continue;
        }

        if pending.len() >= MAX_PENDING_OUTBOUND {
            wait_for_cancel(&cancel, next_retry_wait(&pending));
            continue;
        }

        let timeout = next_retry_wait(&pending).min(OUTBOUND_POLL);
        let timeout_ms = timeout.as_millis().max(1) as u64;
        let Some(envelope) = wait_outbound(&context, timeout_ms) else {
            continue;
        };

        match transport.send(&envelope) {
            Ok(()) => {
                set_connection_state(&context, &mut connected, true, "connected");
            }
            Err(error) if transport.is_retryable(&error) => {
                let attempts = 1;
                log_retry_failure(&*transport, &error, attempts);
                set_connection_state(&context, &mut connected, false, &error.to_string());
                pending.push_back(PendingOutbound {
                    envelope,
                    attempts,
                    retry_at: Instant::now() + retry_delay(attempts),
                });
            }
            Err(error) => {
                log::error!(
                    "Felrax transport {} dropped an outbound envelope after a permanent send failure: {error}",
                    transport.id()
                );
                set_connection_state(&context, &mut connected, false, &error.to_string());
            }
        }
    }
}

fn retry_delay(attempts: u32) -> Duration {
    let shift = attempts.saturating_sub(1).min(6);
    let multiplier = 1_u32 << shift;
    INITIAL_RETRY_DELAY
        .checked_mul(multiplier)
        .unwrap_or(MAX_RETRY_DELAY)
        .min(MAX_RETRY_DELAY)
}

fn next_retry_wait(pending: &VecDeque<PendingOutbound>) -> Duration {
    let now = Instant::now();
    pending
        .iter()
        .map(|item| {
            if item.retry_at <= now {
                Duration::ZERO
            } else {
                item.retry_at.duration_since(now)
            }
        })
        .min()
        .unwrap_or(OUTBOUND_POLL)
}

fn wait_for_cancel(cancel: &AtomicBool, duration: Duration) {
    let deadline = Instant::now() + duration;
    while !cancel.load(Ordering::Acquire) {
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(25)));
    }
}

fn set_connection_state(
    context: &TransportContext,
    connected: &mut bool,
    next: bool,
    detail: &str,
) {
    if *connected == next {
        return;
    }
    if context.set_connected(next, detail).is_ok() {
        *connected = next;
    }
}

fn log_retry_failure(transport: &dyn Transport, error: &TransportError, attempts: u32) {
    if attempts == 1 || attempts.is_power_of_two() {
        log::warn!(
            "Felrax transport {} send failed; retrying attempt {attempts}: {error}",
            transport.id()
        );
    } else {
        log::debug!(
            "Felrax transport {} send failed; retrying attempt {attempts}: {error}",
            transport.id()
        );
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
