//! Felrax server settings panel for Codex application panels.
use super::{
    CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, codex_link, external_codex_link, heading,
};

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
            "Secure groups encrypt their updates before sending. The relay can see routing metadata. Transport Only groups deliberately send unencrypted content.",
        );
        heading(ui, theme, "Use a server from your team");
        bullet(
            ui,
            theme,
            "If your team gave you a server address, add it under Felrax Servers and switch it on. The public Felrax relay does not require an access token. Join your team’s groups to receive their traffic.",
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
