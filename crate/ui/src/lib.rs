use eframe::egui;
use galileo::Color;
use galileo::MapBuilder;
use galileo::galileo_types::latlon;
use galileo::layer::FeatureLayer;
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;
use galileo::symbol::CirclePointSymbol;
use galileo_types::geo::Crs;

use galileo_egui::{EguiMap, EguiMapState};
use galileo_types::geo::GeoPoint;
use galileo_types::geo::impls::GeoPoint2d;

#[derive(serde::Deserialize, serde::Serialize)]
struct AppStorage {
    position: GeoPoint2d,
    resolution: f64,
}

pub struct FelraxUi {
    map_state: EguiMapState,
    storage: AppStorage,
}

const STORAGE_KEY: &str = "FELRAX";

impl FelraxUi {
    pub fn new(map_state: EguiMapState, cc: &eframe::CreationContext<'_>) -> Self {
        let initial_position = map_state
            .map()
            .view()
            .position()
            .expect("invalid map position");
        let initial_resolution = map_state.map().view().resolution();

        let AppStorage {
            position,
            resolution,
        } = cc
            .storage
            .and_then(|storage| eframe::get_value(storage, STORAGE_KEY))
            .unwrap_or(AppStorage {
                position: initial_position,
                resolution: initial_resolution,
            });

        Self {
            map_state,
            storage: AppStorage {
                position,
                resolution,
            },
        }
    }

    pub fn create_initial_map() -> galileo::Map {
        MapBuilder::default()
            .with_latlon(37.566, 126.9784)
            .with_z_level(8)
            .with_layer(
                RasterTileLayerBuilder::new_osm()
                    .build()
                    .expect("failed to build OSM raster layer"),
            )
            .with_layer(FeatureLayer::new(
                vec![latlon!(37.566, 126.9784)],
                CirclePointSymbol::new(Color::BLUE, 5.0),
                Crs::WGS84,
            ))
            .build()
    }
}

impl eframe::App for FelraxUi {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Felrax");
                ui.separator();
                ui.label("Mode: Map");
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            EguiMap::new(&mut self.map_state).show_ui(ui);

            egui::Window::new("Felrax map").show(ctx, |ui| {
                ui.label("Map center position:");
                ui.label(format!(
                    "Lat: {:.4} Lon: {:.4}",
                    self.storage.position.lat(),
                    self.storage.position.lon()
                ));

                ui.separator();
                ui.label("Map resolution:");
                ui.label(format!("{:6}", self.storage.resolution));
            });
        });
    }
}
