use crate::ui::components::tokens::*;

mod form;
mod local;
mod online;

use crate::{
    map::{BaseTile, LocalTileFormat, LocalTileSource},
    ui::{
        components::{
            ButtonContent, ButtonVariant, ComponentButtons, ComponentInputs, ComponentLayout,
            ComponentPanelControls, InputWidth, PanelControlItem, PanelShell, TextInputSpec,
            UiIcon, UiTheme, phosphor_icon,
        },
        platform::tiles as platform_tiles,
        state::UiStateHandle,
    },
};
use eframe::egui::{
    Align2, Color32, FontId, Frame, Id, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use form::*;
use local::*;
use online::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum TileSource {
    Online,
    Local,
}

pub(crate) const LOCAL_TILES_ID: &str = "tiles_panel_local_tiles";
pub(crate) const ACTIVE_LOCAL_TILE_ID: &str = "tiles_panel_active_local";

impl TileSource {
    const CONTROLS: [PanelControlItem<Self>; 2] = [
        PanelControlItem {
            value: Self::Online,
            icon: UiIcon::NetworkWeb,
            label: "Online",
        },
        PanelControlItem {
            value: Self::Local,
            icon: UiIcon::Local,
            label: "Local",
        },
    ];
}

#[derive(Clone, Copy, Debug)]
struct OnlineTile {
    tile: BaseTile,
    label: &'static str,
    description: &'static str,
    attribution: &'static str,
}

impl LocalTileFormat {
    const ALL: [LocalTileFormat; 3] = [
        LocalTileFormat::Mbtiles,
        LocalTileFormat::Pmtiles,
        LocalTileFormat::Directory,
    ];

    fn label(self) -> &'static str {
        match self {
            LocalTileFormat::Mbtiles => "MBTiles",
            LocalTileFormat::Pmtiles => "PMTiles",
            LocalTileFormat::Directory => "XYZ Directory",
        }
    }
}

const ONLINE_TILES: &[OnlineTile] = &[
    OnlineTile {
        tile: BaseTile::Osm,
        label: "OSM",
        description: "Default OpenStreetMap basemap",
        attribution: "© OpenStreetMap",
    },
    OnlineTile {
        tile: BaseTile::GoogleRoadmapStandard,
        label: "Google Road",
        description: "Roadmap standard",
        attribution: "Google tiles",
    },
    OnlineTile {
        tile: BaseTile::GoogleRoadmapAlt,
        label: "Google Road Alt",
        description: "Alternate roadmap",
        attribution: "Google tiles",
    },
    OnlineTile {
        tile: BaseTile::GoogleRoadmapNoPoi,
        label: "Google No POI",
        description: "Roadmap without POI labels",
        attribution: "Google tiles",
    },
    OnlineTile {
        tile: BaseTile::GoogleSatelliteOnly,
        label: "Google Sat",
        description: "Satellite imagery only",
        attribution: "Google imagery",
    },
    OnlineTile {
        tile: BaseTile::GoogleHybrid,
        label: "Google Hybrid",
        description: "Satellite with labels",
        attribution: "Google imagery",
    },
    OnlineTile {
        tile: BaseTile::GoogleTerrain,
        label: "Google Terrain",
        description: "Terrain basemap",
        attribution: "Google terrain",
    },
    OnlineTile {
        tile: BaseTile::BingMaps,
        label: "Bing Street",
        description: "Road map via quadkey",
        attribution: "Bing / Microsoft",
    },
    OnlineTile {
        tile: BaseTile::BingSatellite,
        label: "Bing Sat",
        description: "Satellite imagery via quadkey",
        attribution: "Bing / Microsoft",
    },
    OnlineTile {
        tile: BaseTile::BingHybrid,
        label: "Bing Hybrid",
        description: "Hybrid imagery via quadkey",
        attribution: "Bing / Microsoft",
    },
    OnlineTile {
        tile: BaseTile::EsriClarity,
        label: "Esri Clarity",
        description: "World imagery clarity",
        attribution: "Esri / ArcGIS",
    },
    OnlineTile {
        tile: BaseTile::EsriNatGeoWorld,
        label: "Esri NatGeo",
        description: "National Geographic world map",
        attribution: "Esri / ArcGIS",
    },
    OnlineTile {
        tile: BaseTile::EsriUsaTopoMaps,
        label: "Esri USA Topo",
        description: "USA topographic map",
        attribution: "Esri / ArcGIS",
    },
    OnlineTile {
        tile: BaseTile::EsriWorldTopo,
        label: "Esri World Topo",
        description: "World topographic map",
        attribution: "Esri / ArcGIS",
    },
    OnlineTile {
        tile: BaseTile::UsgsBasemap,
        label: "USGS Topo",
        description: "USGS topo basemap",
        attribution: "USGS / National Map",
    },
    OnlineTile {
        tile: BaseTile::UsgsImageryOnly,
        label: "USGS Imagery",
        description: "USGS imagery only",
        attribution: "USGS / National Map",
    },
    OnlineTile {
        tile: BaseTile::UsgsImageryTopo,
        label: "USGS Img Topo",
        description: "USGS imagery with topo",
        attribution: "USGS / National Map",
    },
    OnlineTile {
        tile: BaseTile::UsgsShadedRelief,
        label: "USGS Relief",
        description: "USGS shaded relief",
        attribution: "USGS / National Map",
    },
    OnlineTile {
        tile: BaseTile::NaipUsdaConusPrime,
        label: "NAIP USDA",
        description: "USDA CONUS aerial imagery",
        attribution: "USDA NAIP",
    },
    OnlineTile {
        tile: BaseTile::OpenTopoMap,
        label: "OpenTopoMap",
        description: "Open topographic tiles",
        attribution: "OpenTopoMap / OSM",
    },
    OnlineTile {
        tile: BaseTile::MtbMapCzEurope,
        label: "MTBMap.cz",
        description: "MTB map Europe",
        attribution: "MTBMap.cz / OSM",
    },
    OnlineTile {
        tile: BaseTile::MichelinOsm,
        label: "Michelin OSM",
        description: "Michelin-style OSM map",
        attribution: "ViaMichelin / OSM",
    },
    OnlineTile {
        tile: BaseTile::CycleOsm,
        label: "CycleOSM",
        description: "Cycling-focused OSM map",
        attribution: "CycleOSM / OSM",
    },
    OnlineTile {
        tile: BaseTile::OpenSeaMapBaseChart,
        label: "SeaMap Base",
        description: "OpenSeaMap base chart",
        attribution: "OpenSeaMap / OSM",
    },
    OnlineTile {
        tile: BaseTile::OpenSeaMapSeamarks,
        label: "Seamarks",
        description: "OpenSeaMap seamark overlay",
        attribution: "OpenSeaMap / OSM",
    },
    OnlineTile {
        tile: BaseTile::PolandOrtofotoStd,
        label: "PL Ortofoto",
        description: "Poland WMTS ortho imagery",
        attribution: "Geoportal Poland",
    },
    OnlineTile {
        tile: BaseTile::BasemapDeRasterFarbe,
        label: "basemap.de Color",
        description: "German raster color map",
        attribution: "basemap.de",
    },
    OnlineTile {
        tile: BaseTile::BasemapDeRasterGrau,
        label: "basemap.de Gray",
        description: "German raster gray map",
        attribution: "basemap.de",
    },
    OnlineTile {
        tile: BaseTile::CanadaTransportation,
        label: "Canada Transport",
        description: "Canada transportation WMS",
        attribution: "Natural Resources Canada",
    },
    OnlineTile {
        tile: BaseTile::CanadaToporama,
        label: "Canada Toporama",
        description: "Canada topographic WMS",
        attribution: "Natural Resources Canada",
    },
    OnlineTile {
        tile: BaseTile::GrgGoogleRoadOnlyOverlay,
        label: "GRG Road Overlay",
        description: "Google road-only overlay",
        attribution: "Google tiles",
    },
    OnlineTile {
        tile: BaseTile::GrgGoogleTerrainShadingOverlay,
        label: "GRG Terrain Shade",
        description: "Google terrain shading overlay",
        attribution: "Google terrain",
    },
    OnlineTile {
        tile: BaseTile::GrgWaymarkedTrailsCycleRoutesOverlay,
        label: "GRG Cycle Routes",
        description: "Waymarked cycle route overlay",
        attribution: "Waymarked Trails / OSM",
    },
    OnlineTile {
        tile: BaseTile::FemaNfhlFloodHazardZones,
        label: "FEMA Flood",
        description: "NFHL flood hazard WMS overlay",
        attribution: "FEMA NFHL",
    },
];

enum TileSelection {
    Online(BaseTile),
    Local(LocalTileSource),
}

#[cfg(not(target_arch = "wasm32"))]
fn format_cache_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub struct TileSwitch<'a, F, L>
where
    F: FnMut(BaseTile),
    L: FnMut(&LocalTileSource) -> Result<(), String>,
{
    pub menu_state: UiStateHandle,
    pub current: BaseTile,
    pub current_local: Option<&'a str>,
    pub tile_cache_dir: Option<std::path::PathBuf>,
    pub on_change: F,
    pub on_local_change: L,
}

impl<F, L> TileSwitch<'_, F, L>
where
    F: FnMut(BaseTile),
    L: FnMut(&LocalTileSource) -> Result<(), String>,
{
    pub fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().show_tiles_overlay {
            return;
        }

        let mut selected_online_tile = None;
        let current = self.current;
        let current_local = self.current_local.map(str::to_owned);
        let source_id = Id::new("tiles_panel_source");
        let source = std::cell::Cell::new(
            ui.ctx()
                .data(|data| data.get_temp(source_id).unwrap_or(TileSource::Online)),
        );
        let overall_cache_label = self.cache_usage_label(ui, None);
        let response = PanelShell::new("tiles_panel")
            .title("Map Tiles")
            .icon(UiIcon::Map)
            .header_actions_width(150.0)
            .show_with_header_actions(
                ui,
                |ui, theme| {
                    let (selected_name, selected_icon) =
                        active_tile_info(ui, current, current_local.as_deref());
                    ComponentPanelControls::labeled_indicator(
                        ui,
                        theme,
                        selected_icon,
                        "",
                        &selected_name,
                        &format!("Selected map: {selected_name}"),
                        146.0,
                    );
                },
                |ui, theme| {
                    ui.horizontal(|ui| {
                        ui.with_layout(
                            eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
                            |ui| {
                                let mut selected_source = source.get();
                                ComponentPanelControls::selection(
                                    ui,
                                    theme,
                                    "tiles_panel_source",
                                    &mut selected_source,
                                    &TileSource::CONTROLS,
                                );
                                source.set(selected_source);
                            },
                        );
                        if let Some(label) = overall_cache_label.as_deref() {
                            ui.label(
                                RichText::new(label)
                                    .size(F10)
                                    .color(theme.text_muted)
                                    .monospace(),
                            );
                        }
                    });
                    ui.add_space(S10);
                    selected_online_tile = self.show_body(ui, theme, source.get());
                },
            );
        ui.ctx()
            .data_mut(|data| data.insert_temp(source_id, source.get()));

        if response.close_clicked {
            self.menu_state.write().show_tiles_overlay = false;
        }

        if let Some(selection) = selected_online_tile {
            match selection {
                TileSelection::Online(tile) => {
                    self.current = tile;
                    (self.on_change)(tile);
                    ui.ctx().request_repaint();
                }
                TileSelection::Local(source) => {
                    if let Err(error) = (self.on_local_change)(&source) {
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(Id::new("tiles_local_error"), error));
                    } else {
                        ui.ctx()
                            .data_mut(|data| data.remove::<String>(Id::new("tiles_local_error")));
                    }
                }
            }
        }
    }

    fn show_body(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        source: TileSource,
    ) -> Option<TileSelection> {
        let selected_tile_id = Id::new("tiles_panel_selected_tile");
        let selected_tile: BaseTile = ui
            .ctx()
            .data(|data| data.get_temp(selected_tile_id).unwrap_or(self.current));

        let selected = match source {
            TileSource::Online => {
                let selected_cache_label = self.cache_usage_label(ui, Some(selected_tile));
                self.show_online(
                    ui,
                    theme,
                    self.current_local.is_none().then_some(selected_tile),
                    selected_cache_label.as_deref(),
                )
                .map(TileSelection::Online)
            }
            TileSource::Local => self.show_local(ui, theme).map(TileSelection::Local),
        };

        if let Some(TileSelection::Online(tile)) = selected.as_ref() {
            ui.ctx()
                .data_mut(|data| data.insert_temp(selected_tile_id, *tile));
        }

        selected
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn cache_usage_label(&self, ui: &mut Ui, tile: Option<BaseTile>) -> Option<String> {
        let path = self.tile_cache_dir.as_ref()?;
        let now = ui.input(|input| input.time);
        let stats_id = Id::new(("tiles_panel_cache_stats", tile));
        let pending_id = Id::new(("tiles_panel_cache_stats_pending", tile));
        let cached = ui.ctx().data(|data| {
            data.get_temp::<(f64, crate::map::TileCacheStats)>(stats_id)
        });
        let pending = ui.ctx().data(|data| {
            data.get_temp::<bool>(pending_id)
                .unwrap_or(false)
        });
        if cached.is_none_or(|(at, _)| now - at > 2.0) && !pending {
            let path = path.clone();
            let ctx = ui.ctx().clone();
            ctx.data_mut(|data| {
                data.insert_temp(pending_id, true);
            });
            std::thread::spawn(move || {
                let stats = tile
                    .map(|tile| crate::map::tile_cache_stats_for_tile(&path, tile))
                    .unwrap_or_else(|| crate::map::tile_cache_stats(&path));
                ctx.data_mut(|data| {
                    data.insert_temp(stats_id, (now, stats));
                    data.insert_temp(pending_id, false);
                });
                ctx.request_repaint();
            });
        }
        let stats = cached.as_ref().map(|(_, stats)| *stats).unwrap_or_default();
        if pending || cached.is_none() {
            return Some("Checking cache…".to_owned());
        }
        Some(format!(
            "{} cached · {} files",
            format_cache_bytes(stats.bytes),
            stats.files
        ))
    }

    #[cfg(target_arch = "wasm32")]
    fn cache_usage_label(&self, _ui: &mut Ui, _tile: Option<BaseTile>) -> Option<String> {
        let _ = &self.tile_cache_dir;
        None
    }

    fn show_online(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        selected_tile: Option<BaseTile>,
        cache_label: Option<&str>,
    ) -> Option<BaseTile> {
        let mut selected = None;
        for tile in ONLINE_TILES {
            if online_tile_card(
                ui,
                theme,
                *tile,
                selected_tile == Some(tile.tile),
                cache_label,
            ) {
                selected = Some(tile.tile);
            }
            ui.add_space(S8);
        }

        selected
    }

    fn show_local(&self, ui: &mut Ui, theme: UiTheme) -> Option<LocalTileSource> {
        let local_tiles_id = Id::new(LOCAL_TILES_ID);
        let active_local_id = Id::new(ACTIVE_LOCAL_TILE_ID);
        let adding_id = Id::new("tiles_panel_adding");

        let mut local_tiles: Vec<LocalTileSource> = ui.ctx().data_mut(|data| {
            data.get_persisted(local_tiles_id)
                .unwrap_or_else(default_local_tiles)
        });

        let mut active_local = self.current_local.map(str::to_owned);

        let mut adding: bool = ui
            .ctx()
            .data(|data| data.get_temp(adding_id).unwrap_or(false));

        if local_tiles.is_empty() && !adding {
            local_empty_state(ui, theme);
            ui.add_space(S12);
        }

        let mut selected_source = None;
        let mut remove_id = None;
        for tile in &local_tiles {
            let active = active_local.as_deref() == Some(tile.id.as_str());
            match local_tile_row(ui, theme, tile, active) {
                LocalTileAction::Select => {
                    active_local = Some(tile.id.clone());
                    selected_source = Some(tile.clone());
                    ui.ctx().data_mut(|data| {
                        data.insert_persisted(active_local_id, active_local.clone())
                    });
                }
                LocalTileAction::Remove => remove_id = Some(tile.id.clone()),
                LocalTileAction::None => {}
            }
            ui.add_space(S8);
        }

        if let Some(id) = remove_id {
            local_tiles.retain(|tile| tile.id != id);

            if active_local.as_deref() == Some(id.as_str()) {
                active_local = None;
                ui.ctx()
                    .data_mut(|data| data.insert_persisted(active_local_id, active_local));
            }

            ui.ctx()
                .data_mut(|data| data.insert_persisted(local_tiles_id, local_tiles.clone()));
        }

        if adding {
            ui.add_space(S4);

            let source_count = local_tiles.len();
            if add_local_form(ui, theme, &mut local_tiles, local_tiles_id, active_local_id) {
                adding = false;
                ui.ctx()
                    .data_mut(|data| data.insert_temp(adding_id, adding));
                if local_tiles.len() > source_count {
                    selected_source = local_tiles.last().cloned();
                }
            }
        } else if add_local_button(ui, theme) {
            adding = true;
            ui.ctx()
                .data_mut(|data| data.insert_temp(adding_id, adding));
        }

        if let Some(error) = ui
            .ctx()
            .data(|data| data.get_temp::<String>(Id::new("tiles_local_error")))
        {
            ui.add_space(S8);
            ui.colored_label(theme.danger, error);
        }

        selected_source
    }
}
