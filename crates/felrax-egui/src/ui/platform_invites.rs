#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
use std::{
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
use crossbeam_channel::{Receiver, Sender};

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
static CAMERA_AVAILABLE: OnceLock<bool> = OnceLock::new();
#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
static QR_RUNNING: AtomicBool = AtomicBool::new(false);
#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
static QR_CHANNEL: OnceLock<(
    Sender<Result<String, String>>,
    Receiver<Result<String, String>>,
)> = OnceLock::new();

pub fn camera_available() -> bool {
    #[cfg(target_os = "android")]
    {
        return felrax_core::platform::invite_io::camera_available();
    }
    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    {
        return *CAMERA_AVAILABLE.get_or_init(|| !felrax_core::camera::list_cameras().is_empty());
    }
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
}

pub fn start_qr_scan() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        return felrax_core::platform::invite_io::start_qr_scan();
    }
    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    {
        if !camera_available() {
            return Err("No camera is available on this device.".to_owned());
        }
        if QR_RUNNING.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let sender = qr_channel().0.clone();
        std::thread::spawn(move || {
            let result = scan_desktop_camera();
            let _ = sender.send(result);
            QR_RUNNING.store(false, Ordering::SeqCst);
        });
        return Ok(());
    }
    #[cfg(target_arch = "wasm32")]
    {
        Err("QR scanning is unavailable on this platform.".to_owned())
    }
}

pub fn poll_qr_scan() -> Option<Result<String, String>> {
    #[cfg(target_os = "android")]
    {
        return felrax_core::platform::invite_io::poll_qr_scan();
    }
    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    {
        return qr_channel().1.try_recv().ok();
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

pub fn open_encfx_file() -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    {
        felrax_core::platform::invite_io::open_encfx_file()?;
        return Ok(None);
    }
    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Felrax encrypted group", &["encfx"])
            .pick_file()
        else {
            return Ok(None);
        };
        return std::fs::read_to_string(path)
            .map(Some)
            .map_err(|error| format!("Unable to read the selected .encfx file: {error}"));
    }
    #[cfg(target_arch = "wasm32")]
    {
        Err("File import is unavailable on this platform.".to_owned())
    }
}

pub fn poll_file_import() -> Option<Result<String, String>> {
    #[cfg(target_os = "android")]
    {
        return felrax_core::platform::invite_io::poll_file_import();
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

pub fn save_encfx_file(name: &str, contents: &str) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        felrax_core::platform::invite_io::save_encfx_file(name, contents)?;
        return Ok(false);
    }
    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(name)
            .add_filter("Felrax encrypted group", &["encfx"])
            .save_file()
        else {
            return Ok(false);
        };
        std::fs::write(path, contents)
            .map(|_| true)
            .map_err(|error| format!("Unable to export the .encfx file: {error}"))
    }
    #[cfg(target_arch = "wasm32")]
    {
        Err("File export is unavailable on this platform.".to_owned())
    }
}

pub fn poll_file_export() -> Option<Result<String, String>> {
    #[cfg(target_os = "android")]
    {
        return felrax_core::platform::invite_io::poll_file_export();
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
fn qr_channel() -> &'static (
    Sender<Result<String, String>>,
    Receiver<Result<String, String>>,
) {
    QR_CHANNEL.get_or_init(crossbeam_channel::unbounded)
}

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
fn scan_desktop_camera() -> Result<String, String> {
    let camera = felrax_core::camera::DesktopCamera::open(0, 1280, 720, 30)
        .ok_or_else(|| "Unable to open the camera.".to_owned())?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        let Some((width, height, rgba)) = camera.grab() else {
            std::thread::sleep(Duration::from_millis(30));
            continue;
        };
        let mut prepared =
            rqrr::PreparedImage::prepare_from_greyscale(width as usize, height as usize, |x, y| {
                let offset = (y * width as usize + x) * 4;
                let red = rgba[offset] as u16;
                let green = rgba[offset + 1] as u16;
                let blue = rgba[offset + 2] as u16;
                ((red * 77 + green * 150 + blue * 29) >> 8) as u8
            });
        for grid in prepared.detect_grids() {
            if let Ok((_, content)) = grid.decode() {
                return Ok(content);
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    Err("No QR code was detected before the scanner timed out.".to_owned())
}
