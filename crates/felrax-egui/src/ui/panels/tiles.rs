//! Map tile sources, loaders, and cache setup.

mod form;
mod local;
mod online;

#[cfg(not(target_arch = "wasm32"))]
mod import;
#[cfg(not(target_arch = "wasm32"))]
mod server_maps;

use crate::ui::components::ButtonSpec;
use crate::ui::components::tokens::{
    F9, F10, FM, FMONO, FS, R4, R7, R8, R12, S4, S6, S8, S10, S12, S14, SW,
};
use crate::{
    map::{BaseTile, BrowserTileArchiveDescriptor, LocalTileFormat, LocalTileSource},
    ui::{
        components::{
            ButtonContent, ButtonVariant, ComponentButtons, ComponentInputs, ComponentLayout,
            InputWidth, PanelShell, TextInputSpec, UiIcon, UiTheme, phosphor_icon,
        },
        platform::tiles as platform_tiles,
        state::UiStateHandle,
    },
};
use eframe::egui::{
    Align2, Color32, FontId, Frame, Id, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use felrax_core::profile::ProfileStoreHandle;
use form::{add_local_form, default_local_tiles, size_label};
use local::{LocalTileAction, add_local_button, local_tile_row};
use online::{active_tile_info, local_empty_state, online_tile_card, short_path};

#[cfg(not(target_arch = "wasm32"))]
use crate::map;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum TileSource {
    Online,
    Local,
}

pub(crate) const LOCAL_TILES_ID: &str = "tiles_panel_local_tiles";
pub(crate) const ACTIVE_LOCAL_TILE_ID: &str = "tiles_panel_active_local";

#[derive(Clone, Copy, Debug)]
struct OnlineTile<'a> {
    tile: BaseTile,
    label: &'a str,
    description: &'a str,
    attribution: &'a str,
}

const ONLINE_TILES: &[OnlineTile] = &[
    OnlineTile {
        tile: BaseTile::Osm,
        label: "OSM",
        description: "OpenStreetMap street map",
        attribution: "© OpenStreetMap contributors",
    },
    OnlineTile {
        tile: BaseTile::OpenFreeMap,
        label: "OpenFreeMap",
        description: "Worldwide vector street map",
        attribution: "© OpenMapTiles / OpenStreetMap",
    },
    OnlineTile {
        tile: BaseTile::NasaGibsTrueColor,
        label: "NASA Satellite",
        description: "Global overview imagery; 250 m source data",
        attribution: "NASA GIBS / ESDIS",
    },
    OnlineTile {
        tile: BaseTile::NasaGibsHybrid,
        label: "NASA Hybrid",
        description: "Overview imagery with roads and place names",
        attribution: "NASA GIBS / OpenMapTiles / OpenStreetMap",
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
    pub profile_store: ProfileStoreHandle,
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
        let source_id = Id::unique("tiles_panel_source");
        let source = std::cell::Cell::new(
            ui.ctx()
                .data(|data| data.get_temp(source_id).unwrap_or(TileSource::Online)),
        );
        let custom_name = self.profile_store.profile().read().settings.online_map_sources.iter().find(|s| matches!(current, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == s.id)).map(|s| s.name.clone());
        ui.ctx().data_mut(|data| {
            if let Some(name) = custom_name {
                data.insert_temp(Id::unique("active_server_map_name"), name);
            } else {
                data.remove::<String>(Id::unique("active_server_map_name"));
            }
        });
        let (selected_name, _) = active_tile_info(ui, current, current_local.as_deref());
        let response = PanelShell::new("tiles_panel")
            .title("Map Tiles")
            .icon(UiIcon::Map)
            .header_actions_width(260.0)
            .show_with_header_actions(
                ui,
                |ui, theme| {
                    ui.with_layout(
                        eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new(selected_name.as_str())
                                    .size(F10)
                                    .color(theme.text),
                            );
                        },
                    );
                },
                |ui, theme| {
                    let mut selected_source = source.get();
                    if let Some(label) = self.cache_usage_label(ui, None) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Cache").size(F10).color(theme.text_muted));
                            ui.add_space(S8);
                            ui.label(
                                RichText::new(label)
                                    .size(F9)
                                    .color(theme.text_muted)
                                    .monospace(),
                            );
                        });
                        ui.add_space(S8);
                    }
                    tile_source_tabs(ui, theme, &mut selected_source);
                    source.set(selected_source);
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
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(Id::unique("tiles_local_error"), error)
                        });
                    } else {
                        ui.ctx().data_mut(|data| {
                            data.remove::<String>(Id::unique("tiles_local_error"))
                        });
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
        let selected_tile_id = Id::unique("tiles_panel_selected_tile");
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
        let stats_id = Id::unique(("tiles_panel_cache_stats", tile));
        let pending_id = Id::unique(("tiles_panel_cache_stats_pending", tile));
        let cached = ui
            .ctx()
            .data(|data| data.get_temp::<(f64, map::TileCacheStats)>(stats_id));
        let pending = ui
            .ctx()
            .data(|data| data.get_temp::<bool>(pending_id).unwrap_or(false));
        if cached.is_none_or(|(at, _)| now - at > 2.0) && !pending {
            let path = path.clone();
            let ctx = ui.ctx().clone();
            ctx.data_mut(|data| {
                data.insert_temp(pending_id, true);
            });
            std::thread::spawn(move || {
                let stats = tile
                    .map(|tile| map::tile_cache_stats_for_tile(&path, tile))
                    .unwrap_or_else(|| map::tile_cache_stats(&path));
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
                false,
            )
            .0
            {
                selected = Some(tile.tile);
            }
            ui.add_space(S8);
        }

        #[cfg(not(target_arch = "wasm32"))]
        if let Some(tile) = self.show_saved_maps(ui, theme, selected_tile, cache_label) {
            selected = Some(tile);
        }
        #[cfg(target_arch = "wasm32")]
        ui.label("Server map imports are available in the desktop and Android apps.");
        selected
    }

    fn show_local(&self, ui: &mut Ui, theme: UiTheme) -> Option<LocalTileSource> {
        let local_tiles_id = Id::unique(LOCAL_TILES_ID);
        let active_local_id = Id::unique(ACTIVE_LOCAL_TILE_ID);
        let adding_id = Id::unique("tiles_panel_adding");

        let saved_local_tiles = self
            .profile_store
            .profile()
            .read()
            .settings
            .local_tile_sources
            .clone();
        let mut local_tiles: Vec<LocalTileSource> = ui
            .ctx()
            .data_mut(|data| data.get_temp(local_tiles_id).unwrap_or(saved_local_tiles));
        let original_local_tiles = local_tiles.clone();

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
                    if tile.format == LocalTileFormat::Directory {
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(
                                Id::unique("tiles_local_error"),
                                "XYZ folder import is temporarily unavailable. Use an MBTiles or PMTiles file.".to_owned(),
                            );
                        });
                    } else {
                        active_local = Some(tile.id.clone());
                        selected_source = Some(tile.clone());
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(active_local_id, active_local.clone());
                        });
                    }
                }
                LocalTileAction::Remove => remove_id = Some(tile.id.clone()),
                LocalTileAction::None => {}
            }
            ui.add_space(S8);
        }

        if let Some(id) = remove_id {
            if let Some(source) = local_tiles.iter().find(|tile| tile.id == id) {
                platform_tiles::remove_source(source);
            }
            local_tiles.retain(|tile| tile.id != id);

            if active_local.as_deref() == Some(id.as_str()) {
                active_local = None;
                ui.ctx()
                    .data_mut(|data| data.insert_temp(active_local_id, active_local));
            }

            ui.ctx()
                .data_mut(|data| data.insert_temp(local_tiles_id, local_tiles.clone()));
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
            .data(|data| data.get_temp::<String>(Id::unique("tiles_local_error")))
        {
            ui.add_space(S8);
            ui.colored_label(theme.danger, error);
        }

        if local_tiles != original_local_tiles {
            self.profile_store.edit(|profile| {
                profile.settings.local_tile_sources = local_tiles;
            });
        }

        selected_source
    }
}

fn tile_source_tabs(ui: &mut Ui, theme: UiTheme, selected: &mut TileSource) {
    let tabs_width = tile_card_width(ui);
    ui.allocate_ui(vec2(tabs_width, 40.0), |ui| {
        Frame::new()
            .fill(theme.secondary.gamma_multiply(0.55))
            .stroke(Stroke::new(SW, theme.border))
            .corner_radius(R8)
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                let width = ((ui.available_width() - S4) * 0.5).max(1.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = S4;
                    let (_, public_rect) = ui.allocate_space(vec2(width, 32.0));
                    if ComponentButtons::button(
                        ui,
                        ButtonSpec {
                            rect: public_rect,
                            theme,
                            label: "Online",
                            id: Id::unique("tiles_panel_source_public"),
                            variant: if *selected == TileSource::Online {
                                ButtonVariant::Accent
                            } else {
                                ButtonVariant::Ghost
                            },
                            content: ButtonContent::IconLeading(UiIcon::NetworkWeb),
                            enabled: true,
                        },
                    ) {
                        *selected = TileSource::Online;
                    }
                    let (_, local_rect) = ui.allocate_space(vec2(width, 32.0));
                    if ComponentButtons::button(
                        ui,
                        ButtonSpec {
                            rect: local_rect,
                            theme,
                            label: "Offline",
                            id: Id::unique("tiles_panel_source_local"),
                            variant: if *selected == TileSource::Local {
                                ButtonVariant::Accent
                            } else {
                                ButtonVariant::Ghost
                            },
                            content: ButtonContent::IconLeading(UiIcon::Local),
                            enabled: true,
                        },
                    ) {
                        *selected = TileSource::Local;
                    }
                });
            });
    });
}

fn tile_card_width(ui: &Ui) -> f32 {
    let available = ui.available_rect_before_wrap();
    let scroll = &ui.style().spacing.scroll;
    let scrollbar_space = if scroll.floating {
        scroll.bar_width + scroll.bar_inner_margin
    } else {
        2.0
    };
    let visible_right = available.right().min(ui.clip_rect().right()) - scrollbar_space;
    (visible_right - available.left())
        .max(1.0)
        .min(available.width())
}
