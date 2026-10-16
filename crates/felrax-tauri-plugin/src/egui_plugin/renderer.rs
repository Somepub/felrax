use anyhow::Error;
use egui::mutex::RwLock;
use egui_wgpu::wgpu;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub struct Renderer {
    gpu: Gpu,
    egui_renderer: Arc<RwLock<egui_wgpu::Renderer>>,
    last_slow_frame_log_at: Instant,
    last_surface_recovery_log_at: Option<Instant>,
}
impl Renderer {
    pub async fn new(
        window: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<Self, Error> {
        let started_at = Instant::now();
        let gpu_started_at = Instant::now();
        let gpu = Gpu::new_async(window, width, height).await?;
        let gpu_duration = gpu_started_at.elapsed();

        let renderer_started_at = Instant::now();
        let egui_renderer = egui_wgpu::Renderer::new(
            &gpu.device,
            gpu.surface_config.format,
            egui_wgpu::RendererOptions::default(),
        );
        log::info!(
            "Felrax egui renderer initialized gpu_ms={} renderer_ms={} total_ms={}",
            gpu_duration.as_millis(),
            renderer_started_at.elapsed().as_millis(),
            started_at.elapsed().as_millis()
        );

        Ok(Self {
            gpu,
            egui_renderer: Arc::new(RwLock::new(egui_renderer)),
            last_slow_frame_log_at: Instant::now(),
            last_surface_recovery_log_at: None,
        })
    }

    #[cfg(target_os = "linux")]
    pub async fn new_for_gtk_area(
        area: gtk::DrawingArea,
        width: u32,
        height: u32,
    ) -> Result<Self, Error> {
        let started_at = Instant::now();
        let gpu_started_at = Instant::now();
        let gpu = Gpu::new_for_gtk_area(area, width, height).await?;
        let gpu_duration = gpu_started_at.elapsed();
        let renderer_started_at = Instant::now();
        let egui_renderer = egui_wgpu::Renderer::new(
            &gpu.device,
            gpu.surface_config.format,
            egui_wgpu::RendererOptions::default(),
        );
        log::info!(
            "Felrax egui renderer initialized gpu_ms={} renderer_ms={} total_ms={}",
            gpu_duration.as_millis(),
            renderer_started_at.elapsed().as_millis(),
            started_at.elapsed().as_millis()
        );
        Ok(Self {
            gpu,
            egui_renderer: Arc::new(RwLock::new(egui_renderer)),
            last_slow_frame_log_at: Instant::now(),
            last_surface_recovery_log_at: None,
        })
    }

    pub fn render_state(&self) -> egui_wgpu::RenderState {
        egui_wgpu::RenderState {
            adapter: self.gpu.adapter.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            available_adapters: vec![self.gpu.adapter.clone()],
            device: self.gpu.device.clone(),
            queue: self.gpu.queue.clone(),
            target_format: self.gpu.surface_format,
            renderer: self.egui_renderer.clone(),
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.gpu.resize(width, height);
    }

    pub fn render_frame(
        &mut self,
        screen_descriptor: egui_wgpu::ScreenDescriptor,
        paint_jobs: Vec<egui::epaint::ClippedPrimitive>,
        textures_delta: egui::TexturesDelta,
    ) -> bool {
        let frame_started_at = Instant::now();
        let textures_started_at = Instant::now();
        for (id, image_delta) in &textures_delta.set {
            self.egui_renderer.write().update_texture(
                &self.gpu.device,
                &self.gpu.queue,
                *id,
                image_delta,
            );
        }

        for id in &textures_delta.free {
            self.egui_renderer.write().free_texture(id);
        }
        let textures_elapsed = textures_started_at.elapsed();

        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Render Encoder"),
            });

        let buffers_started_at = Instant::now();
        self.egui_renderer.write().update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            &paint_jobs,
            &screen_descriptor,
        );
        let buffers_elapsed = buffers_started_at.elapsed();

        let acquire_started_at = Instant::now();
        let surface_texture = loop {
            match self.gpu.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(texture)
                | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => break texture,
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    log::trace!("Felrax egui surface requires reconfiguration while rendering");
                    self.gpu
                        .surface
                        .configure(&self.gpu.device, &self.gpu.surface_config);
                    match self.gpu.surface.get_current_texture() {
                        wgpu::CurrentSurfaceTexture::Success(texture)
                        | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => break texture,
                        wgpu::CurrentSurfaceTexture::Outdated
                        | wgpu::CurrentSurfaceTexture::Lost => {
                            if self
                                .last_surface_recovery_log_at
                                .map_or(true, |last| last.elapsed() >= Duration::from_secs(5))
                            {
                                log::warn!(
                                    "Felrax egui surface remains unavailable after reconfiguration; retrying"
                                );
                                self.last_surface_recovery_log_at = Some(Instant::now());
                            }
                            return false;
                        }
                        wgpu::CurrentSurfaceTexture::Timeout
                        | wgpu::CurrentSurfaceTexture::Occluded
                        | wgpu::CurrentSurfaceTexture::Validation => {
                            log::trace!("Felrax egui surface unavailable after reconfiguration");
                            return false;
                        }
                    }
                }
                wgpu::CurrentSurfaceTexture::Timeout => {
                    log::trace!("Felrax egui surface timeout while rendering");
                    return false;
                }
                wgpu::CurrentSurfaceTexture::Occluded => {
                    log::trace!("Felrax egui surface occluded while rendering");
                    return false;
                }
                wgpu::CurrentSurfaceTexture::Validation => {
                    log::trace!("Felrax egui surface validation failure while rendering");
                    return false;
                }
            }
        };
        let acquire_elapsed = acquire_started_at.elapsed();

        let encode_started_at = Instant::now();
        let surface_texture_view =
            surface_texture
                .texture
                .create_view(&wgpu::TextureViewDescriptor {
                    label: wgpu::Label::default(),
                    aspect: wgpu::TextureAspect::default(),
                    format: Some(self.gpu.surface_format),
                    usage: None,
                    dimension: None,
                    base_mip_level: 0,
                    mip_level_count: None,
                    base_array_layer: 0,
                    array_layer_count: None,
                });

        encoder.insert_debug_marker("Render scene");

        {
            let render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &surface_texture_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            self.egui_renderer.write().render(
                &mut render_pass.forget_lifetime(),
                &paint_jobs,
                &screen_descriptor,
            );
        }

        let encode_elapsed = encode_started_at.elapsed();
        let submit_started_at = Instant::now();
        self.gpu.queue.submit(std::iter::once(encoder.finish()));
        let submit_elapsed = submit_started_at.elapsed();
        let present_started_at = Instant::now();
        surface_texture.present();
        let present_elapsed = present_started_at.elapsed();
        let frame_elapsed = frame_started_at.elapsed();
        if frame_elapsed >= std::time::Duration::from_millis(100)
            && self.last_slow_frame_log_at.elapsed() >= std::time::Duration::from_secs(5)
        {
            log::warn!(
                "Felrax WGPU frame stall total_ms={} textures_ms={} buffers_ms={} acquire_ms={} encode_ms={} submit_ms={} present_ms={}",
                frame_elapsed.as_millis(),
                textures_elapsed.as_millis(),
                buffers_elapsed.as_millis(),
                acquire_elapsed.as_millis(),
                encode_elapsed.as_millis(),
                submit_elapsed.as_millis(),
                present_elapsed.as_millis()
            );
            self.last_slow_frame_log_at = Instant::now();
        }
        true
    }
}

pub struct Gpu {
    pub surface: wgpu::Surface<'static>,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface_config: wgpu::SurfaceConfiguration,
    pub surface_format: wgpu::TextureFormat,
}

impl Gpu {
    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if self.surface_config.width == width && self.surface_config.height == height {
            return;
        }
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.surface.configure(&self.device, &self.surface_config);
    }

    pub async fn new_async(
        window: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<Self, Error> {
        let started_at = Instant::now();
        let surface_started_at = Instant::now();
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window)?;
        let surface_duration = surface_started_at.elapsed();
        let parts =
            Self::configure_surface(&instance, &surface, width, height, surface_duration).await?;
        Ok(Self::from_parts(surface, parts, started_at))
    }

    #[cfg(target_os = "linux")]
    pub async fn new_for_gtk_area(
        area: gtk::DrawingArea,
        width: u32,
        height: u32,
    ) -> Result<Self, Error> {
        let started_at = Instant::now();
        let surface_started_at = Instant::now();
        let instance = wgpu::Instance::default();
        let (raw_display_handle, raw_window_handle) = crate::gtk_view::raw_handles(&area)?;
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_display_handle),
                raw_window_handle,
            })?
        };
        let surface_duration = surface_started_at.elapsed();
        let parts =
            Self::configure_surface(&instance, &surface, width, height, surface_duration).await?;
        Ok(Self::from_parts(surface, parts, started_at))
    }

    async fn configure_surface(
        instance: &wgpu::Instance,
        surface: &wgpu::Surface<'static>,
        width: u32,
        height: u32,
        surface_duration: std::time::Duration,
    ) -> Result<GpuParts, Error> {
        let adapter_started_at = Instant::now();
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: if cfg!(any(target_os = "android", target_arch = "wasm32")) {
                    wgpu::PowerPreference::LowPower
                } else {
                    wgpu::PowerPreference::HighPerformance
                },
                compatible_surface: Some(surface),
                force_fallback_adapter: false,
            })
            .await?;
        let adapter_duration = adapter_started_at.elapsed();

        let device_started_at = Instant::now();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("WGPU Device"),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::default(),
                memory_hints: wgpu::MemoryHints::default(),
                required_features: wgpu::Features::default(),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            })
            .await?;
        let device_duration = device_started_at.elapsed();
        let surface_capabilities = surface.get_capabilities(&adapter);
        let surface_format = surface_capabilities
            .formats
            .iter()
            .copied()
            .find(|format| {
                !format.is_srgb()
                    && matches!(
                        format,
                        wgpu::TextureFormat::Rgba8Unorm
                            | wgpu::TextureFormat::Rgba8UnormSrgb
                            | wgpu::TextureFormat::Bgra8Unorm
                            | wgpu::TextureFormat::Bgra8UnormSrgb
                    )
            })
            .unwrap_or(surface_capabilities.formats[0]);
        let alpha_mode = surface_capabilities
            .alpha_modes
            .iter()
            .copied()
            .find(|mode| *mode != wgpu::CompositeAlphaMode::Opaque)
            .unwrap_or(surface_capabilities.alpha_modes[0]);
        let present_mode = surface_capabilities
            .present_modes
            .iter()
            .copied()
            .find(|mode| *mode == wgpu::PresentMode::Mailbox)
            .or_else(|| {
                surface_capabilities
                    .present_modes
                    .iter()
                    .copied()
                    .find(|mode| *mode == wgpu::PresentMode::Fifo)
            })
            .unwrap_or(surface_capabilities.present_modes[0]);
        let adapter_info = adapter.get_info();
        log::info!(
            "Felrax WGPU adapter name={} backend={:?} device_type={:?} present_mode={:?} available_present_modes={:?}",
            adapter_info.name,
            adapter_info.backend,
            adapter_info.device_type,
            present_mode,
            surface_capabilities.present_modes
        );
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width: width.max(1),
            height: height.max(1),
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &surface_config);
        Ok(GpuParts {
            adapter,
            device,
            queue,
            surface_config,
            surface_format,
            surface_duration,
            adapter_duration,
            device_duration,
        })
    }

    fn from_parts(surface: wgpu::Surface<'static>, parts: GpuParts, started_at: Instant) -> Self {
        log::info!(
            "Felrax WGPU initialized surface_ms={} adapter_ms={} device_ms={} total_ms={}",
            parts.surface_duration.as_millis(),
            parts.adapter_duration.as_millis(),
            parts.device_duration.as_millis(),
            started_at.elapsed().as_millis()
        );
        Self {
            surface,
            adapter: parts.adapter,
            device: parts.device,
            queue: parts.queue,
            surface_config: parts.surface_config,
            surface_format: parts.surface_format,
        }
    }
}

struct GpuParts {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_config: wgpu::SurfaceConfiguration,
    surface_format: wgpu::TextureFormat,
    surface_duration: std::time::Duration,
    adapter_duration: std::time::Duration,
    device_duration: std::time::Duration,
}
