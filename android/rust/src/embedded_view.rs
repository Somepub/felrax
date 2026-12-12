//! Android embedded map view and surface lifecycle.

use super::{android_state, create_handlers};
use crate::init_ime_for_embedded_activity;
use eframe::egui;
use egui_wgpu::{wgpu, RenderState, RendererOptions, ScreenDescriptor};
use felrax_core::runtime::RuntimeHandle;
use felrax_core::ui_profile;
use felrax_egui::{FelraxUi, UiRuntime, UiStateHandle};
use galileo::SharedMap;
use galileo_egui::{EguiMapOptions, EguiMapState};
use jni::{
    errors::ThrowRuntimeExAndDefault,
    objects::{Global, JObject, JString},
    sys::jint,
    EnvUnowned,
};
use raw_window_handle::{AndroidDisplayHandle, AndroidNdkWindowHandle};
use std::{
    collections::HashMap,
    ffi::c_void,
    path::{Path, PathBuf},
    ptr::NonNull,
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

enum Command {
    SurfaceCreated(usize),
    SurfaceChanged(u32, u32),
    SurfaceDestroyed(mpsc::Sender<()>),
    Touch {
        action: i32,
        id: i32,
        x: f32,
        y: f32,
        queued_at: Instant,
    },
    TrimMemory(bool),
    Repaint(Instant),
    Stop,
}

const MAX_COMMANDS_PER_FRAME: usize = 256;
const SURFACE_SETTLE_DELAY: Duration = Duration::from_millis(120);
const MAP_STATUS_STARTING: u8 = 0;
const MAP_STATUS_SURFACE_READY: u8 = 1;
const MAP_STATUS_FIRST_FRAME: u8 = 2;
const MAP_STATUS_FAILED: u8 = 3;
const MAP_STATUS_STOPPED: u8 = 4;

#[derive(Default)]
struct FrameDiagnostics {
    window_started: Option<Instant>,
    frames: u64,
    commands: u64,
    touch_moves: u64,
    touch_starts: u64,
    touch_ends: u64,
    touch_cancels: u64,
    touch_resets: u64,
    coalesced_moves: u64,
    surface_changes: u64,
    max_input_age: Duration,
    ui_time: Duration,
    max_ui_time: Duration,
    render_time: Duration,
    max_render_time: Duration,
}

impl FrameDiagnostics {
    fn record_frame(&mut self, ui_time: Duration, render_time: Duration) {
        self.frames += 1;
        self.ui_time += ui_time;
        self.max_ui_time = self.max_ui_time.max(ui_time);
        self.render_time += render_time;
        self.max_render_time = self.max_render_time.max(render_time);
    }

    fn log_if_due(&mut self, active_touches: usize, primary_touch_active: bool) {
        let started = self.window_started.get_or_insert_with(Instant::now);
        if started.elapsed() < Duration::from_secs(1) {
            return;
        }
        if self.frames == 0
            && self.commands == 0
            && self.surface_changes == 0
            && active_touches == 0
            && !primary_touch_active
        {
            self.window_started = Some(Instant::now());
            return;
        }
        let divisor = self.frames.max(1) as u32;
        log::debug!(
            "Embedded Felrax performance frames={} commands={} moves={} touch_start={} touch_end={} touch_cancel={} touch_reset={} active_touches={} primary_touch={} coalesced={} input_max_ms={:.1} ui_avg_ms={:.1} ui_max_ms={:.1} render_avg_ms={:.1} render_max_ms={:.1} surface_changes={}",
            self.frames,
            self.commands,
            self.touch_moves,
            self.touch_starts,
            self.touch_ends,
            self.touch_cancels,
            self.touch_resets,
            active_touches,
            primary_touch_active,
            self.coalesced_moves,
            self.max_input_age.as_secs_f64() * 1000.0,
            self.ui_time.div_f64(divisor as f64).as_secs_f64() * 1000.0,
            self.max_ui_time.as_secs_f64() * 1000.0,
            self.render_time.div_f64(divisor as f64).as_secs_f64() * 1000.0,
            self.max_render_time.as_secs_f64() * 1000.0,
            self.surface_changes,
        );
        *self = Self {
            window_started: Some(Instant::now()),
            ..Default::default()
        };
    }
}

pub struct NativeMapViewHandle {
    sender: mpsc::Sender<Command>,
    status: Arc<AtomicU8>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for NativeMapViewHandle {
    fn drop(&mut self) {
        self.status.store(MAP_STATUS_STOPPED, Ordering::Release);
        let _ = self.sender.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct SurfaceRenderer {
    _instance: wgpu::Instance,
    surface: Option<wgpu::Surface<'static>>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    format: wgpu::TextureFormat,
    render_state: RenderState,
    // Keep the acquired Android window reference alive for the raw-handle surface.
    _window: Option<NativeWindow>,
    presented_frames: u64,
    last_surface_status: Option<String>,
    pending_resize: Option<[u32; 2]>,
    resize_ready_at: Option<Instant>,
    surface_size_confirmed: bool,
}

struct NativeWindow(usize);

// The JNI callback transfers an acquired ANativeWindow reference to the render
// thread. The wrapper releases that reference only after the renderer drops its surface.
unsafe impl Send for NativeWindow {}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        unsafe { ndk_sys::ANativeWindow_release(self.0 as *mut ndk_sys::ANativeWindow) };
    }
}

impl SurfaceRenderer {
    fn synchronize(&self) {
        if let Err(error) = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_millis(250)),
        }) {
            log::error!("Unable to synchronize embedded Felrax map GPU: {error}");
        }
    }

    fn create_surface(
        instance: &wgpu::Instance,
        window: usize,
    ) -> Result<wgpu::Surface<'static>, String> {
        let window_ptr = NonNull::new(window as *mut c_void)
            .ok_or_else(|| "Android surface window is null".to_owned())?;
        unsafe {
            instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle: Some(AndroidDisplayHandle::new().into()),
                    raw_window_handle: AndroidNdkWindowHandle::new(window_ptr).into(),
                })
                .map_err(|error| format!("failed to create Android map surface: {error}"))
        }
    }

    fn new(window: usize) -> Result<Self, String> {
        let mut errors = Vec::new();
        for backend in [wgpu::Backends::GL, wgpu::Backends::VULKAN] {
            match Self::new_with_backend(window, backend) {
                Ok(renderer) => return Ok(renderer),
                Err(error) => {
                    log::warn!(
                        "Unable to initialize embedded Felrax map with {backend:?}: {error}"
                    );
                    errors.push(format!("{backend:?}: {error}"));
                }
            }
        }
        Err(format!(
            "failed to initialize an Android map renderer: {}",
            errors.join("; ")
        ))
    }

    fn new_with_backend(window: usize, backend: wgpu::Backends) -> Result<Self, String> {
        let mut instance_descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_descriptor.backends = backend;
        let instance = wgpu::Instance::new(instance_descriptor);
        let surface = Self::create_surface(&instance, window)?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: true,
        }))
        .map_err(|error| format!("failed to find Android map GPU: {error}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("FELRAX Android map"),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            trace: wgpu::Trace::default(),
            memory_hints: wgpu::MemoryHints::default(),
            required_features: wgpu::Features::default(),
            required_limits: adapter.limits(),
        }))
        .map_err(|error| format!("failed to create Android map GPU device: {error}"))?;
        device.on_uncaptured_error(Arc::new(|error| {
            log::error!("Embedded Felrax map GPU error: {error}");
        }));
        device.set_device_lost_callback(|reason, message| {
            log::error!("Embedded Felrax map GPU device lost: {reason:?}: {message}");
        });
        let capabilities = surface.get_capabilities(&adapter);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(|format| !format.is_srgb())
            .unwrap_or(capabilities.formats[0]);
        let present_mode = capabilities
            .present_modes
            .iter()
            .copied()
            .find(|mode| *mode == wgpu::PresentMode::Fifo)
            .unwrap_or(capabilities.present_modes[0]);
        let alpha_mode = capabilities
            .alpha_modes
            .iter()
            .copied()
            .find(|mode| *mode == wgpu::CompositeAlphaMode::Opaque)
            .unwrap_or(capabilities.alpha_modes[0]);
        let width = unsafe {
            ndk_sys::ANativeWindow_getWidth(window as *mut ndk_sys::ANativeWindow)
        }
        .max(1) as u32;
        let height =
            unsafe { ndk_sys::ANativeWindow_getHeight(window as *mut ndk_sys::ANativeWindow) }
                .max(1) as u32;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode,
            alpha_mode,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);
        let adapter_info = adapter.get_info();
        log::info!(
            "Embedded Felrax map surface ready: gpu={} backend={:?} size={}x{} format={:?} present={:?} alpha={:?}",
            adapter_info.name,
            adapter_info.backend,
            width,
            height,
            format,
            present_mode,
            alpha_mode,
        );
        let renderer = std::sync::Arc::new(egui::mutex::RwLock::new(egui_wgpu::Renderer::new(
            &device,
            format,
            RendererOptions::default(),
        )));
        let render_state = RenderState {
            instance: instance.clone(),
            adapter: adapter.clone(),
            available_adapters: vec![adapter],
            device: device.clone(),
            queue: queue.clone(),
            target_format: format,
            renderer,
        };
        Ok(Self {
            _instance: instance,
            surface: Some(surface),
            device,
            queue,
            config,
            format,
            render_state,
            _window: Some(NativeWindow(window)),
            presented_frames: 0,
            last_surface_status: None,
            pending_resize: None,
            resize_ready_at: None,
            surface_size_confirmed: false,
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        let size = [width.max(1), height.max(1)];
        if self.surface_size_confirmed
            && (self.pending_resize == Some(size)
                || (self.pending_resize.is_none()
                    && [self.config.width, self.config.height] == size))
        {
            return;
        }
        self.pending_resize = Some(size);
        self.resize_ready_at = Some(Instant::now() + SURFACE_SETTLE_DELAY);
        self.surface_size_confirmed = true;
    }

    fn prepare_for_render(&mut self) -> bool {
        // Let reported surface sizes settle before drawing to avoid a blank first frame.
        if !self.surface_size_confirmed {
            return false;
        }
        if self
            .resize_ready_at
            .is_some_and(|ready_at| Instant::now() < ready_at)
        {
            return false;
        }
        self.resize_ready_at = None;
        let Some([width, height]) = self.pending_resize.take() else {
            return true;
        };
        self.synchronize();
        self.config.width = width;
        self.config.height = height;
        if let Some(surface) = &self.surface {
            surface.configure(&self.device, &self.config);
        }
        true
    }

    fn attach_surface(&mut self, window: usize) -> Result<(), String> {
        self.synchronize();
        let native_window = NativeWindow(window);
        let surface = Self::create_surface(&self._instance, window)?;
        let capabilities = surface.get_capabilities(&self.render_state.adapter);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(|format| *format == self.format)
            .or_else(|| {
                capabilities
                    .formats
                    .iter()
                    .copied()
                    .find(|format| !format.is_srgb())
            })
            .unwrap_or(capabilities.formats[0]);
        let present_mode = capabilities
            .present_modes
            .iter()
            .copied()
            .find(|mode| *mode == wgpu::PresentMode::Fifo)
            .unwrap_or(capabilities.present_modes[0]);
        let alpha_mode = capabilities
            .alpha_modes
            .iter()
            .copied()
            .find(|mode| *mode == wgpu::CompositeAlphaMode::Opaque)
            .unwrap_or(capabilities.alpha_modes[0]);
        let width = unsafe {
            ndk_sys::ANativeWindow_getWidth(window as *mut ndk_sys::ANativeWindow)
        }
        .max(1) as u32;
        let height =
            unsafe { ndk_sys::ANativeWindow_getHeight(window as *mut ndk_sys::ANativeWindow) }
                .max(1) as u32;
        self.format = format;
        self.config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode,
            alpha_mode,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&self.device, &self.config);
        self.surface = Some(surface);
        self._window = Some(native_window);
        self.presented_frames = 0;
        self.last_surface_status = None;
        self.pending_resize = None;
        self.resize_ready_at = None;
        self.surface_size_confirmed = false;
        Ok(())
    }

    fn detach_surface(&mut self) {
        self.synchronize();
        self.surface = None;
        self._window = None;
        self.pending_resize = None;
        self.resize_ready_at = None;
        self.surface_size_confirmed = false;
    }

    fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    fn render(&mut self, context: &egui::Context, output: &egui::FullOutput) -> bool {
        let Some(surface) = &self.surface else {
            return false;
        };
        let paint_jobs = context.tessellate(output.shapes.clone(), output.pixels_per_point);
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                self.render_state.renderer.write().update_texture(
                    &self.device,
                    &self.queue,
                    *id,
                    delta,
                );
            }
        }
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("FELRAX Android map encoder"),
            });
        let descriptor = ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: output.pixels_per_point,
        };
        self.render_state.renderer.write().update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &paint_jobs,
            &descriptor,
        );
        let texture = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                self.last_surface_status = None;
                texture
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&self.device, &self.config);
                match surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(texture)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
                    status => {
                        self.log_surface_status(&status);
                        return false;
                    }
                }
            }
            status => {
                self.log_surface_status(&status);
                return false;
            }
        };
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.format),
            ..Default::default()
        });
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("FELRAX Android map pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.render_state.renderer.write().render(
                &mut pass.forget_lifetime(),
                &paint_jobs,
                &descriptor,
            );
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(texture);
        if self.presented_frames == 0 {
            log::info!(
                "Embedded Felrax map presented first frame: size={}x{} paint_jobs={} textures={}",
                self.config.width,
                self.config.height,
                paint_jobs.len(),
                output.textures_delta.set.len(),
            );
        }
        self.presented_frames += 1;
        true
    }

    fn log_surface_status(&mut self, status: &wgpu::CurrentSurfaceTexture) {
        let status = format!("{status:?}");
        if self.last_surface_status.as_deref() != Some(status.as_str()) {
            log::error!("Unable to acquire embedded Felrax map frame: {status}");
            self.last_surface_status = Some(status);
        }
    }
}

struct NativeMapUi {
    context: egui::Context,
    ui: FelraxUi,
    map: SharedMap,
    started: Instant,
    pixels_per_point: f32,
    last_frame: Instant,
}

const MAP_RENDER_SCALE: f32 = ui_profile::EMBEDDED_MAP_RENDER_SCALE;

impl NativeMapUi {
    fn new(
        runtime: RuntimeHandle,
        renderer: &SurfaceRenderer,
        data_dir: PathBuf,
        pixels_per_point: f32,
        repaint_sender: mpsc::Sender<Command>,
    ) -> Self {
        ui_profile::set_embedded_host(true);
        let context = egui::Context::default();
        context.set_pixels_per_point(pixels_per_point);
        context.add_plugin(egui::text_selection::LabelSelectionState::default());
        context.set_request_repaint_callback(move |info| {
            if info.delay != Duration::MAX {
                let _ = repaint_sender.send(Command::Repaint(Instant::now() + info.delay));
            }
        });
        let initial_logical_size = [
            renderer.config.width as f64 / pixels_per_point.max(1.0) as f64,
            renderer.config.height as f64 / pixels_per_point.max(1.0) as f64,
        ];
        let initial_physical_size = [
            (renderer.config.width as f32 * MAP_RENDER_SCALE)
                .round()
                .max(1.0) as u32,
            (renderer.config.height as f32 * MAP_RENDER_SCALE)
                .round()
                .max(1.0) as u32,
        ];
        let map = runtime.map();
        map.write().reset_renderer_cache();
        let map_state = EguiMapState::new_shared_with_initial_size(
            map.clone(),
            context.clone(),
            renderer.render_state.clone(),
            create_handlers(&runtime),
            EguiMapOptions::default()
                .with_render_scale(MAP_RENDER_SCALE)
                .with_antialiasing(false),
            initial_logical_size,
            initial_physical_size,
        );
        let ui = FelraxUi::new_hosted(
            map_state,
            UiRuntime::embedded(runtime),
            &context,
            data_dir.join("tile_cache"),
            UiStateHandle::default(),
        );
        Self {
            context,
            ui,
            map,
            started: Instant::now(),
            pixels_per_point,
            last_frame: Instant::now(),
        }
    }

    fn frame(&mut self, width: u32, height: u32, events: Vec<egui::Event>) -> egui::FullOutput {
        let pixels_per_point = self.pixels_per_point;
        let size = egui::vec2(
            width as f32 / pixels_per_point,
            height as f32 / pixels_per_point,
        );
        let events = events
            .into_iter()
            .map(|event| match event {
                egui::Event::Touch {
                    device_id,
                    id,
                    phase,
                    pos,
                    force,
                } => egui::Event::Touch {
                    device_id,
                    id,
                    phase,
                    pos: egui::Pos2::new(pos.x / pixels_per_point, pos.y / pixels_per_point),
                    force,
                },
                egui::Event::PointerMoved(pos) => egui::Event::PointerMoved(egui::Pos2::new(
                    pos.x / pixels_per_point,
                    pos.y / pixels_per_point,
                )),
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => egui::Event::PointerButton {
                    pos: egui::Pos2::new(pos.x / pixels_per_point, pos.y / pixels_per_point),
                    button,
                    pressed,
                    modifiers,
                },
                event => event,
            })
            .collect();
        let now = Instant::now();
        let predicted_dt = now
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(1.0 / 240.0, 1.0 / 15.0);
        self.last_frame = now;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(self.started.elapsed().as_secs_f64()),
            predicted_dt,
            events,
            ..Default::default()
        };
        self.context.run_ui(input, |root| self.ui.show_ui(root))
    }

    fn trim_memory(&mut self, aggressive: bool) {
        self.ui.trim_map_memory(aggressive);
        self.context.request_repaint();
    }
}

impl Drop for NativeMapUi {
    fn drop(&mut self) {
        self.map.write().reset_renderer_cache();
        ui_profile::set_embedded_host(false);
    }
}

fn run_view(
    receiver: mpsc::Receiver<Command>,
    repaint_sender: mpsc::Sender<Command>,
    runtime: RuntimeHandle,
    data_dir: PathBuf,
    pixels_per_point: f32,
    activity: Option<Global<JObject<'static>>>,
    status: Arc<AtomicU8>,
) {
    let mut renderer = None;
    let mut ui = None;
    let mut events = Vec::new();
    let mut primary_touch_id = None;
    let mut active_touches = HashMap::new();
    let mut size = [1, 1];
    let mut next_repaint: Option<Instant> = Some(Instant::now());
    let mut dirty = true;
    let mut diagnostics = FrameDiagnostics::default();
    loop {
        let mut commands = Vec::new();
        if !dirty {
            let wait = next_repaint
                .map(|at| at.saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::from_millis(100))
                .clamp(Duration::from_millis(1), Duration::from_millis(100));
            match receiver.recv_timeout(wait) {
                Ok(command) => commands.push(command),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        while commands.len() < MAX_COMMANDS_PER_FRAME {
            let Ok(command) = receiver.try_recv() else {
                break;
            };
            commands.push(command);
        }

        if !commands.is_empty() {
            let commands = coalesce_commands(commands, &mut diagnostics);
            diagnostics.commands += commands.len() as u64;
            for command in commands {
                if let Command::Repaint(at) = &command {
                    next_repaint = Some(next_repaint.map_or(*at, |current| current.min(*at)));
                    dirty |= *at <= Instant::now();
                    continue;
                }
                dirty = true;
                if matches!(
                    &command,
                    Command::SurfaceCreated(_) | Command::SurfaceChanged(_, _)
                ) {
                    diagnostics.surface_changes += 1;
                }
                if let Command::Touch {
                    action, queued_at, ..
                } = &command
                {
                    diagnostics.max_input_age = diagnostics.max_input_age.max(queued_at.elapsed());
                    match action {
                        0 | 5 => diagnostics.touch_starts += 1,
                        1 | 6 => diagnostics.touch_ends += 1,
                        2 => diagnostics.touch_moves += 1,
                        3 => diagnostics.touch_cancels += 1,
                        _ => {}
                    }
                }
                let ui_repaint_sender = repaint_sender.clone();
                if apply_command(
                    command,
                    CommandContext {
                        runtime: &runtime,
                        data_dir: &data_dir,
                        renderer: &mut renderer,
                        ui: &mut ui,
                        events: &mut events,
                        primary_touch_id: &mut primary_touch_id,
                        active_touches: &mut active_touches,
                        size: &mut size,
                        pixels_per_point,
                        activity: activity.as_ref(),
                        repaint_sender: ui_repaint_sender,
                        status: &status,
                        diagnostics: &mut diagnostics,
                    },
                ) {
                    status.store(MAP_STATUS_STOPPED, Ordering::Release);
                    return;
                }
            }
        }

        let due = dirty || next_repaint.is_some_and(|at| Instant::now() >= at);
        let mut retry_render = false;
        match (renderer.as_mut(), ui.as_mut()) {
            (Some(renderer), Some(ui)) if due && renderer.has_surface() => {
                if !renderer.prepare_for_render() {
                    retry_render = true;
                } else {
                    let ui_started = Instant::now();
                    let mut output = ui.frame(size[0], size[1], std::mem::take(&mut events));
                    let ui_time = ui_started.elapsed();
                    let render_started = Instant::now();
                    let rendered = renderer.render(&ui.context, &output);
                    for id in &output.textures_delta.free {
                        renderer.render_state.renderer.write().free_texture(id);
                    }
                    output.textures_delta.clear();
                    if rendered {
                        status.store(MAP_STATUS_FIRST_FRAME, Ordering::Release);
                    } else {
                        retry_render = true;
                    }
                    let render_time = render_started.elapsed();
                    diagnostics.record_frame(ui_time, render_time);
                    let delay = output
                        .viewport_output
                        .values()
                        .map(|viewport| viewport.repaint_delay)
                        .min()
                        .unwrap_or(Duration::ZERO);
                    next_repaint = if delay == Duration::MAX {
                        None
                    } else {
                        Some(Instant::now() + delay)
                    };
                }
            }
            _ => {}
        }
        dirty = false;
        if retry_render {
            next_repaint = Some(Instant::now() + Duration::from_millis(16));
        }
        diagnostics.log_if_due(active_touches.len(), primary_touch_id.is_some());
    }
}

fn coalesce_commands(commands: Vec<Command>, diagnostics: &mut FrameDiagnostics) -> Vec<Command> {
    let mut output = Vec::with_capacity(commands.len());
    let mut pending = HashMap::new();
    let mut repaint = None;
    for command in commands {
        match &command {
            Command::Touch { action: 2, id, .. } => {
                if pending.insert(*id, command).is_some() {
                    diagnostics.coalesced_moves += 1;
                }
            }
            Command::Repaint(at) => {
                repaint = Some(repaint.map_or(*at, |current: Instant| current.min(*at)));
            }
            _ => {
                // Flush moves before presses, releases, or surface changes alter touch state.
                output.extend(pending.drain().map(|(_, command)| command));
                output.push(command);
            }
        }
    }
    output.extend(pending.into_values());
    if let Some(at) = repaint {
        output.push(Command::Repaint(at));
    }
    output
}

struct CommandContext<'a> {
    runtime: &'a RuntimeHandle,
    data_dir: &'a Path,
    renderer: &'a mut Option<SurfaceRenderer>,
    ui: &'a mut Option<NativeMapUi>,
    events: &'a mut Vec<egui::Event>,
    primary_touch_id: &'a mut Option<i32>,
    active_touches: &'a mut HashMap<i32, egui::Pos2>,
    size: &'a mut [u32; 2],
    pixels_per_point: f32,
    activity: Option<&'a Global<JObject<'static>>>,
    repaint_sender: mpsc::Sender<Command>,
    status: &'a Arc<AtomicU8>,
    diagnostics: &'a mut FrameDiagnostics,
}

fn apply_command(command: Command, context: CommandContext<'_>) -> bool {
    let CommandContext {
        runtime,
        data_dir,
        renderer,
        ui,
        events,
        primary_touch_id,
        active_touches,
        size,
        pixels_per_point,
        activity,
        repaint_sender,
        status,
        diagnostics,
    } = context;
    match command {
        Command::SurfaceCreated(window) => {
            status.store(MAP_STATUS_STARTING, Ordering::Release);
            if let Some(value) = renderer.as_mut() {
                match value.attach_surface(window) {
                    Ok(()) => {
                        *size = [value.config.width, value.config.height];
                        status.store(MAP_STATUS_SURFACE_READY, Ordering::Release);
                    }
                    Err(error) => {
                        status.store(MAP_STATUS_FAILED, Ordering::Release);
                        log::error!("Unable to reattach embedded Felrax map: {error}");
                    }
                }
            } else {
                match SurfaceRenderer::new(window) {
                    Ok(value) => {
                        *size = [value.config.width, value.config.height];
                        let native_ui = NativeMapUi::new(
                            runtime.clone(),
                            &value,
                            data_dir.to_path_buf(),
                            pixels_per_point,
                            repaint_sender,
                        );
                        if let Some(activity) = activity {
                            if let Err(error) =
                                init_ime_for_embedded_activity(native_ui.context.clone(), activity)
                            {
                                log::error!("Unable to initialize embedded Android IME: {error}");
                            }
                        }
                        *ui = Some(native_ui);
                        *renderer = Some(value);
                        status.store(MAP_STATUS_SURFACE_READY, Ordering::Release);
                    }
                    Err(error) => {
                        status.store(MAP_STATUS_FAILED, Ordering::Release);
                        log::error!("Unable to initialize embedded Felrax map: {error}");
                    }
                }
            }
        }
        Command::SurfaceChanged(width, height) => {
            *size = [width.max(1), height.max(1)];
            if let Some(renderer) = renderer.as_mut() {
                renderer.resize(size[0], size[1]);
            }
        }
        Command::SurfaceDestroyed(acknowledgement) => {
            status.store(MAP_STATUS_STARTING, Ordering::Release);
            events.clear();
            let had_active_touches = !active_touches.is_empty();
            let primary_position = primary_touch_id
                .and_then(|id| active_touches.get(&id).copied())
                .unwrap_or(egui::Pos2::ZERO);
            for (id, position) in active_touches.drain() {
                events.push(egui::Event::Touch {
                    device_id: egui::TouchDeviceId(0),
                    id: egui::TouchId(id as u64),
                    phase: egui::TouchPhase::Cancel,
                    pos: position,
                    force: None,
                });
            }
            if had_active_touches {
                diagnostics.touch_resets += 1;
            }
            if primary_touch_id.is_some() {
                release_primary_touch(
                    events,
                    primary_touch_id,
                    primary_position,
                    pixels_per_point,
                    true,
                );
            }
            if let Some(renderer) = renderer.as_mut() {
                renderer.detach_surface();
            }
            let _ = acknowledgement.send(());
        }
        Command::Touch {
            action, id, x, y, ..
        } => {
            let position = egui::Pos2::new(x, y);
            if action == 0 && !active_touches.is_empty() {
                diagnostics.touch_resets += 1;
                let primary_position = primary_touch_id
                    .and_then(|primary_id| active_touches.get(&primary_id).copied())
                    .unwrap_or(position);
                for (stale_id, stale_position) in active_touches.drain() {
                    events.push(egui::Event::Touch {
                        device_id: egui::TouchDeviceId(0),
                        id: egui::TouchId(stale_id as u64),
                        phase: egui::TouchPhase::Cancel,
                        pos: stale_position,
                        force: None,
                    });
                }
                release_primary_touch(
                    events,
                    primary_touch_id,
                    primary_position,
                    pixels_per_point,
                    true,
                );
            }
            let phase = match action {
                0 => Some(egui::TouchPhase::Start),
                1 | 6 => Some(egui::TouchPhase::End),
                2 => Some(egui::TouchPhase::Move),
                3 => Some(egui::TouchPhase::Cancel),
                5 => Some(egui::TouchPhase::Start),
                _ => None,
            };
            if let Some(phase) = phase {
                match action {
                    0 | 5 => {
                        active_touches.insert(id, position);
                    }
                    2 => {
                        if let Some(active_position) = active_touches.get_mut(&id) {
                            *active_position = position;
                        }
                    }
                    1 | 3 | 6 => {
                        active_touches.remove(&id);
                    }
                    _ => {}
                }
                events.push(egui::Event::Touch {
                    device_id: egui::TouchDeviceId(0),
                    id: egui::TouchId(id as u64),
                    phase,
                    pos: position,
                    force: None,
                });

                match action {
                    0 if primary_touch_id.is_none() => {
                        *primary_touch_id = Some(id);
                        events.push(egui::Event::PointerMoved(position));
                        events.push(egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::default(),
                        });
                    }
                    2 if *primary_touch_id == Some(id) => {
                        events.push(egui::Event::PointerMoved(position));
                    }
                    1 | 6 if *primary_touch_id == Some(id) => {
                        let next_primary = if action == 6 {
                            active_touches
                                .iter()
                                .next()
                                .map(|(next_id, next_position)| (*next_id, *next_position))
                        } else {
                            None
                        };
                        release_primary_touch(
                            events,
                            primary_touch_id,
                            position,
                            pixels_per_point,
                            next_primary.is_some(),
                        );
                        if let Some((next_id, next_position)) = next_primary {
                            *primary_touch_id = Some(next_id);
                            events.push(egui::Event::PointerMoved(next_position));
                            events.push(egui::Event::PointerButton {
                                pos: next_position,
                                button: egui::PointerButton::Primary,
                                pressed: true,
                                modifiers: egui::Modifiers::default(),
                            });
                        }
                    }
                    3 if *primary_touch_id == Some(id) => {
                        diagnostics.touch_resets += 1;
                        release_primary_touch(
                            events,
                            primary_touch_id,
                            position,
                            pixels_per_point,
                            true,
                        );
                    }
                    _ => {}
                }
            }
        }
        Command::Repaint(_) => {}
        Command::TrimMemory(aggressive) => {
            if let Some(ui) = ui.as_mut() {
                ui.trim_memory(aggressive);
            }
        }
        Command::Stop => return true,
    }
    false
}

fn release_primary_touch(
    events: &mut Vec<egui::Event>,
    primary_touch_id: &mut Option<i32>,
    position: egui::Pos2,
    pixels_per_point: f32,
    cancelled: bool,
) {
    if primary_touch_id.take().is_some() {
        let position = if cancelled {
            let moved_position = position + egui::vec2(12.0 * pixels_per_point, 0.0);
            events.push(egui::Event::PointerMoved(moved_position));
            moved_position
        } else {
            position
        };
        events.push(egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        });
        events.push(egui::Event::PointerGone);
    }
}

pub fn create(
    data_dir: PathBuf,
    pixels_per_point: f32,
    activity: Option<Global<JObject<'static>>>,
) -> usize {
    let runtime = match android_state()
        .lock()
        .ok()
        .and_then(|state| state.runtime.clone())
    {
        Some(runtime) => runtime,
        None => return 0,
    };
    let (sender, receiver) = mpsc::channel();
    let status = Arc::new(AtomicU8::new(MAP_STATUS_STARTING));
    let thread_status = status.clone();
    let repaint_sender = sender.clone();
    let thread = thread::Builder::new()
        .name("felrax-android-map".to_owned())
        .spawn(move || {
            let run_status = thread_status.clone();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let runtime_context = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .expect("failed to create Felrax Android map runtime");
                runtime_context.block_on(async move {
                    run_view(
                        receiver,
                        repaint_sender,
                        runtime,
                        data_dir,
                        pixels_per_point,
                        activity,
                        run_status,
                    )
                });
            }));
            if let Err(payload) = result {
                thread_status.store(MAP_STATUS_FAILED, Ordering::Release);
                let message = payload
                    .downcast_ref::<&str>()
                    .copied()
                    .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                    .unwrap_or("unknown panic payload");
                log::error!("Embedded Felrax map render thread panicked: {message}");
            }
        })
        .map_err(|error| {
            log::error!("Unable to spawn the embedded Felrax map thread: {error}");
            error
        });
    let Ok(thread) = thread else { return 0 };
    Box::into_raw(Box::new(NativeMapViewHandle {
        sender,
        status,
        thread: Some(thread),
    })) as usize
}

unsafe fn handle<'a>(value: usize) -> Option<&'a NativeMapViewHandle> {
    (value as *const NativeMapViewHandle).as_ref()
}

pub fn surface_created(value: usize, window: usize) {
    if let Some(handle) = unsafe { handle(value) } {
        let _ = handle.sender.send(Command::SurfaceCreated(window));
    }
}

pub fn surface_changed(value: usize, width: u32, height: u32) {
    if let Some(handle) = unsafe { handle(value) } {
        let _ = handle.sender.send(Command::SurfaceChanged(width, height));
    }
}

pub fn surface_destroyed(value: usize) {
    if let Some(handle) = unsafe { handle(value) } {
        let (acknowledgement_sender, acknowledgement_receiver) = mpsc::channel();
        if handle
            .sender
            .send(Command::SurfaceDestroyed(acknowledgement_sender))
            .is_ok()
            && acknowledgement_receiver
                .recv_timeout(Duration::from_millis(750))
                .is_err()
        {
            // Bound the Java/UI callback wait. This timeout reports that
            // teardown was not acknowledged; it does not prove GPU completion.
            log::warn!("Timed out waiting for embedded Felrax map surface teardown");
        }
    }
}

pub fn touch(value: usize, action: i32, id: i32, x: f32, y: f32) {
    if let Some(handle) = unsafe { handle(value) } {
        let _ = handle.sender.send(Command::Touch {
            action,
            id,
            x,
            y,
            queued_at: Instant::now(),
        });
    }
}

pub fn trim_memory(value: usize, aggressive: bool) {
    if let Some(handle) = unsafe { handle(value) } {
        let _ = handle.sender.send(Command::TrimMemory(aggressive));
    }
}

pub fn surface_ready(value: usize) -> bool {
    unsafe { handle(value) }.is_some_and(|handle| {
        matches!(
            handle.status.load(Ordering::Acquire),
            MAP_STATUS_FIRST_FRAME
        )
    })
}

pub fn surface_failed(value: usize) -> bool {
    unsafe { handle(value) }
        .is_some_and(|handle| handle.status.load(Ordering::Acquire) == MAP_STATUS_FAILED)
}

pub unsafe fn destroy(value: usize) {
    if value != 0 {
        drop(unsafe { Box::from_raw(value as *mut NativeMapViewHandle) });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeCreate(
    mut env: EnvUnowned<'_>,
    _view: JObject,
    data_dir: JString,
    pixels_per_point: jni::sys::jfloat,
    activity: JObject,
) -> jni::sys::jlong {
    env.with_env(|env| -> jni::errors::Result<jni::sys::jlong> {
        let data_dir = match data_dir.try_to_string(env) {
            Ok(value) => PathBuf::from(value),
            Err(error) => {
                log::error!("Unable to read Felrax map data directory: {error:?}");
                return Ok(0);
            }
        };
        let activity = match env.new_global_ref(activity) {
            Ok(activity) => Some(activity),
            Err(error) => {
                log::error!("Unable to retain Android Activity for IME: {error:?}");
                None
            }
        };
        Ok(create(data_dir, pixels_per_point.max(1.0), activity) as jni::sys::jlong)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeSurfaceCreated(
    env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
    surface: JObject,
) {
    let raw_env = env.as_raw();
    let window =
        unsafe { ndk_sys::ANativeWindow_fromSurface(raw_env as *mut _, surface.as_raw() as _) };
    if !window.is_null() {
        surface_created(handle_value as usize, window as usize);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeSurfaceChanged(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
    width: jint,
    height: jint,
) {
    surface_changed(
        handle_value as usize,
        width.max(1) as u32,
        height.max(1) as u32,
    );
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeSurfaceDestroyed(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
) {
    surface_destroyed(handle_value as usize);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeSurfaceReady(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
) -> jni::sys::jboolean {
    surface_ready(handle_value as usize)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeSurfaceFailed(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
) -> jni::sys::jboolean {
    surface_failed(handle_value as usize)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeTouch(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
    action: jint,
    id: jint,
    x: jni::sys::jfloat,
    y: jni::sys::jfloat,
) {
    touch(handle_value as usize, action, id, x, y);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeMemoryTrim(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
    aggressive: jni::sys::jboolean,
) {
    trim_memory(handle_value as usize, aggressive);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeDestroy(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
) {
    unsafe { destroy(handle_value as usize) };
}
