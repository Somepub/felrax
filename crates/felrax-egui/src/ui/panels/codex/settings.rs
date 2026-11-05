use super::*;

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
            "Map Tiles selects Public or Local sources. Tile cache limits downloaded online tiles. To download a region, use a local tile source.",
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
            "Desktop alerts appear while Felrax is minimized or in the tray. On Android, the runtime forwards alerts to Android notifications.",
        );
        #[cfg(target_os = "android")]
        bullet(
            ui,
            theme,
            "Device Display can follow rotation or lock portrait or landscape.",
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
        heading(ui, theme, "Find connection problems");
        bullet(
            ui,
            theme,
            "Open More > Network monitor for server connection, replay, queue, and delivery details.",
        );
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
