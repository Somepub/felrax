use super::SURFACE_SETTLE_DELAY;
use eframe::egui;
use egui_wgpu::{wgpu, RenderState, RendererOptions, ScreenDescriptor};
use raw_window_handle::{AndroidDisplayHandle, AndroidNdkWindowHandle};
use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) struct SurfaceRenderer {
    pub(super) _instance: wgpu::Instance,
    pub(super) surface: Option<wgpu::Surface<'static>>,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) config: wgpu::SurfaceConfiguration,
    pub(super) format: wgpu::TextureFormat,
    pub(super) render_state: RenderState,
    // Keep the acquired Android window reference alive for the raw-handle surface.
    _window: Option<NativeWindow>,
    pub(super) presented_frames: u64,
    pub(super) last_surface_status: Option<String>,
    pub(super) pending_resize: Option<[u32; 2]>,
    pub(super) resize_ready_at: Option<Instant>,
    pub(super) surface_size_confirmed: bool,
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

    pub(super) fn new(window: usize) -> Result<Self, String> {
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

    pub(super) fn resize(&mut self, width: u32, height: u32) {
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

    pub(super) fn prepare_for_render(&mut self) -> bool {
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

    pub(super) fn attach_surface(&mut self, window: usize) -> Result<(), String> {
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

    pub(super) fn detach_surface(&mut self) {
        self.synchronize();
        self.surface = None;
        self._window = None;
        self.pending_resize = None;
        self.resize_ready_at = None;
        self.surface_size_confirmed = false;
    }

    pub(super) fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    pub(super) fn render(&mut self, context: &egui::Context, output: &egui::FullOutput) -> bool {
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
