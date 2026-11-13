//! Platform services used by the Felrax runtime.

#[cfg(target_arch = "wasm32")]
pub mod browser_file;
pub mod images;
pub mod keyboard;
pub mod margin;
pub mod tiles;
