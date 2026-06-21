use std::sync::Arc;

use parking_lot::RwLock;

use crate::map::{events::CoreEvent, state::OverlayHandle};

pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct MapDispatcher {
    overlay: OverlayHandle,
    wake: Arc<RwLock<Option<WakeFn>>>,
}

impl MapDispatcher {
    pub fn new(overlay: OverlayHandle) -> Self {
        Self {
            overlay,
            wake: Arc::new(RwLock::new(None)),
        }
    }

    pub fn set_wake(&self, wake: WakeFn) {
        *self.wake.write() = Some(wake);
    }

    pub fn send(&self, event: CoreEvent) {
        self.overlay.write().events.push_back(event);

        if let Some(wake) = self.wake.read().as_ref() {
            wake();
        }
    }
}
