//! TAK server settings panel for Codex application panels.
use super::{CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, callout, codex_link, heading, step};

impl CodexPanel {
    pub(super) fn show_tak_server(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "EASIEST SETUP",
            "If your team gave you a TAK ZIP package, import it. It usually includes the server address and any certificate needed, so Felrax fills in the connection for you.",
        );
        heading(ui, theme, "Use a TAK ZIP package");
        step(
            ui,
            theme,
            1,
            "Open Servers > TAK Servers",
            "If the package has a password, enter it in Package password. Then choose Import TAK ZIP package or certificate and select the ZIP file.",
        );
        step(
            ui,
            theme,
            2,
            "Check the form and add the server",
            "Felrax fills in the details it finds. If the package contains several connections, select one from the list and add it. Repeat for each server you need. The Groups API port stays at 8443 unless your team gave you another value.",
        );
        heading(ui, theme, "If you have a certificate but no ZIP package");
        step(
            ui,
            theme,
            1,
            "Enter the details from your team",
            "Enter the server name, address, connection type, and port your team gave you. A certificate file alone does not include these details. Leave the Groups API port at 8443 unless your team gave you a different value.",
        );
        step(
            ui,
            theme,
            2,
            "Import the certificate if needed",
            "For SSL/TLS or QUIC, choose Import TAK ZIP package or certificate and select the identity file from your team. Felrax accepts .p12 or .pfx files, or a PEM file containing the client certificate and key. Enter the password if asked. TCP connections do not use a client certificate.",
        );
        step(
            ui,
            theme,
            3,
            "Add the server",
            "Check the address and connection type, then select Add server. The new server starts enabled with Send to server and Receive from server turned on. You can change either switch on its server card.",
        );
        bullet(
            ui,
            theme,
            "File import is not available in the web version.",
        );
        heading(ui, theme, "Use TAK channels");
        bullet(
            ui,
            theme,
            "After it connects, open Server channels on the card. Turn on IN to receive a channel and OUT to send to it. Only channels allowed by your server will be available.",
        );
        bullet(
            ui,
            theme,
            "Choose Felrax groups, TAK server broadcasts, or a specific TAK server group each time you send a map object. Send location controls PLI forwarding for each TAK server.",
        );
        bullet(
            ui,
            theme,
            "TAK callsign is the name TAK users see. Leave it blank to use your Felrax callsign.",
        );
        heading(ui, theme, "If it will not connect");
        bullet(
            ui,
            theme,
            "Check the address, connection type, and port against the details from your team.",
        );
        bullet(
            ui,
            theme,
            "If you imported a certificate, check that it is current and that you entered its password correctly. Ask your team for a fresh certificate if it has expired.",
        );
        codex_link(
            ui,
            theme,
            "Open TAK servers",
            UiIcon::NetworkWeb,
            Panel::Servers,
            &self.menu_state,
        );
    }
}
