//! Desktop tray handling for Felrax UI.

use eframe::egui::{Context, ViewportCommand};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

const OPEN_ID: &str = "felrax.tray.open";
const EXIT_ID: &str = "felrax.tray.exit";
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../../desktop/assets/felrax-logo.png");

pub(crate) struct DesktopTray {
    _icon: TrayIcon,
}

impl DesktopTray {
    pub(crate) fn create(ctx: &Context) -> Result<Self, String> {
        let open = MenuItem::with_id(OPEN_ID, "Open Felrax", true, None);
        let exit = MenuItem::with_id(EXIT_ID, "Exit Felrax", true, None);
        let menu = Menu::with_items(&[&open, &exit]).map_err(|error| error.to_string())?;
        let icon = felrax_icon()?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(true)
            .with_tooltip("Felrax")
            .with_icon(icon)
            .build()
            .map_err(|error| error.to_string())?;

        let open_id = open.id().clone();
        let exit_id = exit.id().clone();
        let menu_ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if event.id == exit_id {
                crate::request_shutdown();
            } else if event.id == open_id {
                crate::desktop_notifications::show_window(&menu_ctx);
            }
        }));

        let tray_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                crate::desktop_notifications::show_window(&tray_ctx);
            }
        }));

        Ok(Self { _icon: tray })
    }

    pub(crate) fn hide_on_close(&self, ctx: &Context) -> bool {
        if !ctx.input(|input| input.viewport().close_requested()) {
            return false;
        }

        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        crate::desktop_notifications::mark_window_hidden();
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        true
    }
}

fn felrax_icon() -> Result<Icon, String> {
    let image = image::load_from_memory(TRAY_ICON_PNG)
        .map_err(|error| format!("decode Felrax tray icon: {error}"))?
        .to_rgba8();
    let image = image::imageops::resize(&image, 32, 32, image::imageops::FilterType::Lanczos3);
    Icon::from_rgba(image.into_raw(), 32, 32)
        .map_err(|error| format!("create Felrax tray icon: {error}"))
}
