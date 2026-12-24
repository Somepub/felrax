//! Keyboard handling for platform-specific UI adapters.

use parking_lot::RwLock;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, Default)]
/// Text and cursor state exchanged with a platform keyboard host.
pub struct KeyboardState {
    /// Current UTF-8 text value.
    pub text: String,
    /// Selected byte range in `text`.
    pub selection: Range<usize>,
    /// Active input composition byte range in `text`, if any.
    pub composition: Option<Range<usize>>,
}

/// Platform callbacks used by Felrax text fields to control a native keyboard.
pub trait KeyboardHost: Send + Sync + 'static {
    /// Return the keyboard inset in physical screen pixels.
    fn inset_bottom_px(&self) -> u32;
    /// Return whether a text field currently owns keyboard input.
    fn editing_active(&self) -> bool;
    /// Begin editing `key` with the supplied text and selection state.
    fn activate(&self, key: &'static str, state: KeyboardState) -> Result<(), String>;
    /// Ask the platform to show the keyboard for `key`.
    fn show_keyboard(&self, key: &'static str) -> Result<(), String>;
    /// End the active editing session.
    fn deactivate(&self) -> Result<(), String>;
    /// Read current text and selection state for `key`.
    fn state(&self, key: &'static str) -> Option<KeyboardState>;
    /// Replace current text and selection state for `key`.
    fn update(&self, key: &'static str, state: KeyboardState) -> Result<(), String>;
}

static KEYBOARD_HOST: OnceLock<RwLock<Option<Arc<dyn KeyboardHost>>>> = OnceLock::new();
static PLATFORM_SAFE_INSETS_PX: OnceLock<RwLock<[u32; 4]>> = OnceLock::new();

fn host_cell() -> &'static RwLock<Option<Arc<dyn KeyboardHost>>> {
    KEYBOARD_HOST.get_or_init(|| RwLock::new(None))
}

/// Install the platform keyboard callbacks used by Felrax text fields.
pub fn install_keyboard_host(host: Arc<dyn KeyboardHost>) {
    *host_cell().write() = Some(host);
}

/// Remove the installed platform keyboard callbacks.
pub fn clear_keyboard_host() {
    *host_cell().write() = None;
    set_platform_safe_insets_px([0; 4]);
}

/// Return the installed platform keyboard callbacks, if any.
pub fn keyboard_host() -> Option<Arc<dyn KeyboardHost>> {
    host_cell().read().clone()
}

/// Return the native keyboard inset in physical pixels, or zero without a host.
pub fn keyboard_inset_bottom_px() -> u32 {
    keyboard_host()
        .map(|host| host.inset_bottom_px())
        .unwrap_or(0)
}

/// The array order is left, top, right, bottom.
pub fn set_platform_safe_insets_px(insets: [u32; 4]) {
    *PLATFORM_SAFE_INSETS_PX
        .get_or_init(|| RwLock::new([0; 4]))
        .write() = insets;
}

/// The array order is left, top, right, bottom.
pub fn platform_safe_insets_px() -> [u32; 4] {
    *PLATFORM_SAFE_INSETS_PX
        .get_or_init(|| RwLock::new([0; 4]))
        .read()
}

/// Return whether the native keyboard host reports an active editing session.
pub fn keyboard_editing_active() -> bool {
    keyboard_host()
        .map(|host| host.editing_active())
        .unwrap_or(false)
}
