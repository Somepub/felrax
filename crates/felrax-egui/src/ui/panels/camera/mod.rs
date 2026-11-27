//! Platform camera transports and the shared viewer lifecycle.

use crate::ui::components::{ActionButtonSpec, ButtonSpec, ComponentSelection};
use crate::ui::platform::images::prepare_rgba_image;
#[cfg(target_os = "android")]
use felrax_core::camera::android::configure_camera;
#[cfg(target_os = "android")]
use felrax_core::camera::decode_loop;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use felrax_core::camera::desktop::{
    capture_error, is_capturing, list_cameras, start_capture,
    start_preview as desktop_start_preview, stop_capture, stop_preview as desktop_stop_preview,
    take_preview_frame,
};
use felrax_core::camera::{VideoCodec, get_max_fps};
#[cfg(target_os = "android")]
use felrax_core::camera::{
    android_preview_resume_generation, start_preview as camera_start_preview,
    stop_preview as camera_stop_preview,
};

use felrax_core::felrax_message::ImageFeature;

pub mod receive;

use crate::ui::components::tokens::*;
use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentInputs,
        ComponentLayout, ComponentPanelControls, InputWidth, PanelControlItem, PanelShell,
        SectionHeader, Segment, UiIcon, UiTheme,
    },
    state::UiStateHandle,
};
use eframe::egui::{
    Align, Area, Button, Checkbox, Color32, ColorImage, Context, Frame, Id, Layout, Order,
    RichText, Slider, TextureHandle, TextureOptions, Ui, load::SizedTexture, pos2, vec2,
};
#[cfg(not(target_arch = "wasm32"))]
use felrax_core::map::CameraInput;
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::StreamTransport,
    group::{Group, GroupId, GroupProtocol},
    map::{MapStateHandle, MarkerStateHandle},
    profile::{ProfileStoreHandle, VoiceMode},
    voice::{self, VoiceServiceHandle},
};
use receive::{RgbaFrame, StreamPanel};
use std::cell::Cell;
use std::collections::HashSet;
#[cfg(target_os = "android")]
use std::sync::Arc;
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::Instant;

pub type CameraFeedPanel = CameraPanel;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CameraTab {
    Stream,
    Voice,
    Watch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum StreamVoiceMode {
    #[default]
    Off,
    On,
    PushToTalk,
}

impl StreamVoiceMode {
    fn voice_mode(self) -> Option<VoiceMode> {
        match self {
            Self::Off => None,
            Self::On => Some(VoiceMode::AlwaysOn),
            Self::PushToTalk => Some(VoiceMode::PushToTalk),
        }
    }
}

impl CameraTab {
    const CONTROLS: [PanelControlItem<Self>; 3] = [
        PanelControlItem {
            value: Self::Stream,
            icon: UiIcon::Camera,
            label: "Stream",
        },
        PanelControlItem {
            value: Self::Voice,
            icon: UiIcon::Radio,
            label: "Voice",
        },
        PanelControlItem {
            value: Self::Watch,
            icon: UiIcon::Radio,
            label: "Watch",
        },
    ];

    fn subtitle(self) -> &'static str {
        match self {
            Self::Stream => "Broadcast your camera",
            Self::Voice => "Talk with your channels",
            Self::Watch => "Watch incoming streams",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RouteMode {
    Iroh,
    RtpLan,
}

impl RouteMode {
    const SEGMENTS: [Segment<Self>; 2] = [
        Segment {
            value: Self::Iroh,
            icon: UiIcon::NetworkWeb,
            label: "Iroh",
        },
        Segment {
            value: Self::RtpLan,
            icon: UiIcon::Local,
            label: "RTP · LAN",
        },
    ];

    fn transport(self) -> StreamTransport {
        match self {
            Self::Iroh => StreamTransport::Iroh,
            Self::RtpLan => StreamTransport::RtpUdp,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BitratePreset {
    Low,
    Medium,
    High,
    Ultra,
}

impl BitratePreset {
    const ALL: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::Ultra];

    fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Ultra => "Ultra",
        }
    }

    fn value(self) -> i32 {
        match self {
            Self::Low => 1_000_000,
            Self::Medium => 2_500_000,
            Self::High => 4_000_000,
            Self::Ultra => 8_000_000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QualityPreset {
    Speed,
    Balanced,
    Smaller,
}

impl QualityPreset {
    const ALL: [Self; 3] = [Self::Speed, Self::Balanced, Self::Smaller];

    fn label(self) -> &'static str {
        match self {
            Self::Speed => "Speed",
            Self::Balanced => "Balanced",
            Self::Smaller => "Smaller",
        }
    }

    fn iframe(self) -> i32 {
        match self {
            Self::Speed => 1,
            Self::Balanced => 2,
            Self::Smaller => 5,
        }
    }
}

pub struct CameraPanel {
    pub receive: StreamPanel,
    dispatcher: DispatcherHandle,
    profile_store: ProfileStoreHandle,
    voice: VoiceServiceHandle,
    menu_state: UiStateHandle,
    map_state: MapStateHandle,
    marker_meta: MarkerStateHandle,

    fps: i32,
    width: i32,
    height: i32,
    front: bool,
    max_fps: i32,

    bitrate: BitratePreset,
    quality: QualityPreset,
    tab: CameraTab,
    route_mode: RouteMode,
    active_transport: StreamTransport,
    codec: VideoCodec,
    active_codec: VideoCodec,
    selected_groups: HashSet<GroupId>,
    voice_groups: HashSet<GroupId>,
    voice_permission_message: Option<String>,
    stream_voice_mode: StreamVoiceMode,
    stream_voice_owned: bool,
    stream_voice_previous_mode: Option<VoiceMode>,
    stream_voice_message: Option<String>,

    streaming: bool,
    preview_open: bool,
    preview_frames: Option<crossbeam_channel::Receiver<RgbaFrame>>,
    preview_retry_after: Option<Instant>,
    preview_retry_attempts: u8,
    #[cfg(target_os = "android")]
    preview_stop: Option<Arc<AtomicBool>>,
    #[cfg(target_os = "android")]
    preview_resume_generation: u64,
    preview_texture: Option<TextureHandle>,
    #[cfg(not(target_os = "android"))]
    desktop_preview_active: bool,

    #[cfg(not(target_os = "android"))]
    device: usize,

    #[cfg(not(target_os = "android"))]
    device_list: Vec<String>,
    image_capture_active: bool,
    image_capture_processing: bool,
    image_capture_frame: Option<RgbaFrame>,
    image_capture_error: Option<String>,
    image_capture_result: Option<crossbeam_channel::Receiver<Result<ImageFeature, String>>>,
    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    image_capture_owns_camera: bool,
}

impl CameraPanel {
    pub fn new(
        dispatcher: DispatcherHandle,
        profile_store: ProfileStoreHandle,
        voice: VoiceServiceHandle,
        menu_state: UiStateHandle,
        map_state: MapStateHandle,
        marker_meta: MarkerStateHandle,
    ) -> Self {
        Self {
            receive: StreamPanel::new(),
            dispatcher,
            profile_store,
            voice,
            menu_state,
            map_state,
            marker_meta,

            fps: 30,
            width: 640,
            height: 480,
            front: false,
            max_fps: get_max_fps(),

            bitrate: BitratePreset::High,
            quality: QualityPreset::Speed,
            tab: CameraTab::Stream,
            route_mode: RouteMode::Iroh,
            active_transport: StreamTransport::Iroh,
            codec: VideoCodec::default_codec(),
            active_codec: VideoCodec::default_codec(),
            selected_groups: HashSet::new(),
            voice_groups: HashSet::new(),
            voice_permission_message: None,
            stream_voice_mode: StreamVoiceMode::Off,
            stream_voice_owned: false,
            stream_voice_previous_mode: None,
            stream_voice_message: None,

            streaming: false,
            preview_open: true,
            preview_frames: None,
            preview_retry_after: None,
            preview_retry_attempts: 0,
            #[cfg(target_os = "android")]
            preview_stop: None,
            #[cfg(target_os = "android")]
            preview_resume_generation: android_preview_resume_generation(),
            preview_texture: None,
            #[cfg(not(target_os = "android"))]
            desktop_preview_active: false,

            #[cfg(not(target_os = "android"))]
            device: 0,

            #[cfg(not(target_os = "android"))]
            device_list: Vec::new(),
            image_capture_active: false,
            image_capture_processing: false,
            image_capture_frame: None,
            image_capture_error: None,
            image_capture_result: None,
            #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
            image_capture_owns_camera: false,
        }
    }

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
            let generation = android_preview_resume_generation();
            if generation != self.preview_resume_generation {
                self.preview_resume_generation = generation;
                if preview_should_run {
                    log::info!("Restarting Android camera preview decoder after app resume");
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
            CameraTab::Voice => false,
            CameraTab::Watch => {
                self.menu_state.read().show_camera_feed && self.receive.has_active_viewers()
            }
        }) || self.streaming && self.preview_open
    }

    pub fn should_schedule_voice_repaint(&self) -> bool {
        let snapshot = self.voice.snapshot();
        snapshot.active || snapshot.starting
    }

    pub fn poll_network_events(&mut self) -> Option<bool> {
        let profile = self.profile_store.profile();
        let profile = profile.try_read()?;
        let identity = profile.identity.clone();
        let static_group_ids = profile
            .groups
            .entries
            .values()
            .filter(|group| group.protocol.requires_group_key())
            .map(|group| group.id)
            .collect::<HashSet<_>>();
        drop(profile);
        let changed =
            self.receive
                .poll_network_events(&self.map_state, identity, &static_group_ids);
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        if self.streaming && capture_error().is_some() {
            self.stop_streaming();
            return Some(true);
        }
        changed
    }

    pub fn poll_stream_frames(&mut self, ctx: &Context) -> bool {
        let display_frames = self.menu_state.read().show_camera_feed
            && (self.tab == CameraTab::Watch || self.receive.fullscreen_uid.is_some());
        self.receive.poll_frames(ctx, display_frames)
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.show_voice_widget(ui);
        if !self.menu_state.read().show_camera_feed {
            if self.image_capture_active {
                self.finish_image_capture(false);
            }
            return;
        }

        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        if self.device_list.is_empty() {
            self.device_list = list_cameras();
        }

        if self.menu_state.read().image_capture_requested {
            self.menu_state.write().image_capture_requested = false;
            self.start_image_capture();
        }

        self.push_camera_settings();
        self.clamp_fps();

        let current_tab = self.tab;
        let shell = PanelShell::new("camera_feed_panel")
            .title(if self.image_capture_active {
                "Take photo"
            } else {
                "Camera Feed"
            })
            .subtitle(if self.image_capture_active {
                "Capture a photo for the image feature"
            } else {
                current_tab.subtitle()
            })
            .icon(UiIcon::Camera);

        let tab = Cell::new(current_tab);
        let mut toggle_stream = false;
        let mut toggle_voice = false;
        let response = if self.image_capture_active {
            shell.show_with_header_actions(
                ui,
                |_, _| {},
                |ui, theme| self.show_image_capture_body(ui, theme),
            )
        } else if current_tab == CameraTab::Stream {
            let streaming = self.streaming;
            #[cfg(target_os = "android")]
            let camera_available = true;
            #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
            let camera_available = !self.device_list.is_empty();
            #[cfg(target_arch = "wasm32")]
            let camera_available = false;
            let can_start = streaming || (camera_available && !self.selected_groups.is_empty());
            shell.show_with_header_actions_and_footer(
                ui,
                |ui, theme| {
                    let mut selected = tab.get();
                    ComponentPanelControls::selection(
                        ui,
                        theme,
                        "camera_panel_tab",
                        &mut selected,
                        &CameraTab::CONTROLS,
                    );
                    tab.set(selected);
                },
                |ui, theme| self.show_body(ui, theme, current_tab),
                |ui, theme| {
                    let label = if streaming {
                        "Stop Streaming"
                    } else {
                        "Start Streaming"
                    };
                    let color = if streaming {
                        Color32::from_rgb(200, 60, 60)
                    } else {
                        Color32::from_rgb(60, 160, 60)
                    };
                    toggle_stream = stream_button(ui, theme, label, color, can_start);
                },
            )
        } else if current_tab == CameraTab::Voice {
            let voice_active = self.voice.snapshot().active;
            let can_start_voice = voice_active || !self.voice_groups.is_empty();
            shell.show_with_header_actions_and_footer(
                ui,
                |ui, theme| {
                    let mut selected = tab.get();
                    ComponentPanelControls::selection(
                        ui,
                        theme,
                        "camera_panel_tab",
                        &mut selected,
                        &CameraTab::CONTROLS,
                    );
                    tab.set(selected);
                },
                |ui, theme| self.show_body(ui, theme, current_tab),
                |ui, theme| {
                    let label = if voice_active {
                        "Stop Voice"
                    } else {
                        "Start Voice"
                    };
                    let color = if voice_active {
                        Color32::from_rgb(200, 60, 60)
                    } else {
                        Color32::from_rgb(60, 160, 60)
                    };
                    toggle_voice = stream_button(ui, theme, label, color, can_start_voice);
                },
            )
        } else {
            shell.show_with_header_actions(
                ui,
                |ui, theme| {
                    let mut selected = tab.get();
                    ComponentPanelControls::selection(
                        ui,
                        theme,
                        "camera_panel_tab",
                        &mut selected,
                        &CameraTab::CONTROLS,
                    );
                    tab.set(selected);
                },
                |ui, theme| self.show_body(ui, theme, current_tab),
            )
        };

        self.tab = tab.get();
        let watching = self.menu_state.read().show_camera_feed
            && (self.tab == CameraTab::Watch || self.receive.fullscreen_uid.is_some());
        if self.receive.set_watching(watching) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }

        if toggle_stream {
            if self.streaming {
                self.stop_streaming();
            } else {
                self.start_streaming();
            }
        }

        if toggle_voice {
            if self.voice.snapshot().active {
                self.voice.stop();
            } else {
                self.start_voice();
            }
        }

        if response.close_clicked {
            if self.image_capture_active {
                self.cancel_image_capture();
            }
            self.menu_state.write().show_camera_feed = false;
            self.receive.set_watching(false);
        }
    }

    fn start_image_capture(&mut self) {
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

    fn show_image_capture_body(&mut self, ui: &mut Ui, theme: UiTheme) {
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
    fn restart_image_capture_camera(&mut self) {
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

    fn cancel_image_capture(&mut self) {
        self.finish_image_capture(true);
    }

    fn finish_image_capture(&mut self, return_to_marker: bool) {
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

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme, tab: CameraTab) {
        match tab {
            CameraTab::Stream => self.stream_body(ui, theme),
            CameraTab::Voice => self.voice_body(ui, theme),
            CameraTab::Watch => {
                let own_uid = self.profile_store.profile().read().identity.uid.clone();
                self.receive.show(ui, &own_uid);
            }
        }
    }

    fn stream_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        #[cfg(target_arch = "wasm32")]
        {
            ComponentLayout::card(ui, theme, |ui| {
                ComponentLayout::section_header(
                    ui,
                    theme,
                    SectionHeader {
                        icon: UiIcon::Camera,
                        title: "STREAM",
                    },
                );
                ui.add_space(S10);
                ui.label(
                    RichText::new("Live camera streaming is unavailable in the web app.")
                        .color(theme.text_muted),
                );
            });
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        ComponentLayout::card(ui, theme, |ui| {
            ComponentLayout::section_header(
                ui,
                theme,
                SectionHeader {
                    icon: UiIcon::Camera,
                    title: "STREAM",
                },
            );

            ui.add_space(S12);

            ComponentLayout::section_title(ui, theme, "Transport");
            ui.add_space(S6);
            if self.streaming {
                let active = match self.active_transport {
                    StreamTransport::Iroh => "Iroh",
                    StreamTransport::RtpUdp => "RTP · LAN",
                };
                ui.label(RichText::new(active).color(theme.text));
            } else {
                ComponentSelection::segmented_control(
                    ui,
                    theme,
                    "camera_route_mode",
                    &mut self.route_mode,
                    &RouteMode::SEGMENTS,
                );
            }
            if self.route_mode == RouteMode::RtpLan {
                ui.label(
                    RichText::new(
                        "Local Wi-Fi multicast, protected with SRTP. Uses encrypted Felrax groups.",
                    )
                    .small()
                    .color(theme.text_muted),
                );
            } else {
                ui.label(
                    RichText::new(
                        "Iroh connects viewers over the internet or a direct network path.",
                    )
                    .small()
                    .color(theme.text_muted),
                );
            }

            ui.add_space(S12);
            ComponentLayout::section_title(ui, theme, "Video codec");
            ui.add_space(S4);
            if self.streaming {
                ui.label(RichText::new(self.active_codec.label()).color(theme.text));
            } else {
                ComponentInputs::combo(
                    ui,
                    "camera_video_codec",
                    self.codec.label(),
                    InputWidth::Exact(180.0),
                    theme,
                    |ui| {
                        if VideoCodec::Av1.is_enabled() {
                            ui.selectable_value(&mut self.codec, VideoCodec::Av1, "AV1");
                        }
                        if VideoCodec::H264.is_enabled() {
                            ui.selectable_value(&mut self.codec, VideoCodec::H264, "H.264");
                        }
                        if VideoCodec::Vp8.is_enabled() {
                            ui.selectable_value(&mut self.codec, VideoCodec::Vp8, "VP8");
                        }
                    },
                );
            }
            ui.label(
                RichText::new("The selected codec must be supported by both devices.")
                    .small()
                    .color(theme.text_muted),
            );

            ui.add_space(S12);
            self.group_selection(ui, theme);

            ui.add_space(S14);

            ComponentLayout::section_title(ui, theme, "FPS");
            ui.add_space(S4);

            ComponentInputs::slider_value_row(ui, theme, &mut self.fps, 5..=self.max_fps, 5, "");

            ui.add_space(S10);

            ComponentLayout::section_title(ui, theme, "Resolution");
            ui.add_space(S4);

            ComponentInputs::slider_value_row(ui, theme, &mut self.width, 320..=1920, 160, "px");

            ComponentInputs::slider_value_row(ui, theme, &mut self.height, 240..=1080, 120, "px");

            ui.add_space(S10);

            ComponentLayout::section_title(ui, theme, "Bitrate");
            ui.add_space(S4);

            ComponentInputs::combo(
                ui,
                "camera_bitrate",
                self.bitrate.label(),
                InputWidth::Exact(180.0),
                theme,
                |ui| {
                    for preset in BitratePreset::ALL {
                        ui.selectable_value(&mut self.bitrate, preset, preset.label());
                    }
                },
            );

            ui.add_space(S12);

            ComponentLayout::section_title(ui, theme, "Quality");
            ui.add_space(S4);

            ComponentInputs::combo(
                ui,
                "camera_quality",
                self.quality.label(),
                InputWidth::Exact(180.0),
                theme,
                |ui| {
                    for preset in QualityPreset::ALL {
                        ui.selectable_value(&mut self.quality, preset, preset.label());
                    }
                },
            );

            ui.add_space(S12);

            ComponentLayout::section_title(ui, theme, "Camera");
            ui.add_space(S4);

            self.camera_source_controls(ui, theme);

            ui.add_space(S14);
            self.stream_voice_control(ui, theme);
        });

        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        if let Some(error) = capture_error() {
            ui.add_space(S6);
            ui.label(RichText::new(error).size(11.0).color(Color32::LIGHT_RED));
        }
    }

    fn voice_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        ComponentLayout::card(ui, theme, |ui| {
            ComponentLayout::section_header(
                ui,
                theme,
                SectionHeader {
                    icon: UiIcon::Radio,
                    title: "VOICE",
                },
            );
            ui.add_space(S10);
            ComponentLayout::section_title(ui, theme, "Microphone mode");
            let current_mode = self.voice.snapshot().mode;
            let mut selected_mode = current_mode;
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(
                    &mut selected_mode,
                    VoiceMode::PushToTalk,
                    VoiceMode::PushToTalk.label(),
                );
                ui.selectable_value(
                    &mut selected_mode,
                    VoiceMode::AlwaysOn,
                    VoiceMode::AlwaysOn.label(),
                );
            });
            if selected_mode != current_mode {
                self.voice.set_mode(selected_mode);
                let profile = self.profile_store.profile();
                profile.write().settings.voice_mode = selected_mode;
                self.profile_store.save();
            }

            ui.add_space(S10);
            ComponentLayout::section_title(ui, theme, "Voice channels");
            ui.add_space(S4);
            self.voice_group_selection(ui, theme);

            let snapshot = self.voice.snapshot();
            ui.add_space(S10);
            ui.label(RichText::new(&snapshot.status).color(theme.text_muted));
            if let Some(error) = snapshot.error.as_deref() {
                ui.label(RichText::new(error).small().color(Color32::LIGHT_RED));
            }
            if let Some(message) = self.voice_permission_message.as_deref() {
                ui.label(RichText::new(message).small().color(theme.text_muted));
            }
            if !snapshot.speakers.is_empty() {
                ui.label(
                    RichText::new(format!("Connected: {}", snapshot.speakers.join(", ")))
                        .small()
                        .color(theme.text),
                );
            }
        });
    }

    fn stream_voice_control(&mut self, ui: &mut Ui, theme: UiTheme) {
        ComponentLayout::section_title(ui, theme, "Voice");
        ui.add_space(S4);
        let mut selected = self.stream_voice_mode;
        ui.add_enabled_ui(!self.streaming, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut selected, StreamVoiceMode::Off, "Off");
                ui.selectable_value(&mut selected, StreamVoiceMode::On, "On");
                ui.selectable_value(&mut selected, StreamVoiceMode::PushToTalk, "PTT");
            });
        });
        if selected != self.stream_voice_mode {
            self.stream_voice_mode = selected;
            self.stream_voice_message = None;
        }

        ui.label(
            RichText::new(match self.stream_voice_mode {
                StreamVoiceMode::Off => "Off by default for each video stream.",
                StreamVoiceMode::On => "Microphone stays on while the stream is active.",
                StreamVoiceMode::PushToTalk => "Hold the voice widget button to transmit.",
            })
            .small()
            .color(theme.text_muted),
        );
        if self.stream_voice_mode != StreamVoiceMode::Off {
            ui.label(
                RichText::new(
                    "Listeners join automatically; receive-only listening does not open their microphones.",
                )
                .small()
                .color(theme.text_muted),
            );
        }

        if let Some(message) = self.stream_voice_message.as_deref() {
            ui.label(RichText::new(message).small().color(Color32::LIGHT_RED));
        }
    }

    fn voice_group_selection(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mut groups = {
            let profile = self.profile_store.profile();
            let profile = profile.read();
            profile.groups.entries.values().cloned().collect::<Vec<_>>()
        };
        groups.sort_by_key(|group| group.name.to_lowercase());
        let active_groups = groups
            .iter()
            .filter(|group| camera_group_available(group))
            .map(|group| group.id)
            .collect::<HashSet<_>>();
        self.voice_groups.retain(|id| active_groups.contains(id));
        if groups.is_empty() {
            ui.label(
                RichText::new("No secure channels. Create one in Groups first.")
                    .size(FS)
                    .color(theme.text_muted),
            );
            return;
        }
        let active = self.voice.snapshot().active;
        for group in groups {
            let available = camera_group_available(&group);
            let selected = self.voice_groups.contains(&group.id);
            let mut checked = selected;
            let response = ui.add_enabled(
                !active && available,
                Checkbox::new(&mut checked, &group.name),
            );
            if !active && available && checked != selected {
                if checked {
                    self.voice_groups.insert(group.id);
                } else {
                    self.voice_groups.remove(&group.id);
                }
            }
            if !available {
                response.on_hover_text("Voice requires an enabled secure channel");
            }
        }
    }

    fn start_voice(&mut self) {
        self.start_voice_for_groups(self.voice_groups.iter().copied().collect());
    }

    fn start_voice_for_groups(&mut self, groups: Vec<GroupId>) -> bool {
        if groups.is_empty() {
            self.voice_permission_message = Some("Select at least one secure channel.".to_owned());
            return false;
        }
        match voice::microphone_permission_granted() {
            Ok(true) => {
                self.voice_permission_message = None;
                self.voice.start(groups);
                true
            }
            Ok(false) => {
                self.voice_permission_message =
                    Some("Allow microphone access, then tap Start Voice again.".to_owned());
                if let Err(error) = voice::request_microphone_permission() {
                    self.voice_permission_message = Some(error);
                }
                false
            }
            Err(error) => {
                self.voice_permission_message = Some(error);
                false
            }
        }
    }

    fn start_stream_voice(&mut self) {
        let Some(mode) = self.stream_voice_mode.voice_mode() else {
            return;
        };
        let snapshot = self.voice.snapshot();
        if snapshot.active || snapshot.starting {
            let active_groups = snapshot
                .active_groups
                .iter()
                .copied()
                .collect::<HashSet<_>>();
            if active_groups == self.selected_groups {
                if !snapshot.receive_only {
                    self.stream_voice_previous_mode = Some(snapshot.mode);
                    self.voice.set_mode(mode);
                    self.stream_voice_owned = false;
                    self.stream_voice_message = None;
                    return;
                }
            } else {
                self.stream_voice_message = Some(
                    "Stop voice on the other channels before adding audio to this stream."
                        .to_owned(),
                );
                return;
            }
        }

        let previous_mode = snapshot.mode;
        self.stream_voice_previous_mode = Some(previous_mode);
        self.voice.set_mode(mode);
        self.stream_voice_owned =
            self.start_voice_for_groups(self.selected_groups.iter().copied().collect());
        if !self.stream_voice_owned {
            self.voice.set_mode(previous_mode);
            self.stream_voice_previous_mode = None;
            self.stream_voice_message = self.voice_permission_message.clone();
        }
    }

    fn show_voice_widget(&mut self, ui: &mut Ui) {
        let snapshot = self.voice.snapshot();
        if (!snapshot.active && !snapshot.starting && !self.streaming) || self.image_capture_active
        {
            return;
        }

        let screen = ui.ctx().content_rect();
        let width = (screen.width() - 16.0).max(160.0).min(360.0);
        let right = (screen.right() - width - 8.0).max(screen.left() + 8.0);
        let lower_limit = (screen.bottom() - 210.0).max(screen.top() + 8.0);
        let top = (screen.top() + screen.height() * 0.42)
            .max(screen.top() + 8.0)
            .min(lower_limit);
        let preview = self.preview_texture.as_ref().map(|texture| {
            let size = texture.size_vec2();
            (texture.id(), size)
        });
        let mut ptt_held = false;
        let mut muted = snapshot.muted;
        let mut volume = snapshot.volume;
        let mut stop_voice = false;
        let mut stop_stream = false;
        let mut close_preview = false;
        let mut open_preview = false;
        let mut enable_microphone = false;
        let mut persist_volume = false;

        Area::new(Id::unique("felrax_voice_widget"))
            .order(Order::Foreground)
            .default_pos(pos2(right, top))
            .movable(true)
            .constrain(true)
            .show(ui.ctx(), |ui| {
                ui.set_width(width);
                Frame::popup(ui.style()).inner_margin(8.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(if snapshot.active || snapshot.starting {
                            "Felrax voice"
                        } else {
                            "Camera stream"
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if self.streaming {
                                stop_stream = ui.small_button("Stop stream").clicked();
                            }
                        });
                    });

                    if snapshot.active
                        && !snapshot.receive_only
                        && snapshot.microphone_available
                        && snapshot.mode == VoiceMode::PushToTalk
                    {
                        let response = ui.add_sized(
                            [ui.available_width(), 44.0],
                            Button::new(if snapshot.transmitting {
                                "TRANSMITTING — RELEASE TO MUTE"
                            } else {
                                "HOLD TO TALK"
                            }),
                        );
                        ptt_held = response.is_pointer_button_down_on()
                            && ui.ctx().input(|input| input.focused);
                    } else if snapshot.active
                        && !snapshot.receive_only
                        && snapshot.microphone_available
                    {
                        ui.horizontal(|ui| {
                            ui.label("Always on");
                            if ui
                                .button(if muted { "Unmute mic" } else { "Mute mic" })
                                .clicked()
                            {
                                muted = !muted;
                            }
                        });
                    } else if snapshot.active && snapshot.receive_only {
                        ui.label("Listening; microphone off");
                        enable_microphone = ui.button("Enable microphone").clicked();
                    } else if snapshot.active {
                        ui.label("Listening; microphone unavailable");
                    } else if snapshot.starting {
                        ui.label(&snapshot.status);
                    }

                    if snapshot.active {
                        ui.horizontal(|ui| {
                            ui.label("Volume");
                            let response =
                                ui.add(Slider::new(&mut volume, 0..=100).show_value(true));
                            if response.changed() {
                                self.voice.set_volume(volume);
                            }
                            persist_volume = response.drag_stopped()
                                || response.changed() && !response.dragged();
                            stop_voice = ui.small_button("Stop voice").clicked();
                        });
                        if !snapshot.speakers.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "Connected: {}",
                                    snapshot.speakers.join(", ")
                                ))
                                .small()
                                .color(ui.visuals().weak_text_color()),
                            );
                        }
                    } else if snapshot.starting {
                        stop_voice = ui.small_button("Cancel voice").clicked();
                    }

                    if self.streaming {
                        ui.separator();
                        if self.preview_open {
                            ui.horizontal(|ui| {
                                ui.label("Camera preview");
                                if ui
                                    .small_button("×")
                                    .on_hover_text("Close preview")
                                    .clicked()
                                {
                                    close_preview = true;
                                }
                            });
                            if let Some((texture, image_size)) = preview {
                                let available_width = ui.available_width();
                                let scale = (available_width / image_size.x.max(1.0))
                                    .min(116.0 / image_size.y.max(1.0))
                                    .min(1.0);
                                ui.image(SizedTexture {
                                    id: texture,
                                    size: image_size * scale,
                                });
                            } else {
                                ui.label("Waiting for camera frames…");
                            }
                        } else if ui.button("Show camera preview").clicked() {
                            open_preview = true;
                        }
                    }

                    if let Some(error) = snapshot.error.as_deref() {
                        ui.label(RichText::new(error).small().color(Color32::LIGHT_RED));
                    }
                });
            });

        if snapshot.active
            && !snapshot.receive_only
            && snapshot.microphone_available
            && snapshot.mode == VoiceMode::PushToTalk
        {
            self.voice.set_ptt_held(ptt_held);
        }
        if snapshot.active
            && !snapshot.receive_only
            && snapshot.microphone_available
            && snapshot.mode == VoiceMode::AlwaysOn
            && muted != snapshot.muted
        {
            self.voice.set_muted(muted);
        }
        if persist_volume && volume != snapshot.volume {
            let profile = self.profile_store.profile();
            profile.write().settings.voice_volume = volume;
            self.profile_store.save();
        }
        if close_preview {
            self.preview_open = false;
            self.stop_preview_decoder();
        }
        if open_preview {
            self.preview_open = true;
            self.preview_retry_after = None;
            self.preview_retry_attempts = 0;
        }
        if enable_microphone {
            self.start_voice_for_groups(snapshot.active_groups.clone());
        }
        if stop_stream {
            self.stop_streaming();
        }
        if stop_voice {
            self.voice.stop();
        }
    }

    fn group_selection(&mut self, ui: &mut Ui, theme: UiTheme) {
        ComponentLayout::section_title(ui, theme, "Send to channels");
        ui.add_space(S4);

        let mut groups = {
            let profile = self.profile_store.profile();
            let profile = profile.read();
            profile.groups.entries.values().cloned().collect::<Vec<_>>()
        };
        groups.sort_by_key(|a| a.name.to_lowercase());

        let valid = groups
            .iter()
            .filter(|group| {
                camera_group_available(group)
                    && (self.route_mode != RouteMode::RtpLan
                        || group.protocol == GroupProtocol::StaticGroupKey)
            })
            .map(|group| group.id)
            .collect::<HashSet<_>>();
        if !self.streaming {
            self.selected_groups.retain(|id| valid.contains(id));
        }

        if groups.is_empty() {
            ui.label(
                RichText::new("No secure channels. Create one in Groups first.")
                    .size(FS)
                    .color(theme.text_muted),
            );
            return;
        }

        for group in groups {
            let rtp_group_ok = self.route_mode != RouteMode::RtpLan
                || group.protocol == GroupProtocol::StaticGroupKey;
            let available = camera_group_available(&group) && rtp_group_ok;
            let selected = self.selected_groups.contains(&group.id);
            let enabled = available && !self.streaming;
            let mut checked = selected;
            let response = ui.add_enabled(enabled, Checkbox::new(&mut checked, &group.name));

            if enabled && checked != selected {
                if checked {
                    self.selected_groups.insert(group.id);
                } else {
                    self.selected_groups.remove(&group.id);
                }
            }
            if !available {
                response.on_hover_text(if !group.enabled {
                    "This channel is disabled"
                } else if !rtp_group_ok {
                    "RTP LAN streaming requires an encrypted shared-key group"
                } else {
                    "This group has no encryption credentials"
                });
            }
        }
    }

    fn camera_source_controls(&mut self, ui: &mut Ui, theme: UiTheme) {
        #[cfg(target_os = "android")]
        {
            ComponentSelection::segmented_control(
                ui,
                theme,
                "camera_facing",
                &mut self.front,
                &[
                    Segment {
                        value: false,
                        icon: UiIcon::Camera,
                        label: "Back",
                    },
                    Segment {
                        value: true,
                        icon: UiIcon::Camera,
                        label: "Front",
                    },
                ],
            );
        }

        #[cfg(not(target_os = "android"))]
        {
            if self.device_list.is_empty() {
                ui.label(
                    RichText::new("No webcam found")
                        .size(FS)
                        .color(theme.text_muted),
                );

                return;
            }

            let current = self
                .device_list
                .get(self.device)
                .cloned()
                .unwrap_or_default();

            ComponentInputs::combo(
                ui,
                "camera_device",
                &current,
                InputWidth::Exact(220.0),
                theme,
                |ui| {
                    for (index, name) in self.device_list.iter().enumerate() {
                        ui.selectable_value(&mut self.device, index, name);
                    }
                },
            );
        }
    }

    fn start_streaming(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.codec.is_enabled() {
                log::error!(
                    "Cannot start camera stream: {} is disabled in this build",
                    self.codec.label()
                );
                return;
            }
            if self.selected_groups.is_empty() {
                return;
            }
            self.active_transport = self.route_mode.transport();
            self.active_codec = self.codec;
            self.streaming = true;

            if self.preview_open {
                self.preview_retry_after = None;
                self.preview_retry_attempts = 0;
                self.start_preview_decoder();
            }

            self.dispatcher
                .dispatch_camera(CameraInput::StartStreaming {
                    groups: self.selected_groups.iter().copied().collect(),
                    transport: self.active_transport,
                    codec: self.active_codec,
                    width: self.width as u32,
                    height: self.height as u32,
                    fps: self.fps as u32,
                    bitrate: self.bitrate.value() as u32,
                    iframe: self.quality.iframe() as u32,
                    front: self.front,

                    #[cfg(not(target_os = "android"))]
                    camera_device: self.device,
                });

            if self.stream_voice_mode != StreamVoiceMode::Off {
                self.start_stream_voice();
            }
        }
    }

    fn stop_streaming(&mut self) {
        self.streaming = false;
        self.stop_preview_decoder();
        if self.stream_voice_owned {
            self.voice.stop();
        }
        if let Some(mode) = self.stream_voice_previous_mode.take() {
            self.voice.set_mode(mode);
        }
        self.stream_voice_mode = StreamVoiceMode::Off;
        self.stream_voice_owned = false;
        self.stream_voice_message = None;

        #[cfg(not(target_arch = "wasm32"))]
        self.dispatcher.dispatch_camera(CameraInput::StopStreaming {
            transport: self.active_transport,
            codec: self.active_codec,
        });
    }

    #[cfg(target_os = "android")]
    fn device_uid(&self) -> String {
        self.profile_store.profile().read().identity.uid.clone()
    }

    fn start_preview_decoder(&mut self) {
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

    fn stop_preview_decoder(&mut self) {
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

    fn set_preview_texture(&mut self, ctx: &Context, frame: RgbaFrame) {
        let image = ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
        if let Some(texture) = self.preview_texture.as_mut() {
            texture.set(image, TextureOptions::LINEAR);
        } else {
            self.preview_texture =
                Some(ctx.load_texture("preview_stream", image, TextureOptions::LINEAR));
        }
    }

    fn push_camera_settings(&self) {
        #[cfg(target_os = "android")]
        configure_camera(
            self.fps,
            self.bitrate.value(),
            self.width,
            self.height,
            self.front,
            self.quality.iframe(),
            self.codec as i32,
        );
    }

    fn clamp_fps(&mut self) {
        self.max_fps = get_max_fps();

        if self.fps > self.max_fps {
            self.fps = self.max_fps;
        }
    }
}

fn camera_group_available(group: &Group) -> bool {
    group.enabled
}

fn stream_button(ui: &mut Ui, theme: UiTheme, label: &str, _color: Color32, enabled: bool) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 38.0));
    ComponentButtons::button(
        ui,
        ButtonSpec {
            rect,
            theme,
            label,
            id: Id::unique(("camera_stream", label)),
            variant: if label.contains("Stop") {
                ButtonVariant::Danger
            } else {
                ButtonVariant::Primary
            },
            content: ButtonContent::Text,
            enabled,
        },
    )
}
