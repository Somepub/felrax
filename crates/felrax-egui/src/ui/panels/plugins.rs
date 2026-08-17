use crate::ui::components::tokens::*;
use crate::{
    storage::AppStorage,
    ui::{
        components::{
            ComponentButtons, ComponentDisplay, ComponentIcons, ComponentPanelControls,
            EmptyStateContent, PanelShell, PillState, UiIcon, UiTheme,
        },
        state::UiStateHandle,
        toast::Toast,
        widgets::{Confirmation, ConfirmationResult},
    },
};
use eframe::egui::{Align2, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use egui_toast::Toasts;
use felrax_core::platform::{
    plugins::{InstalledPlugin, PluginLifecycleState, PluginLifecycleStatus, PluginManager},
    try_get_platform_context,
};
use std::cell::Cell;

pub struct PluginsPanel {
    plugins: Vec<InstalledPlugin>,
    menu_state: UiStateHandle,
    pending_uninstall: Option<InstalledPlugin>,
}

impl PluginsPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            plugins: PluginManager::discover(),
            menu_state,
            pending_uninstall: None,
        }
    }

    pub fn refresh_development(&mut self, storage: &mut AppStorage) {
        let plugins = PluginManager::discover();
        for plugin in plugins.iter().filter(|plugin| plugin.development) {
            storage.enable_plugin(plugin.id.clone());
            if let Err(error) = PluginManager::activate_development(plugin) {
                log::error!(
                    "Failed to activate development plugin {}: {error}",
                    plugin.id
                );
            }
        }
        self.plugins = plugins;
    }

    pub fn show(&mut self, ui: &mut Ui, storage: &mut AppStorage, toasts: &mut Toasts) {
        if !self.menu_state.read().show_plugins_selection {
            return;
        }

        let active_count = self
            .plugins
            .iter()
            .filter(|plugin| storage.is_plugin_enabled(&plugin.id))
            .count();

        let refresh_requested = Cell::new(false);
        let transport_status =
            try_get_platform_context().map(|context| context.network.transport_status());
        let transport_label = transport_status.map_or_else(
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
        );
        let subtitle = format!(
            "{active_count} of {} active · {transport_label}",
            self.plugins.len()
        );
        let response = PanelShell::new("plugins_panel")
            .title("Plugins")
            .subtitle(subtitle)
            .icon(UiIcon::Puzzle)
            .show_with_header_actions(
                ui,
                |ui, theme| {
                    if ComponentPanelControls::button(
                        ui,
                        theme,
                        "plugins_refresh",
                        UiIcon::Refresh,
                        false,
                        "Refresh plugins",
                    ) {
                        refresh_requested.set(true);
                    }
                },
                |ui, theme| {
                    if refresh_requested.get() {
                        self.refresh_development(storage);
                    }
                    if self.plugins.is_empty() {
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
                                        Err(error) => {
                                            lifecycle_error(toasts, "stop", plugin, error)
                                        }
                                    }
                                } else {
                                    match PluginManager::start(plugin) {
                                        Ok(()) => {
                                            storage.enable_plugin(plugin.id.clone());
                                            toasts.add(Toast::success(format!(
                                                "Started {}",
                                                plugin.name
                                            )));
                                        }
                                        Err(error) => {
                                            lifecycle_error(toasts, "start", plugin, error)
                                        }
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
                },
            );

        if response.close_clicked {
            self.menu_state.write().show_plugins_selection = false;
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

fn plugin_row(
    ui: &mut Ui,
    plugin: &InstalledPlugin,
    enabled: bool,
    status: &PluginLifecycleStatus,
    theme: UiTheme,
) -> PluginRowAction {
    let row_h = 64.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());

    let fill = if enabled {
        theme.card_active
    } else if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };

    let stroke = if enabled {
        Stroke::new(SW, theme.border_active)
    } else {
        Stroke::new(SW, theme.border)
    };

    ui.painter().rect_filled(rect, R8, fill);

    ui.painter()
        .rect_stroke(rect, R8, stroke, StrokeKind::Inside);

    let power_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.top() + 19.0),
        vec2(20.0, 20.0),
    );

    let checkbox_clicked = ComponentButtons::checkbox_tile(
        ui,
        power_rect,
        theme,
        enabled,
        Id::new(("plugin_power", plugin.id.clone())),
    );

    if enabled {
        ComponentIcons::paint(
            ui,
            power_rect.center(),
            UiIcon::Power,
            theme.primary_text,
            12.0,
        );
    }

    let text_left = power_rect.right() + 12.0;

    let trash_rect = Rect::from_min_size(
        pos2(rect.right() - 38.0, rect.top() + 17.0),
        vec2(28.0, 28.0),
    );
    let uninstall_clicked = ComponentButtons::icon_button(
        ui,
        trash_rect,
        theme,
        UiIcon::Trash,
        Id::new(("plugin_uninstall", plugin.id.clone())),
    );
    let status_rect = Rect::from_min_size(
        pos2(trash_rect.left() - 72.0, rect.top() + 21.0),
        vec2(34.0, 20.0),
    );

    let title_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 8.0),
        pos2(status_rect.left() - 10.0, rect.top() + 30.0),
    );

    ui.painter().with_clip_rect(title_clip).text(
        pos2(text_left, rect.top() + 20.0),
        Align2::LEFT_CENTER,
        plugin.name.to_string(),
        FontId::proportional(FM),
        theme.text,
    );

    let version_text = format!("v{}", plugin.version);

    let version_rect =
        Rect::from_min_size(pos2(text_left + 138.0, rect.top() + 12.0), vec2(58.0, 17.0));

    ui.painter()
        .rect_filled(version_rect, 4.0, theme.version_badge_bg);

    ui.painter().text(
        version_rect.center(),
        Align2::CENTER_CENTER,
        version_text,
        FontId::monospace(10.0),
        theme.text_muted,
    );

    let desc_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 32.0),
        pos2(status_rect.left() - 10.0, rect.bottom() - 8.0),
    );

    let detail = if let Some(detail) = &status.detail {
        format!("{detail} · {} capabilities", plugin.capabilities.len())
    } else if status.sessions > 0 {
        format!(
            "{} session{} · {} capabilities",
            status.sessions,
            if status.sessions == 1 { "" } else { "s" },
            plugin.capabilities.len()
        )
    } else if plugin.capabilities.is_empty() {
        "No Plugin API capabilities declared".to_owned()
    } else {
        format!(
            "{} capabilities · waiting for connection",
            plugin.capabilities.len()
        )
    };
    ui.painter().with_clip_rect(desc_clip).text(
        pos2(text_left, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        detail,
        FontId::proportional(FS),
        theme.text_muted,
    );

    let (status_label, pill_state) = match status.state {
        PluginLifecycleState::Stopped => ("OFF", PillState::Inactive),
        PluginLifecycleState::Starting => ("START", PillState::Active),
        PluginLifecycleState::Running => ("ON", PillState::Active),
        PluginLifecycleState::Unresponsive => ("WAIT", PillState::Inactive),
        PluginLifecycleState::Crashed => ("FAIL", PillState::Inactive),
    };
    ComponentDisplay::status_pill(ui, status_rect, theme, status_label, pill_state);

    if uninstall_clicked {
        PluginRowAction::Uninstall
    } else if response.clicked() || checkbox_clicked {
        PluginRowAction::Toggle
    } else {
        PluginRowAction::None
    }
}
