//! Plugin management panel for Codex application panels.
use super::{CodexPanel, Panel, Ui, UiIcon, UiTheme, callout, codex_link, heading, step};

impl CodexPanel {
    pub(super) fn show_plugins(&self, ui: &mut Ui, theme: UiTheme) {
        #[cfg(target_os = "android")]
        callout(
            ui,
            theme,
            "Install a plugin",
            "Install the plugin's .apk, then open More > Plugins and switch it on.",
        );
        #[cfg(all(not(target_arch = "wasm32"), target_os = "windows"))]
        callout(
            ui,
            theme,
            "Install a plugin",
            "Run the plugin's .exe installer, then open More > Plugins and switch it on.",
        );
        #[cfg(all(not(target_arch = "wasm32"), target_os = "linux"))]
        callout(
            ui,
            theme,
            "Install a plugin",
            "Install the plugin's .deb or .rpm package, then open More > Plugins and switch it on.",
        );
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(any(target_os = "android", target_os = "windows", target_os = "linux"))
        ))]
        callout(
            ui,
            theme,
            "Install a plugin",
            "Install the plugin for your system, then open More > Plugins and switch it on.",
        );
        #[cfg(target_arch = "wasm32")]
        callout(
            ui,
            theme,
            "Use a plugin",
            "Turn on available plugins in More > Plugins.",
        );
        heading(ui, theme, "Use a plugin");
        step(
            ui,
            theme,
            1,
            "Open More > Plugins",
            "Installed plugins appear in this list.",
        );
        step(
            ui,
            theme,
            2,
            "Check what it uses, then turn it on",
            "The labels under a plugin describe the app features it uses, such as groups, location, map items, or network sharing. Enable plugins only if you recognize and trust the provider.",
        );
        step(
            ui,
            theme,
            3,
            "Check that it is connected",
            "The status appears below the plugin name. If it does not connect, turn it off and on once. If the problem continues, contact the plugin provider or your support team.",
        );
        let uninstall_instructions = if cfg!(target_os = "android") {
            "Use the switch to stop using a plugin. To remove it, select its trash button, then confirm in the system prompt."
        } else {
            "Use the switch to stop using a plugin. To remove it, select its trash button and confirm."
        };
        step(
            ui,
            theme,
            4,
            "Turn it off or remove it",
            uninstall_instructions,
        );
        codex_link(
            ui,
            theme,
            "Open Plugins",
            UiIcon::Puzzle,
            Panel::Plugins,
            &self.menu_state,
        );
    }
}
