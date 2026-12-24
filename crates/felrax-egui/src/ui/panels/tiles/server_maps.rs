//! Server maps handling for map tile application panels.

use super::{
    BaseTile, ButtonContent, ButtonVariant, ComponentButtons, ComponentInputs, ComponentLayout, FS,
    Id, InputWidth, LocalTileSource, OnlineTile, RichText, S8, TextInputSpec, TileSwitch, Ui,
    UiTheme, online_tile_card,
};
use crate::map::source_import::source_error;
use crate::ui::components::{ActionButtonSpec, ButtonSize};
use crate::ui::platform::margin::safe_rect;
use felrax_core::profile::{OnlineMapSource, RemoteTileLayer, RemoteTileRequest};

#[derive(Clone)]
struct Draft {
    source: OnlineMapSource,
    error: String,
    layer_index: usize,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            source: OnlineMapSource {
                id: uuid::Uuid::new_v4(),
                name: String::new(),
                layers: vec![default_layer()],
                overlay: false,
                attribution: String::new(),
                attribution_url: String::new(),
                cache_seconds: 86400,
            },
            error: String::new(),
            layer_index: 0,
        }
    }
}

fn default_layer() -> RemoteTileLayer {
    RemoteTileLayer {
        request: RemoteTileRequest::Template {
            url: String::new(),
            invert_y: false,
            server_parts: vec![],
        },
        min_zoom: 0,
        max_zoom: 18,
        tile_size: 256,
        opacity: 1.0,
    }
}

pub(super) fn action(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    key: impl std::hash::Hash + std::fmt::Debug,
    enabled: bool,
) -> bool {
    ComponentButtons::action_button(
        ui,
        ActionButtonSpec {
            theme,
            label,
            id: ui.scope_id().with(key),
            variant: ButtonVariant::Secondary,
            content: ButtonContent::Text,
            size: ButtonSize::Regular,
            enabled,
        },
    )
}

pub(super) fn field(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    key: &'static str,
    hint: &'static str,
    value: &mut String,
) {
    ui.label(RichText::new(label).size(FS).color(theme.text_muted));
    ComponentInputs::text_input(ui, theme, TextInputSpec::text(key, hint), value);
}

impl<F, L> TileSwitch<'_, F, L>
where
    F: FnMut(BaseTile),
    L: FnMut(&LocalTileSource) -> Result<(), String>,
{
    pub(super) fn show_saved_maps(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        selected_tile: Option<BaseTile>,
        cache_label: Option<&str>,
    ) -> Option<BaseTile> {
        let draft_id = Id::unique("server_map_draft");
        let mut sources = self
            .profile_store
            .profile()
            .read()
            .settings
            .online_map_sources
            .clone();
        let mut selected = None;
        for source in &sources {
            ui.push_id(source.id, |ui| {
                let tile = if source.overlay {
                    BaseTile::CustomOverlay(source.id)
                } else {
                    BaseTile::Custom(source.id)
                };
                let active = selected_tile == Some(tile);
                let description = if source.needs_configuration() {
                    "API key required · Edit to configure"
                } else if source.overlay {
                    "Overlay on OpenFreeMap"
                } else {
                    "Online map"
                };
                let (clicked, edit) = online_tile_card(
                    ui,
                    theme,
                    OnlineTile {
                        tile,
                        label: &source.name,
                        description,
                        attribution: &source.attribution,
                    },
                    active,
                    cache_label,
                    true,
                );
                if edit || (clicked && source.needs_configuration()) {
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(
                            draft_id,
                            Draft {
                                source: source.clone(),
                                error: String::new(),
                                layer_index: 0,
                            },
                        )
                    });
                } else if clicked {
                    selected = Some(tile);
                }
                if let Some(error) = source_error(source.id) {
                    ui.colored_label(theme.danger, error);
                }
                ui.add_space(S8);
            });
        }
        if action(ui, theme, "Add online map", "add_server_map", true) {
            ui.ctx()
                .data_mut(|data| data.insert_temp(draft_id, Draft::default()));
        }
        if let Some(mut draft) = ui.ctx().data(|data| data.get_temp::<Draft>(draft_id)) {
            let mut close = false;
            let ctx = ui.ctx().clone();
            let available = safe_rect(ctx.content_rect(), ctx.pixels_per_point());
            let response = eframe::egui::Modal::new(draft_id).show(&ctx, |ui| {
                ui.set_width((available.width() - 48.0).clamp(1.0, 440.0));
                eframe::egui::ScrollArea::vertical()
                    .max_height((available.height() - 80.0).max(1.0))
                    .show(ui, |ui| {
                ComponentLayout::section_title(ui, theme, "Edit online map");
                field(
                    ui,
                    theme,
                    "Name",
                    "server_map_name",
                    "My tile server",
                    &mut draft.source.name,
                );
                field(
                    ui,
                    theme,
                    "Attribution",
                    "server_map_credit",
                    "Provider credit",
                    &mut draft.source.attribution,
                );
                field(
                    ui,
                    theme,
                    "Attribution link",
                    "server_map_credit_url",
                    "https://…",
                    &mut draft.source.attribution_url,
                );
                ui.checkbox(&mut draft.source.overlay, "Show over OpenFreeMap");
                ui.horizontal(|ui| {
                    ui.label("Cache duration (hours)");
                    let mut hours = draft.source.cache_seconds as f64 / 3600.0;
                    ui.add(
                        eframe::egui::DragValue::new(&mut hours)
                            .range(1.0 / 60.0..=168.0)
                            .speed(1.0),
                    );
                    draft.source.cache_seconds =
                        (hours * 3600.0).round().clamp(60.0, 604800.0) as u64;
                });
                ComponentInputs::combo(
                    ui,
                    "server_map_edit_layer",
                    &format!("Layer {}", draft.layer_index + 1),
                    InputWidth::Fill,
                    theme,
                    |ui| {
                        for index in 0..draft.source.layers.len() {
                            ui.selectable_value(
                                &mut draft.layer_index,
                                index,
                                format!("Layer {}", index + 1),
                            );
                        }
                    },
                );
                let mut remove_layer = None;
                for (index, layer) in draft.source.layers.iter_mut().enumerate() {
                    if index != draft.layer_index {
                        continue;
                    }
                    ui.push_id(index, |ui| {
                        ui.add_space(S8);
                        ComponentLayout::section_title(ui, theme, &format!("Layer {}", index + 1));
                        edit_layer(ui, theme, layer);
                        if index > 0 && action(ui, theme, "Remove layer", "remove_layer", true) {
                            remove_layer = Some(index);
                        }
                    });
                }
                if let Some(index) = remove_layer {
                    draft.source.layers.remove(index);
                    draft.layer_index = 0;
                }
                if action(
                    ui,
                    theme,
                    "Add layer",
                    "add_layer",
                    draft.source.layers.len() < 16,
                ) {
                    draft.source.layers.push(default_layer());
                    draft.layer_index = draft.source.layers.len() - 1;
                }
                if !draft.error.is_empty() {
                    ui.colored_label(theme.danger, &draft.error);
                }
                if action(ui, theme, "Save source", "save_server_map", true) {
                    draft.source.name = draft.source.name.trim().to_owned();
                    match draft.source.validate() {
                        Ok(()) => {
                            let edited = draft.source.clone();
                            if let Some(existing) = sources.iter_mut().find(|s| s.id == edited.id) {
                                *existing = edited.clone();
                            } else {
                                sources.push(edited.clone());
                            }
                            self.profile_store.edit(|profile| {
                                profile.settings.online_map_sources = sources.clone()
                            });
                            if matches!(self.current, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == edited.id)
                            {
                                selected = Some(if edited.overlay {
                                    BaseTile::CustomOverlay(edited.id)
                                } else {
                                    BaseTile::Custom(edited.id)
                                });
                            }
                            close = true;
                        }
                        Err(error) => draft.error = error,
                    }
                }
                if sources.iter().any(|source| source.id == draft.source.id)
                    && action(ui, theme, "Remove map", "remove_online_map", true)
                {
                    sources.retain(|source| source.id != draft.source.id);
                    self.profile_store
                        .edit(|profile| profile.settings.online_map_sources = sources.clone());
                    if matches!(self.current, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == draft.source.id)
                    {
                        selected = Some(BaseTile::default());
                    }
                    close = true;
                }
                if action(ui, theme, "Cancel", "cancel_server_map", true) {
                    close = true;
                }
                    });
            });
            close |= response.should_close();
            ui.ctx().data_mut(|data| {
                if close {
                    data.remove::<Draft>(draft_id);
                } else {
                    data.insert_temp(draft_id, draft);
                }
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(tile) = self.show_map_import(ui, theme) {
            selected = Some(tile);
        }
        #[cfg(target_arch = "wasm32")]
        ui.label("Map source imports are available in the native app.");
        if let Some(error) = ui
            .ctx()
            .data(|data| data.get_temp::<String>(Id::unique("server_map_error")))
        {
            ui.colored_label(theme.danger, error);
        }
        selected
    }
}

fn edit_layer(ui: &mut Ui, theme: UiTheme, layer: &mut RemoteTileLayer) {
    let mut wms = matches!(layer.request, RemoteTileRequest::Wms { .. });
    let old = wms;
    ComponentInputs::combo(
        ui,
        "server_map_protocol",
        if wms {
            "WMS"
        } else {
            "XYZ / TMS / WMTS / quadkey"
        },
        InputWidth::Fill,
        theme,
        |ui| {
            ui.selectable_value(&mut wms, false, "XYZ / TMS / WMTS / quadkey");
            ui.selectable_value(&mut wms, true, "WMS");
        },
    );
    if old != wms {
        layer.request = if wms {
            RemoteTileRequest::Wms {
                url: String::new(),
                layers: String::new(),
                version: "1.3.0".into(),
                crs: "EPSG:3857".into(),
                format: "image/png".into(),
                styles: String::new(),
                extra: String::new(),
            }
        } else {
            default_layer().request
        };
    }
    match &mut layer.request {
        RemoteTileRequest::Template {
            url,
            invert_y,
            server_parts,
        } => {
            field(
                ui,
                theme,
                "Tile URL",
                "server_map_template",
                "https://server/tiles/{z}/{x}/{y}.png",
                url,
            );
            ui.label(RichText::new("Supports {z}, {x}, {y}, {-y}, {q}, {s}, and Web Mercator {bbox}. WMTS and ArcGIS URLs can use the same placeholders.").size(FS).color(theme.text_muted));
            ui.checkbox(invert_y, "TMS: invert the Y coordinate");
            let mut parts = server_parts.join(",");
            field(
                ui,
                theme,
                "Server parts (optional)",
                "server_map_parts",
                "a,b,c",
                &mut parts,
            );
            *server_parts = parts
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        }
        RemoteTileRequest::Wms {
            url,
            layers,
            version,
            crs,
            format,
            styles,
            extra,
        } => {
            field(
                ui,
                theme,
                "WMS URL",
                "server_map_wms_url",
                "http://192.168.1.10/geoserver/wms",
                url,
            );
            field(
                ui,
                theme,
                "Layers",
                "server_map_wms_layers",
                "workspace:layer",
                layers,
            );
            ComponentInputs::combo(
                ui,
                "server_map_wms_version",
                &version.clone(),
                InputWidth::Fill,
                theme,
                |ui| {
                    for value in ["1.1.1", "1.3.0"] {
                        ui.selectable_value(version, value.to_owned(), value);
                    }
                },
            );
            ComponentInputs::combo(
                ui,
                "server_map_wms_crs",
                &crs.clone(),
                InputWidth::Fill,
                theme,
                |ui| {
                    for value in ["EPSG:3857", "EPSG:4326", "CRS:84"] {
                        ui.selectable_value(crs, value.to_owned(), value);
                    }
                },
            );
            ComponentInputs::combo(
                ui,
                "server_map_wms_format",
                &format.clone(),
                InputWidth::Fill,
                theme,
                |ui| {
                    for value in ["image/png", "image/jpeg"] {
                        ui.selectable_value(format, value.to_owned(), value);
                    }
                },
            );
            field(
                ui,
                theme,
                "Styles (optional)",
                "server_map_wms_styles",
                "",
                styles,
            );
            field(
                ui,
                theme,
                "Additional query parameters (optional)",
                "server_map_wms_extra",
                "key=value",
                extra,
            );
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Zoom");
        ui.add(eframe::egui::DragValue::new(&mut layer.min_zoom).range(0..=23));
        ui.label("to");
        ui.add(eframe::egui::DragValue::new(&mut layer.max_zoom).range(0..=23));
        ui.label("Opacity");
        ui.add(
            eframe::egui::DragValue::new(&mut layer.opacity)
                .range(0.0..=1.0)
                .speed(0.05),
        );
    });
    ComponentInputs::combo(
        ui,
        "server_map_tile_size",
        &layer.tile_size.to_string(),
        InputWidth::Fill,
        theme,
        |ui| {
            for value in [256, 512, 1024] {
                ui.selectable_value(&mut layer.tile_size, value, format!("{value} px tiles"));
            }
        },
    );
}
