//! Notifications panel for application panels.

use crate::ui::components::ActionButtonSpec;
use crate::ui::{
    components::{ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, PanelShell, UiIcon},
    state::UiStateHandle,
};
use crossbeam_channel::RecvTimeoutError;
use eframe::egui::{Align, CornerRadius, Frame, Id, Layout, Margin, RichText, ScrollArea, Ui};
use felrax_core::notifications::{NotificationCenterHandle, NotificationEvent};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const RECEIVER_POLL: Duration = Duration::from_millis(250);

pub struct NotificationsPanel {
    menu_state: UiStateHandle,
    notifications: NotificationCenterHandle,
    history_revision: u64,
    stopping: Arc<AtomicBool>,
    receiver_thread: Option<JoinHandle<()>>,
    events: VecDeque<NotificationEvent>,
}

impl NotificationsPanel {
    pub fn new(
        menu_state: UiStateHandle,
        notifications: NotificationCenterHandle,
        egui_ctx: eframe::egui::Context,
    ) -> Self {
        let (receiver, snapshot) = notifications.subscribe_with_history();
        menu_state.write().unread_notifications = snapshot.unread;
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_stopping = stopping.clone();
        let receiver_thread = thread::Builder::new()
            .name("felrax-in-app-notifications".to_owned())
            .spawn(move || {
                while !worker_stopping.load(Ordering::Acquire) {
                    match receiver.recv_timeout(RECEIVER_POLL) {
                        Ok(_) => egui_ctx.request_repaint(),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .map_err(|error| log::error!("Unable to start notification inbox listener: {error}"))
            .ok();

        Self {
            menu_state,
            notifications,
            history_revision: snapshot.revision,
            stopping,
            receiver_thread,
            events: snapshot.events.into(),
        }
    }

    pub(crate) fn poll(&mut self) {
        if let Some(snapshot) = self
            .notifications
            .inbox_snapshot_since(self.history_revision)
        {
            self.history_revision = snapshot.revision;
            self.events = snapshot.events.into();
            self.menu_state.write().unread_notifications = snapshot.unread;
        }
    }

    pub(crate) fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().show_notifications {
            return;
        }

        self.notifications.mark_inbox_read();
        self.menu_state.write().unread_notifications = 0;
        let count = self.events.len();
        let mut clear_requested = false;
        let response = PanelShell::new("notifications_panel")
            .title("Notifications")
            .subtitle(format!(
                "{count} {}",
                if count == 1 {
                    "notification"
                } else {
                    "notifications"
                }
            ))
            .icon(UiIcon::Bell)
            .body_scroll(false)
            .show(ui, |ui, theme| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Recent activity").strong().color(theme.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        clear_requested = ComponentButtons::action_button(
                            ui,
                            ActionButtonSpec {
                                theme,
                                label: "Clear",
                                id: Id::unique("notifications_clear"),
                                variant: ButtonVariant::Ghost,
                                content: ButtonContent::IconLeading(UiIcon::Trash),
                                size: ButtonSize::Compact,
                                enabled: count > 0,
                            },
                        );
                    });
                });
                ui.add_space(8.0);

                if self.events.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(28.0);
                        ui.label(RichText::new("No notifications").strong().color(theme.text));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("New activity will appear here.").color(theme.text_muted),
                        );
                    });
                } else {
                    ScrollArea::vertical()
                        .id_salt("notifications_list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for event in self.events.iter().rev() {
                                Frame::new()
                                    .fill(theme.card)
                                    .stroke(eframe::egui::Stroke::new(1.0, theme.border_soft))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            RichText::new(event.kind.settings_label())
                                                .small()
                                                .color(theme.text_muted),
                                        );
                                        ui.add_space(2.0);
                                        ui.label(
                                            RichText::new(&event.title).strong().color(theme.text),
                                        );
                                        if !event.body.is_empty() {
                                            ui.add_space(2.0);
                                            ui.label(
                                                RichText::new(&event.body).color(theme.text_muted),
                                            );
                                        }
                                    });
                                ui.add_space(6.0);
                            }
                        });
                }
            });

        if response.close_clicked {
            self.menu_state.write().show_notifications = false;
        }
        if clear_requested {
            self.events.clear();
            self.history_revision = self.notifications.clear_inbox();
            self.menu_state.write().unread_notifications = 0;
        }
    }
}

impl Drop for NotificationsPanel {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(receiver_thread) = self.receiver_thread.take() {
            let _ = receiver_thread.join();
        }
    }
}
