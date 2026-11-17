//! Desktop notifications handling for Felrax UI.

use felrax_core::platform::try_get_platform_context;

use eframe::egui::{Context, ViewportCommand};
use felrax_core::notifications::{NotificationCenterHandle, NotificationEvent};
use std::{
    sync::{
        Once,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

const CHANNEL_POLL: Duration = Duration::from_millis(100);
static WINDOW_HIDDEN: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
const WINDOWS_APP_USER_MODEL_ID: &str = "Somepub.Felrax";

pub(crate) fn start_desktop_notifications(notifications: &NotificationCenterHandle) {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let receiver = notifications.subscribe();
        let notifications = notifications.clone();
        if let Err(error) = thread::Builder::new()
            .name("felrax-desktop-notifications".to_owned())
            .spawn(move || listen(&receiver, &notifications))
        {
            log::error!("Unable to start desktop notification worker: {error}");
        }
    });
}

fn listen(
    receiver: &crossbeam_channel::Receiver<NotificationEvent>,
    notifications: &NotificationCenterHandle,
) {
    log::info!("Desktop notification listener started");
    loop {
        notifications.set_app_foreground(is_window_available());
        let event = match receiver.recv_timeout(CHANNEL_POLL) {
            Ok(event) => event,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                log::warn!("Desktop notification listener disconnected");
                break;
            }
        };
        log::debug!(
            "Desktop notification received kind={} title={:?}",
            event.kind.settings_label(),
            event.title
        );
        if is_window_available() {
            log::debug!(
                "Skipping system notification because Felrax is focused kind={} title={:?}",
                event.kind.settings_label(),
                event.title
            );
        } else {
            show_notification(&event);
        }
    }
}

pub(crate) fn show_window(ctx: &Context) {
    WINDOW_HIDDEN.store(false, Ordering::Release);
    set_notification_foreground(false);
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    #[cfg(target_os = "windows")]
    ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
    ctx.request_repaint();
}

#[cfg(feature = "desktop-tray")]
pub(crate) fn mark_window_hidden() {
    WINDOW_HIDDEN.store(true, Ordering::Release);
    set_notification_foreground(false);
}

fn set_notification_foreground(foreground: bool) {
    if let Some(context) = try_get_platform_context() {
        context.notifications.set_app_foreground(foreground);
    }
}

pub(crate) fn is_window_available() -> bool {
    if WINDOW_HIDDEN.load(Ordering::Acquire) {
        return false;
    }
    let Some(ctx) = crate::window_context() else {
        return false;
    };
    ctx.input(|input| {
        let viewport = input.viewport();
        // egui/winit focus can be unknown or stale on Linux window managers.
        // A visible, non-minimized Felrax window is already available to the user,
        // so don't raise a system notification over it.
        viewport.minimized != Some(true) && viewport.visible() != Some(false)
    })
}

fn show_notification(event: &NotificationEvent) {
    let icon = notification_icon();
    let mut notification = notify_rust::Notification::new();
    notification
        .appname("Felrax")
        .summary(&event.title)
        .body(&event.body)
        .icon(&icon);
    #[cfg(target_os = "windows")]
    notification.app_id(WINDOWS_APP_USER_MODEL_ID);

    #[cfg(target_os = "windows")]
    log::info!(
        "Submitting desktop notification kind={} title={:?} app_id={}",
        event.kind.settings_label(),
        event.title,
        WINDOWS_APP_USER_MODEL_ID
    );
    #[cfg(not(target_os = "windows"))]
    log::info!(
        "Submitting desktop notification kind={} title={:?}",
        event.kind.settings_label(),
        event.title
    );
    match notification.show() {
        Ok(handle) => {
            log::info!(
                "Desktop notification submitted kind={} title={:?}",
                event.kind.settings_label(),
                event.title
            );
            if let Err(error) = thread::Builder::new()
                .name("felrax-notification-activation".to_owned())
                .spawn(move || {
                    if let Err(error) =
                        handle.wait_for_response(|response: &notify_rust::NotificationResponse| {
                            if response.is_default_action() {
                                log::info!("Desktop notification activated; focusing Felrax");
                                crate::request_show_main_window();
                            }
                        })
                    {
                        log::debug!("Unable to receive Felrax notification response: {error}");
                    }
                })
            {
                log::warn!("Unable to listen for Felrax notification clicks: {error}");
            }
        }
        Err(error) => log::warn!(
            "Unable to show Felrax desktop notification kind={} title={:?}: {error}",
            event.kind.settings_label(),
            event.title
        ),
    }
}

fn notification_icon() -> String {
    #[cfg(target_os = "linux")]
    {
        let icon_paths = std::env::current_exe()
            .ok()
            .and_then(|executable| executable.parent().map(std::path::Path::to_path_buf))
            .map(|executable_dir| {
                [
                    executable_dir.join("felrax.png"),
                    executable_dir.join("../share/icons/hicolor/256x256/apps/felrax.png"),
                ]
            });

        if let Some(icon_path) = icon_paths
            .into_iter()
            .flatten()
            .find(|path| path.is_file())
            .and_then(|path| path.canonicalize().ok())
        {
            return icon_path.to_string_lossy().into_owned();
        }
    }

    "felrax".to_owned()
}
