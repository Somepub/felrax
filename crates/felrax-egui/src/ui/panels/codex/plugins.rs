use super::*;

impl CodexPanel {
    pub(super) fn show_plugins(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "GETTING A PLUGIN",
            "Ask your team which plugins are available and how to install them. Installed plugins appear in More > Plugins.",
        );
        heading(ui, theme, "Use a plugin");
        step(
            ui,
            theme,
            1,
            "Open More > Plugins",
            "Plugins provided for your device appear in this list. If it is empty, ask your organization whether it provides any plugins.",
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
        step(
            ui,
            theme,
            4,
            "Turn it off or remove it",
            "Use the switch to stop using a plugin. To remove an installed plugin, select its trash button and confirm. Android will ask you to finish removing it in the system prompt.",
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
