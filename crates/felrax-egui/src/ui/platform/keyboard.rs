use parking_lot::RwLock;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, Default)]
pub struct KeyboardState {
    pub text: String,
    pub selection: Range<usize>,
    pub composition: Option<Range<usize>>,
}

pub trait KeyboardHost: Send + Sync + 'static {
    fn inset_bottom_px(&self) -> u32;
    fn editing_active(&self) -> bool;
    fn activate(&self, key: &'static str, state: KeyboardState) -> Result<(), String>;
    fn show_keyboard(&self, key: &'static str) -> Result<(), String>;
    fn deactivate(&self) -> Result<(), String>;
    fn state(&self, key: &'static str) -> Option<KeyboardState>;
    fn update(&self, key: &'static str, state: KeyboardState) -> Result<(), String>;
}

static KEYBOARD_HOST: OnceLock<RwLock<Option<Arc<dyn KeyboardHost>>>> = OnceLock::new();

fn host_cell() -> &'static RwLock<Option<Arc<dyn KeyboardHost>>> {
    KEYBOARD_HOST.get_or_init(|| RwLock::new(None))
}

pub fn install_keyboard_host(host: Arc<dyn KeyboardHost>) {
    *host_cell().write() = Some(host);
}

pub fn clear_keyboard_host() {
    *host_cell().write() = None;
}

pub fn keyboard_host() -> Option<Arc<dyn KeyboardHost>> {
    host_cell().read().clone()
}

pub fn keyboard_inset_bottom_px() -> u32 {
    keyboard_host()
        .map(|host| host.inset_bottom_px())
        .unwrap_or(0)
}

pub fn keyboard_editing_active() -> bool {
    keyboard_host()
        .map(|host| host.editing_active())
        .unwrap_or(false)
}
