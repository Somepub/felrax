//! Runtime state types and access for the Felrax UI.

use parking_lot::RwLock;
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) struct UiSessionState {
    pub enabled_plugins: HashSet<String>,
    pub disabled_plugins: HashSet<String>,
    pub settings_open_sections: u8,
}

impl Default for UiSessionState {
    fn default() -> Self {
        Self {
            enabled_plugins: HashSet::new(),
            disabled_plugins: HashSet::new(),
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
/// A top-level panel that can be opened in the Felrax UI.
pub enum Panel {
    /// Symbol placement and marker tools.
    Marker,
    /// Camera feed controls.
    Camera,
    /// Map tile source and cache controls.
    Tiles,
    /// Plugin selection and management.
    Plugins,
    /// Server connections and configuration.
    Servers,
    /// Group membership and chat.
    Groups,
    /// Runtime notifications.
    Notifications,
    /// Application preferences.
    Settings,
    /// Details for the selected map object.
    ObjectInfo,
    /// Map object layer visibility and management.
    MapObjects,
    /// Location-based tasks.
    Tasks,
    /// Network connection and traffic state.
    NetworkMonitor,
    /// Runtime power and resource metrics.
    PowerProfiler,
    /// Saved routes and track history.
    Routes,
    /// Application information.
    About,
    /// Built-in help and troubleshooting.
    Codex,
}

/// Visibility and unread state for the Felrax UI panels.
#[derive(Clone, Debug)]
pub struct UiState {
    /// Whether the marker selection panel is open.
    pub show_marker_selection: bool,
    /// Whether the drawing tool selection panel is open.
    pub show_draw_selection: bool,
    /// Whether the camera feed panel is open.
    pub show_camera_feed: bool,
    /// Whether the UI should open the image capture flow.
    pub image_capture_requested: bool,
    /// Whether the tile source overlay is open.
    pub show_tiles_overlay: bool,
    /// Whether the plugin panel is open.
    pub show_plugins_selection: bool,
    /// Whether the server panel is open.
    pub show_servers_selection: bool,
    /// Whether the groups panel is open.
    pub show_groups: bool,
    /// Whether the notifications panel is open.
    pub show_notifications: bool,
    /// Whether the settings panel is open.
    pub show_settings: bool,
    /// Whether selected object details are open.
    pub show_object_info: bool,
    /// Whether map object layer controls are open.
    pub show_map_objects: bool,
    /// Whether the task panel is open.
    pub show_tasks: bool,
    /// Whether the network monitor is open.
    pub show_network_monitor: bool,
    /// Whether the power profiler is open.
    pub show_power_profiler: bool,
    /// Whether route and track history controls are open.
    pub show_routes: bool,
    /// Whether the application information panel is open.
    pub show_about: bool,
    /// Whether the help and troubleshooting panel is open.
    pub show_codex: bool,
    /// Whether closing help should return to the panel that opened it.
    pub return_to_codex_when_closed: bool,
    /// Number of unread group notifications.
    pub unread_group_notifications: usize,
    /// Number of unread non-group notifications.
    pub unread_notifications: usize,
}

/// Shared, lock-protected state for panels hosted by [`FelraxUi`](super::app::FelraxUi).
pub type UiStateHandle = Arc<RwLock<UiState>>;

impl Default for UiState {
    fn default() -> Self {
        Self::new()
    }
}

impl UiState {
    /// Create a state value with every panel closed and no unread notifications.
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
            show_tasks: false,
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

    /// Return the open panel, following the UI's fixed panel priority if flags overlap.
    pub fn active_panel(&self) -> Option<Panel> {
        if self.show_marker_selection || self.show_draw_selection {
            return Some(Panel::Marker);
        } else if self.show_camera_feed {
            return Some(Panel::Camera);
        } else if self.show_tiles_overlay {
            return Some(Panel::Tiles);
        } else if self.show_plugins_selection {
            return Some(Panel::Plugins);
        } else if self.show_servers_selection {
            return Some(Panel::Servers);
        } else if self.show_groups {
            return Some(Panel::Groups);
        } else if self.show_notifications {
            return Some(Panel::Notifications);
        } else if self.show_settings {
            return Some(Panel::Settings);
        } else if self.show_object_info {
            return Some(Panel::ObjectInfo);
        } else if self.show_tasks {
            return Some(Panel::Tasks);
        } else if self.show_map_objects {
            return Some(Panel::MapObjects);
        } else if self.show_network_monitor {
            return Some(Panel::NetworkMonitor);
        }
        if self.show_power_profiler {
            return Some(Panel::PowerProfiler);
        }
        if self.show_routes {
            return Some(Panel::Routes);
        } else if self.show_about {
            return Some(Panel::About);
        } else if self.show_codex {
            return Some(Panel::Codex);
        }
        None
    }

    /// Return whether `panel` is the active panel.
    pub fn is_open(&self, panel: Panel) -> bool {
        self.active_panel() == Some(panel)
    }

    /// Toggle `panel`, closing it when active and opening it otherwise.
    pub fn toggle_panel(&mut self, panel: Panel) {
        if self.is_open(panel) {
            self.close_panel(panel);
        } else {
            self.open_panel(panel);
        }
    }

    /// Open `panel` and close all other panels.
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
            Panel::Tasks => {
                self.show_tasks = true;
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

    /// Close `panel` and clear any related sub-panel flags.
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
            Panel::Tasks => {
                self.show_tasks = false;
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

    /// Close every panel.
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
        self.show_tasks = false;
        self.show_network_monitor = false;
        self.show_power_profiler = false;
        self.show_routes = false;
        self.show_about = false;
        self.show_codex = false;
    }
}
