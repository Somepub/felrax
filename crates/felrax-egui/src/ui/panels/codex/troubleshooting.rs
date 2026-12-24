//! Troubleshooting guidance for Codex application panels.
use super::{
    CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, codex_link, external_codex_link, heading,
};

impl CodexPanel {
    pub(super) fn show_troubleshooting(&self, ui: &mut Ui, theme: UiTheme) {
        heading(ui, theme, "The map is blank or loads slowly");
        bullet(
            ui,
            theme,
            "Check that the selected source covers your area and supports the current zoom level. Regional sources may show nothing outside their country or region.",
        );
        bullet(
            ui,
            theme,
            "In Map Tiles → Online, check the source’s error message. Use Edit to correct its URL or add a required API key, then save and select the tile again. HTTP 401/403 usually means access was refused; 404 can mean the tile or zoom level is unavailable.",
        );
        bullet(
            ui,
            theme,
            "For a LAN server, connect to the right Wi-Fi or VPN and check its address and port. For an import URL, use the direct XML, ZIP, or TileJSON download rather than a website page.",
        );
        bullet(
            ui,
            theme,
            "Online maps load as you move. OpenFreeMap draws vector data, so newly visible areas may take time to appear. Keep using the app while they load. For dependable offline coverage, import a local map archive.",
        );
        heading(ui, theme, "The app opens, but group updates do not arrive");
        bullet(
            ui,
            theme,
            "Open Network monitor and check the server connection. An open app window does not prove that a background connection is working. Verify the server address, internet or VPN connection, and whether your team’s server is available.",
        );
        bullet(
            ui,
            theme,
            "Check that the Felrax group is enabled and that the other device accepted its invitation. For TAK, check Receive from server and the channel’s IN setting. Map servers provide imagery; they do not carry group messages.",
        );
        heading(
            ui,
            theme,
            "Your location is missing or points the wrong way",
        );
        bullet(
            ui,
            theme,
            "Check Location in Settings, system location permissions, the selected source, and the fix age. On Android, leave Automatic selected to use network location while waiting for GNSS. A GNSS fix may need an outdoor view of the sky.",
        );
        bullet(
            ui,
            theme,
            "A direction based on movement can remain at the last reported course while stopped. Keep the phone away from magnets and metal if using its compass. Check whether Manual position is selected before expecting sensor updates.",
        );
        #[cfg(not(target_os = "android"))]
        {
            heading(ui, theme, "Copy or paste does nothing");
            bullet(
                ui,
                theme,
                "Select text or use the panel’s Copy action, then focus the destination input before pasting. On Linux and Windows, use Ctrl+C and Ctrl+V. A drawn map symbol itself is not a text input; open its details to copy available text or coordinates.",
            );
        }
        heading(ui, theme, "Report a problem");
        bullet(
            ui,
            theme,
            "Include your Felrax version, operating system, the action that triggered the problem, and any error message. For map problems, include the source name and area. Remove API keys, passwords, and private coordinates before sharing logs.",
        );
        external_codex_link(
            ui,
            theme,
            "Email Felrax support",
            "mailto:info@felrax.app?subject=Felrax%20support",
        );
        codex_link(
            ui,
            theme,
            "Open Map Tiles",
            UiIcon::Map,
            Panel::Tiles,
            &self.menu_state,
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
            "Open Settings",
            UiIcon::Settings,
            Panel::Settings,
            &self.menu_state,
        );
    }
}
