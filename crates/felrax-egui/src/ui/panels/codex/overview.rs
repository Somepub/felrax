//! Codex overview panel for Codex application panels.
use super::{CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, codex_link, step};

impl CodexPanel {
    pub(super) fn show_overview(&self, ui: &mut Ui, theme: UiTheme) {
        step(
            ui,
            theme,
            1,
            "Connect with your team",
            "Use the Felrax server, TAK server, or plugin.",
        );
        bullet(
            ui,
            theme,
            "Felrax server. Open Servers to use your team's server or turn on the Public Felrax Server that's already listed.",
        );
        bullet(
            ui,
            theme,
            "TAK server. Open Servers and select TAK Servers. Use the connection details or ZIP file from your team.",
        );
        #[cfg(target_os = "android")]
        bullet(
            ui,
            theme,
            "Plugin. Install the .apk, then turn it on in More > Plugins.",
        );
        #[cfg(all(not(target_arch = "wasm32"), target_os = "windows"))]
        bullet(
            ui,
            theme,
            "Plugin. Run the .exe installer, then turn it on in More > Plugins.",
        );
        #[cfg(all(not(target_arch = "wasm32"), target_os = "linux"))]
        bullet(
            ui,
            theme,
            "Plugin. Install the .deb or .rpm, then turn it on in More > Plugins.",
        );
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(any(target_os = "android", target_os = "windows", target_os = "linux"))
        ))]
        bullet(
            ui,
            theme,
            "Plugin. Install it for your system, then turn it on in More > Plugins.",
        );
        #[cfg(target_arch = "wasm32")]
        bullet(
            ui,
            theme,
            "Plugin. Turn on available plugins in More > Plugins.",
        );
        step(
            ui,
            theme,
            2,
            "Choose how your team shares updates",
            "For Felrax groups, accept your team's invitation in Groups. Plugins can also use those groups. For TAK, connect to your team's TAK server and select its channels. To start a Felrax group, create one in Groups and invite your team.",
        );
        step(
            ui,
            theme,
            3,
            "Share your location",
            "Turn on location sharing in Settings > Location and check that the app has found your position.",
        );
        bullet(
            ui,
            theme,
            "Felrax groups: Turn on Location for each group that should receive your position.",
        );
        bullet(
            ui,
            theme,
            "TAK: Turn on Send to server for the active TAK server that should receive your position.",
        );
        step(
            ui,
            theme,
            4,
            "Share a marker or drawing",
            "Place it using Add to Map. To share it, choose Send to group and select who should receive it. You can also keep it on your own map.",
        );
        step(
            ui,
            theme,
            5,
            "Choose your map",
            "Open Map Tiles. Use a built-in online map, import an ATAK XML/ZIP or raster TileJSON source, connect your team’s tile server, or choose an offline map file.",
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
            "Open Servers",
            UiIcon::NetworkWeb,
            Panel::Servers,
            &self.menu_state,
        );
        codex_link(
            ui,
            theme,
            "Open Plugins",
            UiIcon::Puzzle,
            Panel::Plugins,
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
