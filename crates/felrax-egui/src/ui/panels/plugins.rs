//! Plugin management panel for installed and embedded plugins.

mod rows;

use super::servers::servers_tabs;
use crate::{
    ui::{
        components::{
            ComponentDisplay, EmptyStateContent, PanelShell, UiIcon, UiTheme,
            tokens::{F10, S4, S8, S14, S18},
        },
        state::{UiSessionState, UiStateHandle},
        toast::{Toast, Toasts},
        widgets::{Confirmation, ConfirmationResult},
    },
    ui_runtime::UiRuntime,
};
use eframe::egui::{Align2, FontId, Sense, Ui, vec2};
use felrax_core::{
    platform::{
        plugins::{InstalledPlugin, PluginManager},
        try_get_platform_context,
    },
    plugin::{PluginCommand, PluginManagedPlugin, PluginManagedState, capability},
    profile::TakServerProtocol,
    tak::TakServerImport,
};
use rows::{
    PluginRowAction, is_embedded_plugin, managed_plugin_enabled, managed_plugin_row, plugin_row,
    web_plugin_row,
};
use std::cell::Cell;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::Receiver;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PluginsPanelTab {
    Plugins,
    FelraxServers,
    TakServers,
}

pub struct PluginsPanel {
    pub(super) plugins: Vec<InstalledPlugin>,
    pub(super) menu_state: UiStateHandle,
    pub(super) pending_uninstall: Option<InstalledPlugin>,
    pub(super) pending_managed_uninstall: Option<PluginManagedPlugin>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) known_plugin_ids: std::collections::BTreeSet<String>,
    #[cfg(not(target_arch = "wasm32"))]
    discovery_rx: Receiver<Vec<InstalledPlugin>>,
    pub(super) tab: PluginsPanelTab,
    pub(super) felrax_server_name: String,
    pub(super) felrax_server_endpoint: String,
    pub(super) editing_felrax_server_id: Option<String>,
    pub(super) edit_felrax_server_name: String,
    pub(super) edit_felrax_server_endpoint: String,
    pub(super) tak_server_name: String,
    pub(super) tak_server_host: String,
    pub(super) tak_server_port: String,
    pub(super) tak_server_api_port: String,
    pub(super) tak_server_protocol: TakServerProtocol,
    pub(super) tak_server_certificate_package_name: Option<String>,
    pub(super) tak_server_verify_name: String,
    pub(super) tak_server_client_certificate_pem: Option<String>,
    pub(super) tak_server_client_private_key_pem: Option<String>,
    pub(super) tak_server_ca_certificate_pem: Option<String>,
    pub(super) tak_server_callsign: String,
    pub(super) tak_server_package_password: String,
    pub(super) tak_server_imports: Vec<TakServerImport>,
    pub(super) tak_server_import_index: usize,
    pub(super) editing_server_id: Option<String>,
    pub(super) edit_tak_server_name: String,
    pub(super) edit_tak_server_host: String,
    pub(super) edit_tak_server_port: String,
    pub(super) edit_tak_server_api_port: String,
    pub(super) edit_tak_server_protocol: TakServerProtocol,
    pub(super) edit_tak_server_verify_name: String,
    pub(super) edit_tak_server_callsign: String,
    #[cfg(target_os = "android")]
    pub(super) tak_import_pending: bool,
    #[cfg(target_arch = "wasm32")]
    pub(super) tak_browser_import_result: Option<super::BrowserTakImportReceiver>,
}

impl PluginsPanel {
    pub fn new(menu_state: UiStateHandle, plugins: Vec<InstalledPlugin>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let known_plugin_ids = plugins.iter().map(|plugin| plugin.id.clone()).collect();
        #[cfg(not(target_arch = "wasm32"))]
        let (discovery_tx, discovery_rx) = std::sync::mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(error) = std::thread::Builder::new()
            .name("felrax-plugin-discovery".to_owned())
            .spawn(move || {
                loop {
                    if discovery_tx.send(PluginManager::discover()).is_err() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(5));
                }
            })
        {
            log::error!("Unable to start plugin discovery worker: {error}");
        }
        Self {
            plugins,
            menu_state,
            pending_uninstall: None,
            pending_managed_uninstall: None,
            #[cfg(not(target_arch = "wasm32"))]
            known_plugin_ids,
            #[cfg(not(target_arch = "wasm32"))]
            discovery_rx,
            tab: PluginsPanelTab::FelraxServers,
            felrax_server_name: String::new(),
            felrax_server_endpoint: String::new(),
            editing_felrax_server_id: None,
            edit_felrax_server_name: String::new(),
            edit_felrax_server_endpoint: String::new(),
            tak_server_name: String::new(),
            tak_server_host: String::new(),
            tak_server_port: "8089".to_owned(),
            tak_server_api_port: String::new(),
            tak_server_protocol: TakServerProtocol::Ssl,
            tak_server_certificate_package_name: None,
            tak_server_verify_name: String::new(),
            tak_server_client_certificate_pem: None,
            tak_server_client_private_key_pem: None,
            tak_server_ca_certificate_pem: None,
            tak_server_callsign: String::new(),
            tak_server_package_password: "atakatak".to_owned(),
            tak_server_imports: Vec::new(),
            tak_server_import_index: 0,
            editing_server_id: None,
            edit_tak_server_name: String::new(),
            edit_tak_server_host: String::new(),
            edit_tak_server_port: String::new(),
            edit_tak_server_api_port: String::new(),
            edit_tak_server_protocol: TakServerProtocol::Ssl,
            edit_tak_server_verify_name: String::new(),
            edit_tak_server_callsign: String::new(),
            #[cfg(target_os = "android")]
            tak_import_pending: false,
            #[cfg(target_arch = "wasm32")]
            tak_browser_import_result: None,
        }
    }

    pub fn refresh_development(&mut self, storage: &mut UiSessionState) {
        #[cfg(not(target_arch = "wasm32"))]
        let mut latest_plugins = None;
        #[cfg(not(target_arch = "wasm32"))]
        while let Ok(plugins) = self.discovery_rx.try_recv() {
            latest_plugins = Some(plugins);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let Some(plugins) = latest_plugins else {
            return;
        };
        #[cfg(target_arch = "wasm32")]
        {
            let _ = storage;
        }
        #[cfg(not(target_arch = "wasm32"))]
        for plugin in plugins.iter().filter(|plugin| plugin.development) {
            let first_seen = self.known_plugin_ids.insert(plugin.id.clone());
            if first_seen {
                log::info!(
                    "refresh_development first saw plugin id={} has_saved_choice={} enabled={}",
                    plugin.id,
                    storage.plugin_has_saved_choice(&plugin.id),
                    storage.is_plugin_enabled(&plugin.id)
                );
            }
            if first_seen && !storage.plugin_has_saved_choice(&plugin.id) {
                storage.enable_plugin(plugin.id.clone());
            }
            if first_seen && storage.is_plugin_enabled(&plugin.id) {
                match PluginManager::activate_development(plugin) {
                    Ok(()) => {}
                    Err(error) => log::error!(
                        "Failed to activate development plugin {}: {error}",
                        plugin.id
                    ),
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.plugins = plugins;
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        storage: &mut UiSessionState,
        toasts: &mut Toasts,
        runtime: &UiRuntime,
    ) {
        let servers_only = self.menu_state.read().show_servers_selection;
        let plugins_only = self.menu_state.read().show_plugins_selection;
        if !servers_only && !plugins_only {
            return;
        }

        let platform = try_get_platform_context();
        let hosted = platform
            .as_ref()
            .is_some_and(|context| context.profile_store.is_hosted_view());
        let managed_plugins = platform
            .as_ref()
            .filter(|_| hosted)
            .map(|context| context.plugins.managed_plugins())
            .unwrap_or_default();
        let web_plugins = platform
            .as_ref()
            .filter(|_| !hosted)
            .map(|context| context.plugins.registered_plugins())
            .unwrap_or_default();
        let transport_active = platform
            .as_ref()
            .is_some_and(|context| context.network.transport_status().active_transports > 0);
        let embedded_managed = managed_plugins
            .iter()
            .filter(|plugin| is_embedded_plugin(plugin))
            .cloned()
            .collect::<Vec<_>>();
        let installed_managed = managed_plugins
            .iter()
            .filter(|plugin| !is_embedded_plugin(plugin))
            .cloned()
            .collect::<Vec<_>>();

        let active_count = self
            .plugins
            .iter()
            .filter(|plugin| !hosted && storage.is_plugin_enabled(&plugin.id))
            .count()
            + managed_plugins
                .iter()
                .filter(|plugin| plugin.enabled)
                .count()
            + web_plugins.iter().filter(|plugin| plugin.enabled).count();
        let tak_servers = platform
            .as_ref()
            .map(|context| context.profile.read().settings.tak_servers.clone())
            .unwrap_or_default();
        let active_servers = tak_servers.iter().filter(|server| server.enabled).count();
        let felrax_servers = platform
            .as_ref()
            .map(|context| context.profile.read().settings.felrax_servers.clone())
            .unwrap_or_default();
        let active_felrax_servers = felrax_servers
            .iter()
            .filter(|server| server.enabled)
            .count();

        let transport_label = if hosted {
            if managed_plugins.iter().any(|plugin| {
                plugin.enabled
                    && plugin.state == PluginManagedState::Running
                    && plugin
                        .capabilities
                        .iter()
                        .any(|value| value == capability::NETWORK_TRANSPORT)
            }) {
                "transport online".to_owned()
            } else {
                "transport offline".to_owned()
            }
        } else {
            platform
                .as_ref()
                .map(|context| context.network.transport_status())
                .map_or_else(
                    || "transport unavailable".to_owned(),
                    |status| {
                        if status.active_transports > 0 {
                            format!("{} transport online", status.active_transports)
                        } else if status.pending_envelopes > 0 {
                            format!("transport offline · {} pending", status.pending_envelopes)
                        } else {
                            "transport offline".to_owned()
                        }
                    },
                )
        };
        let subtitle = format!(
            "{}/{} servers · {active_count} plugins · {transport_label}",
            active_servers + active_felrax_servers,
            tak_servers.len() + felrax_servers.len()
        );
        let selected_tab = Cell::new(if plugins_only {
            PluginsPanelTab::Plugins
        } else if matches!(self.tab, PluginsPanelTab::Plugins) {
            PluginsPanelTab::FelraxServers
        } else {
            self.tab
        });
        let response = PanelShell::new(if plugins_only {
            "plugins_panel"
        } else {
            "servers_panel"
        })
        .title(if plugins_only { "Plugins" } else { "Servers" })
        .subtitle(if plugins_only {
            format!("{active_count} plugins · {transport_label}")
        } else {
            subtitle
        })
        .icon(UiIcon::Puzzle)
        .show(ui, |ui, theme| {
            if !plugins_only {
                servers_tabs(
                    ui,
                    theme,
                    &selected_tab,
                    felrax_servers.len(),
                    tak_servers.len(),
                    0,
                    false,
                );
                ui.add_space(S14);
            }
            match selected_tab.get() {
                PluginsPanelTab::FelraxServers => {
                    self.show_felrax_servers(ui, theme, toasts);
                    return;
                }
                PluginsPanelTab::TakServers => {
                    self.show_tak_servers(ui, theme, toasts, runtime);
                    return;
                }
                PluginsPanelTab::Plugins if servers_only => return,
                PluginsPanelTab::Plugins => {}
            }
            let installed_empty = if hosted {
                installed_managed.is_empty()
            } else {
                self.plugins.is_empty()
            };
            let embedded_empty = if hosted {
                embedded_managed.is_empty()
            } else {
                web_plugins.is_empty()
            };
            if installed_empty && embedded_empty {
                ComponentDisplay::empty_state(
                    ui,
                    theme,
                    EmptyStateContent {
                        icon: UiIcon::Puzzle,
                        title: "No plugins installed",
                        body: "Install a plugin to enable extra Felrax features.",
                    },
                );

                return;
            }

            if hosted && !installed_managed.is_empty() {
                plugin_section_label(ui, theme, "Installed");
                for plugin in &installed_managed {
                    match managed_plugin_row(ui, plugin, theme, transport_active, true) {
                        PluginRowAction::Toggle => {
                            if let Some(context) = try_get_platform_context() {
                                context.profile_store.forward_hosted_command(
                                    PluginCommand::SetManagedPluginEnabled {
                                        plugin_id: plugin.plugin_id.clone(),
                                        enabled: !managed_plugin_enabled(plugin, transport_active),
                                    },
                                );
                            }
                        }
                        PluginRowAction::Uninstall => {
                            self.pending_managed_uninstall = Some(plugin.clone());
                        }
                        PluginRowAction::None => {}
                    }
                    ui.add_space(S8);
                }
            }

            if !hosted && !self.plugins.is_empty() {
                plugin_section_label(ui, theme, "Installed");
                for plugin in &self.plugins {
                    let enabled = storage.is_plugin_enabled(&plugin.id);
                    let status = PluginManager::status(plugin);

                    match plugin_row(ui, plugin, enabled, &status, theme) {
                        PluginRowAction::Toggle => {
                            if enabled {
                                match PluginManager::stop(plugin) {
                                    Ok(()) => {
                                        storage.disable_plugin(&plugin.id);
                                        toasts.add(Toast::success(format!(
                                            "Stopped {}",
                                            plugin.name
                                        )));
                                    }
                                    Err(error) => lifecycle_error(toasts, "stop", plugin, error),
                                }
                            } else {
                                let result = if plugin.development {
                                    PluginManager::activate_development(plugin)
                                } else {
                                    PluginManager::start(plugin)
                                };
                                match result {
                                    Ok(()) => {
                                        storage.enable_plugin(plugin.id.clone());
                                        toasts.add(Toast::success(format!(
                                            "Started {}",
                                            plugin.name
                                        )));
                                    }
                                    Err(error) => lifecycle_error(toasts, "start", plugin, error),
                                }
                            }
                        }
                        PluginRowAction::Uninstall => {
                            self.pending_uninstall = Some(plugin.clone());
                        }
                        PluginRowAction::None => {}
                    }

                    ui.add_space(S8);
                }
            }

            if hosted && !embedded_managed.is_empty() {
                plugin_section_label(ui, theme, "Embedded");
                for plugin in &embedded_managed {
                    match managed_plugin_row(ui, plugin, theme, transport_active, false) {
                        PluginRowAction::Toggle => {
                            if let Some(context) = try_get_platform_context() {
                                context.profile_store.forward_hosted_command(
                                    PluginCommand::SetManagedPluginEnabled {
                                        plugin_id: plugin.plugin_id.clone(),
                                        enabled: !managed_plugin_enabled(plugin, transport_active),
                                    },
                                );
                            }
                        }
                        PluginRowAction::Uninstall => {}
                        PluginRowAction::None => {}
                    }
                    ui.add_space(S8);
                }
            }

            if !hosted && !web_plugins.is_empty() {
                plugin_section_label(ui, theme, "Embedded");
                ui.add_space(S4);

                for plugin in &web_plugins {
                    if web_plugin_row(ui, plugin, theme) {
                        let next = !plugin.enabled;
                        if let Some(context) = try_get_platform_context() {
                            context.plugins.set_plugin_enabled(&plugin.plugin_id, next);
                        }
                        if next {
                            storage.enable_plugin(plugin.plugin_id.clone());
                            toasts.add(Toast::success(format!("Enabled {}", plugin.plugin_id)));
                        } else {
                            storage.disable_plugin(&plugin.plugin_id);
                            toasts.add(Toast::success(format!("Disabled {}", plugin.plugin_id)));
                        }
                    }

                    ui.add_space(S8);
                }
            }
        });

        self.tab = selected_tab.get();
        if response.close_clicked {
            let mut state = self.menu_state.write();
            state.show_plugins_selection = false;
            state.show_servers_selection = false;
        }

        if let Some(plugin) = self.pending_uninstall.clone() {
            let message = format!(
                "Remove {} from this device? Its local plugin files and saved enabled state will be removed.",
                plugin.name
            );
            match (Confirmation {
                id: "uninstall_plugin_confirmation",
                title: "Uninstall plugin?",
                message: &message,
                confirm_label: "Uninstall",
                destructive: true,
            })
            .show(ui.ctx())
            {
                Some(ConfirmationResult::Confirmed) => {
                    match PluginManager::uninstall(&plugin) {
                        Ok(()) => {
                            storage.disable_plugin(&plugin.id);
                            toasts.add(Toast::success(format!(
                                "Uninstall started for {}",
                                plugin.name
                            )));
                        }
                        Err(error) => lifecycle_error(toasts, "uninstall", &plugin, error),
                    }
                    self.plugins = PluginManager::discover();
                    self.pending_uninstall = None;
                }
                Some(ConfirmationResult::Cancelled) => self.pending_uninstall = None,
                None => {}
            }
        }

        if let Some(plugin) = self.pending_managed_uninstall.clone() {
            let message = format!("Remove {} from the native device?", plugin.name);
            match (Confirmation {
                id: "uninstall_managed_plugin_confirmation",
                title: "Uninstall plugin?",
                message: &message,
                confirm_label: "Uninstall",
                destructive: true,
            })
            .show(ui.ctx())
            {
                Some(ConfirmationResult::Confirmed) => {
                    if let Some(context) = try_get_platform_context() {
                        context.profile_store.forward_hosted_command(
                            PluginCommand::UninstallManagedPlugin {
                                plugin_id: plugin.plugin_id.clone(),
                            },
                        );
                    }
                    self.pending_managed_uninstall = None;
                }
                Some(ConfirmationResult::Cancelled) => self.pending_managed_uninstall = None,
                None => {}
            }
        }
    }
}

fn lifecycle_error(toasts: &mut Toasts, action: &str, plugin: &InstalledPlugin, error: String) {
    log::error!("Failed to {action} plugin {}: {error}", plugin.id);
    toasts.add(Toast::error(format!(
        "Failed to {action} {}: {error}",
        plugin.name
    )));
}

pub(super) fn plugin_section_label(ui: &mut Ui, theme: UiTheme, label: &str) {
    ui.add_space(S4);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), S18), Sense::hover());
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        label.to_uppercase(),
        FontId::proportional(F10),
        theme.section,
    );
    ui.add_space(S4);
}
