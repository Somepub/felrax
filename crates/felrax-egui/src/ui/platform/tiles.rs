//! Tiles handling for platform-specific UI adapters.

use crate::map::LocalTileFormat;

pub fn select_source(format: LocalTileFormat) -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    {
        match format {
            LocalTileFormat::Mbtiles => {
                felrax_core::platform::invite_io::open_local_tile_file("mbtiles,sqlite")
            }
            LocalTileFormat::Pmtiles => {
                felrax_core::platform::invite_io::open_local_tile_file("pmtiles")
            }
            LocalTileFormat::Directory => {
                felrax_core::platform::invite_io::open_xyz_tile_directory()
            }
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
        let _ = format;
        Err("Local tile selection is unavailable in the web build.".to_owned())
    }
}

pub fn poll_selection() -> Option<Result<String, String>> {
    #[cfg(target_os = "android")]
    {
        felrax_core::platform::invite_io::poll_local_tile_selection()
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}
