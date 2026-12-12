use super::{
    CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, callout, codex_link, flow_diagram, heading,
    step,
};

impl CodexPanel {
    pub(super) fn show_overview(&self, ui: &mut Ui, theme: UiTheme) {
        step(
            ui,
            theme,
            1,
            "Check your connection",
            "Open Servers, enable Public Felrax Server, and check that it shows Connected.",
        );
        step(
            ui,
            theme,
            2,
            "Join your team",
            "Accept an invitation in Groups, or create a group and invite teammates connected to the same server.",
        );
        step(
            ui,
            theme,
            3,
            "Share your location",
            "Enable location in Settings, allow the browser's location request, and turn on Location for the groups that should receive your position.",
        );
        step(
            ui,
            theme,
            4,
            "Share a map object",
            "Use Add to Map to place a marker, image, or drawing. Select Send to group to share it, or Keep internal to keep it on your map.",
        );
        step(
            ui,
            theme,
            5,
            "Choose a map",
            "Open Map Tiles to choose an online map or import a local tile archive for offline use.",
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
            "Open Groups",
            UiIcon::Users,
            Panel::Groups,
            &self.menu_state,
        );
    }

    pub(super) fn show_felrax_server(&self, ui: &mut Ui, theme: UiTheme) {
        heading(ui, theme, "Public Felrax server");
        bullet(
            ui,
            theme,
            "Open Servers and enable Public Felrax Server to connect through this website. Switch it off to stop the connection. Your choice is saved in this browser.",
        );
        bullet(
            ui,
            theme,
            "Join the same Felrax groups as your teammates to exchange updates. Secure groups encrypt their content before sending; the relay can still see routing metadata. Transport Only groups send unencrypted content.",
        );
        codex_link(
            ui,
            theme,
            "Open Servers",
            UiIcon::NetworkWeb,
            Panel::Servers,
            &self.menu_state,
        );
    }

    pub(super) fn show_location(&self, ui: &mut Ui, theme: UiTheme) {
        heading(ui, theme, "Allow browser location");
        bullet(
            ui,
            theme,
            "Enable location in Settings and allow this website to access your position. Location access requires HTTPS or localhost. If permission was denied, change it in your browser's site settings.",
        );
        flow_diagram(
            ui,
            theme,
            "Share your position",
            &[
                "Browser location",
                "Location enabled",
                "Group · Location on",
                "Group members",
            ],
        );
        bullet(
            ui,
            theme,
            "Check the position source and fix age on the map. Browser location accuracy depends on the device and available location services.",
        );
        heading(ui, theme, "Choose what teammates see");
        bullet(
            ui,
            theme,
            "Change your callsign and PLI symbol in Settings. Reporting rate and movement suppression control when your enabled groups receive updates.",
        );
        bullet(
            ui,
            theme,
            "Use Manual position to choose a fixed point on the map. Switch back to the browser location source to resume live position updates.",
        );
        callout(
            ui,
            theme,
            "BACKGROUND TABS",
            "Browsers can pause background tabs or suspend the page when the device sleeps. Keep Felrax open and active when live reporting matters.",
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

    pub(super) fn show_offline_maps(&self, ui: &mut Ui, theme: UiTheme) {
        heading(ui, theme, "Online maps");
        bullet(
            ui,
            theme,
            "Choose a built-in map in Map Tiles, or import a supported ATAK XML/ZIP or raster TileJSON source. These imports describe map imagery and do not establish a TAK connection.",
        );
        bullet(
            ui,
            theme,
            "Custom online sources must allow browser access through CORS. An HTTPS page can block insecure HTTP sources. Check the source's error message if tiles do not load.",
        );
        callout(
            ui,
            theme,
            "OFFLINE MAPS",
            "Open Map Tiles → Offline and add an archive. Browser MBTiles imports support raster tiles up to 128 MiB. PMTiles imports support raster and MVT vector tiles up to 4 GiB, stored as encrypted chunks in this browser’s IndexedDB. Actual storage limits depend on available browser quota; clearing site data removes the archives. XYZ tile ZIP import is temporarily unavailable.",
        );
        codex_link(
            ui,
            theme,
            "Open Map Tiles",
            UiIcon::Map,
            Panel::Tiles,
            &self.menu_state,
        );
    }

    pub(super) fn show_settings(&self, ui: &mut Ui, theme: UiTheme) {
        heading(ui, theme, "Identity and map display");
        bullet(
            ui,
            theme,
            "Settings controls your callsign, PLI appearance, location sharing, reporting rate, coordinate format, and map display options.",
        );
        heading(ui, theme, "Browser storage");
        bullet(
            ui,
            theme,
            "Your profile is stored locally in this browser. Different browsers and website origins keep separate data. Clearing site data or ending a private browsing session can remove your profile and group keys.",
        );
        bullet(
            ui,
            theme,
            "Stored record contents are encrypted. Persistent startup requires working browser encryption; storage errors are shown instead of resetting your profile.",
        );
        heading(ui, theme, "Copy and paste");
        bullet(
            ui,
            theme,
            "Focus a text field before pasting. Browser clipboard access can require permission or a direct click. Use the panel's Copy action when available.",
        );
        codex_link(
            ui,
            theme,
            "Open Settings",
            UiIcon::Settings,
            Panel::Settings,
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
    }

    pub(super) fn show_troubleshooting(&self, ui: &mut Ui, theme: UiTheme) {
        heading(ui, theme, "The map is blank");
        bullet(
            ui,
            theme,
            "Check that the map source covers your area and current zoom. For custom online sources, check the tile error, HTTPS support, and browser CORS permission. Try a built-in map to check connectivity.",
        );
        heading(ui, theme, "Group updates do not arrive");
        bullet(
            ui,
            theme,
            "Open Servers and check the connection status. Confirm that your group is enabled and teammates accepted the invitation. If you just returned to a suspended tab, allow time for reconnection.",
        );
        heading(ui, theme, "Your location is missing");
        bullet(
            ui,
            theme,
            "Check the Location switch, this website's location permission, and the fix age. Use HTTPS or localhost. A background or sleeping browser may stop providing updates.",
        );
        heading(ui, theme, "The app cannot open its stored profile");
        bullet(
            ui,
            theme,
            "Read the startup error. Check that browser storage and WebCrypto are available. Do not clear site data unless you intend to remove the local identity and its group keys.",
        );
        heading(ui, theme, "Report a problem");
        bullet(
            ui,
            theme,
            "Include the Felrax version, browser version, the action that failed, and the displayed error. Never share private keys, access tokens, or a database export in a public report.",
        );
        codex_link(
            ui,
            theme,
            "Open Network monitor",
            UiIcon::Pulse,
            Panel::NetworkMonitor,
            &self.menu_state,
        );
    }
}
