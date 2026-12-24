//! Tray actions and desktop window lifecycle.

use crate::desktop_notifications::mark_window_hidden;
use eframe::egui::{Context, ViewportCommand};
use std::{
    cell::{OnceCell, RefCell},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};
use tray_icon::{
    Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

const OPEN_ID: &str = "felrax.tray.open";
const EXIT_ID: &str = "felrax.tray.exit";
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../felrax-core/assets/imgs/felrax-logo.png");

static CLOSED_TO_TRAY: AtomicBool = AtomicBool::new(false);
static WAYLAND_WINDOW: AtomicBool = AtomicBool::new(false);
static CLOSE_STARTED: parking_lot::Mutex<Option<Instant>> = parking_lot::Mutex::new(None);

pub fn set_wayland_window(is_wayland: bool) {
    WAYLAND_WINDOW.store(is_wayland, Ordering::Release);
}

pub(crate) fn window_closed_to_tray() -> bool {
    CLOSED_TO_TRAY.load(Ordering::Acquire)
}

pub(crate) fn mark_window_closed_to_tray() {
    CLOSED_TO_TRAY.store(true, Ordering::Release);
}

pub(crate) fn mark_window_open() {
    CLOSED_TO_TRAY.store(false, Ordering::Release);
}

thread_local! {
    static TRAY: RefCell<OnceCell<Option<TrayIcon>>> = const { RefCell::new(OnceCell::new()) };
}

pub(crate) fn ensure_tray() {
    TRAY.with_borrow(|tray| {
        tray.get_or_init(|| {
            create_tray()
                .inspect_err(|error| log::warn!("Desktop tray is unavailable: {error}"))
                .ok()
        });
    });
}

pub fn shutdown_tray() {
    // The Linux tray waits on async-io, which needs its thread-local state during drop.
    drop(TRAY.take());
}

pub(crate) fn hide_on_close(ctx: &Context) -> bool {
    let has_tray = TRAY.with_borrow(|tray| tray.get().is_some_and(Option::is_some));
    if !has_tray || !ctx.input(|input| input.viewport().close_requested()) {
        return false;
    }

    mark_window_hidden();
    if WAYLAND_WINDOW.load(Ordering::Acquire) {
        // Let this window close so the tray can recreate it on Wayland.
        *CLOSE_STARTED.lock() = Some(Instant::now());
        crate::clear_window_context();
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        return false;
    }
    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    true
}

/// Wait while the window is closed to the tray. Returns `true` when it should be reopened.
pub fn wait_for_window_reopen() -> bool {
    if !CLOSED_TO_TRAY.swap(false, Ordering::AcqRel) {
        return false;
    }
    if let Some(started) = CLOSE_STARTED.lock().take() {
        log::info!(
            "Desktop window closed to tray in {}ms",
            started.elapsed().as_millis()
        );
    }
    crate::wait_for_show_or_shutdown()
}

fn create_tray() -> Result<TrayIcon, String> {
    let open = MenuItem::with_id(OPEN_ID, "Open Felrax", true, None);
    let exit = MenuItem::with_id(EXIT_ID, "Exit Felrax", true, None);
    let menu = Menu::with_items(&[&open, &exit]).map_err(|error| error.to_string())?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(true)
        .with_tooltip("Felrax")
        .with_icon(felrax_icon()?)
        .build()
        .map_err(|error| error.to_string())?;

    let open_id = open.id().clone();
    let exit_id = exit.id().clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == exit_id {
            crate::request_shutdown();
        } else if event.id == open_id {
            crate::request_show_main_window();
        }
    }));

    TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
        let open = matches!(event, TrayIconEvent::DoubleClick { .. })
            || cfg!(target_os = "linux")
                && matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        ..
                    }
                );
        if open {
            crate::request_show_main_window();
        }
    }));

    Ok(tray)
}

fn felrax_icon() -> Result<Icon, String> {
    let image = image::load_from_memory(TRAY_ICON_PNG)
        .map_err(|error| format!("decode Felrax tray icon: {error}"))?
        .to_rgba8();
    let image = image::imageops::resize(&image, 32, 32, image::imageops::FilterType::Lanczos3);
    Icon::from_rgba(image.into_raw(), 32, 32)
        .map_err(|error| format!("create Felrax tray icon: {error}"))
}
