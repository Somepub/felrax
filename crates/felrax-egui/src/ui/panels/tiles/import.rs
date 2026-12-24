//! Map tile source import panel.

use super::server_maps::{action, field};
use super::{
    BaseTile, ComponentLayout, FS, Id, LocalTileSource, RichText, TileSwitch, Ui, UiTheme,
};
use crate::map::source_import::{
    MAX_IMPORT_BYTES, MapImportReport, download_sources, import_map_sources,
};
use felrax_core::profile::RemoteTileRequest;
use felrax_core::profile::validate_map_url;
use std::io::Read;

#[cfg(target_os = "android")]
use felrax_core::platform::invite_io::{open_map_source_file, poll_map_source_selection};

#[derive(Clone)]
struct Preview {
    report: MapImportReport,
    selected: Vec<bool>,
}

const BUSY: &str = "map_import_busy";
const RESULT: &str = "map_import_result";
const PREVIEW: &str = "map_import_preview";
const ERROR: &str = "map_import_error";

fn complete(ctx: &eframe::egui::Context, result: Result<MapImportReport, String>) {
    ctx.data_mut(|data| {
        data.insert_temp(Id::unique(RESULT), result);
        data.insert_temp(Id::unique(BUSY), false);
    });
    ctx.request_repaint();
}

fn import_path(ctx: eframe::egui::Context, path: std::path::PathBuf) {
    std::thread::spawn(move || {
        let result = (|| {
            let file = std::fs::File::open(&path)
                .map_err(|_| "Cannot open the selected map source.".to_owned())?;
            let mut bytes = Vec::new();
            file.take((MAX_IMPORT_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|_| "Cannot read the selected map source.".to_owned())?;
            import_map_sources(
                &bytes,
                path.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("map.xml"),
            )
        })();
        #[cfg(target_os = "android")]
        if path
            .parent()
            .is_some_and(|parent| parent.ends_with("map_source_imports"))
        {
            let _ = std::fs::remove_file(&path);
        }
        complete(&ctx, result);
    });
}

impl<F, L> TileSwitch<'_, F, L>
where
    F: FnMut(BaseTile),
    L: FnMut(&LocalTileSource) -> Result<(), String>,
{
    pub(super) fn show_map_import(&self, ui: &mut Ui, theme: UiTheme) -> Option<BaseTile> {
        let mut selected_tile = None;
        let busy = ui
            .ctx()
            .data(|data| data.get_temp::<bool>(Id::unique(BUSY)).unwrap_or(false));
        #[cfg(target_os = "android")]
        if ui.ctx().data(|data| {
            data.get_temp::<bool>(Id::unique("map_import_android_picker"))
                .unwrap_or(false)
        }) && let Some(result) = poll_map_source_selection()
        {
            ui.ctx()
                .data_mut(|data| data.remove::<bool>(Id::unique("map_import_android_picker")));
            match result {
                Ok(Some(path)) => import_path(ui.ctx().clone(), path.into()),
                Ok(None) => complete(ui.ctx(), Ok(MapImportReport::default())),
                Err(error) => complete(ui.ctx(), Err(error)),
            }
        }
        if action(
            ui,
            theme,
            "Import XML / ZIP / TileJSON",
            "import_map_file",
            !busy,
        ) {
            ui.ctx()
                .data_mut(|data| data.insert_temp(Id::unique(BUSY), true));
            #[cfg(target_os = "android")]
            match open_map_source_file() {
                Ok(()) => {
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(Id::unique("map_import_android_picker"), true);
                    });
                }
                Err(error) => complete(ui.ctx(), Err(error)),
            }
            #[cfg(not(target_os = "android"))]
            {
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Map sources", &["xml", "zip", "json"])
                        .pick_file()
                    {
                        import_path(ctx, path);
                    } else {
                        complete(&ctx, Ok(MapImportReport::default()));
                    }
                });
            }
        }
        let mut import_url = ui.ctx().data(|data| {
            data.get_temp::<String>(Id::unique("map_import_url"))
                .unwrap_or_default()
        });
        field(
            ui,
            theme,
            "Or import from URL",
            "map_import_remote_url",
            "https://server/maps.xml or maps.zip",
            &mut import_url,
        );
        ui.ctx()
            .data_mut(|data| data.insert_temp(Id::unique("map_import_url"), import_url.clone()));
        if action(
            ui,
            theme,
            "Load source list",
            "load_map_url",
            !busy && !import_url.trim().is_empty(),
        ) {
            match validate_map_url(import_url.trim()) {
                Err(error) => {
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(Id::unique(ERROR), error));
                }
                Ok(()) => {
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(Id::unique(BUSY), true));
                    let ctx = ui.ctx().clone();
                    let url = import_url.trim().to_owned();
                    std::thread::spawn(move || {
                        let result = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .map_err(|_| "Cannot start map importer.".to_owned())
                            .and_then(|runtime| runtime.block_on(download_sources(&url)));
                        complete(&ctx, result);
                    });
                }
            }
        }
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading map sources…");
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        let result = ui.ctx().data_mut(|data| {
            let result = data.get_temp::<Result<MapImportReport, String>>(Id::unique(RESULT));
            data.remove::<Result<MapImportReport, String>>(Id::unique(RESULT));
            result
        });
        if let Some(result) = result {
            ui.ctx().data_mut(|data| {
                data.remove::<String>(Id::unique(ERROR));
                match result {
                    Ok(report) if !report.sources.is_empty() || !report.errors.is_empty() => {
                        let selected = vec![true; report.sources.len()];
                        data.insert_temp(Id::unique(PREVIEW), Preview { report, selected });
                    }
                    Ok(_) => {}
                    Err(error) => {
                        data.insert_temp(Id::unique(ERROR), error);
                    }
                }
            });
        }
        if let Some(error) = ui
            .ctx()
            .data(|data| data.get_temp::<String>(Id::unique(ERROR)))
        {
            ui.colored_label(theme.danger, error);
        }
        if let Some(mut preview) = ui
            .ctx()
            .data(|data| data.get_temp::<Preview>(Id::unique(PREVIEW)))
        {
            let mut close = false;
            ComponentLayout::card(ui, theme, |ui| {
                ComponentLayout::section_title(ui, theme, "Import preview");
                ui.label(format!(
                    "{} usable map(s), {} skipped file(s)",
                    preview.report.sources.len(),
                    preview.report.errors.len()
                ));
                ui.label(RichText::new("Sources with the same name will be updated. Configured API-key URLs are kept. Source terms and required attribution still apply.").size(FS).color(theme.text_muted));
                ui.horizontal_wrapped(|ui| {
                    if action(ui, theme, "Select all", "map_import_all", true) {
                        preview.selected.fill(true);
                    }
                    if action(ui, theme, "Select none", "map_import_none", true) {
                        preview.selected.fill(false);
                    }
                });
                for (index, source) in preview.report.sources.iter().enumerate() {
                    ui.push_id(source.id, |ui| {
                        ui.checkbox(&mut preview.selected[index], &source.name);
                        if source.needs_configuration() {
                            ui.label(
                                RichText::new("Needs an API key in Edit")
                                    .size(FS)
                                    .color(theme.text_muted),
                            );
                        }
                        for layer in &source.layers {
                            let url = match &layer.request {
                                RemoteTileRequest::Template { url, .. }
                                | RemoteTileRequest::Wms { url, .. } => url,
                            };
                            let host = url.split('/').take(3).collect::<Vec<_>>().join("/");
                            ui.label(
                                RichText::new(format!(
                                    "{host} · z{}–{}",
                                    layer.min_zoom, layer.max_zoom
                                ))
                                .size(FS)
                                .color(theme.text_muted),
                            );
                        }
                    });
                }
                if !preview.report.errors.is_empty() {
                    ui.collapsing("Skipped files", |ui| {
                        for error in &preview.report.errors {
                            ui.label(error);
                        }
                    });
                }
                if action(
                    ui,
                    theme,
                    "Import selected",
                    "map_import_commit",
                    preview.selected.iter().any(|v| *v),
                ) {
                    let mut sources = self
                        .profile_store
                        .profile()
                        .read()
                        .settings
                        .online_map_sources
                        .clone();
                    for (mut source, selected) in preview
                        .report
                        .sources
                        .clone()
                        .into_iter()
                        .zip(&preview.selected)
                    {
                        if !selected {
                            continue;
                        }
                        if let Some(existing) = sources.iter_mut().find(|s| s.name == source.name) {
                            source.id = existing.id;
                            if source.needs_configuration() && !existing.needs_configuration() {
                                for (new, old) in source.layers.iter_mut().zip(&existing.layers) {
                                    let url = match &new.request {
                                        RemoteTileRequest::Template { url, .. }
                                        | RemoteTileRequest::Wms { url, .. } => url,
                                    };
                                    if ["API_KEY_HERE", "YOUR_API_KEY", "YOUR_ACCESS_TOKEN"]
                                        .iter()
                                        .any(|placeholder| url.contains(placeholder))
                                    {
                                        new.request = old.request.clone();
                                    }
                                }
                            }
                            if matches!(self.current, BaseTile::Custom(id) | BaseTile::CustomOverlay(id) if id == source.id)
                            {
                                selected_tile = Some(if source.overlay {
                                    BaseTile::CustomOverlay(source.id)
                                } else {
                                    BaseTile::Custom(source.id)
                                });
                            }
                            *existing = source;
                        } else {
                            sources.push(source);
                        }
                    }
                    self.profile_store
                        .edit(|profile| profile.settings.online_map_sources = sources);
                    close = true;
                }
                if action(ui, theme, "Cancel import", "map_import_cancel", true) {
                    close = true;
                }
            });
            ui.ctx().data_mut(|data| {
                if close {
                    data.remove::<Preview>(Id::unique(PREVIEW));
                } else {
                    data.insert_temp(Id::unique(PREVIEW), preview);
                }
            });
        }
        selected_tile
    }
}
