//! Tiles handling for platform-specific UI adapters.

#[cfg(target_os = "android")]
use felrax_core::platform::invite_io::{
    open_local_tile_file, open_xyz_tile_directory, poll_local_tile_selection,
};
#[cfg(target_arch = "wasm32")]
use felrax_core::platform::web_store::save_checked;

use crate::map::LocalTileFormat;
#[cfg(target_arch = "wasm32")]
use std::{cell::RefCell, future::Future};

#[cfg(target_arch = "wasm32")]
thread_local! {
    static BROWSER_IMPORT: RefCell<Option<crossbeam_channel::Receiver<Result<String, String>>>> = const { RefCell::new(None) };
}

pub fn select_source(format: LocalTileFormat) -> Result<Option<String>, String> {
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
        let (accept, max_bytes) = match format {
            LocalTileFormat::Mbtiles => (
                ".mbtiles,.sqlite,application/x-sqlite3",
                MAX_BROWSER_TILE_BYTES,
            ),
            LocalTileFormat::Pmtiles => {
                (".pmtiles,application/octet-stream", MAX_BROWSER_TILE_BYTES)
            }
            LocalTileFormat::Directory => (".zip,application/zip", MAX_BROWSER_TILE_BYTES),
        };
        let selected = super::browser_file::pick_file(accept, max_bytes)?;
        let (sender, receiver) = crossbeam_channel::bounded(1);
        BROWSER_IMPORT.with(|slot| *slot.borrow_mut() = Some(receiver));
        wasm_bindgen_futures::spawn_local(async move {
            let result = save_browser_tile_file(selected, format).await;
            let _ = sender.send(result);
            crate::request_repaint();
        });
        Ok(None)
    }
}

#[cfg(target_arch = "wasm32")]
const MAX_BROWSER_TILE_BYTES: u64 = 128 * 1024 * 1024;

#[cfg(target_arch = "wasm32")]
async fn save_browser_tile_file(
    selected: impl Future<Output = Result<Option<super::browser_file::BrowserFile>, String>>,
    format: LocalTileFormat,
) -> Result<String, String> {
    let Some(file) = selected.await? else {
        return Ok("cancelled".to_owned());
    };
    crate::map::validate_browser_tile_archive(format, &file.bytes)?;
    let id = uuid::Uuid::new_v4().to_string();
    let record_key = format!("felrax-local-tiles:{id}");
    let size = file.bytes.len();
    save_checked(&record_key, file.bytes).await?;
    let encoded_name = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        file.name.as_bytes(),
    );
    Ok(format!("felrax-idb://{id}/{encoded_name}?size={size}"))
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
