use super::CameraPanel;
use crate::ui::{
    components::{
        ActionButtonSpec, ButtonContent, ButtonSize, ButtonVariant, ComponentButtons,
        ComponentLayout, UiIcon, UiTheme, tokens::S10,
    },
    platform::images::prepare_rgba_image,
};
use eframe::egui::{Id, RichText, Ui, vec2};

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
use crate::ui::components::{ComponentInputs, InputWidth};

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use felrax_core::camera::desktop::{
    is_capturing, list_cameras, start_capture, start_preview as desktop_start_preview,
    stop_capture, stop_preview as desktop_stop_preview,
};

impl CameraPanel {
    pub(super) fn start_image_capture(&mut self) {
        self.image_capture_active = true;
        self.image_capture_processing = false;
        self.image_capture_result = None;
        self.image_capture_frame = None;
        self.image_capture_error = None;

        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        {
            if self.device_list.is_empty() {
                self.device_list = list_cameras();
            }
            if self.device_list.is_empty() {
                self.image_capture_error = Some("No webcam is available.".to_owned());
                return;
            }
            self.image_capture_owns_camera = !is_capturing();
            if self.image_capture_owns_camera
                && let Err(error) = start_capture(self.device, 1280, 720, 15)
            {
                self.image_capture_error = Some(error);
                self.image_capture_owns_camera = false;
                return;
            }
            self.desktop_preview_active = desktop_start_preview();
            if !self.desktop_preview_active {
                self.image_capture_error = Some("Camera runtime is unavailable.".to_owned());
            }
        }
    }

    pub(super) fn show_image_capture_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        ComponentLayout::card(ui, theme, |ui| {
            #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
            if self.device_list.is_empty() {
                ui.label(RichText::new("No webcam is available.").color(theme.danger));
            }

            #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
            if self.image_capture_owns_camera && self.device_list.len() > 1 {
                let mut selected = self.device;
                let current = self.device_list.get(selected).cloned().unwrap_or_default();
                ComponentInputs::combo(
                    ui,
                    "feature_image_capture_camera",
                    &current,
                    InputWidth::Exact(220.0),
                    theme,
                    |ui| {
                        for (index, name) in self.device_list.iter().enumerate() {
                            ui.selectable_value(&mut selected, index, name);
                        }
                    },
                );
                if selected != self.device {
                    self.device = selected;
                    self.restart_image_capture_camera();
                }
            }

            if let Some(error) = &self.image_capture_error {
                ui.label(RichText::new(error).color(theme.danger));
            }

            if self.image_capture_processing {
                ui.horizontal(|ui| {
                    ui.add(eframe::egui::Spinner::new());
                    ui.label(RichText::new("Preparing photo…").color(theme.text_muted));
                });
            } else if let Some(texture) = &self.preview_texture {
                let size = texture.size_vec2();
                let width = ui.available_width();
                let aspect = if size.y > 0.0 {
                    size.x / size.y
                } else {
                    16.0 / 9.0
                };
                ui.image(eframe::egui::load::SizedTexture {
                    id: texture.id(),
                    size: vec2(width, width / aspect),
                });
            } else if self.image_capture_error.is_none() {
                ui.horizontal(|ui| {
                    ui.add(eframe::egui::Spinner::new());
                    ui.label(RichText::new("Opening camera…").color(theme.text_muted));
                });
            }

            ui.add_space(S10);
            ui.horizontal(|ui| {
                let capture_enabled =
                    self.image_capture_frame.is_some() && !self.image_capture_processing;
                if ComponentButtons::action_button(
                    ui,
                    ActionButtonSpec {
                        theme,
                        label: "Capture",
                        id: Id::unique("feature_image_capture_shutter"),
                        variant: ButtonVariant::Primary,
                        content: ButtonContent::IconLeading(UiIcon::CameraPhoto),
                        size: ButtonSize::Regular,
                        enabled: capture_enabled,
                    },
                ) {
                    self.commit_image_capture();
                }
                if ComponentButtons::action_button(
                    ui,
                    ActionButtonSpec {
                        theme,
                        label: "Cancel",
                        id: Id::unique("feature_image_capture_cancel"),
                        variant: ButtonVariant::Secondary,
                        content: ButtonContent::Text,
                        size: ButtonSize::Regular,
                        enabled: true,
                    },
                ) {
                    self.cancel_image_capture();
                }
            });
        });
    }

    fn commit_image_capture(&mut self) {
        let Some(frame) = self.image_capture_frame.take() else {
            return;
        };
        let (sender, receiver) = crossbeam_channel::bounded(1);
        let worker = std::thread::Builder::new()
            .name("felrax-camera-image-encode".to_owned())
            .spawn(move || {
                let result = prepare_rgba_image(
                    "Camera photo".to_owned(),
                    frame.width as u32,
                    frame.height as u32,
                    frame.rgba,
                );
                let _ = sender.send(result);
            });
        match worker {
            Ok(_) => {
                self.image_capture_result = Some(receiver);
                self.image_capture_processing = true;
                self.image_capture_error = None;
                self.preview_texture = None;
                #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
                {
                    desktop_stop_preview();
                    self.desktop_preview_active = false;
                    if self.image_capture_owns_camera {
                        stop_capture();
                    }
                }
            }
            Err(error) => {
                self.image_capture_error =
                    Some(format!("Could not prepare the captured photo: {error}"));
            }
        }
    }

    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    pub(super) fn restart_image_capture_camera(&mut self) {
        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        {
            desktop_stop_preview();
            stop_capture();
            self.image_capture_frame = None;
            self.preview_texture = None;
            match start_capture(self.device, 1280, 720, 15) {
                Ok(()) => {
                    self.desktop_preview_active = desktop_start_preview();
                    self.image_capture_error = (!self.desktop_preview_active)
                        .then(|| "Camera runtime is unavailable.".to_owned());
                }
                Err(error) => self.image_capture_error = Some(error),
            }
        }
    }

    pub(super) fn cancel_image_capture(&mut self) {
        self.finish_image_capture(true);
    }

    pub(super) fn finish_image_capture(&mut self, return_to_marker: bool) {
        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        {
            desktop_stop_preview();
            self.desktop_preview_active = false;
            if self.image_capture_owns_camera {
                stop_capture();
            }
            self.image_capture_owns_camera = false;
        }
        self.image_capture_active = false;
        self.image_capture_processing = false;
        self.image_capture_result = None;
        self.image_capture_frame = None;
        self.preview_texture = None;
        self.image_capture_error = None;
        self.marker_meta.write().image_capture_active = false;
        if return_to_marker {
            let mut menu = self.menu_state.write();
            menu.show_camera_feed = false;
            menu.show_marker_selection = true;
        }
    }
}
