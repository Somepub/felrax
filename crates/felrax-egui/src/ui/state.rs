use parking_lot::RwLock;
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) struct UiSessionState {
    pub enabled_plugins: HashSet<String>,
    pub disabled_plugins: HashSet<String>,
    pub deleted_feature_uids: HashSet<String>,
    pub settings_open_sections: u8,
}

impl Default for UiSessionState {
    fn default() -> Self {
        Self {
            enabled_plugins: HashSet::new(),
            disabled_plugins: HashSet::new(),
            deleted_feature_uids: HashSet::new(),
            settings_open_sections: 0b0000_0011,
        }
    }
}

impl UiSessionState {
    pub fn is_plugin_enabled(&self, id: &str) -> bool {
        self.enabled_plugins.contains(id)
    }

    pub fn enable_plugin(&mut self, id: String) {
        self.disabled_plugins.remove(&id);
        self.enabled_plugins.insert(id);
    }

    pub fn disable_plugin(&mut self, id: &str) {
        self.enabled_plugins.remove(id);
        self.disabled_plugins.insert(id.to_owned());
    }

    pub fn disabled_plugin_ids(&self) -> Vec<String> {
        self.disabled_plugins.iter().cloned().collect()
    }

    pub fn plugin_has_saved_choice(&self, id: &str) -> bool {
        self.enabled_plugins.contains(id) || self.disabled_plugins.contains(id)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Panel {
    Marker,
    Camera,
    Tiles,
    Plugins,
    Servers,
    Groups,
    Notifications,
    Settings,
    ObjectInfo,
    MapObjects,
    NetworkMonitor,
    PowerProfiler,
    Routes,
    About,
    Codex,
}

#[derive(Clone, Debug)]
pub struct UiState {
    pub show_marker_selection: bool,
    pub show_draw_selection: bool,
    pub show_camera_feed: bool,
    pub image_capture_requested: bool,
    pub show_tiles_overlay: bool,
    pub show_plugins_selection: bool,
    pub show_servers_selection: bool,
    pub show_groups: bool,
    pub show_notifications: bool,
    pub show_settings: bool,
    pub show_object_info: bool,
    pub show_map_objects: bool,
    pub show_network_monitor: bool,
    pub show_power_profiler: bool,
    pub show_routes: bool,
    pub show_about: bool,
    pub show_codex: bool,
    pub return_to_codex_when_closed: bool,
    pub unread_group_notifications: usize,
    pub unread_notifications: usize,
}

pub type UiStateHandle = Arc<RwLock<UiState>>;

impl Default for UiState {
    fn default() -> Self {
        Self::new()
    }
}

impl UiState {
    pub fn new() -> Self {
        Self {
            show_marker_selection: false,
            show_draw_selection: false,
            show_camera_feed: false,
            image_capture_requested: false,
            show_tiles_overlay: false,
            show_plugins_selection: false,
            show_servers_selection: false,
            show_groups: false,
            show_notifications: false,
            show_settings: false,
            show_object_info: false,
            show_map_objects: false,
            show_network_monitor: false,
            show_power_profiler: false,
            show_routes: false,
            show_about: false,
            show_codex: false,
            return_to_codex_when_closed: false,
            unread_group_notifications: 0,
            unread_notifications: 0,
        }
    }

    pub fn active_panel(&self) -> Option<Panel> {
        if self.show_marker_selection || self.show_draw_selection {
            Some(Panel::Marker)
        } else if self.show_camera_feed {
            Some(Panel::Camera)
        } else if self.show_tiles_overlay {
            Some(Panel::Tiles)
        } else if self.show_plugins_selection {
            Some(Panel::Plugins)
        } else if self.show_servers_selection {
            Some(Panel::Servers)
        } else if self.show_groups {
            Some(Panel::Groups)
        } else if self.show_notifications {
            Some(Panel::Notifications)
        } else if self.show_settings {
            Some(Panel::Settings)
        } else if self.show_object_info {
            Some(Panel::ObjectInfo)
        } else if self.show_map_objects {
            Some(Panel::MapObjects)
        } else if self.show_network_monitor {
            Some(Panel::NetworkMonitor)
        } else if self.show_power_profiler {
            Some(Panel::PowerProfiler)
        } else if self.show_routes {
            Some(Panel::Routes)
        } else if self.show_about {
            Some(Panel::About)
        } else if self.show_codex {
            Some(Panel::Codex)
        } else {
            None
        }
    }

    pub fn is_open(&self, panel: Panel) -> bool {
        self.active_panel() == Some(panel)
    }

    pub fn toggle_panel(&mut self, panel: Panel) {
        if self.is_open(panel) {
            self.close_panel(panel);
        } else {
            self.open_panel(panel);
        }
    }

    pub fn open_panel(&mut self, panel: Panel) {
        self.return_to_codex_when_closed = false;
        self.close_all();

        match panel {
            Panel::Marker => {
                self.show_marker_selection = true;
            }
            Panel::Camera => {
                self.show_camera_feed = true;
            }
            Panel::Tiles => {
                self.show_tiles_overlay = true;
            }
            Panel::Plugins => {
                self.show_plugins_selection = true;
            }
            Panel::Servers => {
                self.show_servers_selection = true;
            }
            Panel::Groups => {
                self.show_groups = true;
            }
            Panel::Notifications => {
                self.show_notifications = true;
            }
            Panel::Settings => {
                self.show_settings = true;
            }
            Panel::ObjectInfo => {
                self.show_object_info = true;
            }
            Panel::MapObjects => {
                self.show_map_objects = true;
            }
            Panel::NetworkMonitor => {
                self.show_network_monitor = true;
            }
            Panel::PowerProfiler => {
                self.show_power_profiler = true;
            }
            Panel::Routes => {
                self.show_routes = true;
            }
            Panel::About => self.show_about = true,
            Panel::Codex => self.show_codex = true,
        }
    }

    pub fn close_panel(&mut self, panel: Panel) {
        match panel {
            Panel::Marker => {
                self.show_marker_selection = false;
                self.show_draw_selection = false;
            }
            Panel::Camera => {
                self.show_camera_feed = false;
            }
            Panel::Tiles => {
                self.show_tiles_overlay = false;
            }
            Panel::Plugins => {
                self.show_plugins_selection = false;
            }
            Panel::Servers => {
                self.show_servers_selection = false;
            }
            Panel::Groups => {
                self.show_groups = false;
            }
            Panel::Notifications => {
                self.show_notifications = false;
            }
            Panel::Settings => {
                self.show_settings = false;
            }
            Panel::ObjectInfo => {
                self.show_object_info = false;
            }
            Panel::MapObjects => {
                self.show_map_objects = false;
            }
            Panel::NetworkMonitor => {
                self.show_network_monitor = false;
            }
            Panel::PowerProfiler => {
                self.show_power_profiler = false;
            }
            Panel::Routes => {
                self.show_routes = false;
            }
            Panel::About => self.show_about = false,
            Panel::Codex => self.show_codex = false,
        }
    }

    pub fn close_all(&mut self) {
        self.show_marker_selection = false;
        self.show_draw_selection = false;
        self.show_camera_feed = false;
        self.image_capture_requested = false;
        self.show_tiles_overlay = false;
        self.show_plugins_selection = false;
        self.show_servers_selection = false;
        self.show_groups = false;
        self.show_notifications = false;
        self.show_settings = false;
        self.show_object_info = false;
        self.show_map_objects = false;
        self.show_network_monitor = false;
        self.show_power_profiler = false;
        self.show_routes = false;
        self.show_about = false;
        self.show_codex = false;
    }
}
