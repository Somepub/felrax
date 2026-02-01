use eframe::egui::{Align2, Ui, Window};
use felrax_core::plugin::discover::{DiscoveredPlugin, PluginDiscovery};

use crate::components::UiStateHandle;
use crate::storage::AppStorage;

pub struct Plugins {
    plugins: Vec<DiscoveredPlugin>,
    menu_state: UiStateHandle,
}

impl Plugins {
    pub fn new(menu_state: UiStateHandle, storage: &AppStorage) -> Self {
        let plugins = PluginDiscovery::discover_plugins();

        Self {
            plugins,
            menu_state,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, storage: &mut AppStorage) {
        if !self.menu_state.read().show_plugins_selection {
            return;
        }

        Window::new("Plugins")
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                if ui.button("Refresh").clicked() {
                    self.plugins = PluginDiscovery::discover_plugins();
                }

                if ui.button("✕ Cancel").clicked() {
                    self.menu_state.write().show_plugins_selection = false;
                }

                ui.separator();

                if self.plugins.is_empty() {
                    ui.label("No plugins installed.");
                    return;
                }

                for plugin in &self.plugins {
                    let mut checked = storage.is_plugin_enabled(&plugin.id);

                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut checked, "").changed() {
                                if checked {
                                    PluginDiscovery::start_plugin(plugin);
                                    storage.enable_plugin(plugin.id.clone());
                                } else {
                                    PluginDiscovery::stop_plugin(plugin);
                                    storage.disable_plugin(&plugin.id);
                                }
                            }

                            ui.vertical(|ui| {
                                ui.label(&plugin.name.to_string());
                            });
                        });
                    });
                }
            });
    }
}
