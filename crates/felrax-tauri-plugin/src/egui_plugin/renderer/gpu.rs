use anyhow::Error;
use egui_wgpu::wgpu;
use std::time::Instant;

#[cfg(target_os = "linux")]
use crate::gtk_view;

pub(super) struct Gpu {
    pub(super) instance: wgpu::Instance,
    pub(super) surface: wgpu::Surface<'static>,
    pub(super) adapter: wgpu::Adapter,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) surface_config: wgpu::SurfaceConfiguration,
    pub(super) surface_format: wgpu::TextureFormat,
}

impl Gpu {
    pub(super) fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if self.surface_config.width == width && self.surface_config.height == height {
            return;
        }
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.surface.configure(&self.device, &self.surface_config);
    }

    pub(super) async fn new_async(
        window: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
        power_preference: wgpu::PowerPreference,
        max_frame_latency: u32,
    ) -> Result<Self, Error> {
        let started_at = Instant::now();
        let surface_started_at = Instant::now();
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window)?;
        let surface_duration = surface_started_at.elapsed();
        let parts = Self::configure_surface(
            &instance,
            &surface,
            width,
            height,
            surface_duration,
            power_preference,
            max_frame_latency,
        )
        .await?;
        Ok(Self::from_parts(instance, surface, parts, started_at))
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
        let (raw_display_handle, raw_window_handle) = gtk_view::raw_handles(&area)?;
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_display_handle),
                raw_window_handle,
            })?
        };
        let surface_duration = surface_started_at.elapsed();
        let parts = Self::configure_surface(
            &instance,
            &surface,
            width,
            height,
            surface_duration,
            wgpu::PowerPreference::LowPower,
            1,
        )
        .await?;
        Ok(Self::from_parts(instance, surface, parts, started_at))
    }

    async fn configure_surface(
        instance: &wgpu::Instance,
        surface: &wgpu::Surface<'static>,
        width: u32,
        height: u32,
        surface_duration: std::time::Duration,
        power_preference: wgpu::PowerPreference,
        max_frame_latency: u32,
    ) -> Result<GpuParts, Error> {
        let adapter_started_at = Instant::now();
        let adapter_options = |power_preference| wgpu::RequestAdapterOptions {
            power_preference,
            compatible_surface: Some(surface),
            force_fallback_adapter: false,
            apply_limit_buckets: true,
        };
        let adapter = match instance
            .request_adapter(&adapter_options(power_preference))
            .await
        {
            Ok(adapter) => adapter,
            Err(first_error) if power_preference != wgpu::PowerPreference::HighPerformance => {
                log::warn!(
                    "Felrax WGPU adapter unavailable for preference={power_preference:?}; retrying with high performance: {first_error}"
                );
                instance
                    .request_adapter(&adapter_options(wgpu::PowerPreference::HighPerformance))
                    .await
                    .map_err(|fallback_error| {
                        Error::msg(format!(
                            "No WGPU adapter for {power_preference:?} ({first_error}); high-performance fallback also failed ({fallback_error})"
                        ))
                    })?
            }
            Err(error) => return Err(error.into()),
        };
        let adapter_duration = adapter_started_at.elapsed();

        let device_started_at = Instant::now();
        let timestamp_features =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let required_features = if adapter.features().contains(timestamp_features) {
            timestamp_features
        } else {
            wgpu::Features::default()
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("WGPU Device"),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::default(),
                memory_hints: wgpu::MemoryHints::default(),
                required_features,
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
            "Felrax WGPU adapter name={} backend={:?} device_type={:?} power_preference={power_preference:?} max_frame_latency={} present_mode={:?} available_present_modes={:?}",
            adapter_info.name,
            adapter_info.backend,
            adapter_info.device_type,
            max_frame_latency,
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
            color_space: wgpu::SurfaceColorSpace::Auto,
            desired_maximum_frame_latency: max_frame_latency.max(1),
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

    fn from_parts(
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        parts: GpuParts,
        started_at: Instant,
    ) -> Self {
        log::info!(
            "Felrax WGPU initialized surface_ms={} adapter_ms={} device_ms={} total_ms={}",
            parts.surface_duration.as_millis(),
            parts.adapter_duration.as_millis(),
            parts.device_duration.as_millis(),
            started_at.elapsed().as_millis()
        );
        Self {
            instance,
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
