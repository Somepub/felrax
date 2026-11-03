use super::*;

impl CodexPanel {
    pub(super) fn show_location(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "PLI = YOUR REPORTED POSITION",
            "The device-wide Location switch gates live position reporting. Felrax groups and TAK servers then use separate destination controls.",
        );
        flow_diagram(
            ui,
            theme,
            "Felrax group position sharing",
            &[
                "Position fix",
                "Location enabled",
                "Group · Location on",
                "Group members",
            ],
        );
        flow_diagram(
            ui,
            theme,
            "TAK position sharing",
            &[
                "Position fix",
                "Location enabled",
                "TAK · Send to server",
                "TAK server",
            ],
        );
        heading(ui, theme, "Change your callsign");
        bullet(
            ui,
            theme,
            "Your callsign is the name teammates see with your position on the map. Change it under Settings > General > Callsign.",
        );
        heading(ui, theme, "Change your PLI symbol");
        bullet(
            ui,
            theme,
            "By default, your position appears to teammates as a cyan hexagon with your callsign.",
        );
        bullet(
            ui,
            theme,
            "To change it, open Settings > General > PLI Symbol. Choose Hexagon, Milsymbol, Dot, or Phosphor icon. The preview shows what other devices will see.",
        );
        bullet(
            ui,
            theme,
            "Choose Milsymbol to build a military map symbol, or Phosphor icon to search for a different icon. The selected symbol is sent with your position reports.",
        );
        codex_link(
            ui,
            theme,
            "Settings",
            UiIcon::Settings,
            Panel::Settings,
            &self.menu_state,
        );
        heading(ui, theme, "Set your position");
        bullet(
            ui,
            theme,
            "Leave Location source on Automatic to let the app choose. Check the map to see whether your position appears.",
        );
        #[cfg(target_os = "android")]
        bullet(
            ui,
            theme,
            "If your position is missing, check that Android Location is on and that Felrax has permission to use it.",
        );
        #[cfg(target_os = "windows")]
        bullet(
            ui,
            theme,
            "If your position is missing, check that Location services are on in Windows Settings.",
        );
        bullet(
            ui,
            theme,
            "Use Manual position to pick a spot on the map. The point stays where you put it until you change or clear it.",
        );
        heading(ui, theme, "Choose how often to send updates");
        bullet(
            ui,
            theme,
            "Set this in Settings > Location > Reporting rate. The default sends your position every 5 minutes.",
        );
        bullet(
            ui,
            theme,
            "Choose a shorter interval when teammates need to follow your movement. Choose a longer interval for occasional check-ins and to use less battery.",
        );
        #[cfg(target_os = "android")]
        bullet(
            ui,
            theme,
            "Android has a separate Location power setting. Reporting rate controls how often Felrax sends your position. Location power controls how often the phone looks for a new position.",
        );
        bullet(
            ui,
            theme,
            "Smart movement suppression pauses updates while you are still. Turn it off if teammates need your position while you are stopped.",
        );
        heading(ui, theme, "Place a manual position");
        step(
            ui,
            theme,
            1,
            "Start placement",
            "Use the location control beside the map status, or select Manual position in Settings > Location.",
        );
        step(
            ui,
            theme,
            2,
            "Tap the map",
            "The next map tap becomes the fixed position. Return to a device source in Settings to resume sensor updates.",
        );
        bullet(
            ui,
            theme,
            "If the status says Searching or Unavailable, check provider access, GPSD/serial/UDP settings, and whether a fix is reaching the device.",
        );
        #[cfg(target_os = "android")]
        {
            callout(
                ui,
                theme,
                "ANDROID BACKGROUND LOCATION",
                "Adaptive mode reduces updates in the background. Choose Continuous when uninterrupted tracking matters, and check Android battery restrictions if reports stop while Felrax is backgrounded.",
            );
            external_codex_link(
                ui,
                theme,
                "Android location access and background behavior",
                "https://developer.android.com/develop/sensors-and-location/location/background",
            );
        }
    }
}
