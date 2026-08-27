use crate::ui::components::tokens::*;
use crate::{
    storage::AppStorage,
    ui::{
        components::{
            ButtonContent, ButtonVariant, ComponentButtons, ComponentDisplay, ComponentIcons,
            ComponentPanelControls, EmptyStateContent, PanelShell, UiIcon, UiTheme,
        },
        state::UiStateHandle,
        toast::{Toast, Toasts},
        widgets::{Confirmation, ConfirmationResult},
    },
};
use eframe::egui::{Align2, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use felrax_core::platform::{
    plugins::{InstalledPlugin, PluginLifecycleStatus, PluginManager},
    try_get_platform_context,
};
use felrax_core::plugin::{
    PluginCommand, PluginManagedPlugin, PluginManagedState, RegisteredPlugin, capability,
};
use std::cell::Cell;

pub struct PluginsPanel {
    plugins: Vec<InstalledPlugin>,
    menu_state: UiStateHandle,
    pending_uninstall: Option<InstalledPlugin>,
    pending_managed_uninstall: Option<PluginManagedPlugin>,
    known_plugin_ids: std::collections::BTreeSet<String>,
    expanded_plugin: Option<String>,
}

impl PluginsPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        let plugins = PluginManager::discover();
        let known_plugin_ids = plugins.iter().map(|plugin| plugin.id.clone()).collect();
        Self {
            plugins,
            menu_state,
            pending_uninstall: None,
            pending_managed_uninstall: None,
            known_plugin_ids,
            expanded_plugin: None,
        }
    }

    pub fn refresh_development(&mut self, storage: &mut AppStorage) {
        let plugins = PluginManager::discover();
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
            if storage.is_plugin_enabled(&plugin.id) {
                match PluginManager::activate_development(plugin) {
                    Ok(()) => {}
                    Err(error) => log::error!(
                        "Failed to activate development plugin {}: {error}",
                        plugin.id
                    ),
                }
            }
        }
        self.plugins = plugins;
    }

    pub fn show(&mut self, ui: &mut Ui, storage: &mut AppStorage, toasts: &mut Toasts) {
        if !self.menu_state.read().show_plugins_selection {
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

        let refresh_requested = Cell::new(false);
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
            "{active_count} of {} active · {transport_label}",
            if hosted {
                managed_plugins.len()
            } else {
                self.plugins.len() + web_plugins.len()
            }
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
                        if hosted {
                            if let Some(context) = try_get_platform_context() {
                                context
                                    .profile_store
                                    .forward_hosted_command(PluginCommand::RefreshManagedPlugins);
                            }
                        } else {
                            self.refresh_development(storage);
                        }
                    }
                    if (hosted && managed_plugins.is_empty())
                        || (!hosted && self.plugins.is_empty() && web_plugins.is_empty())
                    {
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

                    if hosted {
                        for plugin in &managed_plugins {
                            let expanded =
                                self.expanded_plugin.as_deref() == Some(plugin.plugin_id.as_str());
                            match managed_plugin_row(ui, plugin, theme, expanded) {
                                PluginRowAction::Toggle => {
                                    if let Some(context) = try_get_platform_context() {
                                        context.profile_store.forward_hosted_command(
                                            PluginCommand::SetManagedPluginEnabled {
                                                plugin_id: plugin.plugin_id.clone(),
                                                enabled: !plugin.enabled,
                                            },
                                        );
                                    }
                                }
                                PluginRowAction::Uninstall => {
                                    self.pending_managed_uninstall = Some(plugin.clone());
                                }
                                PluginRowAction::Details => {
                                    self.expanded_plugin =
                                        (!expanded).then(|| plugin.plugin_id.clone());
                                }
                                PluginRowAction::None => {}
                            }
                            ui.add_space(S8);
                        }
                    }

                    if !hosted {
                        for plugin in &self.plugins {
                            let enabled = storage.is_plugin_enabled(&plugin.id);
                            let status = PluginManager::status(plugin);

                            let expanded =
                                self.expanded_plugin.as_deref() == Some(plugin.id.as_str());
                            match plugin_row(ui, plugin, enabled, &status, theme, expanded) {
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
                                            Err(error) => {
                                                lifecycle_error(toasts, "start", plugin, error)
                                            }
                                        }
                                    }
                                }
                                PluginRowAction::Uninstall => {
                                    self.pending_uninstall = Some(plugin.clone());
                                }
                                PluginRowAction::Details => {
                                    self.expanded_plugin = (!expanded).then(|| plugin.id.clone());
                                }
                                PluginRowAction::None => {}
                            }

                            ui.add_space(S8);
                        }
                    }

                    if !web_plugins.is_empty() {
                        if !self.plugins.is_empty() {
                            ui.add_space(S4);
                        }
                        let (label_rect, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), S18), Sense::hover());
                        ui.painter().text(
                            pos2(label_rect.left(), label_rect.center().y),
                            Align2::LEFT_CENTER,
                            "Embedded",
                            FontId::proportional(F10),
                            theme.text_muted,
                        );
                        ui.add_space(S4);

                        for plugin in &web_plugins {
                            if web_plugin_row(ui, plugin, theme) {
                                let next = !plugin.enabled;
                                if let Some(context) = try_get_platform_context() {
                                    context.plugins.set_plugin_enabled(&plugin.plugin_id, next);
                                }
                                if next {
                                    storage.enable_plugin(plugin.plugin_id.clone());
                                    toasts.add(Toast::success(format!(
                                        "Enabled {}",
                                        plugin.plugin_id
                                    )));
                                } else {
                                    storage.disable_plugin(&plugin.plugin_id);
                                    toasts.add(Toast::success(format!(
                                        "Disabled {}",
                                        plugin.plugin_id
                                    )));
                                }
                            }

                            ui.add_space(S8);
                        }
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
    Details,
}

fn managed_plugin_row(
    ui: &mut Ui,
    plugin: &PluginManagedPlugin,
    theme: UiTheme,
    expanded: bool,
) -> PluginRowAction {
    let row_height = if expanded { 116.0 } else { 64.0 };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::click());
    ui.painter().rect_filled(
        rect,
        R8,
        if plugin.enabled {
            theme.card_active
        } else if response.hovered() {
            theme.card_hover
        } else {
            theme.card
        },
    );
    ui.painter().rect_stroke(
        rect,
        R8,
        Stroke::new(
            SW,
            if plugin.enabled {
                theme.border_active
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_min_size(pos2(rect.left() + S12, rect.top() + S18), vec2(S28, S28));
    ComponentIcons::paint(
        ui,
        icon_rect.center(),
        UiIcon::Puzzle,
        if plugin.enabled {
            theme.primary
        } else {
            theme.text_muted
        },
        S16,
    );
    let trash_rect = Rect::from_min_size(
        pos2(rect.right() - S40, rect.top() + S16 + SW),
        vec2(S28, S28),
    );
    let uninstall = ComponentButtons::icon_button(
        ui,
        trash_rect,
        theme,
        UiIcon::Trash,
        Id::new(("managed_plugin_uninstall", &plugin.plugin_id)),
    );
    let toggle_rect = Rect::from_min_size(
        pos2(trash_rect.left() - S48, rect.top() + S18),
        vec2(S40, S28),
    );
    let toggle = ComponentButtons::button(
        ui,
        toggle_rect,
        theme,
        if plugin.enabled { "ON" } else { "OFF" },
        Id::new(("managed_plugin_power", &plugin.plugin_id)),
        if plugin.enabled {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        },
        ButtonContent::Text,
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
        felrax_core::text::ellipsize(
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
    ui.painter()
        .with_clip_rect(Rect::from_min_max(
            pos2(text_left, rect.top() + S30),
            pos2(text_right, rect.top() + S56),
        ))
        .text(
            pos2(text_left, rect.top() + S40 + S2 + SW),
            Align2::LEFT_CENTER,
            format!("v{} · {state}", plugin.version),
            FontId::proportional(FS),
            theme.text_muted,
        );
    if expanded {
        let detail = plugin.detail.clone().unwrap_or_else(|| {
            if plugin.capabilities.is_empty() {
                "No declared capabilities".to_owned()
            } else {
                plugin.capabilities.join(" · ")
            }
        });
        ui.painter()
            .with_clip_rect(Rect::from_min_max(
                pos2(text_left, rect.top() + S62),
                pos2(rect.right() - S12, rect.bottom() - S8),
            ))
            .text(
                pos2(text_left, rect.top() + S76),
                Align2::LEFT_TOP,
                detail,
                FontId::proportional(FS),
                theme.text_muted,
            );
    }
    if uninstall {
        PluginRowAction::Uninstall
    } else if toggle {
        PluginRowAction::Toggle
    } else if response.clicked() {
        PluginRowAction::Details
    } else {
        PluginRowAction::None
    }
}

fn web_plugin_row(ui: &mut Ui, plugin: &RegisteredPlugin, theme: UiTheme) -> bool {
    let (rect, _response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    let enabled = plugin.enabled;

    ui.painter().rect_filled(
        rect,
        R8,
        if enabled {
            theme.card_active
        } else {
            theme.card
        },
    );
    ui.painter().rect_stroke(
        rect,
        R8,
        Stroke::new(
            SW,
            if enabled {
                theme.border_active
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );

    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.top() + 19.0),
        vec2(28.0, 28.0),
    );
    ui.painter().rect_filled(
        icon_rect,
        R7,
        if enabled {
            theme.primary_soft
        } else {
            theme.secondary
        },
    );
    ComponentIcons::paint(
        ui,
        icon_rect.center(),
        UiIcon::Puzzle,
        if enabled {
            theme.primary
        } else {
            theme.text_muted
        },
        15.0,
    );

    let button_w = 56.0;
    let status_rect = Rect::from_min_size(
        pos2(rect.right() - 12.0 - button_w, rect.center().y - 14.0),
        vec2(button_w, 28.0),
    );
    let text_left = icon_rect.right() + 10.0;
    let text_clip = Rect::from_min_max(
        pos2(text_left, rect.top()),
        pos2(status_rect.left() - S8, rect.bottom()),
    );

    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, rect.top() + 22.0),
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
    let detail = if plugin.capabilities.is_empty() {
        format!("{state_text} · no declared capabilities")
    } else {
        format!("{state_text} · {}", plugin.capabilities.join(" · "))
    };
    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        detail,
        FontId::proportional(FS),
        theme.text_muted,
    );

    ComponentButtons::button(
        ui,
        status_rect,
        theme,
        if enabled { "ON" } else { "OFF" },
        Id::new(("web_plugin_power", plugin.plugin_id.clone())),
        if enabled {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        },
        ButtonContent::Text,
        true,
    )
}

fn plugin_row(
    ui: &mut Ui,
    plugin: &InstalledPlugin,
    enabled: bool,
    status: &PluginLifecycleStatus,
    theme: UiTheme,
    expanded: bool,
) -> PluginRowAction {
    let row_h = if expanded { 126.0 } else { 64.0 };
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

    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.top() + 19.0),
        vec2(28.0, 28.0),
    );
    ui.painter().rect_filled(
        icon_rect,
        R7,
        if enabled {
            theme.primary_soft
        } else {
            theme.secondary
        },
    );
    ComponentIcons::paint(
        ui,
        icon_rect.center(),
        UiIcon::Puzzle,
        if enabled {
            theme.primary
        } else {
            theme.text_muted
        },
        15.0,
    );
    let text_left = icon_rect.right() + 10.0;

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
        pos2(trash_rect.left() - 46.0, rect.top() + 18.0),
        vec2(40.0, 28.0),
    );

    let title_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 8.0),
        pos2(status_rect.left() - 10.0, rect.top() + 30.0),
    );

    let title_response = ui.interact(
        title_clip,
        Id::new(("plugin_name", plugin.id.clone())),
        Sense::hover(),
    );
    let display_name = felrax_core::text::ellipsize(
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
        Id::new(("plugin_name_tooltip", plugin.id.clone())),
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
        theme.text_muted,
    );

    let status_label = if enabled { "ON" } else { "OFF" };
    let toggle_clicked = ComponentButtons::button(
        ui,
        status_rect,
        theme,
        status_label,
        Id::new(("plugin_power", plugin.id.clone())),
        if enabled {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        },
        ButtonContent::Text,
        true,
    );

    if expanded {
        let detail_rect = Rect::from_min_max(
            pos2(text_left, rect.top() + 68.0),
            pos2(rect.right() - 12.0, rect.bottom() - 10.0),
        );
        ui.painter().with_clip_rect(detail_rect).text(
            detail_rect.left_top(),
            Align2::LEFT_TOP,
            if plugin.capabilities.is_empty() {
                "Capabilities: none declared".to_owned()
            } else {
                format!(
                    "Capabilities: {}",
                    plugin
                        .capabilities
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" · ")
                )
            },
            FontId::proportional(FS),
            theme.text_muted,
        );
    }

    if uninstall_clicked {
        PluginRowAction::Uninstall
    } else if toggle_clicked {
        PluginRowAction::Toggle
    } else if response.clicked() {
        PluginRowAction::Details
    } else {
        PluginRowAction::None
    }
}
