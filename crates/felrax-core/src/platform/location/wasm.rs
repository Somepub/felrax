//! Browser location service composition for the WebAssembly target.

use super::{LocationProvider, providers::BrowserLocationProvider};
use crate::dispatcher::DispatcherHandle;
use std::sync::Arc;

pub(super) fn create_provider(dispatcher: DispatcherHandle) -> Arc<dyn LocationProvider> {
    Arc::new(BrowserLocationProvider::new(dispatcher))
}
