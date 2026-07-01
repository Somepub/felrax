pub mod camera;
pub mod chat;
pub mod drawing_indicator;
pub mod feature_action_popup;
pub mod feature_selection_popup;
pub mod groups;
pub mod info;
pub mod marker_indicator;
pub mod marker_selection_popup;
pub mod menu_icons;
pub mod milsymbol;
pub mod plugins;
pub mod scale_bar;
pub mod settings_popup;
pub mod smart_sidebar;
pub mod tile_switch;
pub mod toast;

pub use camera::CameraFeedPanel;
pub use chat::Chat;
pub use drawing_indicator::DrawingIndicator;
use eframe::egui::Frame;
pub use feature_action_popup::FeatureActionPopup;
pub use feature_selection_popup::FeatureSelectionPopup;
pub use groups::{GroupsPanel, GroupsSidebar};
pub use info::Info;
pub use marker_indicator::MarkerIndicator;
pub use marker_selection_popup::MarkerSelectionPopup;
pub use menu_icons::MenuIcons;
use parking_lot::RwLock;
pub use plugins::Plugins;
pub use scale_bar::ScaleBar;
pub use settings_popup::SettingsPopup;
use std::sync::Arc;

pub use tile_switch::TileSwitch;
//pub use toast::Toast;

pub fn get_main_frame() -> Frame {
    #[cfg(target_os = "android")]
    {
        use eframe::egui::Margin;
        use felrax_core::util::orientation::is_landscape;

        Frame::NONE.inner_margin(if is_landscape() {
            Margin {
                top: 32,
                bottom: 0,
                left: 0,
                right: 48,
            }
        } else {
            Margin {
                top: 32,
                bottom: 58,
                left: 0,
                right: 0,
            }
        })
    }

    #[cfg(not(target_os = "android"))]
    {
        Frame::NONE
    }
}

pub fn get_top_margin() -> f32 {
    #[cfg(target_os = "android")]
    {
        48.0
    }
    #[cfg(not(target_os = "android"))]
    {
        16.0
    }
}

pub fn safe_insets() -> (f32, f32, f32, f32) {
    #[cfg(target_os = "android")]
    {
        use felrax_core::util::orientation::is_landscape;
        if is_landscape() {
            (32.0, 0.0, 0.0, 48.0)
        } else {
            (32.0, 58.0, 0.0, 0.0)
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        (0.0, 0.0, 0.0, 0.0)
    }
}

#[derive(Clone)]
pub struct UiState {
    pub show_camera_feed: bool,
    pub camera_sending: bool,
    pub stream_mode: u8, // 0=Local (RTP/UDP), 1=Public (IROH/QUIC)
    pub show_tiles_overlay: bool,
    pub show_draw_selection: bool,
    pub show_marker_selection: bool,
    pub show_feature_action: bool,
    pub show_plugins_selection: bool,
    pub show_settings: bool,
    pub show_groups: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(PartialEq)]
pub enum Panel {
    Camera,
    Marker,
    Tiles,
    Drawer,
    Plugins,
    Settings,
    Groups,
}

pub type UiStateHandle = Arc<RwLock<UiState>>;

impl UiState {
    pub fn new() -> Self {
        Self {
            show_camera_feed: false,
            camera_sending: false,
            stream_mode: 1,
            show_tiles_overlay: false,
            show_draw_selection: false,
            show_marker_selection: false,
            show_feature_action: false,
            show_plugins_selection: false,
            show_settings: false,
            show_groups: false,
        }
    }

    pub fn toggle_panel(&mut self, panel: Panel) {
        let was_open = match panel {
            Panel::Camera => self.show_camera_feed,
            Panel::Marker => self.show_marker_selection,
            Panel::Tiles => self.show_tiles_overlay,
            Panel::Drawer => self.show_draw_selection,
            Panel::Plugins => self.show_plugins_selection,
            Panel::Settings => self.show_settings,
            Panel::Groups => self.show_groups,
        };

        self.show_camera_feed = false;
        self.show_marker_selection = false;
        self.show_tiles_overlay = false;
        self.show_draw_selection = false;
        self.show_plugins_selection = false;
        self.show_settings = false;
        self.show_groups = false;

        if !was_open {
            match panel {
                Panel::Camera => self.show_camera_feed = true,
                Panel::Marker => self.show_marker_selection = true,
                Panel::Tiles => self.show_tiles_overlay = true,
                Panel::Drawer => self.show_draw_selection = true,
                Panel::Plugins => self.show_plugins_selection = true,
                Panel::Settings => self.show_settings = true,
                Panel::Groups => self.show_groups = true,
            }
        }
    }
}
