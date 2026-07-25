use crate::ui::components::tokens::*;
use crate::{
    map::{BaseTile, LocalTileFormat, LocalTileSource},
    ui::{
        components::{
            ComponentDisplay, ComponentIcons, ComponentInputs, ComponentLayout, ComponentSelection,
            InputWidth, PanelShell, Segment, TextInputSpec, UiIcon, UiTheme, phosphor_icon,
        },
        platform_tiles,
        state::UiStateHandle,
    },
};
use eframe::egui::{
    Align2, Color32, FontId, Frame, Id, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum TileSource {
    Online,
    Local,
}

impl TileSource {
    const SEGMENTS: [Segment<Self>; 2] = [
        Segment {
            value: Self::Online,
            icon: UiIcon::NetworkWeb,
            label: "Online",
        },
        Segment {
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

pub struct TileSwitch<'a, F, L>
where
    F: FnMut(BaseTile),
    L: FnMut(&LocalTileSource) -> Result<(), String>,
{
    pub menu_state: UiStateHandle,
    pub current: BaseTile,
    pub current_local: Option<&'a str>,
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
        let response = PanelShell::new("tiles_panel")
            .title("Map Tiles")
            .subtitle("Choose an online or offline basemap")
            .icon(UiIcon::Map)
            .show(ui, |ui, theme| {
                selected_online_tile = self.show_body(ui, theme);
            });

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

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme) -> Option<TileSelection> {
        let source_id = Id::new("tiles_panel_source");
        let selected_tile_id = Id::new("tiles_panel_selected_tile");

        let mut source: TileSource = ui
            .ctx()
            .data(|data| data.get_temp(source_id).unwrap_or(TileSource::Online));

        let selected_tile: BaseTile = ui
            .ctx()
            .data(|data| data.get_temp(selected_tile_id).unwrap_or(self.current));

        ComponentSelection::segmented_control(
            ui,
            theme,
            "tiles_panel_source_segmented",
            &mut source,
            &TileSource::SEGMENTS,
        );

        ui.ctx()
            .data_mut(|data| data.insert_temp(source_id, source));

        ui.add_space(S18);

        let mut selected = None;
        let list_height = (ui.available_height() - 62.0).max(120.0);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), list_height),
            eframe::egui::Layout::top_down(eframe::egui::Align::Min),
            |ui| {
                selected = match source {
                    TileSource::Online => self
                        .show_online(
                            ui,
                            theme,
                            self.current_local.is_none().then_some(selected_tile),
                        )
                        .map(TileSelection::Online),
                    TileSource::Local => self.show_local(ui, theme).map(TileSelection::Local),
                };
            },
        );

        if let Some(TileSelection::Online(tile)) = selected.as_ref() {
            ui.ctx()
                .data_mut(|data| data.insert_temp(selected_tile_id, *tile));
        }

        ui.add_space(S8);
        active_tile_footer(ui, theme, self.current, self.current_local);

        selected
    }

    fn show_online(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        selected_tile: Option<BaseTile>,
    ) -> Option<BaseTile> {
        ComponentDisplay::info_line(
            ui,
            theme,
            UiIcon::Radio,
            "Streamed over the network. Requires a connection.",
        );

        ui.add_space(S12);

        let mut selected = None;
        let scroll_h = (ui.available_height() - 4.0).max(160.0);

        ScrollArea::vertical()
            .id_salt("tiles_online_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for tile in ONLINE_TILES {
                    if online_tile_card(ui, theme, *tile, selected_tile == Some(tile.tile)) {
                        selected = Some(tile.tile);
                    }
                    ui.add_space(S8);
                }
            });

        selected
    }

    fn show_local(&self, ui: &mut Ui, theme: UiTheme) -> Option<LocalTileSource> {
        ComponentDisplay::info_line(
            ui,
            theme,
            UiIcon::MapPin,
            "Stored on this device and available without a network connection.",
        );

        ui.add_space(S12);

        let local_tiles_id = Id::new("tiles_panel_local_tiles");
        let active_local_id = Id::new("tiles_panel_active_local");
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
        let list_height = (ui.available_height() - 54.0).max(110.0);
        ScrollArea::vertical()
            .id_salt("tiles_local_scroll")
            .max_height(list_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width());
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
            });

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

fn online_tile_card(ui: &mut Ui, theme: UiTheme, tile: OnlineTile, active: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 82.0), Sense::click());

    let fill = if active {
        theme.card
    } else if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };

    let stroke = if active {
        Stroke::new(SW, theme.border_active)
    } else {
        Stroke::new(SW, theme.border)
    };

    ui.painter().rect_filled(rect, 12.0, fill);
    ui.painter()
        .rect_stroke(rect, 12.0, stroke, StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.center().y - 18.0),
        vec2(36.0, 36.0),
    );
    ui.painter().rect_filled(
        icon_rect,
        R8,
        if active {
            Color32::from_rgb(232, 234, 236)
        } else {
            theme.input
        },
    );
    phosphor_icon(
        ui,
        icon_rect.center(),
        if active {
            UiIcon::Check
        } else {
            UiIcon::NetworkWeb
        },
        if active {
            Color32::from_rgb(20, 23, 26)
        } else {
            theme.text_muted
        },
        17.0,
    );

    let text_left = icon_rect.right() + 12.0;
    let text_top = rect.top() + 12.0;
    let text_clip = Rect::from_min_max(
        pos2(text_left, text_top),
        pos2(rect.right() - 12.0, rect.bottom() - 8.0),
    );

    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, text_top),
        Align2::LEFT_TOP,
        tile.label,
        FontId::proportional(FM),
        theme.text,
    );

    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, text_top + 20.0),
        Align2::LEFT_TOP,
        tile.description,
        FontId::proportional(FS),
        theme.text_muted,
    );

    let tag_font = FontId::proportional(9.0);
    let tag_galley = ui.painter().layout_no_wrap(
        tile.attribution.to_uppercase(),
        tag_font.clone(),
        theme.text_muted,
    );
    let tag_rect = Rect::from_min_size(
        pos2(text_left, text_top + 42.0),
        vec2(tag_galley.size().x + 10.0, 16.0),
    );
    ui.painter().rect_filled(tag_rect, R4, theme.input);
    ui.painter().galley(
        tag_rect.min + vec2(5.0, (tag_rect.height() - tag_galley.size().y) * 0.5),
        tag_galley,
        theme.text_muted,
    );

    response.clicked()
}

fn active_tile_footer(ui: &mut Ui, theme: UiTheme, online: BaseTile, local_id: Option<&str>) {
    let local = local_id.and_then(|id| {
        ui.ctx().data_mut(|data| {
            data.get_persisted::<Vec<LocalTileSource>>(Id::new("tiles_panel_local_tiles"))
                .unwrap_or_else(default_local_tiles)
                .into_iter()
                .find(|tile| tile.id == id)
        })
    });
    let (name, detail, icon) = if let Some(local) = local {
        (
            local.name,
            format!("{} · Offline", local.format.label()),
            UiIcon::Local,
        )
    } else {
        let tile = ONLINE_TILES
            .iter()
            .find(|tile| tile.tile == online)
            .copied()
            .unwrap_or(ONLINE_TILES[0]);
        (
            tile.label.to_owned(),
            "Online basemap".to_owned(),
            UiIcon::NetworkWeb,
        )
    };

    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
    ui.painter().rect_filled(rect, R10, theme.card);
    ui.painter().rect_stroke(
        rect,
        R10,
        Stroke::new(SW, theme.border_active),
        StrokeKind::Inside,
    );
    ComponentIcons::paint(
        ui,
        pos2(rect.left() + 20.0, rect.center().y),
        icon,
        theme.primary,
        15.0,
    );
    ui.painter().text(
        pos2(rect.left() + 38.0, rect.top() + 14.0),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(FS),
        theme.text,
    );
    ui.painter().text(
        pos2(rect.left() + 38.0, rect.top() + 32.0),
        Align2::LEFT_CENTER,
        detail,
        FontId::proportional(10.0),
        theme.text_muted,
    );
    ui.painter().text(
        pos2(rect.right() - 12.0, rect.center().y),
        Align2::RIGHT_CENTER,
        "ACTIVE",
        FontId::proportional(10.0),
        theme.primary,
    );
}

fn short_path(path: &str, max_chars: usize) -> String {
    if path.chars().count() <= max_chars {
        return path.to_owned();
    }

    let normalized = path.replace('\\', "/");
    let segments = normalized
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    let tail = if segments.len() >= 2 {
        format!(
            "{}/{}",
            segments[segments.len() - 2],
            segments[segments.len() - 1]
        )
    } else {
        segments.last().copied().unwrap_or(path).to_owned()
    };
    format!("…/{tail}")
}

fn local_empty_state(ui: &mut Ui, theme: UiTheme) {
    Frame::new()
        .fill(Color32::from_rgba_premultiplied(34, 34, 34, 90))
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R12)
        .inner_margin(Margin::same(20))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());

                ui.painter()
                    .circle_filled(icon_rect.center(), 20.0, theme.primary_soft);

                phosphor_icon(ui, icon_rect.center(), UiIcon::Stack, theme.text, 20.0);

                ui.add_space(S8);

                ui.label(
                    RichText::new("No offline tiles yet")
                        .size(FM)
                        .strong()
                        .color(theme.text),
                );

                ui.add_space(S4);

                ui.label(
                    RichText::new(
                        "Add an MBTiles, PMTiles, or XYZ tile directory to view maps offline.",
                    )
                    .size(FS)
                    .color(theme.text_muted),
                );
            });
        });
}

enum LocalTileAction {
    None,
    Select,
    Remove,
}

fn local_tile_row(
    ui: &mut Ui,
    theme: UiTheme,
    tile: &LocalTileSource,
    active: bool,
) -> LocalTileAction {
    let row_h = 82.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width().max(1.0), row_h), Sense::click());

    let fill = if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };

    let stroke = if active {
        Stroke::new(SW, theme.border_active)
    } else {
        Stroke::new(SW, theme.border)
    };

    ui.painter().rect_filled(rect, 12.0, fill);
    ui.painter()
        .rect_stroke(rect, 12.0, stroke, StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.top() + 20.0),
        vec2(36.0, 36.0),
    );

    ui.painter().rect_filled(
        icon_rect,
        R8,
        if active {
            Color32::from_rgb(232, 234, 236)
        } else {
            theme.input
        },
    );

    phosphor_icon(
        ui,
        icon_rect.center(),
        if active { UiIcon::Check } else { UiIcon::Rect },
        if active {
            Color32::from_rgb(20, 23, 26)
        } else {
            theme.text_muted
        },
        17.0,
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
        FontId::proportional(FM + 0.5),
        theme.text,
    );

    ui.painter().with_clip_rect(clip).text(
        pos2(text_left, rect.top() + 38.0),
        Align2::LEFT_CENTER,
        short_path(&tile.path, 44),
        FontId::monospace(11.0),
        theme.text_muted,
    );

    let tag_width = match tile.format {
        LocalTileFormat::Mbtiles | LocalTileFormat::Pmtiles => 56.0,
        LocalTileFormat::Directory => 86.0,
    };
    let tag_rect = Rect::from_min_size(pos2(text_left, rect.top() + 56.0), vec2(tag_width, 17.0));

    ui.painter().rect_filled(tag_rect, 4.0, theme.input);

    ui.painter().text(
        tag_rect.center(),
        Align2::CENTER_CENTER,
        tile.format.label().to_uppercase(),
        FontId::proportional(FMONO),
        theme.text_muted,
    );

    if tile.size_mb > 0 {
        ui.painter().text(
            pos2(tag_rect.right() + 8.0, tag_rect.center().y),
            Align2::LEFT_CENTER,
            size_label(tile.size_mb),
            FontId::proportional(FMONO),
            theme.text_muted,
        );
    }

    let rect = Rect::from_min_size(
        pos2(rect.right() - 42.0, rect.center().y - 15.0),
        vec2(30.0, 30.0),
    );

    let remove_response = ui.interact(
        rect,
        Id::new(("tiles_remove_local", &tile.id)),
        Sense::click(),
    );

    let fill = if remove_response.hovered() {
        theme.danger_bg
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().rect_filled(rect, R7, fill);

    phosphor_icon(
        ui,
        rect.center(),
        UiIcon::Trash,
        if remove_response.hovered() {
            theme.danger
        } else {
            theme.text_muted
        },
        15.0,
    );

    if remove_response.clicked() {
        LocalTileAction::Remove
    } else if response.clicked() {
        LocalTileAction::Select
    } else {
        LocalTileAction::None
    }
}

fn add_local_button(ui: &mut Ui, theme: UiTheme) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());

    let fill = if response.hovered() {
        Color32::from_rgba_unmultiplied(235, 236, 238, 12)
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().rect_filled(rect, 12.0, fill);

    paint_dashed_rect(ui, rect.shrink(0.5), 12.0, Stroke::new(SW, theme.border));

    let label = "Add local tile source";
    let font = FontId::proportional(FM);
    let label_galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), font.clone(), theme.text_muted);
    let group_width = 13.0 + 10.0 + label_galley.size().x;
    let plus_center = pos2(rect.center().x - group_width * 0.5 + 6.5, rect.center().y);
    ui.painter().text(
        plus_center,
        Align2::CENTER_CENTER,
        "+",
        FontId::proportional(19.0),
        theme.text_muted,
    );
    ui.painter().galley(
        pos2(
            plus_center.x + 13.0,
            rect.center().y - label_galley.size().y * 0.5,
        ),
        label_galley,
        theme.text_muted,
    );

    response.clicked()
}

fn paint_dashed_rect(ui: &Ui, rect: Rect, radius: f32, stroke: Stroke) {
    let dash = 4.0;
    let gap = 4.0;
    let horizontal_start = rect.left() + radius;
    let horizontal_end = rect.right() - radius;
    let vertical_start = rect.top() + radius;
    let vertical_end = rect.bottom() - radius;

    let mut x = horizontal_start;
    while x < horizontal_end {
        let end = (x + dash).min(horizontal_end);
        ui.painter()
            .line_segment([pos2(x, rect.top()), pos2(end, rect.top())], stroke);
        ui.painter()
            .line_segment([pos2(x, rect.bottom()), pos2(end, rect.bottom())], stroke);
        x += dash + gap;
    }

    let mut y = vertical_start;
    while y < vertical_end {
        let end = (y + dash).min(vertical_end);
        ui.painter()
            .line_segment([pos2(rect.left(), y), pos2(rect.left(), end)], stroke);
        ui.painter()
            .line_segment([pos2(rect.right(), y), pos2(rect.right(), end)], stroke);
        y += dash + gap;
    }

    let corners = [
        (
            pos2(rect.left() + radius, rect.top() + radius),
            std::f32::consts::PI,
        ),
        (
            pos2(rect.right() - radius, rect.top() + radius),
            std::f32::consts::FRAC_PI_2 * 3.0,
        ),
        (pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (
            pos2(rect.left() + radius, rect.bottom() - radius),
            std::f32::consts::FRAC_PI_2,
        ),
    ];
    for (center, start) in corners {
        let mut previous = center + vec2(start.cos(), start.sin()) * radius;
        for step in 1..=5 {
            let angle = start + std::f32::consts::FRAC_PI_2 * step as f32 / 5.0;
            let next = center + vec2(angle.cos(), angle.sin()) * radius;
            ui.painter().line_segment([previous, next], stroke);
            previous = next;
        }
    }
}

fn add_local_form(
    ui: &mut Ui,
    theme: UiTheme,
    local_tiles: &mut Vec<LocalTileSource>,
    local_tiles_id: Id,
    active_local_id: Id,
) -> bool {
    let name_id = Id::new("tiles_add_local_name");
    let path_id = Id::new("tiles_add_local_path");
    let format_id = Id::new("tiles_add_local_format");
    let pending_format_id = Id::new("tiles_add_local_pending_format");
    let picker_error_id = Id::new("tiles_add_local_picker_error");

    let mut name: String = ui
        .ctx()
        .data(|data| data.get_temp(name_id).unwrap_or_default());

    let mut path: String = ui
        .ctx()
        .data(|data| data.get_temp(path_id).unwrap_or_default());

    let mut format: LocalTileFormat = ui
        .ctx()
        .data(|data| data.get_temp(format_id).unwrap_or(LocalTileFormat::Mbtiles));

    if name.trim().is_empty() && !path.is_empty() {
        name = source_name(&path);
        ui.ctx()
            .data_mut(|data| data.insert_temp(name_id, name.clone()));
    }

    if let Some(result) = platform_tiles::poll_selection() {
        match result {
            Ok(selected_path) => {
                path = selected_path;
                if name.trim().is_empty() {
                    name = source_name(&path);
                }
                ui.ctx().data_mut(|data| {
                    data.insert_temp(path_id, path.clone());
                    data.insert_temp(name_id, name.clone());
                    data.remove::<String>(picker_error_id);
                    data.remove::<LocalTileFormat>(pending_format_id);
                });
            }
            Err(error) => {
                ui.ctx().data_mut(|data| {
                    data.insert_temp(picker_error_id, error);
                    data.remove::<LocalTileFormat>(pending_format_id);
                });
            }
        }
    }

    let mut done = false;
    let mut cancel = false;

    Frame::new()
        .fill(Color32::from_rgba_premultiplied(34, 34, 34, 120))
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R12)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ComponentLayout::section_title(ui, theme, "DISPLAY NAME");

            ui.add_space(S6);

            if ComponentInputs::text_input(
                ui,
                theme,
                TextInputSpec::text("tiles_local_name_input", "e.g. AO — Baltic Region"),
                &mut name,
            ) {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(name_id, name.clone()));
            }

            ui.add_space(S12);

            ComponentLayout::section_title(ui, theme, "SOURCE");

            ui.add_space(S6);

            let source_label = if path.is_empty() {
                match format {
                    LocalTileFormat::Mbtiles => "Choose .mbtiles file",
                    LocalTileFormat::Pmtiles => "Choose .pmtiles file",
                    LocalTileFormat::Directory => "Choose XYZ tile folder",
                }
            } else {
                &path
            };
            if source_picker_button(ui, theme, source_label) {
                begin_source_selection(ui, format, pending_format_id, picker_error_id, path_id);
            }

            ui.add_space(S12);

            ComponentLayout::section_title(ui, theme, "FORMAT");

            ui.add_space(S6);

            let previous_format = format;
            ComponentInputs::combo(
                ui,
                "tiles_local_format_combo",
                format.label(),
                InputWidth::Fill,
                theme,
                |ui| {
                    for item in LocalTileFormat::ALL {
                        ui.selectable_value(&mut format, item, item.label());
                    }
                },
            );

            ui.ctx()
                .data_mut(|data| data.insert_temp(format_id, format));
            if format != previous_format {
                path.clear();
                ui.ctx()
                    .data_mut(|data| data.insert_temp(path_id, String::new()));
                begin_source_selection(ui, format, pending_format_id, picker_error_id, path_id);
            }

            if let Some(error) = ui
                .ctx()
                .data(|data| data.get_temp::<String>(picker_error_id))
            {
                ui.add_space(S6);
                ui.colored_label(theme.danger, error);
            }

            ui.add_space(S14);

            ui.horizontal(|ui| {
                let can_add = !name.trim().is_empty() && !path.trim().is_empty();
                let add_w = (ui.available_width() - 8.0) * 0.65;

                if form_primary_button(ui, theme, "Add source", can_add, add_w) {
                    let id = format!("local-{}", uuid::Uuid::new_v4());

                    local_tiles.push(LocalTileSource {
                        id: id.clone(),
                        name: name.trim().to_owned(),
                        path: path.trim().to_owned(),
                        format,
                        size_mb: source_size_mb(&path, format),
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
                        data.remove::<LocalTileFormat>(pending_format_id);
                        data.remove::<String>(picker_error_id);
                    });

                    done = true;
                }

                if form_secondary_button(ui, theme, "Cancel") {
                    ui.ctx().data_mut(|data| {
                        data.remove::<String>(name_id);
                        data.remove::<String>(path_id);
                        data.remove::<LocalTileFormat>(format_id);
                        data.remove::<LocalTileFormat>(pending_format_id);
                        data.remove::<String>(picker_error_id);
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

    ui.painter().rect_filled(rect, R8, fill);

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(FM),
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

    ui.painter().rect_filled(rect, R8, fill);

    ui.painter()
        .rect_stroke(rect, 8.0, Stroke::new(SW, theme.border), StrokeKind::Inside);

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(FM),
        theme.text,
    );

    response.clicked()
}

fn source_picker_button(ui: &mut Ui, theme: UiTheme, label: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    ui.painter().rect_filled(
        rect,
        R8,
        if response.hovered() {
            theme.secondary_hover
        } else {
            theme.input
        },
    );
    ui.painter()
        .rect_stroke(rect, R8, Stroke::new(SW, theme.border), StrokeKind::Inside);
    phosphor_icon(
        ui,
        pos2(rect.left() + 18.0, rect.center().y),
        UiIcon::Local,
        theme.text_muted,
        15.0,
    );
    ui.painter()
        .with_clip_rect(rect.shrink2(vec2(38.0, 0.0)))
        .text(
            pos2(rect.left() + 34.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(FS),
            if label.starts_with("Choose ") {
                theme.text_muted
            } else {
                theme.text
            },
        );
    response.clicked()
}

fn begin_source_selection(
    ui: &Ui,
    format: LocalTileFormat,
    pending_format_id: Id,
    picker_error_id: Id,
    path_id: Id,
) {
    match platform_tiles::select_source(format) {
        Ok(Some(selected_path)) => {
            ui.ctx().data_mut(|data| {
                data.insert_temp(path_id, selected_path);
                data.remove::<String>(picker_error_id);
            });
        }
        Ok(None) => {
            ui.ctx()
                .data_mut(|data| data.insert_temp(pending_format_id, format));
        }
        Err(error) => {
            ui.ctx()
                .data_mut(|data| data.insert_temp(picker_error_id, error));
        }
    }
}

fn source_name(path: &str) -> String {
    if path.starts_with("content://") {
        return "Offline XYZ tiles".to_owned();
    }
    std::path::Path::new(path)
        .file_stem()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("Offline tiles")
        .to_owned()
}

fn source_size_mb(path: &str, format: LocalTileFormat) -> u64 {
    if format == LocalTileFormat::Directory || path.starts_with("content://") {
        return 0;
    }
    std::fs::metadata(path)
        .map(|metadata| metadata.len().div_ceil(1024 * 1024))
        .unwrap_or(0)
}

fn size_label(size_mb: u64) -> String {
    if size_mb >= 1024 {
        format!("{:.1} GB", size_mb as f32 / 1024.0)
    } else {
        format!("{size_mb} MB")
    }
}

fn default_local_tiles() -> Vec<LocalTileSource> {
    vec![]
}
