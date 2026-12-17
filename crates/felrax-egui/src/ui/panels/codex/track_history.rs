//! Track history display and controls for Codex application panels.
use super::{
    CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, callout, codex_link, flow_diagram, heading,
    step,
};

impl CodexPanel {
    pub(super) fn show_track_history(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "REVIEW REPORTED POSITIONS",
            "Track History shows PLI fixes stored by a server. It is not a recording control and cannot restore positions the server never received.",
        );
        flow_diagram(
            ui,
            theme,
            "Read a route",
            &[
                "Choose time range",
                "Select a callsign",
                "Move the timeline",
                "Inspect map point",
            ],
        );
        heading(ui, theme, "Review a track");
        step(
            ui,
            theme,
            1,
            "Open More > Track History",
            "The panel requests route history from connected servers. If none is connected, it waits. You can see loading progress above the list.",
        );
        step(
            ui,
            theme,
            2,
            "Choose a time range and person",
            "Filter to 30 minutes, 1 hour, 4 hours, 12 hours, a day, a week, or a month, then choose a track.",
        );
        step(
            ui,
            theme,
            3,
            "Scrub or return to the latest fix",
            "Drag the timeline to move the marker through the route. Choose Now to return to the newest available point.",
        );
        step(
            ui,
            theme,
            4,
            "Inspect a fix",
            "Select a point on the map for its timestamp and quality details. Route age and gaps depend on the fixes the server retained.",
        );
        bullet(
            ui,
            theme,
            "All history can load up to 10,000 fixes and asks for confirmation because it may use time and memory.",
        );
        bullet(
            ui,
            theme,
            "If no tracks appear, connect the server that stores history, widen the time filter, and confirm that devices are sharing PLI to an enabled group.",
        );
        codex_link(
            ui,
            theme,
            "Open Track History",
            UiIcon::Navigation,
            Panel::Routes,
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
}
