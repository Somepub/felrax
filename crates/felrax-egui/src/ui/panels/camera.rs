//! Camera panel for streaming, watching, and image capture.

mod image_capture;
mod preview;
pub mod receive;
mod streaming;

use crate::ui::{
    components::{
        ButtonContent, ButtonSpec, ButtonVariant, ComponentButtons, ComponentPanelControls,
        PanelControlItem, PanelShell, Segment, UiIcon, UiTheme,
    },
    state::UiStateHandle,
};
use eframe::egui::{Color32, Context, Id, TextureHandle, Ui, vec2};
use felrax_core::{
    camera::{VideoCodec, get_max_fps},
    dispatcher::DispatcherHandle,
    felrax_message::{ImageFeature, StreamTransport},
    group::GroupId,
    map::{MapStateHandle, MarkerStateHandle},
    profile::ProfileStoreHandle,
};
use receive::{RgbaFrame, StreamPanel};
use std::{cell::Cell, collections::HashSet};
use web_time::Instant;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use felrax_core::camera::desktop::{capture_error, list_cameras};

#[cfg(target_os = "android")]
use felrax_core::camera::android_preview_refresh_generation;

#[cfg(target_os = "android")]
use std::sync::{Arc, atomic::AtomicBool};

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

    streaming: bool,
    preview_open: bool,
    preview_frames: Option<crossbeam_channel::Receiver<RgbaFrame>>,
    preview_retry_after: Option<Instant>,
    preview_retry_attempts: u8,
    #[cfg(target_os = "android")]
    preview_stop: Option<Arc<AtomicBool>>,
    #[cfg(target_os = "android")]
    preview_refresh_generation: u64,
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
        menu_state: UiStateHandle,
        map_state: MapStateHandle,
        marker_meta: MarkerStateHandle,
    ) -> Self {
        Self {
            receive: StreamPanel::new(),
            dispatcher,
            profile_store,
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

            streaming: false,
            preview_open: true,
            preview_frames: None,
            preview_retry_after: None,
            preview_retry_attempts: 0,
            #[cfg(target_os = "android")]
            preview_stop: None,
            #[cfg(target_os = "android")]
            preview_refresh_generation: android_preview_refresh_generation(),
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

        if response.close_clicked {
            if self.image_capture_active {
                self.cancel_image_capture();
            }
            self.menu_state.write().show_camera_feed = false;
            self.receive.set_watching(false);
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
