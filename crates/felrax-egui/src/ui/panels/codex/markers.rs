use super::*;

impl CodexPanel {
    pub(super) fn show_markers(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "MAKE AN OBJECT, THEN CHOOSE WHO GETS IT",
            "The placement tool creates a local object first. The send dialog lets you keep it internal or select group recipients.",
        );
        flow_diagram(
            ui,
            theme,
            "Create and send",
            &[
                "Choose type",
                "Place on map",
                "Review recipients",
                "Send or keep internal",
            ],
        );
        heading(ui, theme, "Available objects");
        bullet(
            ui,
            theme,
            "Points and images: Add a Dot, Text, MilSymbol, icon, or photo. Available options include labels, size, and color.",
        );
        bullet(
            ui,
            theme,
            "Drawings: Rectangle, Circle, Ellipse, Shape, Freehand, and Line. Builds with tactical graphics also include tactical lines and areas.",
        );
        heading(ui, theme, "Add a point, image, or drawing");
        step(
            ui,
            theme,
            1,
            "Choose what to add",
            "Open Add to Map. Choose Points for a marker or photo, or Drawing for one of the six drawing tools. Set its style before placing it.",
        );
        let drawing_placement = if cfg!(target_os = "android") {
            "For a point or photo, tap the map once. For Rectangle, Circle, Ellipse, or Line, tap two places. For Shape, add at least three points, then double-tap to finish. For Freehand, drag across the map."
        } else {
            "For a point or photo, click the map once. For Rectangle, Circle, Ellipse, or Line, click two places. For Shape, add at least three points, then double-click to finish. For Freehand, drag across the map."
        };
        let open_object_info = if cfg!(target_os = "android") {
            "Open Map Objects, expand Markers or Drawings, and select an item to focus the map. Tap its symbol and choose Info in the radial menu to see its details."
        } else {
            "Open Map Objects, expand Markers or Drawings, and select an item to focus the map. Click its symbol and choose Info in the radial menu to see its details."
        };
        step(ui, theme, 2, "Draw it on the map", drawing_placement);
        bullet(
            ui,
            theme,
            "Drawings can use a color and outline width. Rectangle, Circle, Ellipse, and Shape can also have a fill.",
        );
        bullet(
            ui,
            theme,
            "The red bar shows placement progress and lets you cancel.",
        );
        step(
            ui,
            theme,
            3,
            "Choose recipients",
            "Select Send to group, choose one or more enabled groups, then press Send. Use Keep internal to save without sending.",
        );
        step(ui, theme, 4, "Find it again", open_object_info);
        codex_link(
            ui,
            theme,
            "Open Add to Map",
            UiIcon::MapPin,
            Panel::Marker,
            &self.menu_state,
        );
        codex_link(
            ui,
            theme,
            "Open Map Objects",
            UiIcon::Stack,
            Panel::MapObjects,
            &self.menu_state,
        );
    }
}
