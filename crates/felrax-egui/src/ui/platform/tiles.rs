//! Tiles handling for platform-specific UI adapters.

#[cfg(target_os = "android")]
use felrax_core::platform::invite_io::{
    open_local_tile_file, open_xyz_tile_directory, poll_local_tile_selection,
};
#[cfg(target_arch = "wasm32")]
use felrax_core::platform::web_store::{save_checked, save_tile_archive};

use crate::map::LocalTileFormat;
#[cfg(target_arch = "wasm32")]
use std::{cell::RefCell, future::Future, pin::Pin};

#[cfg(target_arch = "wasm32")]
thread_local! {
    static BROWSER_IMPORT: RefCell<Option<crossbeam_channel::Receiver<Result<String, String>>>> = const { RefCell::new(None) };
}

pub fn select_source(format: LocalTileFormat) -> Result<Option<String>, String> {
    if format == LocalTileFormat::Directory {
        return Err(
            "XYZ folder import is temporarily unavailable. Use an MBTiles or PMTiles file."
                .to_owned(),
        );
    }

    #[cfg(target_os = "android")]
    {
        match format {
            LocalTileFormat::Mbtiles => open_local_tile_file("mbtiles,sqlite"),
            LocalTileFormat::Pmtiles => open_local_tile_file("pmtiles"),
            LocalTileFormat::Directory => open_xyz_tile_directory(),
        }?;
        return Ok(None);
    }

    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    {
        let path = match format {
            LocalTileFormat::Mbtiles => rfd::FileDialog::new()
                .add_filter("MBTiles", &["mbtiles", "sqlite"])
                .pick_file(),
            LocalTileFormat::Pmtiles => rfd::FileDialog::new()
                .add_filter("PMTiles", &["pmtiles"])
                .pick_file(),
            LocalTileFormat::Directory => rfd::FileDialog::new().pick_folder(),
        };
        return Ok(path.map(|path| path.to_string_lossy().into_owned()));
    }

    #[cfg(target_arch = "wasm32")]
    {
        let import: Pin<Box<dyn Future<Output = Result<String, String>>>> = match format {
            LocalTileFormat::Mbtiles => {
                let selected = super::browser_file::pick_file(
                    ".mbtiles,.sqlite,application/x-sqlite3",
                    MAX_BROWSER_MBTILES_BYTES,
                )?;
                Box::pin(async move { save_browser_mbtiles(selected).await })
            }
            LocalTileFormat::Pmtiles => {
                let selected = super::browser_file::pick_file_handle(
                    ".pmtiles,application/octet-stream",
                    MAX_BROWSER_PMTILES_BYTES,
                )?;
                Box::pin(async move { save_browser_pmtiles(selected).await })
            }
            LocalTileFormat::Directory => {
                return Err("XYZ folder import is temporarily unavailable.".to_owned());
            }
        };
        start_browser_import(import);
        Ok(None)
    }
}

pub fn remove_source(_source: &crate::map::LocalTileSource) {
    #[cfg(target_arch = "wasm32")]
    if _source.format == LocalTileFormat::Pmtiles && _source.path.contains("storage=chunks") {
        if let Some(id) = _source
            .path
            .strip_prefix("felrax-idb://")
            .and_then(|path| path.split('/').next())
            .filter(|id| !id.is_empty())
        {
            felrax_core::platform::web_store::delete_tile_archive(id);
        }
    }
}

#[cfg(target_arch = "wasm32")]
const MAX_BROWSER_MBTILES_BYTES: u64 = 128 * 1024 * 1024;

#[cfg(target_arch = "wasm32")]
const MAX_BROWSER_PMTILES_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[cfg(target_arch = "wasm32")]
fn start_browser_import(import: Pin<Box<dyn Future<Output = Result<String, String>>>>) {
    let (sender, receiver) = crossbeam_channel::bounded(1);
    BROWSER_IMPORT.with(|slot| *slot.borrow_mut() = Some(receiver));
    wasm_bindgen_futures::spawn_local(async move {
        let _ = sender.send(import.await);
        crate::request_repaint();
    });
}

#[cfg(target_arch = "wasm32")]
async fn save_browser_mbtiles(
    selected: impl Future<Output = Result<Option<super::browser_file::BrowserFile>, String>>,
) -> Result<String, String> {
    let Some(file) = selected.await? else {
        return Ok("cancelled".to_owned());
    };
    crate::map::validate_browser_tile_archive(LocalTileFormat::Mbtiles, &file.bytes)?;
    let id = uuid::Uuid::new_v4().to_string();
    let record_key = format!("felrax-local-tiles:{id}");
    let size = file.bytes.len();
    save_checked(&record_key, file.bytes).await?;
    Ok(browser_tile_source_path(
        &id,
        &file.name,
        &format!("size={size}"),
    ))
}

#[cfg(target_arch = "wasm32")]
async fn save_browser_pmtiles(
    selected: impl Future<Output = Result<Option<super::browser_file::BrowserFileHandle>, String>>,
) -> Result<String, String> {
    let Some(file) = selected.await? else {
        return Ok("cancelled".to_owned());
    };
    let header_bytes = super::browser_file::read_file_range(&file.file, 0, 127).await?;
    let header = crate::map::validate_browser_pmtiles_header(&header_bytes, file.size_bytes)?;
    let id = uuid::Uuid::new_v4().to_string();
    save_tile_archive(&id, file.file.as_ref()).await?;
    let metadata = format!(
        "size={}&storage=chunks&tile_type={}&compression={}&min_zoom={}&max_zoom={}",
        file.size_bytes,
        header.tile_type as u8,
        header.tile_compression as u8,
        header.min_zoom,
        header.max_zoom,
    );
    Ok(browser_tile_source_path(&id, &file.name, &metadata))
}

#[cfg(target_arch = "wasm32")]
fn browser_tile_source_path(id: &str, name: &str, metadata: &str) -> String {
    let encoded_name = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        name.as_bytes(),
    );
    format!("felrax-idb://{id}/{encoded_name}?{metadata}")
}

pub fn poll_selection() -> Option<Result<String, String>> {
    #[cfg(target_os = "android")]
    {
        poll_local_tile_selection()
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(target_arch = "wasm32")]
        {
            return BROWSER_IMPORT.with(|slot| {
                let receiver = slot.borrow_mut().take()?;
                let result = receiver.try_recv();
                match result {
                    Ok(result) => Some(result),
                    Err(crossbeam_channel::TryRecvError::Disconnected) => {
                        Some(Err("Browser file import was interrupted.".to_owned()))
                    }
                    Err(crossbeam_channel::TryRecvError::Empty) => {
                        *slot.borrow_mut() = Some(receiver);
                        None
                    }
                }
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        None
    }
}
