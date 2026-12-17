//! Group management panel for Codex application panels.
use super::{
    CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, callout, codex_link, flow_diagram, heading,
    step,
};

impl CodexPanel {
    pub(super) fn show_groups(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "GROUPS ARE RECIPIENTS",
            "Positions, chat, and map objects are shared inside groups. A server connection alone does not share anything.",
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
        heading(ui, theme, "Create a group and invite devices");
        step(
            ui,
            theme,
            1,
            "Open Groups > Add",
            if cfg!(target_arch = "wasm32") {
                "Enter a name. Devices connected to the same Felrax server appear in the list. Select the devices you want to invite, then create the group."
            } else {
                "Enter a name. Devices connected to the same server or network plugin will appear in the list. Select the devices you want to invite, then create the group."
            },
        );
        step(
            ui,
            theme,
            2,
            "Wait for acceptance",
            "An invite stays pending until the other device accepts. Incoming invites appear in Groups with Join and Decline actions.",
        );
        step(
            ui,
            theme,
            3,
            "Choose sharing",
            "In the group list, turn Location on only for groups that should receive your PLI. Default group preselects a destination in the object send dialog.",
        );
        heading(ui, theme, "What the controls mean");
        bullet(
            ui,
            theme,
            "The group must be enabled to carry messages. Its Location control is separate from the device-wide Location switch in Settings.",
        );
        bullet(
            ui,
            theme,
            "Default group is locked on while this is your only group. With more groups, it preselects one destination. You can change the group or choose Keep internal to keep the item on your map.",
        );
        bullet(
            ui,
            theme,
            "Open Members to inspect or invite devices, and Chat to message the group. Pending invites can be retried from the member list.",
        );
        bullet(
            ui,
            theme,
            "Use separate groups for separate audiences. Check the member list before sharing sensitive locations or map objects.",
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
}
