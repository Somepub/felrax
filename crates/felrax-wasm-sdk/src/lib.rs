#[cfg(target_arch = "wasm32")]
pub mod map;

#[cfg(target_arch = "wasm32")]
pub use map::start_map;
