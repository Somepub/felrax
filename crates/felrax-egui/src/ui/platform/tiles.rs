//! Tiles handling for platform-specific UI adapters.

#[cfg(target_os = "android")]
use felrax_core::platform::invite_io::{
    open_local_tile_file, open_xyz_tile_directory, poll_local_tile_selection,
};
#[cfg(target_arch = "wasm32")]
use felrax_core::platform::web_store::{
    delete_record, delete_tile_archive, save_checked, save_tile_archive,
};

#[cfg(target_arch = "wasm32")]
use crate::map::{
    BrowserTileArchiveDescriptor, MAX_BROWSER_MBTILES_BYTES, MAX_BROWSER_PMTILES_BYTES,
    validate_browser_pmtiles_header, validate_browser_tile_archive,
};
use crate::map::{LocalTileFormat, LocalTileSource};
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
        Ok(None)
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
        Ok(path.map(|path| path.to_string_lossy().into_owned()))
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

pub fn remove_source(_source: &LocalTileSource) {
    #[cfg(target_arch = "wasm32")]
    if let Ok(Some(archive)) = BrowserTileArchiveDescriptor::parse(&_source.path) {
        if archive.chunked {
            delete_tile_archive(&archive.id);
        } else {
            delete_record(&archive.record_key());
        }
    }
}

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
    validate_browser_tile_archive(LocalTileFormat::Mbtiles, &file.bytes)?;
    let id = uuid::Uuid::new_v4().to_string();
    let size = file.bytes.len();
    let archive = BrowserTileArchiveDescriptor::mbtiles(id, file.name, size as u64);
    save_checked(&archive.record_key(), file.bytes).await?;
    Ok(archive.to_path())
}

#[cfg(target_arch = "wasm32")]
async fn save_browser_pmtiles(
    selected: impl Future<Output = Result<Option<super::browser_file::BrowserFileHandle>, String>>,
) -> Result<String, String> {
    let Some(file) = selected.await? else {
        return Ok("cancelled".to_owned());
    };
    let header_bytes = super::browser_file::read_file_range(&file.file, 0, 127).await?;
    let header = validate_browser_pmtiles_header(&header_bytes, file.size_bytes)?;
    let id = uuid::Uuid::new_v4().to_string();
    save_tile_archive(&id, file.file.as_ref()).await?;
    Ok(BrowserTileArchiveDescriptor::pmtiles(id, file.name, file.size_bytes, &header).to_path())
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
