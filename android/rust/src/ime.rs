//! Android input method integration for editable Felrax fields.

mod callbacks;
mod connection;
mod editable;
mod host;
mod jni_view;
mod manager;
mod text;

pub use editable::AndroidImeEditableHandler;
pub use host::install as install_keyboard_host;
pub use manager::{
    init_global, keyboard_editing_active, keyboard_inset_bottom_px, keyboard_overlap_bottom_px,
    with_ime, AndroidImeContext,
};
