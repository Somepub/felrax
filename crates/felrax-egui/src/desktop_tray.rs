//! Desktop tray handling for Felrax UI.

use eframe::egui::{Context, ViewportCommand};
use std::{
    cell::OnceCell,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tray_icon::{
    Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

const OPEN_ID: &str = "felrax.tray.open";
const EXIT_ID: &str = "felrax.tray.exit";
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../../desktop/assets/felrax-logo.png");
const REOPEN_POLL: Duration = Duration::from_millis(100);

static CLOSED_TO_TRAY: AtomicBool = AtomicBool::new(false);

thread_local! {
    static TRAY: OnceCell<Option<TrayIcon>> = const { OnceCell::new() };
}

pub(crate) fn ensure_tray() {
    TRAY.with(|tray| {
        tray.get_or_init(|| {
            create_tray()
                .inspect_err(|error| log::warn!("Desktop tray is unavailable: {error}"))
                .ok()
        });
    });
}

pub(crate) fn hide_on_close(ctx: &Context) -> bool {
    let has_tray = TRAY.with(|tray| tray.get().is_some_and(Option::is_some));
    if !has_tray || !ctx.input(|input| input.viewport().close_requested()) {
        return false;
    }

    crate::desktop_notifications::mark_window_hidden();
    if is_wayland() {
        CLOSED_TO_TRAY.store(true, Ordering::Release);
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
    while !crate::shutdown_requested() {
        if crate::show_window_requested() {
            return true;
        }
        std::thread::sleep(REOPEN_POLL);
    }
    false
}

/// winit cannot hide a Wayland window, so it is destroyed and recreated instead.
fn is_wayland() -> bool {
    cfg!(target_os = "linux")
        && ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
            .into_iter()
            .any(|var| std::env::var_os(var).is_some_and(|value| !value.is_empty()))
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
