use nokhwa::pixel_format::RgbFormat;
use nokhwa::query;
use nokhwa::utils::{ApiBackend, CameraIndex, RequestedFormat, RequestedFormatType};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub struct DesktopCamera {
    inner: RefCell<Option<nokhwa::Camera>>,
    width: u32,
    height: u32,
}

pub struct DesktopCameraService {
    camera: Mutex<Option<DesktopCamera>>,
    running: AtomicBool,
}

pub type DesktopCameraServiceHandle = Arc<DesktopCameraService>;

impl DesktopCameraService {
    pub fn new() -> Self {
        Self {
            camera: Mutex::new(None),
            running: AtomicBool::new(false),
        }
    }

    pub fn start_capture(&self, idx: usize, w: u32, h: u32, fps: u32) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(cam) = DesktopCamera::open(idx, w, h, fps) {
            if let Ok(mut current) = self.camera.lock() {
                *current = Some(cam);
            }
            log::info!("desktop camera {idx} started: {w}x{h} @{fps}fps");
        } else {
            self.running.store(false, Ordering::Release);
            log::error!("failed to open desktop camera {idx}");
        }
    }

    pub fn stop_capture(&self) {
        self.running.store(false, Ordering::Release);
        if let Ok(mut current) = self.camera.lock() {
            *current = None;
        }
    }

    pub fn grab_frame(&self) -> Option<(u32, u32, Vec<u8>)> {
        self.camera.lock().ok()?.as_ref()?.grab()
    }
}

impl Default for DesktopCameraService {
    fn default() -> Self {
        Self::new()
    }
}

unsafe impl Send for DesktopCamera {}

pub fn list_cameras() -> Vec<String> {
    query(ApiBackend::Auto)
        .map(|devs| devs.iter().map(|d| d.human_name().to_string()).collect())
        .unwrap_or_default()
}

impl DesktopCamera {
    pub fn open(idx: usize, w: u32, h: u32, fps: u32) -> Option<Self> {
        let devs = query(ApiBackend::Auto).ok()?;
        let _info = devs.into_iter().nth(idx)?;
        let camera_idx = CameraIndex::Index(idx as u32);
        let fmt =
            nokhwa::utils::CameraFormat::new_from(w, h, nokhwa::utils::FrameFormat::MJPEG, fps);
        let req = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Exact(fmt));
        let mut cam = nokhwa::Camera::new(camera_idx, req).ok()?;
        cam.open_stream().ok()?;
        Some(Self {
            inner: RefCell::new(Some(cam)),
            width: w,
            height: h,
        })
    }

    pub fn grab(&self) -> Option<(u32, u32, Vec<u8>)> {
        let mut cam_ref = self.inner.borrow_mut();
        let cam = cam_ref.as_mut()?;
        let buffer = cam.frame().ok()?;
        let img = buffer.decode_image::<RgbFormat>().ok()?;
        // RgbFormat decoder outputs RGB, convert to RGBA
        let rgb = img.into_raw();
        let mut rgba = Vec::with_capacity(rgb.len() / 3 * 4);
        for chunk in rgb.chunks_exact(3) {
            rgba.push(chunk[0]);
            rgba.push(chunk[1]);
            rgba.push(chunk[2]);
            rgba.push(255);
        }
        Some((self.width, self.height, rgba))
    }
}

impl Drop for DesktopCamera {
    fn drop(&mut self) {
        if let Ok(mut cam_ref) = self.inner.try_borrow_mut() {
            if let Some(mut cam) = cam_ref.take() {
                let _ = cam.stop_stream();
            }
        }
    }
}

pub fn start_capture(idx: usize, w: u32, h: u32, fps: u32) {
    if let Some(context) = crate::platform::try_get_platform_context() {
        context.desktop_camera.start_capture(idx, w, h, fps);
    }
}

pub fn stop_capture() {
    if let Some(context) = crate::platform::try_get_platform_context() {
        context.desktop_camera.stop_capture();
    }
}

pub fn grab_frame() -> Option<(u32, u32, Vec<u8>)> {
    crate::platform::try_get_platform_context()?
        .desktop_camera
        .grab_frame()
}
