//! Desktop handling for Felrax core camera.

use crate::{
    camera::{
        RgbaFrame,
        desktop_stream::{DesktopStreamConfig, DesktopVideoStream, validate_iroh_identity},
    },
    felrax_message::StreamTransport,
    platform,
};
use nokhwa::pixel_format::RgbFormat;
use nokhwa::query;
use nokhwa::utils::{ApiBackend, CameraIndex, RequestedFormat, RequestedFormatType};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
    stream_feed: Arc<Mutex<Option<crossbeam_channel::Sender<RgbaFrame>>>>,
    live_stream: Mutex<Option<DesktopVideoStream>>,
    stream_starting: AtomicBool,
    stream_generation: AtomicU64,
    stream_lifecycle: Mutex<()>,
}

pub type DesktopCameraServiceHandle = Arc<DesktopCameraService>;

struct CaptureOutputState {
    preview_enabled: Arc<AtomicBool>,
    latest_preview: Arc<Mutex<Option<RgbaFrame>>>,
    stream_feed: Arc<Mutex<Option<crossbeam_channel::Sender<RgbaFrame>>>>,
}

impl DesktopCameraService {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            stop: Mutex::new(None),
            worker: Mutex::new(None),
            preview_enabled: Arc::new(AtomicBool::new(false)),
            latest_preview: Arc::new(Mutex::new(None)),
            last_error: Arc::new(Mutex::new(None)),
            stream_feed: Arc::new(Mutex::new(None)),
            live_stream: Mutex::new(None),
            stream_starting: AtomicBool::new(false),
            stream_generation: AtomicU64::new(0),
            stream_lifecycle: Mutex::new(()),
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

        self.start_capture_with_camera(camera, fps)
    }

    fn start_capture_with_camera(&self, camera: DesktopCamera, fps: u32) -> Result<(), String> {
        self.running.store(true, Ordering::Release);
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut current) = self.stop.lock() {
            *current = Some(stop.clone());
        }
        let running = self.running.clone();
        let output = CaptureOutputState {
            preview_enabled: self.preview_enabled.clone(),
            latest_preview: self.latest_preview.clone(),
            stream_feed: self.stream_feed.clone(),
        };
        let error_slot = self.last_error.clone();
        let worker_stop = stop.clone();
        let worker = std::thread::Builder::new()
            .name("felrax-camera-capture".to_owned())
            .spawn(move || {
                run_capture(camera, output, worker_stop, running, error_slot, fps);
            });
        let worker = match worker {
            Ok(worker) => worker,
            Err(error) => {
                stop.store(true, Ordering::Release);
                self.running.store(false, Ordering::Release);
                if let Ok(mut current) = self.stop.lock() {
                    *current = None;
                }
                let message = format!("Unable to start camera capture worker: {error}");
                self.set_error(Some(message.clone()));
                return Err(message);
            }
        };
        if let Ok(mut current) = self.worker.lock() {
            *current = Some(worker);
        }
        Ok(())
    }

    pub(crate) fn start_streaming(
        self: &Arc<Self>,
        config: DesktopStreamConfig,
    ) -> Result<(), String> {
        if config.transport == StreamTransport::Iroh
            && let Err(error) = validate_iroh_identity(&config.identity)
        {
            self.set_error(Some(error.clone()));
            return Err(error);
        }
        if self
            .stream_starting
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("Desktop camera stream is already starting".to_owned());
        }

        self.set_error(None);
        let generation = self.stream_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let service = self.clone();
        let worker = std::thread::Builder::new()
            .name("felrax-camera-startup".to_owned())
            .spawn(move || {
                service.start_streaming_background(config, generation);
                service.stream_starting.store(false, Ordering::Release);
            });
        if let Err(error) = worker {
            self.stream_starting.store(false, Ordering::Release);
            let message = format!("Unable to start desktop camera startup worker: {error}");
            self.set_error(Some(message.clone()));
            return Err(message);
        }
        Ok(())
    }

    fn start_streaming_background(&self, config: DesktopStreamConfig, generation: u64) {
        {
            let Ok(_lifecycle) = self.stream_lifecycle.lock() else {
                return;
            };
            if generation != self.stream_generation.load(Ordering::Acquire) {
                return;
            }
            self.stop_streaming_resources();
        }

        let camera =
            match DesktopCamera::open(config.camera_index, config.width, config.height, config.fps)
            {
                Ok(camera) => camera,
                Err(error) => {
                    self.set_error(Some(error));
                    return;
                }
            };
        if generation != self.stream_generation.load(Ordering::Acquire) {
            return;
        }
        let (input_width, input_height) = match camera.dimensions() {
            Ok(dimensions) => dimensions,
            Err(error) => {
                self.set_error(Some(error));
                return;
            }
        };
        let fps = config.fps;
        let publish_started = config.publish_started.clone();
        let stream = match DesktopVideoStream::start(input_width, input_height, config) {
            Ok(stream) => stream,
            Err(error) => {
                self.set_error(Some(error));
                return;
            }
        };
        if generation != self.stream_generation.load(Ordering::Acquire) {
            return;
        }

        let Ok(_lifecycle) = self.stream_lifecycle.lock() else {
            return;
        };
        if generation != self.stream_generation.load(Ordering::Acquire) {
            return;
        }
        if let Ok(mut feed) = self.stream_feed.lock() {
            *feed = Some(stream.frame_sender());
        }
        if let Ok(mut current) = self.live_stream.lock() {
            *current = Some(stream);
        }
        if let Err(error) = self.start_capture_with_camera(camera, fps) {
            self.stop_streaming_resources();
            self.set_error(Some(error));
            return;
        }
        publish_started();
    }

    pub fn stop_streaming(&self) {
        self.stream_generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(_lifecycle) = self.stream_lifecycle.lock() {
            self.stop_streaming_resources();
        }
    }

    fn stop_streaming_resources(&self) {
        if let Ok(mut feed) = self.stream_feed.lock() {
            *feed = None;
        }
        self.stop_capture();
        if let Ok(mut stream) = self.live_stream.lock()
            && let Some(mut stream) = stream.take()
        {
            stream.stop();
        }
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
            && worker.thread().id() != std::thread::current().id()
        {
            let _ = worker.join();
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
        let stream_failure = self
            .live_stream
            .lock()
            .ok()
            .and_then(|stream| stream.as_ref().and_then(DesktopVideoStream::failure));
        if stream_failure.is_some() {
            self.set_error(stream_failure);
        }
        self.last_error.lock().ok().and_then(|error| error.clone())
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire) || self.stream_starting.load(Ordering::Acquire)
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
        self.stop_streaming();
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
            RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestFrameRate),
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

    fn dimensions(&self) -> Result<(u32, u32), String> {
        let inner = self.inner.borrow();
        let camera = inner
            .as_ref()
            .ok_or_else(|| "Camera stream is closed".to_owned())?;
        let format = camera.camera_format();
        Ok((format.width(), format.height()))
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
        for pixel in rgb.as_chunks::<3>().0 {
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
    output: CaptureOutputState,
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
                if output.preview_enabled.load(Ordering::Acquire)
                    && let Ok(mut latest) = output.latest_preview.lock()
                {
                    *latest = Some(frame.clone());
                }
                let mut stream_failed = false;
                if let Ok(feed) = output.stream_feed.lock()
                    && let Some(feed) = feed.as_ref()
                    && let Err(crossbeam_channel::TrySendError::Disconnected(_)) =
                        feed.try_send(frame)
                {
                    let message =
                        "Desktop H.264 encoder stopped. Check the FFmpeg log for details."
                            .to_owned();
                    if let Ok(mut current) = error_slot.lock() {
                        *current = Some(message.clone());
                    }
                    log::error!("{message}");
                    stream_failed = true;
                }
                if stream_failed {
                    break;
                }
            }
            Err(error) => {
                consecutive_errors = consecutive_errors.saturating_add(1);
                if consecutive_errors == 1 || consecutive_errors.is_multiple_of(30) {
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

pub(crate) fn start_streaming(config: DesktopStreamConfig) -> Result<(), String> {
    let context = platform::try_get_platform_context()
        .ok_or_else(|| "Felrax platform runtime is not initialized".to_owned())?;
    context.desktop_camera.start_streaming(config)
}

pub(crate) fn stop_streaming() {
    if let Some(context) = platform::try_get_platform_context() {
        context.desktop_camera.stop_streaming();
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
