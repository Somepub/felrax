//! Tile source form handling for map tile application panels.

use super::{
    BrowserTileArchiveDescriptor, ButtonContent, ButtonVariant, Color32, ComponentButtons,
    ComponentInputs, ComponentLayout, Frame, Id, InputWidth, LocalTileFormat, LocalTileSource,
    Margin, R12, S6, S12, S14, SW, Stroke, TextInputSpec, Ui, UiIcon, UiTheme, platform_tiles,
    vec2,
};
use crate::ui::components::ButtonSpec;

pub(super) fn add_local_form(
    ui: &mut Ui,
    theme: UiTheme,
    local_tiles: &mut Vec<LocalTileSource>,
    local_tiles_id: Id,
    active_local_id: Id,
) -> bool {
    let name_id = Id::unique("tiles_add_local_name");
    let path_id = Id::unique("tiles_add_local_path");
    let format_id = Id::unique("tiles_add_local_format");
    let pending_format_id = Id::unique("tiles_add_local_pending_format");
    let picker_error_id = Id::unique("tiles_add_local_picker_error");

    let mut name: String = ui
        .ctx()
        .data(|data| data.get_temp(name_id).unwrap_or_default());

    let mut path: String = ui
        .ctx()
        .data(|data| data.get_temp(path_id).unwrap_or_default());

    let mut format: LocalTileFormat = ui
        .ctx()
        .data(|data| data.get_temp(format_id).unwrap_or(LocalTileFormat::Mbtiles));

    if !LocalTileFormat::ALL.contains(&format) {
        format = LocalTileFormat::Mbtiles;
        path.clear();
        ui.ctx().data_mut(|data| {
            data.insert_temp(format_id, format);
            data.insert_temp(path_id, path.clone());
        });
    }

    if name.trim().is_empty() && !path.is_empty() {
        name = source_name(&path);
        ui.ctx()
            .data_mut(|data| data.insert_temp(name_id, name.clone()));
    }

    if let Some(result) = platform_tiles::poll_selection() {
        match result {
            Ok(selected_path) if selected_path == "cancelled" => {
                ui.ctx()
                    .data_mut(|data| data.remove::<LocalTileFormat>(pending_format_id));
            }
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
                    LocalTileFormat::Directory => {
                        if cfg!(target_arch = "wasm32") {
                            "Choose XYZ tile ZIP"
                        } else {
                            "Choose XYZ tile folder"
                        }
                    }
                }
            } else {
                &path
            };
            if source_picker_button(ui, theme, source_label) {
                begin_source_selection(ui, format, pending_format_id, picker_error_id, path_id);
            }

            #[cfg(target_arch = "wasm32")]
            if ui
                .ctx()
                .data(|data| data.get_temp::<LocalTileFormat>(pending_format_id))
                .is_some()
            {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(33));
                ui.colored_label(
                    theme.text_muted,
                    "Waiting for file selection or encrypted import to finish…",
                );
            }

            ui.add_space(S12);

            ComponentLayout::section_title(ui, theme, "FORMAT");

            ui.add_space(S6);

            let previous_format = format;
            ComponentInputs::combo(
                ui,
                "tiles_local_format_combo",
                local_format_label(format),
                InputWidth::Fill,
                theme,
                |ui| {
                    for item in LocalTileFormat::ALL {
                        ui.selectable_value(&mut format, item, local_format_label(item));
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

                    ui.ctx()
                        .data_mut(|data| data.insert_temp(local_tiles_id, local_tiles.clone()));

                    ui.ctx()
                        .data_mut(|data| data.insert_temp(active_local_id, Some(id)));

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

pub(super) fn form_primary_button(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    enabled: bool,
    width: f32,
) -> bool {
    let (_, rect) = ui.allocate_space(vec2(width, 36.0));
    ComponentButtons::button(
        ui,
        ButtonSpec {
            rect,
            theme,
            label,
            id: Id::unique(("tile_form_primary", label)),
            variant: ButtonVariant::Primary,
            content: ButtonContent::Text,
            enabled,
        },
    )
}

pub(super) fn form_secondary_button(ui: &mut Ui, theme: UiTheme, label: &str) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 36.0));
    ComponentButtons::button(
        ui,
        ButtonSpec {
            rect,
            theme,
            label,
            id: Id::unique(("tile_form_secondary", label)),
            variant: ButtonVariant::Secondary,
            content: ButtonContent::Text,
            enabled: true,
        },
    )
}

pub(super) fn source_picker_button(ui: &mut Ui, theme: UiTheme, label: &str) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 40.0));
    ComponentButtons::button(
        ui,
        ButtonSpec {
            rect,
            theme,
            label,
            id: Id::unique(("tile_source_picker", label)),
            variant: ButtonVariant::Secondary,
            content: ButtonContent::IconLeading(UiIcon::Local),
            enabled: true,
        },
    )
}

pub(super) fn begin_source_selection(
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

pub(super) fn source_name(path: &str) -> String {
    if let Ok(Some(archive)) = BrowserTileArchiveDescriptor::parse(path) {
        return std::path::Path::new(&archive.name)
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("Offline tiles")
            .to_owned();
    }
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

fn local_format_label(format: LocalTileFormat) -> &'static str {
    if cfg!(target_arch = "wasm32") && format == LocalTileFormat::Directory {
        "XYZ tile ZIP"
    } else {
        format.label()
    }
}

pub(super) fn source_size_mb(path: &str, format: LocalTileFormat) -> u64 {
    if let Ok(Some(archive)) = BrowserTileArchiveDescriptor::parse(path) {
        return archive.size_mb();
    }
    if format == LocalTileFormat::Directory || path.starts_with("content://") {
        return 0;
    }
    std::fs::metadata(path)
        .map(|metadata| metadata.len().div_ceil(1024 * 1024))
        .unwrap_or(0)
}

pub(super) fn size_label(size_mb: u64) -> String {
    if size_mb >= 1024 {
        format!("{:.1} GB", size_mb as f32 / 1024.0)
    } else {
        format!("{size_mb} MB")
    }
}

pub(super) fn default_local_tiles() -> Vec<LocalTileSource> {
    vec![]
}
