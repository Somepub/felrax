use super::*;

impl CodexPanel {
    pub(super) fn show_felrax_server(&self, ui: &mut Ui, theme: UiTheme) {
        heading(ui, theme, "Use the public server");
        bullet(
            ui,
            theme,
            "Public Felrax Server is already in your server list. Open Servers and switch it on. You can use it without hosting a server yourself.",
        );
        external_codex_link(
            ui,
            theme,
            "https://public.felrax.app",
            "https://public.felrax.app",
        );
        bullet(
            ui,
            theme,
            "Your group updates are encrypted before they leave your device. The server can see which group an update is for, but it cannot read the contents.",
        );
        heading(ui, theme, "Use a server from your team");
        bullet(
            ui,
            theme,
            "If your team gave you a server address, add it under Felrax Servers. Enter the access token if they gave you one, then switch the server on. Ask your team for an invitation to its group.",
        );
        codex_link(
            ui,
            theme,
            "Open Felrax servers",
            UiIcon::NetworkWeb,
            Panel::Servers,
            &self.menu_state,
        );
    }
}
