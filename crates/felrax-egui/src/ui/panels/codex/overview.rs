use super::*;

impl CodexPanel {
    pub(super) fn show_overview(&self, ui: &mut Ui, theme: UiTheme) {
        step(
            ui,
            theme,
            1,
            "Connect to your team's server",
            "Open Servers and turn on Public Felrax Server. It is already listed, so you can use it without hosting your own. If your team gave you a Felrax or TAK server address, use that instead.",
        );
        step(
            ui,
            theme,
            2,
            "Join a Felrax group",
            "If your team uses Felrax groups, accept its invitation in Groups. To set up a new team, create a group and invite the people you want to share with.",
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
        bullet(
            ui,
            theme,
            "If Send to server is on for any TAK servers, the item also goes to those servers. Check the server count in the send dialog before confirming.",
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
            "Open Settings",
            UiIcon::Settings,
            Panel::Settings,
            &self.menu_state,
        );
    }
}
