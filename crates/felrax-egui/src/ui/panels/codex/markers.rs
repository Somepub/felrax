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
            "Point types: Dot, Text, Image, MilSymbol, and Phosphor icon. Style options include labels, size, and color where applicable.",
        );
        bullet(
            ui,
            theme,
            "Drawings: Circle and Rectangle. In builds with tactical graphics, choose point, line, or area symbols and add their required map points.",
        );
        heading(ui, theme, "Add a point, image, or shape");
        step(
            ui,
            theme,
            1,
            "Open Add to Map",
            "Choose a type and set its label, symbol, color, or image before placement.",
        );
        step(
            ui,
            theme,
            2,
            "Place it",
            "Click or tap the map. A line or tactical graphic may need more than one point. The red bar shows your progress and lets you cancel.",
        );
        step(
            ui,
            theme,
            3,
            "Choose recipients",
            "Select Send to group, choose one or more enabled groups, then press Send. Use Keep internal to save without sending.",
        );
        step(
            ui,
            theme,
            4,
            "Find it again",
            "Open Map Objects, expand Markers or Drawings, and select the item to focus the map. Tap or click its symbol and choose Info in the radial menu to open Object information.",
        );
        heading(ui, theme, "Attach a still image");
        bullet(
            ui,
            theme,
            "Choose Image, then Take photo or Choose image. Confirm the preview/title, place it on the map, and send it through the group picker like other objects.",
        );
        bullet(
            ui,
            theme,
            "A photo is a map object, not a live stream. Use Camera Feed > Stream for live video.",
        );
        bullet(
            ui,
            theme,
            "Map Objects visibility only hides objects on your map. Deleting an object you own can also remove it from shared groups. Check the confirmation before deleting.",
        );
        bullet(
            ui,
            theme,
            "On the map, use Send to share your feature with another group. Your own point markers also offer Edit and Move. You can also move your photos. Already-sent groups are disabled.",
        );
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
