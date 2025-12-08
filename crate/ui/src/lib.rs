use eframe::egui;
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;
use galileo::layer::FeatureLayer;
use galileo::symbol::CirclePointSymbol;
use galileo::MapBuilder;
use galileo::Color;
use galileo::galileo_types::latlon;
use galileo_types::geo::Crs;

use galileo_egui::{EguiMap, EguiMapState};

/// Your ATAK-like app: owns map state + UI state.
pub struct AtakApp {
    map_state: EguiMapState,
    // later: tracks, layers, networking, settings, etc.
}

impl AtakApp {
    /// Called by desktop/android entrypoints (via InitBuilder) with a ready EguiMapState.
    pub fn new(map_state: EguiMapState) -> Self {
        Self { map_state }
    }

    /// Provide a Map builder so platforms can create the initial map.
    /// This is basically the Galileo quick-start example wrapped as a method.
    pub fn create_initial_map() -> galileo::Map {
        MapBuilder::default()
            // Center somewhere sensible (Seoul from the quick-start example):
            .with_latlon(37.566, 126.9784)
            // Initial zoom level
            .with_z_level(8)
            // OSM raster tiles
            .with_layer(
                RasterTileLayerBuilder::new_osm()
                    .build()
                    .expect("failed to build OSM raster layer"),
            )
            // Blue dot marker
            .with_layer(FeatureLayer::new(
                vec![latlon!(37.566, 126.9784)],
                CirclePointSymbol::new(Color::BLUE, 5.0),
                Crs::WGS84,
            ))
            .build()
    }
}

impl eframe::App for AtakApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Top bar – this is where you’ll put tools, modes, team status, etc.
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("ATAK-like Rust app (WIP)");
                ui.separator();
                ui.label("Mode: Map");
                // later: zoom buttons, layer toggles, etc.
            });
        });

        // Central panel is the map
        egui::CentralPanel::default().show(ctx, |ui| {
            // The EguiMap widget wraps Galileo in an egui widget.
            let mut map_widget = EguiMap::new(&mut self.map_state);

            // Optional: set position / resolution bindings if you want to control them externally.
            // map_widget = map_widget.with_position(&mut some_geo_point);
            // map_widget = map_widget.with_resolution(&mut some_resolution);

            map_widget.show_ui(ui);
        });
    }
}
