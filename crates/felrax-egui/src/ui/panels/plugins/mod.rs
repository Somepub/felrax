//! Platform plugin host implementations.

use felrax_core::text::ellipsize;

use felrax_core::tak::TakServerImport;

use super::servers::servers_tabs;
use crate::ui::components::tokens::*;
use crate::ui::{
    components::{
        ComponentButtons, ComponentDisplay, ComponentIcons, EmptyStateContent, PanelShell, UiIcon,
        UiTheme,
    },
    state::{UiSessionState, UiStateHandle},
    toast::{Toast, Toasts},
    widgets::{Confirmation, ConfirmationResult},
};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{Align2, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use felrax_core::platform::{
    plugins::{InstalledPlugin, PluginLifecycleStatus, PluginManager},
    try_get_platform_context,
};
use felrax_core::plugin::{
    PluginCommand, PluginManagedPlugin, PluginManagedState, RegisteredPlugin, capability,
};
use felrax_core::profile::TakServerProtocol;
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
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) felrax_server_name: String,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) felrax_server_endpoint: String,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) editing_felrax_server_id: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) edit_felrax_server_name: String,
    #[cfg(not(target_arch = "wasm32"))]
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
    pub(super) tak_browser_import_result:
        Option<crossbeam_channel::Receiver<Result<Option<(String, Vec<TakServerImport>)>, String>>>,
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
            #[cfg(not(target_arch = "wasm32"))]
            felrax_server_name: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            felrax_server_endpoint: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            editing_felrax_server_id: None,
            #[cfg(not(target_arch = "wasm32"))]
            edit_felrax_server_name: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            edit_felrax_server_endpoint: String::new(),
            tak_server_name: String::new(),
            tak_server_host: String::new(),
            tak_server_port: "8089".to_owned(),
            tak_server_api_port: "8443".to_owned(),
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
            edit_tak_server_api_port: "8443".to_owned(),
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
            return;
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum PluginRowAction {
    None,
    Toggle,
    Uninstall,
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

fn paint_capabilities(ui: &mut Ui, rect: Rect, capabilities: &[String], theme: UiTheme) {
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.top() - S4),
            pos2(rect.right(), rect.top() - S4),
        ],
        Stroke::new(SW, theme.border_soft),
    );
    let mut x = rect.left();
    let mut y = rect.top();
    let font = FontId::monospace(F9);
    for capability in capabilities {
        let text_width = ui
            .painter()
            .layout_no_wrap(capability.clone(), font.clone(), theme.text_muted)
            .size()
            .x;
        let width = (text_width + S10).min(rect.width());
        if x > rect.left() && x + width > rect.right() {
            x = rect.left();
            y += 22.0;
        }
        if y + 18.0 > rect.bottom() {
            break;
        }
        let chip = Rect::from_min_size(pos2(x, y), vec2(width, 18.0));
        ui.painter().rect_filled(chip, R5, theme.bg);
        ui.painter()
            .rect_stroke(chip, R5, Stroke::new(SW, theme.border), StrokeKind::Inside);
        ui.painter()
            .with_clip_rect(chip.shrink2(vec2(S4, 0.0)))
            .text(
                chip.center(),
                Align2::CENTER_CENTER,
                capability,
                font.clone(),
                theme.text_muted,
            );
        x += width + S6;
    }
}

fn plugin_icon(ui: &mut Ui, rect: Rect, theme: UiTheme, enabled: bool) {
    ui.painter().rect_filled(
        rect,
        R7,
        if enabled {
            theme.primary_soft
        } else {
            theme.secondary
        },
    );
    ComponentIcons::paint(
        ui,
        rect.center(),
        UiIcon::Puzzle,
        if enabled {
            theme.accent_green
        } else {
            theme.text_muted
        },
        SECTION_ICON,
    );
}

fn is_embedded_plugin(plugin: &PluginManagedPlugin) -> bool {
    plugin.version.eq_ignore_ascii_case("javascript")
        || plugin.version.eq_ignore_ascii_case("embedded")
        || plugin
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("Embedded WebView"))
}

fn managed_plugin_enabled(plugin: &PluginManagedPlugin, transport_active: bool) -> bool {
    plugin.enabled
        || plugin.sessions > 0
        || (transport_active
            && plugin
                .capabilities
                .iter()
                .any(|value| value == capability::NETWORK_TRANSPORT))
        || matches!(
            plugin.state,
            PluginManagedState::Starting | PluginManagedState::Running
        )
}

fn managed_plugin_row(
    ui: &mut Ui,
    plugin: &PluginManagedPlugin,
    theme: UiTheme,
    transport_active: bool,
    allow_uninstall: bool,
) -> PluginRowAction {
    let row_height = 96.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::click());
    let enabled = managed_plugin_enabled(plugin, transport_active);
    ui.painter().rect_filled(
        rect,
        R8,
        if response.hovered() {
            theme.card_hover
        } else {
            theme.card
        },
    );
    ui.painter()
        .rect_stroke(rect, R8, Stroke::new(SW, theme.border), StrokeKind::Inside);
    let icon_rect = Rect::from_min_size(pos2(rect.left() + S12, rect.top() + S14), vec2(S30, S30));
    plugin_icon(ui, icon_rect, theme, enabled);
    let toggle_right = rect.right() - S12;
    let trash_rect = Rect::from_min_size(
        pos2(toggle_right - 44.0 - S8 - S28, rect.top() + S14),
        vec2(S28, S28),
    );
    let uninstall = allow_uninstall
        && ComponentButtons::icon_button(
            ui,
            trash_rect,
            theme,
            UiIcon::Trash,
            Id::unique(("managed_plugin_uninstall", &plugin.plugin_id)),
        );
    let toggle_rect = Rect::from_min_size(
        pos2(
            if allow_uninstall {
                trash_rect.left() - 44.0 - S8
            } else {
                toggle_right - 44.0
            },
            rect.top() + S16 + S2,
        ),
        vec2(44.0, 26.0),
    );
    let toggle = ComponentButtons::toggle(
        ui,
        toggle_rect,
        theme,
        enabled,
        Id::unique(("managed_plugin_power", &plugin.plugin_id)),
        true,
    );
    let text_left = icon_rect.right() + S10;
    let text_right = toggle_rect.left() - S8;
    let title_rect = Rect::from_min_max(
        pos2(text_left, rect.top() + S8),
        pos2(text_right, rect.top() + S30),
    );
    ui.painter().with_clip_rect(title_rect).text(
        pos2(text_left, rect.top() + S20),
        Align2::LEFT_CENTER,
        ellipsize(
            &plugin.name,
            ((title_rect.width() / 7.5).floor() as usize).max(2),
        ),
        FontId::proportional(FM),
        theme.text,
    );
    let state = match plugin.state {
        PluginManagedState::Stopped => "stopped",
        PluginManagedState::Starting => "starting",
        PluginManagedState::Running => "running",
        PluginManagedState::Unresponsive => "unresponsive",
        PluginManagedState::Crashed => "crashed",
    };
    let activity = if plugin.sessions > 0 {
        format!(
            "{} session{}",
            plugin.sessions,
            if plugin.sessions == 1 { "" } else { "s" }
        )
    } else {
        state.to_owned()
    };
    let status_line = if allow_uninstall {
        format!("v{} · {activity}", plugin.version)
    } else if plugin.state == PluginManagedState::Running || plugin.sessions > 0 {
        "connected".to_owned()
    } else if enabled {
        "not connected".to_owned()
    } else {
        "disabled".to_owned()
    };
    ui.painter()
        .with_clip_rect(Rect::from_min_max(
            pos2(text_left, rect.top() + S30 + S2),
            pos2(text_right, rect.top() + S56),
        ))
        .text(
            pos2(text_left, rect.top() + S40 + S2 + 1.0),
            Align2::LEFT_CENTER,
            status_line,
            FontId::proportional(FS),
            if enabled {
                theme.accent_green
            } else {
                theme.text_muted
            },
        );
    paint_capabilities(
        ui,
        Rect::from_min_max(
            pos2(text_left, rect.top() + 64.0),
            pos2(rect.right() - S12, rect.top() + 86.0),
        ),
        &plugin.capabilities,
        theme,
    );
    if uninstall {
        PluginRowAction::Uninstall
    } else if toggle {
        PluginRowAction::Toggle
    } else {
        PluginRowAction::None
    }
}

fn web_plugin_row(ui: &mut Ui, plugin: &RegisteredPlugin, theme: UiTheme) -> bool {
    let (rect, _response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
    let enabled = plugin.enabled || plugin.connected;

    ui.painter().rect_filled(
        rect,
        R8,
        if _response.hovered() {
            theme.card_hover
        } else {
            theme.card
        },
    );
    ui.painter()
        .rect_stroke(rect, R8, Stroke::new(SW, theme.border), StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(pos2(rect.left() + S12, rect.top() + S14), vec2(S30, S30));
    plugin_icon(ui, icon_rect, theme, enabled);

    let button_w = 44.0;
    let status_rect = Rect::from_min_size(
        pos2(rect.right() - 12.0 - button_w, rect.top() + 17.0),
        vec2(button_w, 26.0),
    );
    let text_left = icon_rect.right() + 10.0;
    let text_clip = Rect::from_min_max(
        pos2(text_left, rect.top()),
        pos2(status_rect.left() - S8, rect.bottom()),
    );

    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, rect.top() + 20.0),
        Align2::LEFT_CENTER,
        &plugin.plugin_id,
        FontId::proportional(FM),
        theme.text,
    );

    let state_text = if !enabled {
        "disabled".to_owned()
    } else if plugin.connected {
        "connected".to_owned()
    } else {
        "not connected".to_owned()
    };
    let detail = state_text;
    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        detail,
        FontId::proportional(FS),
        if enabled {
            theme.accent_green
        } else {
            theme.text_muted
        },
    );

    paint_capabilities(
        ui,
        Rect::from_min_max(
            pos2(text_left, rect.top() + 64.0),
            pos2(rect.right() - S12, rect.top() + 86.0),
        ),
        &plugin.capabilities,
        theme,
    );
    ComponentButtons::toggle(
        ui,
        status_rect,
        theme,
        enabled,
        Id::unique(("web_plugin_power", plugin.plugin_id.clone())),
        true,
    )
}

fn plugin_row(
    ui: &mut Ui,
    plugin: &InstalledPlugin,
    enabled: bool,
    status: &PluginLifecycleStatus,
    theme: UiTheme,
) -> PluginRowAction {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());

    let fill = if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };

    ui.painter().rect_filled(rect, R8, fill);

    ui.painter()
        .rect_stroke(rect, R8, Stroke::new(SW, theme.border), StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(pos2(rect.left() + S12, rect.top() + S14), vec2(S30, S30));
    plugin_icon(ui, icon_rect, theme, enabled);
    let text_left = icon_rect.right() + S10;

    let trash_rect = Rect::from_min_size(
        pos2(rect.right() - 38.0, rect.top() + 14.0),
        vec2(28.0, 28.0),
    );
    let uninstall_clicked = ComponentButtons::icon_button(
        ui,
        trash_rect,
        theme,
        UiIcon::Trash,
        Id::unique(("plugin_uninstall", plugin.id.clone())),
    );
    let status_rect = Rect::from_min_size(
        pos2(trash_rect.left() - 50.0, rect.top() + 17.0),
        vec2(44.0, 26.0),
    );

    let title_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 8.0),
        pos2(status_rect.left() - 10.0, rect.top() + 30.0),
    );

    let title_response = ui.interact(
        title_clip,
        ui.scope_id().with(("plugin_name", plugin.id.clone())),
        Sense::hover(),
    );
    let display_name = ellipsize(
        &plugin.name,
        ((title_clip.width() / 7.5).floor() as usize).max(2),
    );
    ui.painter().with_clip_rect(title_clip).text(
        pos2(text_left, rect.top() + 20.0),
        Align2::LEFT_CENTER,
        display_name,
        FontId::proportional(FM),
        theme.text,
    );
    ComponentDisplay::hover_or_tap_tooltip(
        ui,
        &title_response,
        ui.scope_id()
            .with(("plugin_name_tooltip", plugin.id.clone())),
        &plugin.name,
    );

    let version_text = format!("v{}", plugin.version);

    let desc_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 32.0),
        pos2(status_rect.left() - 10.0, rect.bottom() - 8.0),
    );

    let detail = if let Some(detail) = &status.detail {
        format!("{version_text} · {detail}")
    } else if status.sessions > 0 {
        format!(
            "{version_text} · {} session{}",
            status.sessions,
            if status.sessions == 1 { "" } else { "s" },
        )
    } else if plugin.capabilities.is_empty() {
        format!("{version_text} · no declared capabilities")
    } else {
        format!("{version_text} · waiting for connection",)
    };
    ui.painter().with_clip_rect(desc_clip).text(
        pos2(text_left, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        detail,
        FontId::proportional(FS),
        if enabled {
            theme.accent_green
        } else {
            theme.text_muted
        },
    );

    let toggle_clicked = ComponentButtons::toggle(
        ui,
        status_rect,
        theme,
        enabled,
        Id::unique(("plugin_power", plugin.id.clone())),
        true,
    );

    paint_capabilities(
        ui,
        Rect::from_min_max(
            pos2(text_left, rect.top() + 64.0),
            pos2(rect.right() - S12, rect.top() + 86.0),
        ),
        &plugin.capabilities,
        theme,
    );
    if uninstall_clicked {
        PluginRowAction::Uninstall
    } else if toggle_clicked {
        PluginRowAction::Toggle
    } else {
        PluginRowAction::None
    }
}
