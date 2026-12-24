use super::LocationSettings;

#[cfg(not(target_arch = "wasm32"))]
use std::{
    sync::{Mutex, mpsc},
    thread::{self, JoinHandle},
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocationEndpoints {
    pub gpsd_address: String,
    pub serial_port: String,
    pub serial_baud_rate: u32,
    pub radio_port: u16,
    pub location_api_url: String,
}

pub trait LocationProvider: Send + Sync {
    fn configure_endpoints(&self, endpoints: &LocationEndpoints);
    fn apply_settings(&self, settings: LocationSettings);
    fn start_updates(&self) -> Result<(), String>;
    fn stop_updates(&self) -> Result<(), String>;
}

/// Owns the worker thread used by a streaming location provider.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct LocationProviderWorker {
    state: Mutex<Option<WorkerState>>,
}

#[cfg(not(target_arch = "wasm32"))]
struct WorkerState {
    stop: mpsc::Sender<()>,
    thread: JoinHandle<()>,
}

#[cfg(not(target_arch = "wasm32"))]
impl LocationProviderWorker {
    pub(crate) const fn new() -> Self {
        Self {
            state: Mutex::new(None),
        }
    }

    pub(crate) fn is_running(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .is_some_and(|state| !state.thread.is_finished())
    }

    pub(crate) fn start(
        &self,
        name: &'static str,
        run: impl FnOnce(mpsc::Receiver<()>) + Send + 'static,
    ) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state
            .as_ref()
            .is_some_and(|state| !state.thread.is_finished())
        {
            return Ok(());
        }
        if let Some(finished) = state.take() {
            let _ = finished.thread.join();
        }

        let (stop, stop_rx) = mpsc::channel();
        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || run(stop_rx))
            .map_err(|error| format!("Unable to start {name} location provider: {error}"))?;
        *state = Some(WorkerState { stop, thread });
        Ok(())
    }

    pub(crate) fn stop(&self) -> Result<(), String> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        let Some(state) = state else {
            return Ok(());
        };

        let _ = state.stop.send(());
        state
            .thread
            .join()
            .map_err(|_| "Location provider worker panicked".to_owned())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for LocationProviderWorker {
    fn default() -> Self {
        Self::new()
    }
}
