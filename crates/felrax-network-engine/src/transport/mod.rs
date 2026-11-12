//! Native and WebAssembly transport implementations.

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
pub use wasm::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportCapabilities {
    pub ordered: bool,
    pub reliable: bool,
    pub history_backed: bool,
}

impl TransportCapabilities {
    pub const fn history_stream() -> Self {
        Self {
            ordered: true,
            reliable: true,
            history_backed: true,
        }
    }

    pub const fn best_effort() -> Self {
        Self {
            ordered: false,
            reliable: false,
            history_backed: false,
        }
    }
}
