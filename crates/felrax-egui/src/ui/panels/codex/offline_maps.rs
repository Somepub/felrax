use super::*;

impl CodexPanel {
    pub(super) fn show_offline_maps(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "Get a map file",
            "Ask your team or map provider for an MBTiles or PMTiles file, or an XYZ map folder. Felrax opens these files but does not download a whole map area for you.",
        );
        heading(ui, theme, "Add a local map");
        step(
            ui,
            theme,
            1,
            "Open Map Tiles and choose Local tiles",
            "Select Add local tile source.",
        );
        step(
            ui,
            theme,
            2,
            "Choose your map file or folder",
            "Give it a name, choose MBTiles, PMTiles, or XYZ folder, then select the matching file or folder. Select Add source.",
        );
        step(
            ui,
            theme,
            3,
            "Check the places you need",
            "After adding the map, look at the places you need and zoom in to check the detail. A map file may cover only certain areas or zoom levels.",
        );
        heading(ui, theme, "When the internet is available");
        bullet(
            ui,
            theme,
            "Public maps load as you use them. Felrax may keep viewed tiles in its cache. The cache limit in Settings controls how many fit on your device.",
        );
        bullet(
            ui,
            theme,
            "Cached tiles may still show if you lose internet, but only for places already saved. For a map you can rely on offline, add a local map file.",
        );
        bullet(
            ui,
            theme,
            "Follow any map use or credit instructions that came with the file.",
        );
        #[cfg(target_arch = "wasm32")]
        callout(
            ui,
            theme,
            "Using Felrax in a browser",
            "The browser version can't open local map files. Use the desktop or Android app to add one.",
        );
        codex_link(
            ui,
            theme,
            "Open Map Tiles",
            UiIcon::Map,
            Panel::Tiles,
            &self.menu_state,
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
}
