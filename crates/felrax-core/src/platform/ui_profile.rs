//! Ui profile handling for platform services.

use std::sync::atomic::{AtomicU8, Ordering};

const UNSET: u8 = 0;
const COMPACT: u8 = 1;
const REGULAR: u8 = 2;

static OVERRIDE: AtomicU8 = AtomicU8::new(UNSET);
static EMBEDDED_HOST: AtomicU8 = AtomicU8::new(0);

pub const EMBEDDED_MAP_RENDER_SCALE: f32 = 0.8;

#[cfg(target_os = "android")]
const PLATFORM_DEFAULT_COMPACT: bool = true;

#[cfg(not(target_os = "android"))]
const PLATFORM_DEFAULT_COMPACT: bool = false;

pub fn compact_ui() -> bool {
    match OVERRIDE.load(Ordering::Relaxed) {
        COMPACT => return true,
        REGULAR => return false,
        _ => {}
    }

    let compact = detect_compact();
    OVERRIDE.store(if compact { COMPACT } else { REGULAR }, Ordering::Relaxed);
    compact
}

pub fn set_compact_ui(compact: bool) {
    OVERRIDE.store(if compact { COMPACT } else { REGULAR }, Ordering::Relaxed);
}

pub fn reset_compact_ui() {
    OVERRIDE.store(UNSET, Ordering::Relaxed);
}

pub fn embedded_host() -> bool {
    EMBEDDED_HOST.load(Ordering::Relaxed) != 0
}

pub fn embedded_map_render_scale() -> f32 {
    if embedded_host() {
        EMBEDDED_MAP_RENDER_SCALE
    } else {
        1.0
    }
}

pub fn map_render_target_scale() -> f32 {
    #[cfg(target_os = "android")]
    {
        EMBEDDED_MAP_RENDER_SCALE
    }
    #[cfg(not(target_os = "android"))]
    {
        1.0
    }
}

pub fn map_drawing_stroke_scale() -> f32 {
    #[cfg(target_os = "android")]
    {
        0.5
    }
    #[cfg(not(target_os = "android"))]
    {
        1.0
    }
}

pub fn set_embedded_host(embedded: bool) {
    EMBEDDED_HOST.store(embedded as u8, Ordering::Relaxed);
}

#[cfg(not(target_arch = "wasm32"))]
fn detect_compact() -> bool {
    PLATFORM_DEFAULT_COMPACT
}

#[cfg(target_arch = "wasm32")]
fn detect_compact() -> bool {
    if PLATFORM_DEFAULT_COMPACT {
        return true;
    }

    if let Some(requested) = query_override() {
        return requested;
    }

    let Some(window) = web_sys::window() else {
        return false;
    };
    let agent = window.navigator().user_agent().unwrap_or_default();

    agent.contains("Android") || agent.contains("iPhone") || agent.contains("iPad")
}

#[cfg(target_arch = "wasm32")]
fn query_override() -> Option<bool> {
    let search = web_sys::window()?.location().search().ok()?;
    let params = web_sys::UrlSearchParams::new_with_str(&search).ok()?;
    let value = params.get("compact")?;

    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" | "compact" | "android" => Some(true),
        "0" | "false" | "no" | "off" | "desktop" => Some(false),
        _ => None,
    }
}
