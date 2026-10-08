use super::{android_state, create_handlers};
use eframe::egui;
use egui_wgpu::{wgpu, RenderState, RendererOptions, ScreenDescriptor};
use felrax_core::runtime::RuntimeHandle;
use felrax_egui::{FelraxUi, UiRuntime, UiStateHandle};
use galileo_egui::{EguiMapOptions, EguiMapState};
use jni::{
    objects::{GlobalRef, JObject, JString},
    sys::jint,
    JNIEnv,
};
use raw_window_handle::{AndroidDisplayHandle, AndroidNdkWindowHandle};
use std::{
    ffi::c_void,
    path::PathBuf,
    ptr::NonNull,
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant},
};

enum Command {
    SurfaceCreated(usize),
    SurfaceChanged(u32, u32),
    SurfaceDestroyed,
    Touch {
        action: i32,
        id: i32,
        x: f32,
        y: f32,
    },
    Stop,
}

pub struct NativeMapViewHandle {
    sender: mpsc::Sender<Command>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for NativeMapViewHandle {
    fn drop(&mut self) {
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
    _window: Option<NativeWindow>,
    presented_frames: u64,
    last_surface_status: Option<String>,
}

struct NativeWindow(usize);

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
            timeout: None,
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
        let mut instance_descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_descriptor.backends = wgpu::Backends::GL;
        let instance = wgpu::Instance::new(instance_descriptor);
        let surface = Self::create_surface(&instance, window)?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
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
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.synchronize();
        self.config.width = width.max(1);
        self.config.height = height.max(1);
        if let Some(surface) = &self.surface {
            surface.configure(&self.device, &self.config);
        }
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
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&self.device, &self.config);
        self.surface = Some(surface);
        self._window = Some(native_window);
        self.presented_frames = 0;
        self.last_surface_status = None;
        Ok(())
    }

    fn detach_surface(&mut self) {
        self.synchronize();
        self.surface = None;
        self._window = None;
    }

    fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    fn render(&mut self, context: &egui::Context, output: &egui::FullOutput) {
        self.synchronize();
        let Some(surface) = &self.surface else { return };
        let paint_jobs = context.tessellate(output.shapes.clone(), output.pixels_per_point);
        for (id, delta) in &output.textures_delta.set {
            self.render_state.renderer.write().update_texture(
                &self.device,
                &self.queue,
                *id,
                delta,
            );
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
                        return;
                    }
                }
            }
            status => {
                self.log_surface_status(&status);
                return;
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
        texture.present();
        self.synchronize();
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
        for id in &output.textures_delta.free {
            self.render_state.renderer.write().free_texture(id);
        }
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
    started: Instant,
    pixels_per_point: f32,
}

impl NativeMapUi {
    fn new(
        runtime: RuntimeHandle,
        renderer: &SurfaceRenderer,
        data_dir: PathBuf,
        pixels_per_point: f32,
    ) -> Self {
        let context = egui::Context::default();
        context.set_pixels_per_point(pixels_per_point);
        context.add_plugin(egui::text_selection::LabelSelectionState::default());
        let map_state = EguiMapState::new_shared(
            runtime.map(),
            context.clone(),
            renderer.render_state.clone(),
            create_handlers(&runtime),
            EguiMapOptions::default(),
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
            started: Instant::now(),
            pixels_per_point,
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
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(self.started.elapsed().as_secs_f64()),
            predicted_dt: 1.0 / 60.0,
            events,
            ..Default::default()
        };
        self.context.run_ui(input, |root| self.ui.show_ui(root))
    }
}

fn run_view(
    receiver: mpsc::Receiver<Command>,
    runtime: RuntimeHandle,
    data_dir: PathBuf,
    pixels_per_point: f32,
    activity: Option<GlobalRef>,
) {
    let mut renderer = None;
    let mut ui = None;
    let mut events = Vec::new();
    let mut primary_touch_id = None;
    let mut size = [1, 1];
    let mut next_repaint: Option<Instant> = Some(Instant::now());
    loop {
        let mut received_input = false;
        while let Ok(command) = receiver.try_recv() {
            received_input = true;
            if apply_command(
                command,
                &runtime,
                &data_dir,
                &mut renderer,
                &mut ui,
                &mut events,
                &mut primary_touch_id,
                &mut size,
                pixels_per_point,
                activity.as_ref(),
            ) {
                return;
            }
        }

        let due = received_input || next_repaint.map_or(true, |at| Instant::now() >= at);
        let rendered = match (renderer.as_mut(), ui.as_mut()) {
            (Some(renderer), Some(ui)) if due && renderer.has_surface() => {
                renderer.synchronize();
                let output = ui.frame(size[0], size[1], std::mem::take(&mut events));
                renderer.render(&ui.context, &output);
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
                true
            }
            _ => false,
        };
        if !rendered {
            let wait = next_repaint
                .map(|at| at.saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::from_millis(100))
                .clamp(Duration::from_millis(1), Duration::from_millis(100));
            match receiver.recv_timeout(wait) {
                Ok(command) => {
                    if apply_command(
                        command,
                        &runtime,
                        &data_dir,
                        &mut renderer,
                        &mut ui,
                        &mut events,
                        &mut primary_touch_id,
                        &mut size,
                        pixels_per_point,
                        activity.as_ref(),
                    ) {
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

fn apply_command(
    command: Command,
    runtime: &RuntimeHandle,
    data_dir: &PathBuf,
    renderer: &mut Option<SurfaceRenderer>,
    ui: &mut Option<NativeMapUi>,
    events: &mut Vec<egui::Event>,
    primary_touch_id: &mut Option<i32>,
    size: &mut [u32; 2],
    pixels_per_point: f32,
    activity: Option<&GlobalRef>,
) -> bool {
    match command {
        Command::SurfaceCreated(window) => {
            if let Some(value) = renderer.as_mut() {
                match value.attach_surface(window) {
                    Ok(()) => {
                        *size = [value.config.width, value.config.height];
                    }
                    Err(error) => log::error!("Unable to reattach embedded Felrax map: {error}"),
                }
            } else {
                match SurfaceRenderer::new(window) {
                    Ok(value) => {
                        *size = [value.config.width, value.config.height];
                        let native_ui = NativeMapUi::new(
                            runtime.clone(),
                            &value,
                            data_dir.clone(),
                            pixels_per_point,
                        );
                        if let Some(activity) = activity {
                            if let Err(error) = crate::init_ime_for_embedded_activity(
                                native_ui.context.clone(),
                                activity,
                            ) {
                                log::error!("Unable to initialize embedded Android IME: {error}");
                            }
                        }
                        *ui = Some(native_ui);
                        *renderer = Some(value);
                    }
                    Err(error) => log::error!("Unable to initialize embedded Felrax map: {error}"),
                }
            }
        }
        Command::SurfaceChanged(width, height) => {
            *size = [width.max(1), height.max(1)];
            if let Some(renderer) = renderer.as_mut() {
                renderer.resize(size[0], size[1]);
            }
        }
        Command::SurfaceDestroyed => {
            if let Some(renderer) = renderer.as_mut() {
                renderer.detach_surface();
            }
        }
        Command::Touch { action, id, x, y } => {
            let position = egui::Pos2::new(x, y);
            let phase = match action {
                0 => Some(egui::TouchPhase::Start),
                1 | 6 => Some(egui::TouchPhase::End),
                2 => Some(egui::TouchPhase::Move),
                3 => Some(egui::TouchPhase::Cancel),
                5 => Some(egui::TouchPhase::Start),
                _ => None,
            };
            if let Some(phase) = phase {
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
                        events.push(egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::default(),
                        });
                        events.push(egui::Event::PointerGone);
                        *primary_touch_id = None;
                    }
                    3 if *primary_touch_id == Some(id) => {
                        events.push(egui::Event::PointerGone);
                        *primary_touch_id = None;
                    }
                    _ => {}
                }
            }
        }
        Command::Stop => return true,
    }
    false
}

pub fn create(data_dir: PathBuf, pixels_per_point: f32, activity: Option<GlobalRef>) -> usize {
    let runtime = match android_state()
        .lock()
        .ok()
        .and_then(|state| state.runtime.clone())
    {
        Some(runtime) => runtime,
        None => {
            log::warn!("Embedded Felrax map is waiting for the runtime");
            return 0;
        }
    };
    let (sender, receiver) = mpsc::channel();
    let thread = thread::Builder::new()
        .name("felrax-android-map".to_owned())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let runtime_context = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .expect("failed to create Felrax Android map runtime");
                runtime_context.block_on(async move {
                    run_view(receiver, runtime, data_dir, pixels_per_point, activity)
                });
            }));
            if let Err(payload) = result {
                let message = payload
                    .downcast_ref::<&str>()
                    .copied()
                    .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                    .unwrap_or("unknown panic payload");
                log::error!("Embedded Felrax map render thread panicked: {message}");
            }
        })
        .ok();
    let Some(thread) = thread else { return 0 };
    Box::into_raw(Box::new(NativeMapViewHandle {
        sender,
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
        let _ = handle.sender.send(Command::SurfaceDestroyed);
    }
}

pub fn touch(value: usize, action: i32, id: i32, x: f32, y: f32) {
    if let Some(handle) = unsafe { handle(value) } {
        let _ = handle.sender.send(Command::Touch { action, id, x, y });
    }
}

pub unsafe fn destroy(value: usize) {
    if value != 0 {
        drop(unsafe { Box::from_raw(value as *mut NativeMapViewHandle) });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_FelraxMapView_nativeCreate(
    mut env: JNIEnv,
    _view: JObject,
    data_dir: JString,
    pixels_per_point: jni::sys::jfloat,
    activity: JObject,
) -> jni::sys::jlong {
    let data_dir = match env.get_string(&data_dir) {
        Ok(value) => PathBuf::from(value.to_string_lossy().as_ref()),
        Err(error) => {
            log::error!("Unable to read Felrax map data directory: {error:?}");
            return 0;
        }
    };
    let activity = match env.new_global_ref(activity) {
        Ok(activity) => Some(activity),
        Err(error) => {
            log::error!("Unable to retain Android Activity for IME: {error:?}");
            None
        }
    };
    create(data_dir, pixels_per_point.max(1.0), activity) as jni::sys::jlong
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_FelraxMapView_nativeSurfaceCreated(
    env: JNIEnv,
    _view: JObject,
    handle_value: jni::sys::jlong,
    surface: JObject,
) {
    let window = unsafe {
        ndk_sys::ANativeWindow_fromSurface(
            env.get_native_interface(),
            surface.as_raw() as jni::sys::jobject,
        )
    };
    if !window.is_null() {
        surface_created(handle_value as usize, window as usize);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_FelraxMapView_nativeSurfaceChanged(
    _env: JNIEnv,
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
pub extern "system" fn Java_ee_felrax_android_FelraxMapView_nativeSurfaceDestroyed(
    _env: JNIEnv,
    _view: JObject,
    handle_value: jni::sys::jlong,
) {
    surface_destroyed(handle_value as usize);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_FelraxMapView_nativeTouch(
    _env: JNIEnv,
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
pub extern "system" fn Java_ee_felrax_android_FelraxMapView_nativeDestroy(
    _env: JNIEnv,
    _view: JObject,
    handle_value: jni::sys::jlong,
) {
    unsafe { destroy(handle_value as usize) };
}
