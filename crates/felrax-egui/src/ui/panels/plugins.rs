use crate::ui::components::tokens::*;
use crate::{
    storage::AppStorage,
    ui::{
        components::{
            ComponentButtons, ComponentDisplay, ComponentIcons, ComponentPanelControls,
            EmptyStateContent, PanelShell, PillState, UiIcon, UiTheme,
        },
        state::UiStateHandle,
    },
};
use eframe::egui::{Align2, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use felrax_core::platform::extensions::{Extension, ExtensionManager};
use std::cell::Cell;

pub struct PluginsPanel {
    plugins: Vec<Extension>,
    menu_state: UiStateHandle,
}

impl PluginsPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            plugins: ExtensionManager::discover(),
            menu_state,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, storage: &mut AppStorage) {
        if !self.menu_state.read().show_plugins_selection {
            return;
        }

        let active_count = self
            .plugins
            .iter()
            .filter(|plugin| storage.is_plugin_enabled(&plugin.id))
            .count();

        let subtitle = format!("{active_count} of {} active", self.plugins.len());

        let refresh_requested = Cell::new(false);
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
                        self.plugins = ExtensionManager::discover();
                    }
                    if self.plugins.is_empty() {
                        ComponentDisplay::empty_state(
                            ui,
                            theme,
                            EmptyStateContent {
                                icon: UiIcon::Puzzle,
                                title: "No plugins installed",
                                body: "Install an extension to enable extra Felrax features.",
                            },
                        );

                        return;
                    }

                    for plugin in &self.plugins {
                        let enabled = storage.is_plugin_enabled(&plugin.id);

                        if plugin_row(ui, plugin, enabled, theme) {
                            if enabled {
                                ExtensionManager::stop(plugin);
                                storage.disable_plugin(&plugin.id);
                            } else {
                                ExtensionManager::start(plugin);
                                storage.enable_plugin(plugin.id.clone());
                            }
                        }

                        ui.add_space(S8);
                    }
                },
            );

        if response.close_clicked {
            self.menu_state.write().show_plugins_selection = false;
        }
    }
}

fn plugin_row(ui: &mut Ui, plugin: &Extension, enabled: bool, theme: UiTheme) -> bool {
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

    let status_rect = Rect::from_min_size(
        pos2(rect.right() - 48.0, rect.top() + 21.0),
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

    ui.painter().with_clip_rect(desc_clip).text(
        pos2(text_left, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        plugin.name.to_string(),
        FontId::proportional(FS),
        theme.text_muted,
    );

    ComponentDisplay::status_pill(
        ui,
        status_rect,
        theme,
        if enabled { "ON" } else { "OFF" },
        if enabled {
            PillState::Active
        } else {
            PillState::Inactive
        },
    );

    response.clicked() || checkbox_clicked
}
