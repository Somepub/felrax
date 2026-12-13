//! Map rendering for Tauri window integration.

mod gpu;

use anyhow::Error;
use egui::mutex::RwLock;
use egui_wgpu::wgpu;
use gpu::Gpu;
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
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
        let gpu = Gpu::new_async(
            window,
            width,
            height,
            wgpu::PowerPreference::HighPerformance,
            1,
        )
        .await?;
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
            instance: self.gpu.instance.clone(),
            adapter: self.gpu.adapter.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            available_adapters: vec![self.gpu.adapter.clone()],
            device: self.gpu.device.clone(),
            queue: self.gpu.queue.clone(),
            target_format: self.gpu.surface_format,
            renderer: self.egui_renderer.clone(),
        }
    }

    pub fn start_render_worker(
        self,
        label: String,
        active: Arc<AtomicBool>,
        request_retry: Arc<dyn Fn(Duration) + Send + Sync>,
    ) -> Result<RenderWorker, Error> {
        let mailbox = Arc::new(RenderMailbox::default());
        let worker_mailbox = mailbox.clone();
        let gpu_access = Arc::new(Mutex::new(()));
        let worker_gpu_access = gpu_access.clone();
        let thread = thread::Builder::new()
            .name(format!("felrax-render-{label}"))
            .spawn(move || {
                let mut renderer = self;
                let mut failed_present_count = 0_u32;
                let mut deferred_textures = TextureUpdates::default();
                let mut first_present_logged = false;
                log::info!("Felrax render worker started label={label}");
                while let Some(mut job) = worker_mailbox.receive() {
                    let queue_wait = job.submitted_at.elapsed();
                    if !deferred_textures.is_empty() {
                        deferred_textures.append(&mut job.textures_delta);
                        job.textures_delta = std::mem::take(&mut deferred_textures);
                    }
                    let mut textures_delta = job.textures_delta;
                    let presented = {
                        let Ok(_gpu_guard) = worker_gpu_access.lock() else {
                            log::error!("Felrax GPU access lock is poisoned label={label}");
                            break;
                        };
                        renderer.render_frame(
                            job.screen_descriptor,
                            job.paint_jobs,
                            &textures_delta,
                            queue_wait,
                        )
                    };
                    if presented {
                        for delta in textures_delta.iter_mut() { delta.clear(); }
                        if !first_present_logged {
                            log::info!(
                                "Felrax render worker presented first frame label={} queue_wait_ms={}",
                                label,
                                queue_wait.as_millis()
                            );
                            first_present_logged = true;
                        }
                        failed_present_count = 0;
                    } else {
                        deferred_textures = textures_delta;
                        if active.load(Ordering::Acquire) {
                            if failed_present_count == 0 {
                                log::warn!(
                                    "Felrax render worker could not present frame label={} queue_wait_ms={}",
                                    label,
                                    queue_wait.as_millis()
                                );
                            }
                            failed_present_count = failed_present_count.saturating_add(1);
                            let retry_ms = 20_u64.saturating_mul(
                                1_u64 << failed_present_count.saturating_sub(1).min(5),
                            );
                            request_retry(Duration::from_millis(retry_ms.min(800)));
                        }
                    }
                }
                log::debug!("Felrax render worker stopped label={label}");
            })
            .map_err(|error| {
                Error::msg(format!("Failed to start Felrax render worker: {error}"))
            })?;

        Ok(RenderWorker {
            mailbox,
            gpu_access,
            thread: Some(thread),
        })
    }

    pub fn acquire_surface_texture(
        &mut self,
        width: u32,
        height: u32,
    ) -> Option<(wgpu::SurfaceTexture, Duration)> {
        let started_at = Instant::now();
        let width = width.max(1);
        let height = height.max(1);
        self.gpu.resize(width, height);
        let mut texture = self.gpu.surface.get_current_texture();
        if matches!(
            texture,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost
        ) {
            log::trace!("Felrax egui surface requires reconfiguration before rendering");
            self.gpu
                .surface
                .configure(&self.gpu.device, &self.gpu.surface_config);
            texture = self.gpu.surface.get_current_texture();
        }

        let texture = match texture {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                if self
                    .last_surface_recovery_log_at
                    .is_none_or(|last| last.elapsed() >= Duration::from_secs(5))
                {
                    log::warn!(
                        "Felrax egui surface remains unavailable after reconfiguration size={}x{}; retrying",
                        self.gpu.surface_config.width,
                        self.gpu.surface_config.height
                    );
                    self.last_surface_recovery_log_at = Some(Instant::now());
                }
                return None;
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => return None,
        };

        let texture_size = (texture.texture.width(), texture.texture.height());
        if texture_size != (width, height) {
            self.gpu.queue.present(texture);
            if self
                .last_surface_recovery_log_at
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(5))
            {
                log::warn!(
                    "Felrax egui surface size mismatch configured={}x{} acquired={}x{}; retrying",
                    width,
                    height,
                    texture_size.0,
                    texture_size.1
                );
                self.last_surface_recovery_log_at = Some(Instant::now());
            }
            return None;
        }

        Some((texture, started_at.elapsed()))
    }

    pub fn render_frame(
        &mut self,
        screen_descriptor: egui_wgpu::ScreenDescriptor,
        paint_jobs: Vec<egui::epaint::ClippedPrimitive>,
        textures_deltas: &[egui::TexturesDelta],
        queue_wait: Duration,
    ) -> bool {
        let frame_started_at = Instant::now();
        let Some((surface_texture, surface_acquire_elapsed)) = self.acquire_surface_texture(
            screen_descriptor.size_in_pixels[0],
            screen_descriptor.size_in_pixels[1],
        ) else {
            return false;
        };
        let expected_size = screen_descriptor.size_in_pixels;
        let texture_size = (
            surface_texture.texture.width(),
            surface_texture.texture.height(),
        );
        if texture_size != (expected_size[0], expected_size[1]) {
            self.gpu.queue.present(surface_texture);
            if self
                .last_surface_recovery_log_at
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(5))
            {
                log::warn!(
                    "Felrax egui frame size mismatch expected={}x{} acquired={}x{}; skipping frame",
                    expected_size[0],
                    expected_size[1],
                    texture_size.0,
                    texture_size.1
                );
                self.last_surface_recovery_log_at = Some(Instant::now());
            }
            return false;
        }

        let textures_started_at = Instant::now();
        let mut pending_free = Vec::new();
        for textures_delta in textures_deltas {
            for (id, image_deltas) in &textures_delta.set {
                pending_free.retain(|free_id| free_id != id);
                for image_delta in image_deltas {
                    self.egui_renderer.write().update_texture(
                        &self.gpu.device,
                        &self.gpu.queue,
                        *id,
                        image_delta,
                    );
                }
            }
            for id in &textures_delta.free {
                if !pending_free.contains(id) {
                    pending_free.push(*id);
                }
            }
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
        self.gpu.queue.present(surface_texture);
        let present_elapsed = present_started_at.elapsed();
        for id in &pending_free {
            self.egui_renderer.write().free_texture(id);
        }
        let frame_elapsed = frame_started_at.elapsed();
        if (frame_elapsed >= Duration::from_millis(50) || queue_wait >= Duration::from_millis(50))
            && self.last_slow_frame_log_at.elapsed() >= std::time::Duration::from_secs(5)
        {
            log::warn!(
                "Felrax WGPU frame stall queue_ms={} total_ms={} textures_ms={} buffers_ms={} acquire_ms={} encode_ms={} submit_ms={} present_ms={}",
                queue_wait.as_millis(),
                frame_elapsed.as_millis(),
                textures_elapsed.as_millis(),
                buffers_elapsed.as_millis(),
                surface_acquire_elapsed.as_millis(),
                encode_elapsed.as_millis(),
                submit_elapsed.as_millis(),
                present_elapsed.as_millis()
            );
            self.last_slow_frame_log_at = Instant::now();
        }
        true
    }
}

pub struct RenderWorker {
    mailbox: Arc<RenderMailbox>,
    gpu_access: Arc<Mutex<()>>,
    thread: Option<JoinHandle<()>>,
}

impl RenderWorker {
    pub fn gpu_access(&self) -> Arc<Mutex<()>> {
        self.gpu_access.clone()
    }

    pub fn submit(
        &self,
        screen_descriptor: egui_wgpu::ScreenDescriptor,
        paint_jobs: Vec<egui::epaint::ClippedPrimitive>,
        textures_delta: egui::TexturesDelta,
    ) {
        let textures_delta = if textures_delta.set.is_empty() && textures_delta.free.is_empty() {
            Vec::new()
        } else {
            vec![textures_delta]
        };
        self.mailbox.submit(RenderJob {
            screen_descriptor,
            paint_jobs,
            textures_delta: TextureUpdates(textures_delta),
            submitted_at: Instant::now(),
        });
    }
}

impl Drop for RenderWorker {
    fn drop(&mut self) {
        self.mailbox.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
struct RenderMailbox {
    state: Mutex<RenderMailboxState>,
    ready: Condvar,
}

#[derive(Default)]
struct RenderMailboxState {
    pending: Option<RenderJob>,
    closed: bool,
}

#[derive(Default)]
struct TextureUpdates(Vec<egui::TexturesDelta>);

impl std::ops::Deref for TextureUpdates {
    type Target = Vec<egui::TexturesDelta>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for TextureUpdates {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for TextureUpdates {
    fn drop(&mut self) {
        for delta in &mut self.0 {
            delta.clear();
        }
    }
}

struct RenderJob {
    screen_descriptor: egui_wgpu::ScreenDescriptor,
    paint_jobs: Vec<egui::epaint::ClippedPrimitive>,
    textures_delta: TextureUpdates,
    submitted_at: Instant,
}

impl RenderMailbox {
    fn submit(&self, mut job: RenderJob) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.closed {
            return;
        }
        if let Some(mut pending) = state.pending.take() {
            pending.textures_delta.append(&mut job.textures_delta);
            job.textures_delta = pending.textures_delta;
        }
        state.pending = Some(job);
        self.ready.notify_one();
    }

    fn receive(&self) -> Option<RenderJob> {
        let mut state = self.state.lock().ok()?;
        loop {
            if let Some(job) = state.pending.take() {
                return Some(job);
            }
            if state.closed {
                return None;
            }
            state = self.ready.wait(state).ok()?;
        }
    }

    fn close(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.closed = true;
            state.pending = None;
            self.ready.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Instant, RenderJob, RenderMailbox, TextureUpdates};

    fn job_with_texture_free(id: u64) -> RenderJob {
        let mut delta = egui::TexturesDelta::default();
        delta.free(egui::TextureId::Managed(id));
        RenderJob {
            screen_descriptor: egui_wgpu::ScreenDescriptor {
                size_in_pixels: [100, 100],
                pixels_per_point: 1.0,
            },
            paint_jobs: Vec::new(),
            textures_delta: TextureUpdates(vec![delta]),
            submitted_at: Instant::now(),
        }
    }

    #[test]
    fn closing_mailbox_releases_queued_texture_updates() {
        let mailbox = RenderMailbox::default();
        mailbox.submit(job_with_texture_free(1));
        mailbox.close();
        assert!(mailbox.receive().is_none());
        mailbox.submit(job_with_texture_free(2));
    }

    #[test]
    fn superseded_frames_keep_texture_updates_in_order() {
        let mailbox = RenderMailbox::default();
        mailbox.submit(job_with_texture_free(1));
        mailbox.submit(job_with_texture_free(2));
        let job = mailbox.receive().unwrap();
        assert_eq!(job.textures_delta.len(), 2);
        assert!(
            job.textures_delta[0]
                .free
                .contains(&egui::TextureId::Managed(1))
        );
        assert!(
            job.textures_delta[1]
                .free
                .contains(&egui::TextureId::Managed(2))
        );
    }
}
