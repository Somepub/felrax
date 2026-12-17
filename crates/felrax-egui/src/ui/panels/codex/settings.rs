//! Application settings panel for Codex application panels.
use super::{CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, callout, codex_link, heading};

impl CodexPanel {
    pub(super) fn show_settings(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "SETTINGS",
            "The panel is grouped into Identity, Location, Map Display, and Local Storage.",
        );
        heading(ui, theme, "Identity and location");
        bullet(
            ui,
            theme,
            "Callsign appears with your position and group activity. Changing it updates the roster in your groups.",
        );
        bullet(
            ui,
            theme,
            "Location sharing is a device-wide switch. Source, reporting rate, movement suppression, manual position, and PLI appearance are separate controls.",
        );
        #[cfg(target_os = "android")]
        bullet(
            ui,
            theme,
            "Location power controls how often your phone looks for a new position.",
        );
        bullet(
            ui,
            theme,
            "Coordinate format changes displayed coordinates (latitude/longitude, degrees/minutes, MGRS, or UTM), not the stored position.",
        );
        heading(ui, theme, "Map display");
        bullet(
            ui,
            theme,
            "Map controls, callsign/coordinate overlay, scale bar, grid, overlap hiding, favorites, and performance overlay change what is drawn on your screen.",
        );
        bullet(
            ui,
            theme,
            "Map Tiles selects Online or Offline sources. Online includes built-in maps and imported maps. Tile cache limits cached online tiles. Import a local map file for reliable offline coverage.",
        );
        heading(ui, theme, "Notifications");
        bullet(
            ui,
            theme,
            "The Notifications switch turns alerts on or off. Separate switches control map objects, chat messages, group invites, group changes, and video streams.",
        );
        bullet(
            ui,
            theme,
            "Alerts are intended for background activity. Your own outgoing messages do not generate alerts. If notifications are missing, check their category switches and your system’s notification permissions.",
        );
        #[cfg(target_os = "android")]
        bullet(
            ui,
            theme,
            "Display can follow rotation or lock portrait or landscape. Map edge-to-edge extends the map beneath Android system bars while keeping controls in their safe areas.",
        );
        heading(ui, theme, "Local Storage actions");
        bullet(
            ui,
            theme,
            "Server replay cache remembers how far server history was restored. Changing it closes the app. Reopen it to apply the change.",
        );
        bullet(
            ui,
            theme,
            "Clear stored map objects removes objects stored on this device. It does not delete objects from the network.",
        );
        bullet(
            ui,
            theme,
            "Delete chat history and downloaded tiles remove local copies. Delete local profile or Delete all local data reset broader local app data.",
        );
        bullet(
            ui,
            theme,
            "These storage actions require confirmation. Read the prompt before confirming, especially before deleting the profile or all local data.",
        );
        #[cfg(not(target_os = "android"))]
        {
            heading(ui, theme, "Copy, paste, and app windows");
            bullet(
                ui,
                theme,
                "Select text and press Ctrl+C, or use a panel’s Copy action. Focus an input before pressing Ctrl+V. Website and email links open through your system’s default applications.",
            );
            bullet(
                ui,
                theme,
                "Launching Felrax again brings its existing window forward. If the app is still running in the tray, open it there;
    use Exit in the tray menu to quit completely.",
            );
        }
        heading(ui, theme, "Find connection problems");
        bullet(
            ui,
            theme,
            "Open More > Network monitor for server connection, replay, queue, and delivery details.",
        );
        #[cfg(not(target_arch = "wasm32"))]
        bullet(
            ui,
            theme,
            "Open More > Power profiler to inspect location provider state and power-mode activity.",
        );
        codex_link(
            ui,
            theme,
            "Open Network monitor",
            UiIcon::Pulse,
            Panel::NetworkMonitor,
            &self.menu_state,
        );
        #[cfg(not(target_arch = "wasm32"))]
        codex_link(
            ui,
            theme,
            "Open Power profiler",
            UiIcon::Power,
            Panel::PowerProfiler,
            &self.menu_state,
        );
        codex_link(
            ui,
            theme,
            "Open Settings",
            UiIcon::Settings,
            Panel::Settings,
            &self.menu_state,
        );
    }
}
