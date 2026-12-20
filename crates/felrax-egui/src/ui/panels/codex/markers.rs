//! Map marker settings panel for Codex application panels.
use super::{
    CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, callout, codex_link, flow_diagram, heading,
    step,
};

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
            "Points and images: add a dot, text, milsymbol, icon, vehicle, or photo. The tool preview shows the selected text, symbol, model, or image.",
        );
        bullet(
            ui,
            theme,
            "Drawings: Rectangle, Circle, Ellipse, Shape, Freehand, and Line.",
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
            "For a point or photo, tap the map once. For Rectangle, Circle, Ellipse, or Line, tap two places. For Shape, add at least three points, then double-tap to finish. For Freehand, drag across the map and lift your finger to save."
        } else {
            "For a point or photo, click the map once. For Rectangle, Circle, Ellipse, or Line, click two places. For Shape, add at least three points, then double-click to finish. For Freehand, drag across the map and release to save."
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
            "The placement indicator shows progress and lets you cancel. After an object is placed, choose a tool again to add another.",
        );
        step(
            ui,
            theme,
            3,
            "Choose recipients",
            "Select Send to group, choose one or more enabled groups, then press Send. Use Keep internal to save without sending.",
        );
        heading(ui, theme, "Photos on the map");
        bullet(
            ui,
            theme,
            if cfg!(target_arch = "wasm32") {
                "Select an image file in the image tool. Its preview appears before you place it on the map."
            } else {
                "Take a photo or select an image in the image tool. Its preview appears in the tool. The map uses a camera icon for a captured photo and a gallery icon for a selected image."
            },
        );
        bullet(
            ui,
            theme,
            "Enable Show image on map to draw the photo itself. Size changes its footprint, and the Z setting controls whether other objects appear above it. Open Info to view the full image.",
        );
        #[cfg(not(target_os = "android"))]
        bullet(
            ui,
            theme,
            "Move the pointer to preview text or the next drawing point before clicking. The preview updates as you move.",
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
