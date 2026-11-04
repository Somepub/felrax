use eframe::egui::{Context, ViewportCommand};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuId, MenuItem},
};

const OPEN_ID: &str = "felrax.tray.open";
const EXIT_ID: &str = "felrax.tray.exit";
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../../desktop/assets/felrax-logo.png");

pub(crate) struct DesktopTray {
    _icon: TrayIcon,
    open_id: MenuId,
    exit_id: MenuId,
}

impl DesktopTray {
    pub(crate) fn create() -> Result<Self, String> {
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

        Ok(Self {
            _icon: tray,
            open_id: open.id().clone(),
            exit_id: exit.id().clone(),
        })
    }

    pub(crate) fn poll(&self, ctx: &Context) -> TrayAction {
        let mut action = TrayAction::None;

        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.open_id {
                action = TrayAction::Open;
            } else if event.id == self.exit_id {
                action = TrayAction::Exit;
            }
        }

        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                action = TrayAction::Open;
            }
        }

        match action {
            TrayAction::Open => {
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            TrayAction::Exit | TrayAction::None => {}
        }

        action
    }

    pub(crate) fn hide_on_close(&self, ctx: &Context) -> bool {
        if !ctx.input(|input| input.viewport().close_requested()) {
            return false;
        }

        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayAction {
    None,
    Open,
    Exit,
}

fn felrax_icon() -> Result<Icon, String> {
    let image = image::load_from_memory(TRAY_ICON_PNG)
        .map_err(|error| format!("decode Felrax tray icon: {error}"))?
        .to_rgba8();
    let image = image::imageops::resize(&image, 32, 32, image::imageops::FilterType::Lanczos3);
    Icon::from_rgba(image.into_raw(), 32, 32)
        .map_err(|error| format!("create Felrax tray icon: {error}"))
}
