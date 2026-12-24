use super::super::collapsible_card;
use super::super::{S8, SECTION_NOTIFICATIONS, SettingsPanel, Ui, UiIcon, UiTheme};
use super::setting_toggle_card;
#[cfg(target_arch = "wasm32")]
use crate::ui::components::ComponentRows;
use felrax_core::profile::LocalProfile;

#[cfg(target_arch = "wasm32")]
use super::super::{RichText, S4};
#[cfg(target_arch = "wasm32")]
use super::{
    browser_notification_permission, hide_browser_notification_toggle,
    position_browser_notification_toggle,
};

impl SettingsPanel {
    pub(super) fn show_notification_section(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        profile: &mut LocalProfile,
        section_mask: u8,
    ) -> (bool, u8) {
        let mut open_sections = section_mask;
        let mut changed = false;
        collapsible_card(
            ui,
            theme,
            &mut open_sections,
            SECTION_NOTIFICATIONS,
            UiIcon::Alert,
            "NOTIFICATIONS",
            |ui| {
                #[cfg(target_arch = "wasm32")]
                let notifications_were_enabled = profile.settings.notifications.enabled;
                #[cfg(target_arch = "wasm32")]
                let (notifications_changed, notifications_rect) =
                    ComponentRows::toggle_card_with_rect(
                        ui,
                        theme,
                        "Notifications",
                        "Allow Felrax to deliver notifications while the app is in the background",
                        &mut profile.settings.notifications.enabled,
                        58.0,
                        false,
                    );
                #[cfg(target_arch = "wasm32")]
                {
                    changed |= notifications_changed;
                    if ui.is_rect_visible(notifications_rect) {
                        position_browser_notification_toggle(
                            notifications_rect,
                            !notifications_were_enabled,
                        );
                    } else {
                        hide_browser_notification_toggle();
                    }
                    ui.add_space(S4);
                    let permission = browser_notification_permission();
                    let status = match permission.as_str() {
                        "granted" => "Browser permission is allowed.",
                        "denied" => {
                            "Blocked by the browser. Allow notifications for this site in browser settings."
                        }
                        "default" => "Turn this on to ask the browser for notification permission.",
                        _ => "Browser notifications are unavailable in this browser.",
                    };
                    ui.label(RichText::new(status).color(theme.text_muted));
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    changed |= setting_toggle_card(
                        ui,
                        theme,
                        "Notifications",
                        "Allow Felrax to deliver notifications while the app is in the background",
                        &mut profile.settings.notifications.enabled,
                    );
                }
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Map objects",
                    "Notify when a map object is received from a group",
                    &mut profile.settings.notifications.map_objects,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Chat messages",
                    "Notify when a new chat message arrives",
                    &mut profile.settings.notifications.chat,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Group invites",
                    "Notify when someone invites this device to a group",
                    &mut profile.settings.notifications.group_invites,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Group changes",
                    "Notify when group membership or access changes",
                    &mut profile.settings.notifications.group_changes,
                );
                ui.add_space(S8);
                changed |= setting_toggle_card(
                    ui,
                    theme,
                    "Video streams",
                    "Notify when a group announces a video stream",
                    &mut profile.settings.notifications.video_streams,
                );
            },
        );
        (changed, open_sections)
    }
}
