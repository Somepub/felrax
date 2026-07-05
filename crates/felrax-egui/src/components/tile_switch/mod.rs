use crate::{
    components::{
        PanelShell, UiIcon, UiStateHandle, UiTheme, phosphor_icon, section_title, styled_combo,
        text_input,
    },
    util::tile_layer::BaseTile,
};
use eframe::egui::{
    Align2, Color32, FontId, Frame, Id, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use serde::{Deserialize, Serialize};

const TILES_PANEL_W: f32 = 572.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TileSource {
    Online,
    Local,
}

#[derive(Clone, Copy, Debug)]
struct OnlineTile {
    tile: BaseTile,
    label: &'static str,
    description: &'static str,
    attribution: &'static str,
    swatch: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum LocalTileFormat {
    Mbtiles,
    Pmtiles,
    Directory,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LocalTile {
    id: String,
    name: String,
    path: String,
    format: LocalTileFormat,
    size_mb: u64,
}

const ONLINE_TILES: &[OnlineTile] = &[
    OnlineTile {
        tile: BaseTile::Osm,
        label: "OSM",
        description: "Default OpenStreetMap basemap",
        attribution: "© OpenStreetMap",
        swatch: Color32::from_rgb(155, 178, 135),
    },
    OnlineTile {
        tile: BaseTile::GoogleRoadmapStandard,
        label: "Google Road",
        description: "Roadmap standard",
        attribution: "Google tiles",
        swatch: Color32::from_rgb(197, 193, 172),
    },
    OnlineTile {
        tile: BaseTile::GoogleRoadmapAlt,
        label: "Google Road Alt",
        description: "Alternate roadmap",
        attribution: "Google tiles",
        swatch: Color32::from_rgb(205, 199, 179),
    },
    OnlineTile {
        tile: BaseTile::GoogleRoadmapNoPoi,
        label: "Google No POI",
        description: "Roadmap without POI labels",
        attribution: "Google tiles",
        swatch: Color32::from_rgb(205, 201, 185),
    },
    OnlineTile {
        tile: BaseTile::GoogleSatelliteOnly,
        label: "Google Sat",
        description: "Satellite imagery only",
        attribution: "Google imagery",
        swatch: Color32::from_rgb(62, 95, 72),
    },
    OnlineTile {
        tile: BaseTile::GoogleHybrid,
        label: "Google Hybrid",
        description: "Satellite with labels",
        attribution: "Google imagery",
        swatch: Color32::from_rgb(74, 109, 79),
    },
    OnlineTile {
        tile: BaseTile::GoogleTerrain,
        label: "Google Terrain",
        description: "Terrain basemap",
        attribution: "Google terrain",
        swatch: Color32::from_rgb(185, 176, 132),
    },
    OnlineTile {
        tile: BaseTile::BingMaps,
        label: "Bing Street",
        description: "Road map via quadkey",
        attribution: "Bing / Microsoft",
        swatch: Color32::from_rgb(191, 187, 166),
    },
    OnlineTile {
        tile: BaseTile::BingSatellite,
        label: "Bing Sat",
        description: "Satellite imagery via quadkey",
        attribution: "Bing / Microsoft",
        swatch: Color32::from_rgb(56, 91, 71),
    },
    OnlineTile {
        tile: BaseTile::BingHybrid,
        label: "Bing Hybrid",
        description: "Hybrid imagery via quadkey",
        attribution: "Bing / Microsoft",
        swatch: Color32::from_rgb(67, 104, 78),
    },
    OnlineTile {
        tile: BaseTile::EsriClarity,
        label: "Esri Clarity",
        description: "World imagery clarity",
        attribution: "Esri / ArcGIS",
        swatch: Color32::from_rgb(58, 93, 70),
    },
    OnlineTile {
        tile: BaseTile::EsriNatGeoWorld,
        label: "Esri NatGeo",
        description: "National Geographic world map",
        attribution: "Esri / ArcGIS",
        swatch: Color32::from_rgb(203, 187, 135),
    },
    OnlineTile {
        tile: BaseTile::EsriUsaTopoMaps,
        label: "Esri USA Topo",
        description: "USA topographic map",
        attribution: "Esri / ArcGIS",
        swatch: Color32::from_rgb(194, 174, 122),
    },
    OnlineTile {
        tile: BaseTile::EsriWorldTopo,
        label: "Esri World Topo",
        description: "World topographic map",
        attribution: "Esri / ArcGIS",
        swatch: Color32::from_rgb(190, 172, 123),
    },
    OnlineTile {
        tile: BaseTile::UsgsBasemap,
        label: "USGS Topo",
        description: "USGS topo basemap",
        attribution: "USGS / National Map",
        swatch: Color32::from_rgb(180, 167, 126),
    },
    OnlineTile {
        tile: BaseTile::UsgsImageryOnly,
        label: "USGS Imagery",
        description: "USGS imagery only",
        attribution: "USGS / National Map",
        swatch: Color32::from_rgb(65, 98, 73),
    },
    OnlineTile {
        tile: BaseTile::UsgsImageryTopo,
        label: "USGS Img Topo",
        description: "USGS imagery with topo",
        attribution: "USGS / National Map",
        swatch: Color32::from_rgb(78, 105, 79),
    },
    OnlineTile {
        tile: BaseTile::UsgsShadedRelief,
        label: "USGS Relief",
        description: "USGS shaded relief",
        attribution: "USGS / National Map",
        swatch: Color32::from_rgb(166, 156, 135),
    },
    OnlineTile {
        tile: BaseTile::NaipUsdaConusPrime,
        label: "NAIP USDA",
        description: "USDA CONUS aerial imagery",
        attribution: "USDA NAIP",
        swatch: Color32::from_rgb(66, 101, 75),
    },
    OnlineTile {
        tile: BaseTile::OpenTopoMap,
        label: "OpenTopoMap",
        description: "Open topographic tiles",
        attribution: "OpenTopoMap / OSM",
        swatch: Color32::from_rgb(190, 174, 121),
    },
    OnlineTile {
        tile: BaseTile::MtbMapCzEurope,
        label: "MTBMap.cz",
        description: "MTB map Europe",
        attribution: "MTBMap.cz / OSM",
        swatch: Color32::from_rgb(154, 174, 137),
    },
    OnlineTile {
        tile: BaseTile::MichelinOsm,
        label: "Michelin OSM",
        description: "Michelin-style OSM map",
        attribution: "ViaMichelin / OSM",
        swatch: Color32::from_rgb(204, 190, 142),
    },
    OnlineTile {
        tile: BaseTile::CycleOsm,
        label: "CycleOSM",
        description: "Cycling-focused OSM map",
        attribution: "CycleOSM / OSM",
        swatch: Color32::from_rgb(169, 184, 151),
    },
    OnlineTile {
        tile: BaseTile::OpenSeaMapBaseChart,
        label: "SeaMap Base",
        description: "OpenSeaMap base chart",
        attribution: "OpenSeaMap / OSM",
        swatch: Color32::from_rgb(100, 136, 170),
    },
    OnlineTile {
        tile: BaseTile::OpenSeaMapSeamarks,
        label: "Seamarks",
        description: "OpenSeaMap seamark overlay",
        attribution: "OpenSeaMap / OSM",
        swatch: Color32::from_rgb(92, 128, 163),
    },
    OnlineTile {
        tile: BaseTile::PolandOrtofotoStd,
        label: "PL Ortofoto",
        description: "Poland WMTS ortho imagery",
        attribution: "Geoportal Poland",
        swatch: Color32::from_rgb(62, 95, 73),
    },
    OnlineTile {
        tile: BaseTile::BasemapDeRasterFarbe,
        label: "basemap.de Color",
        description: "German raster color map",
        attribution: "basemap.de",
        swatch: Color32::from_rgb(189, 184, 166),
    },
    OnlineTile {
        tile: BaseTile::BasemapDeRasterGrau,
        label: "basemap.de Gray",
        description: "German raster gray map",
        attribution: "basemap.de",
        swatch: Color32::from_rgb(160, 160, 160),
    },
    OnlineTile {
        tile: BaseTile::CanadaTransportation,
        label: "Canada Transport",
        description: "Canada transportation WMS",
        attribution: "Natural Resources Canada",
        swatch: Color32::from_rgb(188, 186, 168),
    },
    OnlineTile {
        tile: BaseTile::CanadaToporama,
        label: "Canada Toporama",
        description: "Canada topographic WMS",
        attribution: "Natural Resources Canada",
        swatch: Color32::from_rgb(187, 172, 126),
    },
    OnlineTile {
        tile: BaseTile::GrgGoogleRoadOnlyOverlay,
        label: "GRG Road Overlay",
        description: "Google road-only overlay",
        attribution: "Google tiles",
        swatch: Color32::from_rgb(194, 189, 168),
    },
    OnlineTile {
        tile: BaseTile::GrgGoogleTerrainShadingOverlay,
        label: "GRG Terrain Shade",
        description: "Google terrain shading overlay",
        attribution: "Google terrain",
        swatch: Color32::from_rgb(150, 142, 122),
    },
    OnlineTile {
        tile: BaseTile::GrgWaymarkedTrailsCycleRoutesOverlay,
        label: "GRG Cycle Routes",
        description: "Waymarked cycle route overlay",
        attribution: "Waymarked Trails / OSM",
        swatch: Color32::from_rgb(108, 146, 183),
    },
    OnlineTile {
        tile: BaseTile::FemaNfhlFloodHazardZones,
        label: "FEMA Flood",
        description: "NFHL flood hazard WMS overlay",
        attribution: "FEMA NFHL",
        swatch: Color32::from_rgb(86, 128, 180),
    },
];

pub struct TileSwitch<F>
where
    F: FnMut(BaseTile),
{
    pub menu_state: UiStateHandle,
    pub current: BaseTile,
    pub on_change: F,
}

impl<F> TileSwitch<F>
where
    F: FnMut(BaseTile),
{
    pub fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().show_tiles_overlay {
            return;
        }

        let mut selected_online_tile = None;
        let active_label = online_tile_label(self.current.clone()).unwrap_or("Unknown");

        let response = PanelShell::new("tiles_panel")
            .title("Map Tiles")
            .subtitle("Choose an online or offline basemap")
            .icon(UiIcon::Stack)
            .width(TILES_PANEL_W)
            .header_height(64.0)
            .right_margin(16)
            .show_with_footer(
                ui,
                |ui, theme| {
                    selected_online_tile = self.show_body(ui, theme);
                },
                |ui, theme| {
                    footer(ui, theme, active_label);
                },
            );

        if response.close_clicked {
            self.menu_state.write().show_tiles_overlay = false;
        }

        if let Some(tile) = selected_online_tile {
            self.current = tile;
            (self.on_change)(tile);
            ui.ctx().request_repaint();
        }
    }

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme) -> Option<BaseTile> {
        let source_id = Id::new("tiles_panel_source");
        let selected_tile_id = Id::new("tiles_panel_selected_tile");

        let mut source: TileSource = ui
            .ctx()
            .data(|data| data.get_temp(source_id).unwrap_or(TileSource::Online));

        let selected_tile: BaseTile = ui
            .ctx()
            .data(|data| data.get_temp(selected_tile_id).unwrap_or(self.current));

        segmented_source_toggle(ui, theme, &mut source);

        ui.ctx()
            .data_mut(|data| data.insert_temp(source_id, source));

        ui.add_space(18.0);

        let selected = match source {
            TileSource::Online => self.show_online(ui, theme, selected_tile),
            TileSource::Local => {
                self.show_local(ui, theme);
                None
            }
        };

        if let Some(tile) = selected {
            ui.ctx()
                .data_mut(|data| data.insert_temp(selected_tile_id, tile));

            return Some(tile);
        }

        None
    }

    fn show_online(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        selected_tile: BaseTile,
    ) -> Option<BaseTile> {
        info_line(
            ui,
            theme,
            UiIcon::Radio,
            "Streamed over the network. Requires a connection.",
        );

        ui.add_space(12.0);

        let mut selected = None;
        let card_gap = 10.0;
        let scroll_h = (ui.available_height() - 4.0).max(160.0);

        ScrollArea::vertical()
            .id_salt("tiles_online_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let card_w = ((ui.available_width() - card_gap) / 2.0).max(150.0);

                for row in ONLINE_TILES.chunks(2) {
                    ui.horizontal(|ui| {
                        for tile in row {
                            if online_tile_card(
                                ui,
                                theme,
                                *tile,
                                selected_tile == tile.tile,
                                card_w,
                            ) {
                                selected = Some(tile.tile);
                            }
                        }

                        if row.len() == 1 {
                            ui.allocate_exact_size(vec2(card_w, 1.0), Sense::hover());
                        }
                    });

                    ui.add_space(card_gap);
                }
            });

        selected
    }

    fn show_local(&self, ui: &mut Ui, theme: UiTheme) {
        info_line(
            ui,
            theme,
            UiIcon::MapPin,
            "Stored on this device. Local tile loading is TODO in core.",
        );

        ui.add_space(12.0);

        let local_tiles_id = Id::new("tiles_panel_local_tiles");
        let active_local_id = Id::new("tiles_panel_active_local");
        let adding_id = Id::new("tiles_panel_adding");

        let mut local_tiles: Vec<LocalTile> = ui.ctx().data_mut(|data| {
            data.get_persisted(local_tiles_id)
                .unwrap_or_else(default_local_tiles)
        });

        let mut active_local: Option<String> = ui
            .ctx()
            .data_mut(|data| data.get_persisted(active_local_id).unwrap_or(None));

        let mut adding: bool = ui
            .ctx()
            .data(|data| data.get_temp(adding_id).unwrap_or(false));

        if local_tiles.is_empty() && !adding {
            local_empty_state(ui, theme);
            ui.add_space(12.0);
        }

        let mut remove_id = None;

        for tile in &local_tiles {
            let active = active_local.as_deref() == Some(tile.id.as_str());

            if local_tile_row(ui, theme, tile, active) {
                active_local = Some(tile.id.clone());

                ui.ctx()
                    .data_mut(|data| data.insert_persisted(active_local_id, active_local.clone()));

                // TODO core/map:
                // Switch to this local tile source once MBTiles/PMTiles/directory support exists.
            }

            if local_remove_clicked(ui, theme, &tile.id, tile.name.as_str()) {
                remove_id = Some(tile.id.clone());
            }

            ui.add_space(8.0);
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
            ui.add_space(4.0);

            if add_local_form(ui, theme, &mut local_tiles, local_tiles_id, active_local_id) {
                adding = false;
                ui.ctx()
                    .data_mut(|data| data.insert_temp(adding_id, adding));
            }
        } else if add_local_button(ui, theme) {
            adding = true;
            ui.ctx()
                .data_mut(|data| data.insert_temp(adding_id, adding));
        }
    }
}

fn segmented_source_toggle(ui: &mut Ui, theme: UiTheme, source: &mut TileSource) {
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());

    ui.painter().rect_filled(outer, 9.0, theme.input);
    ui.painter().rect_stroke(
        outer,
        9.0,
        Stroke::new(1.0, theme.border),
        StrokeKind::Inside,
    );

    let inner = outer.shrink(4.0);
    let gap = 4.0;
    let w = (inner.width() - gap) / 2.0;

    let online_rect = Rect::from_min_size(inner.min, vec2(w, inner.height()));
    let local_rect = Rect::from_min_size(
        pos2(online_rect.right() + gap, inner.top()),
        vec2(w, inner.height()),
    );

    if source_button(
        ui,
        theme,
        online_rect,
        UiIcon::NetworkWeb,
        "Online",
        *source == TileSource::Online,
        Id::new("tiles_source_online"),
    ) {
        *source = TileSource::Online;
    }

    if source_button(
        ui,
        theme,
        local_rect,
        UiIcon::Local,
        "Local",
        *source == TileSource::Local,
        Id::new("tiles_source_local"),
    ) {
        *source = TileSource::Local;
    }
}

fn source_button(
    ui: &mut Ui,
    theme: UiTheme,
    rect: Rect,
    icon: UiIcon,
    label: &str,
    active: bool,
    id: Id,
) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if active {
        theme.primary
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        Color32::TRANSPARENT
    };

    let text = if active {
        theme.primary_text
    } else {
        theme.text_muted
    };

    ui.painter().rect_filled(rect, 7.0, fill);

    let text_pos = pos2(rect.center().x - 8.0, rect.center().y);
    let icon_pos = pos2(text_pos.x - 24.0, rect.center().y);

    phosphor_icon(ui, icon_pos, icon, text, 14.0);

    ui.painter().text(
        text_pos,
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        text,
    );

    response.clicked()
}

fn info_line(ui: &mut Ui, theme: UiTheme, icon: UiIcon, text: &str) {
    ui.horizontal(|ui| {
        let (icon_rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());

        phosphor_icon(ui, icon_rect.center(), icon, theme.primary, 13.0);

        ui.label(RichText::new(text).size(12.0).color(theme.text_muted));
    });
}

fn online_tile_card(
    ui: &mut Ui,
    theme: UiTheme,
    tile: OnlineTile,
    active: bool,
    width: f32,
) -> bool {
    let height = 150.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());

    let fill = if active {
        Color32::from_rgba_premultiplied(235, 236, 238, 26)
    } else if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };

    let stroke = if active {
        Stroke::new(1.0, theme.primary)
    } else {
        Stroke::new(1.0, theme.border)
    };

    ui.painter().rect_filled(rect, 12.0, fill);
    ui.painter()
        .rect_stroke(rect, 12.0, stroke, StrokeKind::Inside);

    let swatch_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 64.0));

    ui.painter().rect_filled(swatch_rect, 12.0, tile.swatch);

    let dot_color = Color32::from_rgba_premultiplied(0, 0, 0, 34);
    let mut x = swatch_rect.left() + 4.0;

    while x < swatch_rect.right() {
        let mut y = swatch_rect.top() + 4.0;

        while y < swatch_rect.bottom() {
            ui.painter().circle_filled(pos2(x, y), 1.0, dot_color);
            y += 8.0;
        }

        x += 8.0;
    }

    if active {
        let check_rect = Rect::from_center_size(
            pos2(swatch_rect.right() - 16.0, swatch_rect.top() + 16.0),
            vec2(20.0, 20.0),
        );

        ui.painter()
            .circle_filled(check_rect.center(), 10.0, theme.primary);
        phosphor_icon(
            ui,
            check_rect.center(),
            UiIcon::Check,
            theme.primary_text,
            12.0,
        );
    }

    let text_left = rect.left() + 10.0;
    let text_top = swatch_rect.bottom() + 12.0;
    let text_clip = Rect::from_min_max(
        pos2(text_left, text_top),
        pos2(rect.right() - 10.0, rect.bottom() - 8.0),
    );

    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, text_top),
        Align2::LEFT_TOP,
        tile.label,
        FontId::proportional(14.0),
        theme.text,
    );

    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, text_top + 22.0),
        Align2::LEFT_TOP,
        tile.description,
        FontId::proportional(12.0),
        theme.text_muted,
    );

    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, text_top + 48.0),
        Align2::LEFT_TOP,
        tile.attribution,
        FontId::proportional(10.0),
        Color32::from_rgba_premultiplied(
            theme.text_muted.r(),
            theme.text_muted.g(),
            theme.text_muted.b(),
            170,
        ),
    );

    response.clicked()
}

fn local_empty_state(ui: &mut Ui, theme: UiTheme) {
    Frame::new()
        .fill(Color32::from_rgba_premultiplied(34, 34, 34, 90))
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(12.0)
        .inner_margin(Margin::same(20))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());

                ui.painter()
                    .circle_filled(icon_rect.center(), 20.0, theme.primary_soft);
                phosphor_icon(ui, icon_rect.center(), UiIcon::Stack, theme.text, 20.0);

                ui.add_space(8.0);

                ui.label(
                    RichText::new("No offline tiles yet")
                        .size(14.0)
                        .strong()
                        .color(theme.text),
                );

                ui.add_space(4.0);

                ui.label(
                    RichText::new(
                        "Add an MBTiles, PMTiles, or XYZ tile directory to view maps offline.",
                    )
                    .size(12.0)
                    .color(theme.text_muted),
                );
            });
        });
}

fn local_tile_row(ui: &mut Ui, theme: UiTheme, tile: &LocalTile, active: bool) -> bool {
    let row_h = 82.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());

    let fill = if active {
        Color32::from_rgba_premultiplied(235, 236, 238, 26)
    } else if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };

    let stroke = if active {
        Stroke::new(1.0, theme.primary)
    } else {
        Stroke::new(1.0, theme.border)
    };

    ui.painter().rect_filled(rect, 12.0, fill);
    ui.painter()
        .rect_stroke(rect, 12.0, stroke, StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.top() + 18.0),
        vec2(38.0, 38.0),
    );

    ui.painter().rect_filled(
        icon_rect,
        9.0,
        if active { theme.primary } else { theme.input },
    );

    phosphor_icon(
        ui,
        icon_rect.center(),
        if active { UiIcon::Check } else { UiIcon::Rect },
        if active {
            theme.primary_text
        } else {
            theme.text_muted
        },
        18.0,
    );

    let text_left = icon_rect.right() + 12.0;
    let text_right = rect.right() - 48.0;
    let clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 10.0),
        pos2(text_right, rect.bottom() - 8.0),
    );

    ui.painter().with_clip_rect(clip).text(
        pos2(text_left, rect.top() + 18.0),
        Align2::LEFT_CENTER,
        &tile.name,
        FontId::proportional(14.0),
        theme.text,
    );

    ui.painter().with_clip_rect(clip).text(
        pos2(text_left, rect.top() + 38.0),
        Align2::LEFT_CENTER,
        &tile.path,
        FontId::monospace(11.0),
        theme.text_muted,
    );

    let tag_rect = Rect::from_min_size(pos2(text_left, rect.top() + 54.0), vec2(78.0, 18.0));

    ui.painter().rect_filled(tag_rect, 4.0, theme.input);

    ui.painter().text(
        tag_rect.center(),
        Align2::CENTER_CENTER,
        tile.format.label(),
        FontId::proportional(10.0),
        theme.text_muted,
    );

    if tile.size_mb > 0 {
        ui.painter().text(
            pos2(tag_rect.right() + 8.0, tag_rect.center().y),
            Align2::LEFT_CENTER,
            size_label(tile.size_mb),
            FontId::proportional(10.0),
            theme.text_muted,
        );
    }

    response.clicked()
}

fn local_remove_clicked(ui: &mut Ui, theme: UiTheme, id: &str, _name: &str) -> bool {
    let rect = Rect::from_min_size(
        pos2(ui.min_rect().right() - 42.0, ui.cursor().min.y - 58.0),
        vec2(30.0, 30.0),
    );

    let response = ui.interact(rect, Id::new(("tiles_remove_local", id)), Sense::click());

    let fill = if response.hovered() {
        theme.danger_bg
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().rect_filled(rect, 7.0, fill);

    phosphor_icon(
        ui,
        rect.center(),
        UiIcon::Close,
        if response.hovered() {
            theme.danger
        } else {
            theme.text_muted
        },
        15.0,
    );

    response.clicked()
}

fn add_local_button(ui: &mut Ui, theme: UiTheme) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());

    let fill = if response.hovered() {
        Color32::from_rgba_premultiplied(235, 236, 238, 18)
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().rect_filled(rect, 12.0, fill);
    ui.painter().rect_stroke(
        rect,
        12.0,
        Stroke::new(1.0, theme.border),
        StrokeKind::Inside,
    );

    ui.painter().text(
        pos2(rect.center().x - 72.0, rect.center().y),
        Align2::CENTER_CENTER,
        "+",
        FontId::proportional(20.0),
        theme.text_muted,
    );

    ui.painter().text(
        pos2(rect.center().x - 52.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Add local tile source",
        FontId::proportional(14.0),
        theme.text_muted,
    );

    response.clicked()
}

fn add_local_form(
    ui: &mut Ui,
    theme: UiTheme,
    local_tiles: &mut Vec<LocalTile>,
    local_tiles_id: Id,
    active_local_id: Id,
) -> bool {
    let name_id = Id::new("tiles_add_local_name");
    let path_id = Id::new("tiles_add_local_path");
    let format_id = Id::new("tiles_add_local_format");

    let mut name: String = ui
        .ctx()
        .data(|data| data.get_temp(name_id).unwrap_or_default());

    let mut path: String = ui
        .ctx()
        .data(|data| data.get_temp(path_id).unwrap_or_default());

    let mut format: LocalTileFormat = ui
        .ctx()
        .data(|data| data.get_temp(format_id).unwrap_or(LocalTileFormat::Mbtiles));

    let mut done = false;
    let mut cancel = false;

    Frame::new()
        .fill(Color32::from_rgba_premultiplied(34, 34, 34, 120))
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(12.0)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            section_title(ui, theme, "DISPLAY NAME");
            ui.add_space(6.0);

            if text_input(
                ui,
                theme,
                "tiles_local_name_input",
                &mut name,
                "e.g. AO — Baltic Region",
            ) {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(name_id, name.clone()));
            }

            ui.add_space(12.0);

            section_title(ui, theme, "FILE OR DIRECTORY PATH");
            ui.add_space(6.0);

            if text_input(
                ui,
                theme,
                "tiles_local_path_input",
                &mut path,
                "/sdcard/tiles/region.mbtiles",
            ) {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(path_id, path.clone()));
            }

            ui.add_space(12.0);

            section_title(ui, theme, "FORMAT");
            ui.add_space(6.0);

            styled_combo(
                ui,
                "tiles_local_format_combo",
                format.label(),
                ui.available_width(),
                theme,
                |ui| {
                    for item in LocalTileFormat::ALL {
                        ui.selectable_value(&mut format, item, item.label());
                    }
                },
            );

            ui.ctx()
                .data_mut(|data| data.insert_temp(format_id, format));

            ui.add_space(14.0);

            ui.horizontal(|ui| {
                let can_add = !name.trim().is_empty() && !path.trim().is_empty();
                let add_w = (ui.available_width() - 8.0) * 0.65;

                if form_primary_button(ui, theme, "Add source", can_add, add_w) {
                    let id = format!("local-{}", local_tiles.len() + 1);

                    local_tiles.push(LocalTile {
                        id: id.clone(),
                        name: name.trim().to_owned(),
                        path: path.trim().to_owned(),
                        format,
                        size_mb: 0,
                    });

                    ui.ctx().data_mut(|data| {
                        data.insert_persisted(local_tiles_id, local_tiles.clone())
                    });

                    ui.ctx()
                        .data_mut(|data| data.insert_persisted(active_local_id, Some(id)));

                    ui.ctx().data_mut(|data| {
                        data.remove::<String>(name_id);
                        data.remove::<String>(path_id);
                        data.remove::<LocalTileFormat>(format_id);
                    });

                    done = true;
                }

                if form_secondary_button(ui, theme, "Cancel") {
                    ui.ctx().data_mut(|data| {
                        data.remove::<String>(name_id);
                        data.remove::<String>(path_id);
                        data.remove::<LocalTileFormat>(format_id);
                    });

                    cancel = true;
                }
            });
        });

    done || cancel
}

fn form_primary_button(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    enabled: bool,
    width: f32,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());

    let fill = if enabled {
        if response.hovered() {
            theme.primary_hover
        } else {
            theme.primary
        }
    } else {
        theme.secondary
    };

    let text = if enabled {
        theme.primary_text
    } else {
        theme.text_muted
    };

    ui.painter().rect_filled(rect, 8.0, fill);

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(14.0),
        text,
    );

    enabled && response.clicked()
}

fn form_secondary_button(ui: &mut Ui, theme: UiTheme, label: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());

    let fill = if response.hovered() {
        theme.secondary_hover
    } else {
        theme.secondary
    };

    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, theme.border),
        StrokeKind::Inside,
    );

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(14.0),
        theme.text,
    );

    response.clicked()
}

fn footer(ui: &mut Ui, theme: UiTheme, active_label: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Active basemap:")
                .size(12.0)
                .color(theme.text_muted),
        );

        ui.label(
            RichText::new(active_label)
                .size(12.0)
                .strong()
                .color(theme.text),
        );
    });
}

fn online_tile_label(tile: BaseTile) -> Option<&'static str> {
    ONLINE_TILES
        .iter()
        .find(|entry| entry.tile == tile)
        .map(|entry| entry.label)
}

fn size_label(size_mb: u64) -> String {
    if size_mb >= 1024 {
        format!("{:.1} GB", size_mb as f32 / 1024.0)
    } else {
        format!("{size_mb} MB")
    }
}

fn default_local_tiles() -> Vec<LocalTile> {
    vec![LocalTile {
        id: "local-1".to_owned(),
        name: "AO — Baltic Region".to_owned(),
        path: "/sdcard/tiles/baltic.mbtiles".to_owned(),
        format: LocalTileFormat::Mbtiles,
        size_mb: 842,
    }]
}
