//! Offline map settings panel for Codex application panels.
use super::{CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, callout, codex_link, heading, step};

impl CodexPanel {
    pub(super) fn show_offline_maps(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "Get a map file",
            "Use MBTiles or PMTiles containing map tiles for your area. XYZ folder import is temporarily unavailable. Custom vector datasets use basic feature styling.",
        );
        heading(ui, theme, "Add a local map");
        step(
            ui,
            theme,
            1,
            "Open Map Tiles and choose Offline",
            "Select Add local tile source.",
        );
        step(
            ui,
            theme,
            2,
            "Choose your map file",
            "Give it a name, choose MBTiles or PMTiles, then select the matching file. Select Add source.",
        );
        step(
            ui,
            theme,
            3,
            "Check the places you need",
            "After adding the map, look at the places you need and zoom in to check the detail. A map file may cover only certain areas or zoom levels.",
        );
        heading(ui, theme, "Choose a built-in map");
        bullet(
            ui,
            theme,
            "OSM is the default raster street map. OpenFreeMap provides a worldwide vector street map. NASA Satellite shows global overview imagery; NASA Hybrid adds roads and place names. NASA imagery is coarse, can contain clouds, and is requested from two days earlier.",
        );
        heading(ui, theme, "Add an online or LAN map server");
        bullet(
            ui,
            theme,
            "Open Map Tiles → Online. Import an ATAK XML file, an ATAK-Maps ZIP, or raster TileJSON. You can also load a source list from a URL.",
        );
        bullet(
            ui,
            theme,
            "Review the map names and servers, then choose Import selected. Select its tile card to load it. The settings button on its card lets you change its URL, zoom range, attribution, and layers.",
        );
        bullet(
            ui,
            theme,
            "For your own server, choose Add online map. Enter an XYZ/TMS/quadkey or WMTS tile URL, or select WMS and enter the service URL and layer name. HTTP LAN addresses such as http://192.168.1.10:8080 are supported.",
        );
        bullet(
            ui,
            theme,
            "An ATAK-Maps ZIP contains server settings, not offline imagery. Maps still need access to their public or LAN server. Sources marked as needing an API key must be configured in Edit before use.",
        );
        bullet(
            ui,
            theme,
            "Composite imports preserve their layers and opacity. Overlay sources can be shown over OpenFreeMap. Reimporting updates matching names while keeping configured API-key URLs.",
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
            "Browser imports support raster MBTiles up to 128 MiB, and raster or MVT PMTiles up to 4 GiB. PMTiles are encrypted in IndexedDB chunks; the browser's available storage quota can be lower than 4 GiB. The browser does not support XYZ tile folders.",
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
