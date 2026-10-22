pub mod receive;

use crate::ui::components::tokens::*;
use crate::ui::{
    components::{
        ButtonContent, ButtonVariant, ComponentButtons, ComponentInputs, ComponentLayout,
        ComponentPanelControls, ComponentRows, ComponentSelection, InputWidth, PanelControlItem,
        PanelShell, SectionHeader, Segment, UiIcon, UiTheme,
    },
    state::UiStateHandle,
};
use eframe::egui::{
    Color32, ColorImage, Context, Id, RichText, TextureHandle, TextureOptions, Ui, vec2,
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::StreamTransport,
    group::{Group, GroupId},
    map::{CameraInput, MapStateHandle},
    profile::ProfileStoreHandle,
};
use receive::{RgbaFrame, StreamPanel, decode_loop_software};
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub type CameraFeedPanel = CameraPanel;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CameraTab {
    Stream,
    Watch,
}

impl CameraTab {
    const CONTROLS: [PanelControlItem<Self>; 2] = [
        PanelControlItem {
            value: Self::Stream,
            icon: UiIcon::Camera,
            label: "Stream",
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
            Self::Watch => "Watch incoming streams",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RouteMode {
    Public,
    Local,
}

impl RouteMode {
    const SEGMENTS: [Segment<Self>; 2] = [
        Segment {
            value: Self::Public,
            icon: UiIcon::NetworkWeb,
            label: "Public",
        },
        Segment {
            value: Self::Local,
            icon: UiIcon::Local,
            label: "Local",
        },
    ];

    fn transport(self) -> StreamTransport {
        match self {
            Self::Public => StreamTransport::Iroh,
            Self::Local => StreamTransport::RtpUdp,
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
    menu_state: UiStateHandle,
    map_state: MapStateHandle,

    fps: i32,
    width: i32,
    height: i32,
    front: bool,
    max_fps: i32,

    bitrate: BitratePreset,
    quality: QualityPreset,
    tab: CameraTab,
    route_mode: RouteMode,
    selected_groups: HashSet<GroupId>,

    streaming: bool,
    preview_open: bool,
    preview_frames: Option<crossbeam_channel::Receiver<RgbaFrame>>,
    preview_stop: Option<Arc<AtomicBool>>,
    preview_texture: Option<TextureHandle>,

    #[cfg(not(target_os = "android"))]
    device: usize,

    #[cfg(not(target_os = "android"))]
    device_list: Vec<String>,
}

impl CameraPanel {
    pub fn new(
        dispatcher: DispatcherHandle,
        profile_store: ProfileStoreHandle,
        menu_state: UiStateHandle,
        map_state: MapStateHandle,
    ) -> Self {
        Self {
            receive: StreamPanel::new(),
            dispatcher,
            profile_store,
            menu_state,
            map_state,

            fps: 30,
            width: 640,
            height: 480,
            front: false,
            max_fps: felrax_core::camera::get_max_fps(),

            bitrate: BitratePreset::High,
            quality: QualityPreset::Speed,
            tab: CameraTab::Stream,
            route_mode: RouteMode::Public,
            selected_groups: HashSet::new(),

            streaming: false,
            preview_open: true,
            preview_frames: None,
            preview_stop: None,
            preview_texture: None,

            #[cfg(not(target_os = "android"))]
            device: 0,

            #[cfg(not(target_os = "android"))]
            device_list: Vec::new(),
        }
    }

    pub fn poll_preview(&mut self, ctx: &Context) -> bool {
        let mut changed = false;

        if let Some(ref frames) = self.preview_frames {
            let mut last = None;

            while let Ok(frame) = frames.try_recv() {
                last = Some(frame);
            }

            if let Some(frame) = last {
                self.preview_texture = Some(ctx.load_texture(
                    "preview_stream",
                    ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba),
                    TextureOptions::LINEAR,
                ));

                changed = true;
            }
        }

        changed
    }

    pub fn should_schedule_video_repaint(&self) -> bool {
        if !self.menu_state.read().show_camera_feed {
            return false;
        }

        match self.tab {
            CameraTab::Stream => self.preview_frames.is_some(),
            CameraTab::Watch => self.receive.has_active_viewers(),
        }
    }

    pub fn poll_network_events(&mut self) {
        self.receive.poll_network_events(&self.map_state);
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().show_camera_feed {
            return;
        }

        self.push_camera_settings();
        self.clamp_fps();

        let current_tab = self.tab;
        let shell = PanelShell::new("camera_feed_panel")
            .title("Camera Feed")
            .subtitle(current_tab.subtitle())
            .icon(UiIcon::Camera);

        let tab = Cell::new(current_tab);
        let mut toggle_stream = false;
        let response = if current_tab == CameraTab::Stream {
            let streaming = self.streaming;
            let can_start = streaming || !self.selected_groups.is_empty();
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
                    if !streaming && !can_start {
                        ui.add_space(S4);
                        ui.label(
                            RichText::new("Select at least one channel to start streaming.")
                                .size(FS)
                                .color(theme.text_muted),
                        );
                    }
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

        if toggle_stream {
            if self.streaming {
                self.stop_streaming();
            } else {
                self.start_streaming();
            }
        }

        if response.close_clicked {
            self.menu_state.write().show_camera_feed = false;
        }
    }

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme, tab: CameraTab) {
        match tab {
            CameraTab::Stream => self.stream_body(ui, theme),
            CameraTab::Watch => {
                let own_uid = self.profile_store.profile().read().identity.uid.clone();
                self.receive.show(ui, &own_uid);
            }
        }
    }

    fn stream_body(&mut self, ui: &mut Ui, theme: UiTheme) {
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

            ComponentLayout::section_title(ui, theme, "Mode");
            ui.add_space(S6);

            ComponentSelection::segmented_control(
                ui,
                theme,
                "camera_route_mode",
                &mut self.route_mode,
                &RouteMode::SEGMENTS,
            );

            ui.add_space(S14);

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
        });

        if self.streaming {
            self.preview_section(ui, theme);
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
        groups.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

        let valid = groups
            .iter()
            .filter(|group| camera_group_available(group))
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
            let available = camera_group_available(&group);
            let selected = self.selected_groups.contains(&group.id);
            let enabled = available && !self.streaming;
            let mut checked = selected;
            let response = ui.add_enabled(
                enabled,
                eframe::egui::Checkbox::new(&mut checked, &group.name),
            );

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
                self.device_list = felrax_core::camera::desktop::list_cameras();
            }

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

    fn preview_section(&mut self, ui: &mut Ui, theme: UiTheme) {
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

            ui.ctx().request_repaint();
        } else if self.preview_frames.is_some() {
            ui.label(
                RichText::new("Waiting for frames...")
                    .size(11.0)
                    .color(theme.text_muted),
            );

            ui.ctx().request_repaint();
        }
    }

    fn start_streaming(&mut self) {
        if self.selected_groups.is_empty() {
            return;
        }
        self.streaming = true;

        if self.preview_open {
            self.start_preview_decoder();
        }

        self.dispatcher
            .dispatch_camera(CameraInput::StartStreaming {
                groups: self.selected_groups.iter().copied().collect(),
                transport: self.route_mode.transport(),
                width: self.width as u32,
                height: self.height as u32,
                fps: self.fps as u32,
                bitrate: self.bitrate.value() as u32,
                iframe: self.quality.iframe() as u32,
                front: self.front,

                #[cfg(not(target_os = "android"))]
                camera_device: self.device,
            });
    }

    fn stop_streaming(&mut self) {
        self.streaming = false;
        self.stop_preview_decoder();

        self.dispatcher.dispatch_camera(CameraInput::StopStreaming {
            transport: self.route_mode.transport(),
        });
    }

    fn device_uid(&self) -> String {
        self.profile_store.profile().read().identity.uid.clone()
    }

    fn start_preview_decoder(&mut self) {
        if let Some(ref stop) = self.preview_stop {
            stop.store(false, Ordering::SeqCst);
        }

        let device_uid = self.device_uid();
        let nal_rx = felrax_core::camera::start_preview();
        let (frame_tx, frame_rx) = crossbeam_channel::bounded::<RgbaFrame>(3);
        let stop = Arc::new(AtomicBool::new(true));
        let uid = format!("preview-{device_uid}");
        let thread_stop = stop.clone();
        let decoder_frame_rx = frame_rx.clone();

        std::thread::spawn(move || {
            decode_loop_software(nal_rx, frame_tx, decoder_frame_rx, &uid, thread_stop);
        });

        self.preview_frames = Some(frame_rx);
        self.preview_stop = Some(stop);
    }

    fn stop_preview_decoder(&mut self) {
        if let Some(ref stop) = self.preview_stop {
            stop.store(false, Ordering::SeqCst);
        }

        self.preview_frames = None;
        self.preview_stop = None;
        self.preview_texture = None;

        felrax_core::camera::stop_preview();
    }

    fn push_camera_settings(&self) {
        #[cfg(target_os = "android")]
        felrax_core::camera::android::configure_camera(
            self.fps,
            self.bitrate.value(),
            self.width,
            self.height,
            self.front,
            self.quality.iframe(),
        );
    }

    fn clamp_fps(&mut self) {
        self.max_fps = felrax_core::camera::get_max_fps();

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
        rect,
        theme,
        label,
        Id::new(("camera_stream", label)),
        if label.contains("Stop") {
            ButtonVariant::Danger
        } else {
            ButtonVariant::Primary
        },
        ButtonContent::Text,
        enabled,
    )
}
