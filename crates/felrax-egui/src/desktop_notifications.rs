//! Desktop notifications handling for Felrax UI.

use felrax_core::platform::try_get_platform_context;

use eframe::egui::{Context, ViewportCommand};
use felrax_core::notifications::{NotificationCenterHandle, NotificationEvent};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const CHANNEL_POLL: Duration = Duration::from_millis(100);
static WINDOW_HIDDEN: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
const WINDOWS_APP_USER_MODEL_ID: &str = "Somepub.Felrax";

pub(crate) struct DesktopNotificationService {
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl DesktopNotificationService {
    pub(crate) fn start(
        receiver: crossbeam_channel::Receiver<NotificationEvent>,
        egui_ctx: Context,
        notifications: NotificationCenterHandle,
    ) -> Self {
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_stopping = stopping.clone();
        let worker_ctx = egui_ctx;
        let worker_notifications = notifications;
        let worker = thread::Builder::new()
            .name("felrax-desktop-notifications".to_owned())
            .spawn(move || {
                log::info!("Desktop notification listener started");
                while !worker_stopping.load(Ordering::Acquire) {
                    worker_notifications
                        .set_app_foreground(is_window_available(&worker_ctx));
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
                    if is_window_available(&worker_ctx) {
                        log::debug!(
                            "Skipping system notification because Felrax is focused kind={} title={:?}",
                            event.kind.settings_label(),
                            event.title
                        );
                    } else {
                        show_notification(&event, &worker_ctx);
                    }
                }
            })
            .map_err(|error| {
                log::error!("Unable to start desktop notification worker: {error}");
            })
            .ok();

        Self { stopping, worker }
    }
}

impl Drop for DesktopNotificationService {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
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

pub(crate) fn is_window_available(ctx: &Context) -> bool {
    if WINDOW_HIDDEN.load(Ordering::Acquire) {
        return false;
    }
    ctx.input(|input| {
        let viewport = input.viewport();
        // egui/winit focus can be unknown or stale on Linux window managers.
        // A visible, non-minimized Felrax window is already available to the user,
        // so don't raise a system notification over it.
        viewport.minimized != Some(true) && viewport.visible() != Some(false)
    })
}

fn show_notification(event: &NotificationEvent, egui_ctx: &Context) {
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
            let ctx = egui_ctx.clone();
            if let Err(error) = thread::Builder::new()
                .name("felrax-notification-activation".to_owned())
                .spawn(move || {
                    if let Err(error) =
                        handle.wait_for_response(|response: &notify_rust::NotificationResponse| {
                            if response.is_default_action() {
                                log::info!("Desktop notification activated; focusing Felrax");
                                show_window(&ctx);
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
