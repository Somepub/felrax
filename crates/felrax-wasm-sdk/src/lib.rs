#[cfg(target_arch = "wasm32")]
pub mod logging;
#[cfg(target_arch = "wasm32")]
pub mod map;
#[cfg(target_arch = "wasm32")]
pub mod network;
#[cfg(target_arch = "wasm32")]
pub mod plugin;

#[cfg(target_arch = "wasm32")]
pub use map::start_map;
#[cfg(target_arch = "wasm32")]
pub use network::start_network;
#[cfg(target_arch = "wasm32")]
pub use plugin::WasmPluginClient;
