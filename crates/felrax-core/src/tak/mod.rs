//! Module definitions for tak components.

mod cot;

#[derive(Debug, Clone)]
pub struct TakOutboundMessage {
    pub cot: String,
    pub server_ids: Option<Vec<String>>,
    pub group_name: Option<String>,
    pub all_active_groups: bool,
}

mod import;

#[cfg(not(target_arch = "wasm32"))]
mod groups;

#[cfg(not(target_arch = "wasm32"))]
mod transport;

pub use cot::*;

pub use import::{TakServerImport, import_tak_file};

#[cfg(not(target_arch = "wasm32"))]
pub use transport::TakServerManager;
