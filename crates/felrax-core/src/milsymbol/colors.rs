//! Colors handling for the military symbol renderer.

pub(crate) use super::tables::{fill_palette, frame_palette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    Light,
    Medium,
    Dark,
}
