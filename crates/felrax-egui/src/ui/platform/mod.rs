//! Platform services used by the Felrax runtime.

pub mod images;
pub mod keyboard;
pub mod margin;
pub mod tiles;

#[cfg(target_arch = "wasm32")]
pub mod browser_file;
