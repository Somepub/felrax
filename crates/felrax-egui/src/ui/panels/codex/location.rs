//! Location settings panel for Codex application panels.
#[cfg(target_os = "android")]
use super::external_codex_link;
use super::{
    CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, callout, codex_link, flow_diagram, heading,
    step,
};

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
                "TAK · Send location",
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
            "To change it, open Settings > General > PLI Symbol. Choose Hexagon, Milsymbol, Dot, Icons, or Vehicles. The preview shows what other devices will see.",
        );
        bullet(
            ui,
            theme,
            "Choose Milsymbol to build a military symbol, Icons for an icon, or Vehicles for a vehicle model. The selected symbol is sent with your position reports.",
        );
        codex_link(
            ui,
            theme,
            "Settings",
            UiIcon::Settings,
            Panel::Settings,
            &self.menu_state,
        );
        bullet(
            ui,
            theme,
            "When a heading or course is available, vehicles rotate to show it. Other PLI symbols can show a direction arrow. A course describes movement; it can differ from the direction the phone is facing.",
        );
        heading(ui, theme, "Set your position");
        bullet(
            ui,
            theme,
            "Leave Location source on Automatic to let Felrax select an available position source. On Android, network location can provide a fix while GNSS is unavailable; Felrax returns to GNSS when a usable fix arrives. Check the source and fix age in the map status.",
        );
        #[cfg(target_os = "android")]
        bullet(
            ui,
            theme,
            "If your position is missing, check that Location is on and Felrax can access it.",
        );
        #[cfg(target_os = "windows")]
        bullet(
            ui,
            theme,
            "If your position is missing, check that Location services are on.",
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
            "Reporting rate controls how often Felrax sends your position. Location power controls how often your phone looks for a new one.",
        );
        bullet(
            ui,
            theme,
            "Smart movement suppression pauses updates while you are still. Turn it off if teammates need your position while you are stopped.",
        );
        heading(ui, theme, "Place a manual position");
        let manual_position_action = if cfg!(target_os = "android") {
            "Tap the map"
        } else {
            "Click the map"
        };
        let manual_position_instructions = if cfg!(target_os = "android") {
            "The point you tap becomes your fixed position. Return to a device source in Settings to resume sensor updates."
        } else {
            "The point you click becomes your fixed position. Return to a device source in Settings to resume sensor updates."
        };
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
            manual_position_action,
            manual_position_instructions,
        );
        bullet(
            ui,
            theme,
            "If the status says Searching or Unavailable, check that location access is enabled and your selected source is available.",
        );
        #[cfg(target_os = "android")]
        {
            callout(
                ui,
                theme,
                "BACKGROUND LOCATION",
                "Adaptive mode reduces updates in the background. Choose Continuous when uninterrupted tracking matters, and check battery restrictions if reports stop while Felrax is in the background.",
            );
            external_codex_link(
                ui,
                theme,
                "Location access and background updates",
                "https://developer.android.com/develop/sensors-and-location/location/background",
            );
        }
    }
}
