//! Desktop handling for Felrax core camera.

use crate::{camera::RgbaFrame, platform};
use nokhwa::pixel_format::RgbFormat;
use nokhwa::query;
use nokhwa::utils::{ApiBackend, CameraIndex, RequestedFormat, RequestedFormatType};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub struct DesktopCamera {
    inner: RefCell<Option<nokhwa::Camera>>,
}

pub struct DesktopCameraService {
    running: Arc<AtomicBool>,
    stop: Mutex<Option<Arc<AtomicBool>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    preview_enabled: Arc<AtomicBool>,
    latest_preview: Arc<Mutex<Option<RgbaFrame>>>,
    last_error: Arc<Mutex<Option<String>>>,
}

pub type DesktopCameraServiceHandle = Arc<DesktopCameraService>;

impl DesktopCameraService {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            stop: Mutex::new(None),
            worker: Mutex::new(None),
            preview_enabled: Arc::new(AtomicBool::new(false)),
            latest_preview: Arc::new(Mutex::new(None)),
            last_error: Arc::new(Mutex::new(None)),
        }
    }

    pub fn start_capture(
        &self,
        idx: usize,
        width: u32,
        height: u32,
        fps: u32,
    ) -> Result<(), String> {
        if self.running.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        self.set_error(None);

        let camera = match DesktopCamera::open(idx, width, height, fps) {
            Ok(camera) => camera,
            Err(error) => {
                self.running.store(false, Ordering::Release);
                self.set_error(Some(error.clone()));
                return Err(error);
            }
        };

        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut current) = self.stop.lock() {
            *current = Some(stop.clone());
        }
        let running = self.running.clone();
        let preview_enabled = self.preview_enabled.clone();
        let latest_preview = self.latest_preview.clone();
        let error_slot = self.last_error.clone();
        let worker_stop = stop.clone();
        let worker = std::thread::Builder::new()
            .name("felrax-camera-capture".to_owned())
            .spawn(move || {
                run_capture(
                    camera,
                    preview_enabled,
                    latest_preview,
                    worker_stop,
                    running,
                    error_slot,
                    fps,
                );
            })
            .map_err(|error| {
                self.running.store(false, Ordering::Release);
                self.set_error(Some(format!(
                    "Unable to start camera capture worker: {error}"
                )));
                format!("Unable to start camera capture worker: {error}")
            })?;
        if let Ok(mut current) = self.worker.lock() {
            *current = Some(worker);
        }
        Ok(())
    }

    pub fn stop_capture(&self) {
        self.running.store(false, Ordering::Release);
        if let Ok(mut stop) = self.stop.lock()
            && let Some(stop) = stop.take()
        {
            stop.store(true, Ordering::Release);
        }
        if let Ok(mut worker) = self.worker.lock()
            && let Some(worker) = worker.take()
        {
            if worker.thread().id() != std::thread::current().id() {
                let _ = worker.join();
            }
        }
    }

    pub fn start_preview(&self) {
        self.preview_enabled.store(true, Ordering::Release);
    }

    pub fn stop_preview(&self) {
        self.preview_enabled.store(false, Ordering::Release);
        if let Ok(mut latest) = self.latest_preview.lock() {
            *latest = None;
        }
    }

    pub fn take_preview_frame(&self) -> Option<RgbaFrame> {
        self.latest_preview.lock().ok()?.take()
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|error| error.clone())
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    fn set_error(&self, error: Option<String>) {
        if let Ok(mut current) = self.last_error.lock() {
            *current = error;
        }
    }
}

impl Default for DesktopCameraService {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DesktopCameraService {
    fn drop(&mut self) {
        self.stop_capture();
    }
}

unsafe impl Send for DesktopCamera {}

pub fn list_cameras() -> Vec<String> {
    match query(ApiBackend::Auto) {
        Ok(devices) => devices
            .iter()
            .map(|device| device.human_name().to_string())
            .collect(),
        Err(error) => {
            log::warn!("Unable to enumerate desktop cameras: {error}");
            Vec::new()
        }
    }
}

impl DesktopCamera {
    pub fn open(idx: usize, width: u32, height: u32, fps: u32) -> Result<Self, String> {
        let devices = query(ApiBackend::Auto)
            .map_err(|error| format!("Unable to enumerate cameras: {error}"))?;
        let device = devices.get(idx).ok_or_else(|| {
            format!(
                "Camera {idx} is not available; found {} camera(s)",
                devices.len()
            )
        })?;
        let camera_idx = CameraIndex::Index(idx as u32);
        let mut camera = nokhwa::Camera::new(
            camera_idx,
            RequestedFormat::new::<RgbFormat>(RequestedFormatType::None),
        )
        .map_err(|error| format!("Unable to open camera {}: {error}", device.human_name()))?;
        if let Ok(formats) = camera.compatible_camera_formats()
            && let Some(format) = formats
                .into_iter()
                .filter(|format| {
                    matches!(
                        format.format(),
                        nokhwa::utils::FrameFormat::MJPEG
                            | nokhwa::utils::FrameFormat::YUYV
                            | nokhwa::utils::FrameFormat::NV12
                            | nokhwa::utils::FrameFormat::GRAY
                            | nokhwa::utils::FrameFormat::RAWRGB
                            | nokhwa::utils::FrameFormat::RAWBGR
                    )
                })
                .min_by_key(|format| {
                    let width_delta = i64::from(format.width()) - i64::from(width.max(2));
                    let height_delta = i64::from(format.height()) - i64::from(height.max(2));
                    let fps_delta = i64::from(format.frame_rate()) - i64::from(fps.max(1));
                    (width_delta * width_delta
                        + height_delta * height_delta
                        + fps_delta * fps_delta * 400) as u64
                })
        {
            let request = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(format));
            camera.set_camera_requset(request).map_err(|error| {
                format!(
                    "Unable to configure camera {}: {error}",
                    device.human_name()
                )
            })?;
        }
        camera
            .open_stream()
            .map_err(|error| format!("Unable to start camera {}: {error}", device.human_name()))?;
        log::info!(
            "Desktop camera started name={:?} requested={}x{}@{} actual={:?}",
            device.human_name(),
            width,
            height,
            fps,
            camera.camera_format()
        );
        Ok(Self {
            inner: RefCell::new(Some(camera)),
        })
    }

    pub fn grab(&self) -> Option<(u32, u32, Vec<u8>)> {
        self.read_frame()
            .ok()
            .map(|frame| (frame.width as u32, frame.height as u32, frame.rgba))
    }

    fn read_frame(&self) -> Result<RgbaFrame, String> {
        let mut inner = self.inner.borrow_mut();
        let camera = inner
            .as_mut()
            .ok_or_else(|| "Camera stream is closed".to_owned())?;
        let buffer = camera
            .frame()
            .map_err(|error| format!("Unable to read a camera frame: {error}"))?;
        let image = buffer
            .decode_image::<RgbFormat>()
            .map_err(|error| format!("Unable to decode a camera frame: {error}"))?;
        let (width, height) = image.dimensions();
        let rgb = image.into_raw();
        let mut rgba = Vec::with_capacity(rgb.len() / 3 * 4);
        for pixel in rgb.chunks_exact(3) {
            rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
        }
        Ok(RgbaFrame {
            width: width as usize,
            height: height as usize,
            rgba,
        })
    }
}

impl Drop for DesktopCamera {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.inner.try_borrow_mut()
            && let Some(mut camera) = inner.take()
        {
            let _ = camera.stop_stream();
        }
    }
}

fn run_capture(
    camera: DesktopCamera,
    preview_enabled: Arc<AtomicBool>,
    latest_preview: Arc<Mutex<Option<RgbaFrame>>>,
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    error_slot: Arc<Mutex<Option<String>>>,
    fps: u32,
) {
    let frame_interval = Duration::from_secs_f64(1.0 / fps.clamp(1, 60) as f64);
    let mut next_frame = Instant::now();
    let mut frame_count = 0u64;
    let mut consecutive_errors = 0u32;
    while !stop.load(Ordering::Acquire) {
        match camera.read_frame() {
            Ok(frame) => {
                consecutive_errors = 0;
                frame_count = frame_count.saturating_add(1);
                if frame_count == 1 {
                    log::info!(
                        "Desktop camera received first frame size={}x{} bytes={}",
                        frame.width,
                        frame.height,
                        frame.rgba.len()
                    );
                }
                if preview_enabled.load(Ordering::Acquire)
                    && let Ok(mut latest) = latest_preview.lock()
                {
                    *latest = Some(frame);
                }
            }
            Err(error) => {
                consecutive_errors = consecutive_errors.saturating_add(1);
                if consecutive_errors == 1 || consecutive_errors % 30 == 0 {
                    log::warn!(
                        "Desktop camera frame read failed count={consecutive_errors}: {error}"
                    );
                }
                if consecutive_errors >= 90 {
                    let message = format!("Camera stopped returning frames: {error}");
                    if let Ok(mut current) = error_slot.lock() {
                        *current = Some(message.clone());
                    }
                    log::error!("{message}");
                    break;
                }
            }
        }

        next_frame += frame_interval;
        if let Some(wait) = next_frame.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        } else {
            next_frame = Instant::now();
        }
    }
    running.store(false, Ordering::Release);
    log::info!("Desktop camera capture stopped frames={frame_count}");
}

pub fn start_capture(idx: usize, width: u32, height: u32, fps: u32) -> Result<(), String> {
    platform::try_get_platform_context()
        .ok_or_else(|| "Felrax platform runtime is not initialized".to_owned())?
        .desktop_camera
        .start_capture(idx, width, height, fps)
}

pub fn stop_capture() {
    if let Some(context) = platform::try_get_platform_context() {
        context.desktop_camera.stop_capture();
    }
}

pub fn start_preview() -> bool {
    let Some(context) = platform::try_get_platform_context() else {
        return false;
    };
    context.desktop_camera.start_preview();
    true
}

pub fn take_preview_frame() -> Option<RgbaFrame> {
    platform::try_get_platform_context()?
        .desktop_camera
        .take_preview_frame()
}

pub fn stop_preview() {
    if let Some(context) = platform::try_get_platform_context() {
        context.desktop_camera.stop_preview();
    }
}

pub fn capture_error() -> Option<String> {
    platform::try_get_platform_context()?
        .desktop_camera
        .last_error()
}

pub fn is_capturing() -> bool {
    platform::try_get_platform_context().is_some_and(|context| context.desktop_camera.is_running())
}
