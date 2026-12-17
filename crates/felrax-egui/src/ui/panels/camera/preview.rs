use super::{CameraPanel, CameraTab, receive::RgbaFrame};
use crate::ui::components::{
    ComponentRows, UiTheme,
    tokens::{S6, S10},
};
use eframe::egui::{ColorImage, Context, RichText, TextureOptions, Ui, vec2};
use web_time::Instant;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use felrax_core::camera::desktop::{
    start_preview as desktop_start_preview, stop_preview as desktop_stop_preview,
    take_preview_frame,
};

#[cfg(target_os = "android")]
use felrax_core::camera::{
    android_preview_refresh_generation, decode_loop, start_preview as camera_start_preview,
    stop_preview as camera_stop_preview,
};

#[cfg(target_os = "android")]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

impl CameraPanel {
    pub fn poll_preview(&mut self, ctx: &Context) -> bool {
        let mut changed = false;
        let preview_should_run = self.streaming && self.preview_open && !self.image_capture_active;
        if !preview_should_run {
            self.preview_retry_after = None;
            self.preview_retry_attempts = 0;
        }

        #[cfg(target_os = "android")]
        if !preview_should_run && self.preview_frames.is_some() {
            self.stop_preview_decoder();
            changed = true;
        }
        #[cfg(not(target_os = "android"))]
        if !preview_should_run && self.desktop_preview_active {
            self.stop_preview_decoder();
            changed = true;
        }
        #[cfg(target_os = "android")]
        if preview_should_run
            && self.preview_frames.is_none()
            && self
                .preview_retry_after
                .is_none_or(|retry_at| retry_at <= Instant::now())
        {
            self.start_preview_decoder();
            self.preview_retry_after = None;
            changed = true;
        }
        #[cfg(not(target_os = "android"))]
        if preview_should_run && !self.desktop_preview_active {
            self.start_preview_decoder();
            changed = true;
        }

        #[cfg(target_os = "android")]
        {
            let generation = android_preview_refresh_generation();
            if generation != self.preview_refresh_generation {
                self.preview_refresh_generation = generation;
                if preview_should_run {
                    log::info!("Restarting Android camera preview decoder after platform change");
                    self.stop_preview_decoder();
                    self.preview_retry_after = None;
                    self.preview_retry_attempts = 0;
                    self.start_preview_decoder();
                    changed = true;
                }
            }
        }

        #[cfg(not(target_os = "android"))]
        if self.desktop_preview_active
            && let Some(frame) = take_preview_frame()
        {
            if self.image_capture_active {
                self.image_capture_frame = Some(frame.clone());
            }
            self.set_preview_texture(ctx, frame);
            changed = true;
        }

        let mut preview_disconnected = false;
        if let Some(ref frames) = self.preview_frames {
            let mut last = None;
            loop {
                match frames.try_recv() {
                    Ok(frame) => last = Some(frame),
                    Err(crossbeam_channel::TryRecvError::Empty) => break,
                    Err(crossbeam_channel::TryRecvError::Disconnected) => {
                        preview_disconnected = true;
                        break;
                    }
                }
            }

            if let Some(frame) = last {
                self.set_preview_texture(ctx, frame);
                self.preview_retry_after = None;
                self.preview_retry_attempts = 0;
                changed = true;
            }
        }
        if preview_disconnected {
            self.preview_retry_attempts = self.preview_retry_attempts.saturating_add(1);
            let delay = 1_u64
                .checked_shl(u32::from(
                    self.preview_retry_attempts.saturating_sub(1).min(4),
                ))
                .unwrap_or(16)
                .min(15);
            self.preview_retry_after = Some(Instant::now() + std::time::Duration::from_secs(delay));
            log::warn!(
                "Camera preview decoder stopped; retrying in {}s while preview is visible",
                delay
            );
            self.stop_preview_decoder();
            changed = true;
        }

        let capture_result = self
            .image_capture_result
            .as_ref()
            .map(|receiver| receiver.try_recv());
        match capture_result {
            Some(Ok(Ok(mut image))) => {
                image.captured_with_camera = true;
                self.image_capture_result = None;
                self.image_capture_processing = false;
                self.marker_meta.write().select_image(Some(image));
                self.finish_image_capture(true);
                changed = true;
            }
            Some(Ok(Err(error))) => {
                self.image_capture_result = None;
                self.image_capture_processing = false;
                self.image_capture_error = Some(error);
                #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
                self.restart_image_capture_camera();
                changed = true;
            }
            Some(Err(crossbeam_channel::TryRecvError::Disconnected)) => {
                self.image_capture_result = None;
                self.image_capture_processing = false;
                self.image_capture_error = Some("Could not prepare the captured photo.".to_owned());
                #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
                self.restart_image_capture_camera();
                changed = true;
            }
            Some(Err(crossbeam_channel::TryRecvError::Empty)) | None => {}
        }

        changed
    }

    pub fn should_schedule_video_repaint(&self) -> bool {
        if self.image_capture_active {
            return true;
        }

        (match self.tab {
            CameraTab::Stream => {
                self.preview_frames.is_some()
                    || cfg!(target_os = "android") && self.streaming && self.preview_open
                    || {
                        #[cfg(not(target_os = "android"))]
                        {
                            self.desktop_preview_active && self.streaming
                        }
                        #[cfg(target_os = "android")]
                        {
                            false
                        }
                    }
            }
            CameraTab::Watch => {
                self.menu_state.read().show_camera_feed && self.receive.has_active_viewers()
            }
        }) || self.streaming && self.preview_open
    }

    pub(super) fn preview_section(&mut self, ui: &mut Ui, theme: UiTheme) {
        ui.add_space(S10);

        if ComponentRows::toggle_card(
            ui,
            theme,
            "Camera preview",
            "Show the outgoing camera feed",
            &mut self.preview_open,
            54.0,
            false,
        ) {
            if self.preview_open {
                self.start_preview_decoder();
            } else {
                self.stop_preview_decoder();
            }
        }

        if !self.preview_open {
            return;
        }

        ui.add_space(S6);

        if let Some(ref texture) = self.preview_texture {
            let size = texture.size_vec2();
            let aspect = if size.y > 0.0 { size.x / size.y } else { 1.6 };
            let preview_w = ui.available_width();

            ui.image(eframe::egui::load::SizedTexture {
                id: texture.id(),
                size: vec2(preview_w, preview_w / aspect),
            });
        } else if self.preview_frames.is_some() || {
            #[cfg(not(target_os = "android"))]
            {
                self.desktop_preview_active
            }
            #[cfg(target_os = "android")]
            {
                false
            }
        } {
            ui.label(
                RichText::new("Waiting for frames...")
                    .size(11.0)
                    .color(theme.text_muted),
            );
        }
    }

    pub(super) fn start_preview_decoder(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            self.desktop_preview_active = desktop_start_preview();
        }

        #[cfg(target_os = "android")]
        {
            if let Some(ref stop) = self.preview_stop {
                stop.store(false, Ordering::SeqCst);
            }

            let device_uid = self.device_uid();
            let nal_rx = camera_start_preview();
            let (frame_tx, frame_rx) = crossbeam_channel::bounded::<RgbaFrame>(3);
            let stop = Arc::new(AtomicBool::new(true));
            let uid = format!("preview-{device_uid}");
            let codec = if self.streaming {
                self.active_codec
            } else {
                self.codec
            };
            let thread_stop = stop.clone();
            let decoder_frame_rx = frame_rx.clone();

            std::thread::spawn(move || {
                if let Err(error) =
                    decode_loop(nal_rx, frame_tx, decoder_frame_rx, &uid, thread_stop, codec)
                {
                    log::error!("[{uid}] camera preview decoder unavailable: {error}");
                }
            });

            self.preview_frames = Some(frame_rx);
            self.preview_stop = Some(stop);
        }
    }

    pub(super) fn stop_preview_decoder(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            self.desktop_preview_active = false;
            self.preview_texture = None;
            desktop_stop_preview();
        }

        #[cfg(target_os = "android")]
        {
            if let Some(ref stop) = self.preview_stop {
                stop.store(false, Ordering::SeqCst);
            }

            self.preview_frames = None;
            self.preview_stop = None;
            self.preview_texture = None;

            camera_stop_preview();
        }
    }

    pub(super) fn set_preview_texture(&mut self, ctx: &Context, frame: RgbaFrame) {
        let image = ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
        if let Some(texture) = self.preview_texture.as_mut() {
            texture.set(image, TextureOptions::LINEAR);
        } else {
            self.preview_texture =
                Some(ctx.load_texture("preview_stream", image, TextureOptions::LINEAR));
        }
    }
}
