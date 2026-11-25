//! Felrax server controls.

use crate::ui::components::{ActionButtonSpec, ButtonSpec};
use crate::ui::panels::plugins::{PluginsPanel, plugin_section_label};
#[cfg(not(target_arch = "wasm32"))]
use crate::ui::{
    components::{ButtonContent, ButtonSize, ButtonVariant, ComponentInputs, TextInputSpec},
    toast::Toast,
};
use crate::ui::{
    components::{ComponentButtons, ComponentIcons, UiIcon, UiTheme, tokens::*},
    toast::Toasts,
};
use eframe::egui::{Align, Frame, Id, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use felrax_core::{
    network::bus::{ServerConnectionState, ServerReplayDiagnostics},
    platform::try_get_platform_context,
    profile::{FelraxServer, ProfileStoreHandle},
};

impl PluginsPanel {
    pub(crate) fn show_felrax_servers(&mut self, ui: &mut Ui, theme: UiTheme, toasts: &mut Toasts) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = toasts;
            let Some(context) = try_get_platform_context() else {
                ui.label("Felrax servers require an initialized runtime.");
                return;
            };
            let server = context
                .profile
                .read()
                .settings
                .felrax_servers
                .iter()
                .find(|server| server.is_public_server())
                .cloned()
                .unwrap_or_else(FelraxServer::public_default);
            let connection = server.enabled.then(|| {
                context
                    .network
                    .server_connection("felrax-wasm-server")
                    .unwrap_or(ServerConnectionState::Connecting)
            });
            plugin_section_label(ui, theme, "Configured servers");
            if matches!(
                server_card(ui, theme, &server, connection, None),
                ServerAction::Toggle
            ) {
                update_server(&context.profile_store, &server.id, |entry| {
                    entry.enabled = !entry.enabled
                });
            }
            ui.add_space(S8);
            ui.colored_label(
                theme.text_muted,
                "Browser mode uses this deployment's configured server through its same-origin proxy. Set the server and proxy in felrax.config.json.",
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(context) = try_get_platform_context() else {
                ui.label("Felrax servers require an initialized runtime.");
                return;
            };
            let servers = context.profile.read().settings.felrax_servers.clone();
            plugin_section_label(ui, theme, "Configured servers");
            if servers.is_empty() {
                empty_servers_card(ui, theme);
            } else {
                for server in servers {
                    if self.editing_felrax_server_id.as_deref() == Some(server.id.as_str()) {
                        self.show_felrax_server_editor(ui, theme, &server, toasts);
                    } else {
                        let diagnostics = context.network.server_replay_diagnostics(&server.id);
                        let connection = server.enabled.then(|| {
                            context
                                .network
                                .server_connection(&server.id)
                                .unwrap_or(ServerConnectionState::Connecting)
                        });
                        match server_card(ui, theme, &server, connection, diagnostics) {
                            ServerAction::Toggle => {
                                update_server(&context.profile_store, &server.id, |entry| {
                                    entry.enabled = !entry.enabled;
                                });
                            }
                            ServerAction::Edit => self.begin_felrax_server_edit(&server),
                            ServerAction::Remove => {
                                let id = server.id.clone();
                                context.profile_store.edit(|profile| {
                                    profile
                                        .settings
                                        .felrax_servers
                                        .retain(|entry| entry.id != id);
                                });
                                toasts.add(Toast::success("Felrax server removed"));
                            }
                            ServerAction::None => {}
                        }
                    }
                    ui.add_space(S10);
                }
            }

            ui.add_space(S8);
            Frame::new()
                .fill(theme.card)
                .stroke(Stroke::new(SW, theme.border))
                .corner_radius(R8)
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    let input_theme = input_theme(theme);
                    plugin_section_label(ui, theme, "Add Felrax server");
                    field_label(ui, theme, "Server name");
                    ComponentInputs::text_input(
                        ui,
                        input_theme,
                        TextInputSpec::text("felrax_server_name", "Operations server"),
                        &mut self.felrax_server_name,
                    );
                    ui.add_space(S10);
                    field_label(ui, theme, "Endpoint");
                    ComponentInputs::text_input(
                        ui,
                        input_theme,
                        TextInputSpec::text(
                            "felrax_server_endpoint",
                            "https://relay.example.com:50051",
                        ),
                        &mut self.felrax_server_endpoint,
                    );
                    ui.add_space(S10);
                    let valid = !self.felrax_server_name.trim().is_empty()
                        && valid_endpoint(&self.felrax_server_endpoint);
                    if full_width_button(
                        ui,
                        theme,
                        "Add server",
                        Id::unique("felrax_server_add"),
                        ButtonVariant::Accent,
                        ButtonContent::IconLeading(UiIcon::Plus),
                        valid,
                    ) {
                        context.profile_store.edit(|profile| {
                            profile.settings.felrax_servers.push(FelraxServer {
                                id: uuid::Uuid::new_v4().to_string(),
                                name: self.felrax_server_name.trim().to_owned(),
                                endpoint: self.felrax_server_endpoint.trim().to_owned(),
                                enabled: true,
                            });
                        });
                        self.felrax_server_name.clear();
                        self.felrax_server_endpoint.clear();
                        toasts.add(Toast::success("Felrax server added"));
                    }
                });
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn begin_felrax_server_edit(&mut self, server: &FelraxServer) {
        self.editing_felrax_server_id = Some(server.id.clone());
        self.edit_felrax_server_name.clone_from(&server.name);
        self.edit_felrax_server_endpoint
            .clone_from(&server.endpoint);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn show_felrax_server_editor(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        server: &FelraxServer,
        toasts: &mut Toasts,
    ) {
        let Some(context) = try_get_platform_context() else {
            return;
        };
        Frame::new()
            .fill(theme.card)
            .stroke(Stroke::new(SW, theme.accent_green))
            .corner_radius(R8)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                let input_theme = input_theme(theme);
                field_label(ui, theme, "Server name");
                ComponentInputs::text_input(
                    ui,
                    input_theme,
                    TextInputSpec::text("felrax_edit_server_name", "Server name"),
                    &mut self.edit_felrax_server_name,
                );
                ui.add_space(S10);
                field_label(ui, theme, "Endpoint");
                ComponentInputs::text_input(
                    ui,
                    input_theme,
                    TextInputSpec::text(
                        "felrax_edit_server_endpoint",
                        "https://relay.example.com:50051",
                    ),
                    &mut self.edit_felrax_server_endpoint,
                );
                ui.add_space(S10);
                ui.horizontal(|ui| {
                    let valid = !self.edit_felrax_server_name.trim().is_empty()
                        && valid_endpoint(&self.edit_felrax_server_endpoint);
                    if ComponentButtons::action_button(
                        ui,
                        ActionButtonSpec {
                            theme,
                            label: "Save",
                            id: Id::unique(("felrax_server_save", &server.id)),
                            variant: ButtonVariant::Accent,
                            content: ButtonContent::IconLeading(UiIcon::Check),
                            size: ButtonSize::Compact,
                            enabled: valid,
                        },
                    ) {
                        let name = self.edit_felrax_server_name.trim().to_owned();
                        let endpoint = self.edit_felrax_server_endpoint.trim().to_owned();
                        update_server(&context.profile_store, &server.id, |entry| {
                            entry.name = name;
                            entry.endpoint = endpoint;
                        });
                        self.editing_felrax_server_id = None;
                        toasts.add(Toast::success("Felrax server updated"));
                    }
                    if ComponentButtons::action_button(
                        ui,
                        ActionButtonSpec {
                            theme,
                            label: "Cancel",
                            id: Id::unique(("felrax_server_cancel", &server.id)),
                            variant: ButtonVariant::Secondary,
                            content: ButtonContent::Text,
                            size: ButtonSize::Compact,
                            enabled: true,
                        },
                    ) {
                        self.editing_felrax_server_id = None;
                    }
                });
            });
    }
}

#[derive(Clone, Copy)]
enum ServerAction {
    None,
    Toggle,
    #[cfg(not(target_arch = "wasm32"))]
    Edit,
    #[cfg(not(target_arch = "wasm32"))]
    Remove,
}

fn server_card(
    ui: &mut Ui,
    theme: UiTheme,
    server: &FelraxServer,
    connection: Option<ServerConnectionState>,
    diagnostics: Option<ServerReplayDiagnostics>,
) -> ServerAction {
    let mut action = ServerAction::None;
    let (connection_label, connection_color) = match connection {
        None => ("Disabled", theme.text_muted),
        Some(ServerConnectionState::Connecting) => ("Connecting…", theme.primary),
        Some(ServerConnectionState::Connected) => ("Connected", theme.accent_green),
        Some(ServerConnectionState::Reconnecting) => ("Disconnected · retrying", theme.danger),
        Some(ServerConnectionState::Disconnected) => ("Disconnected", theme.danger),
    };
    let stroke = Stroke::new(
        SW,
        connection_color.gamma_multiply(if connection.is_some() { 0.65 } else { 0.35 }),
    );
    Frame::new()
        .fill(connection_color.gamma_multiply(if connection.is_some() { 0.10 } else { 0.0 }))
        .stroke(stroke)
        .corner_radius(R8)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                ui.painter().rect_filled(icon_rect, R8, theme.primary_soft);
                ComponentIcons::paint(
                    ui,
                    icon_rect.center(),
                    UiIcon::NetworkWeb,
                    connection_color,
                    SECTION_ICON,
                );
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(&server.name)
                            .size(FM)
                            .color(theme.text)
                            .strong(),
                    );
                    ui.label(
                        RichText::new(server.normalized_endpoint())
                            .size(F10)
                            .color(theme.text_muted)
                            .monospace(),
                    );
                    ui.label(
                        RichText::new(connection_label)
                            .size(F10)
                            .color(connection_color),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (_, rect) = ui.allocate_space(vec2(38.0, 22.0));
                    if ComponentButtons::toggle(
                        ui,
                        rect,
                        theme,
                        server.enabled,
                        Id::unique(("felrax_server_enabled", &server.id)),
                        true,
                    ) {
                        action = ServerAction::Toggle;
                    }
                });
            });
            #[cfg(not(target_arch = "wasm32"))]
            {
                ui.add_space(S8);
                ui.horizontal(|ui| {
                    if ComponentButtons::action_button(
                        ui,
                        ActionButtonSpec {
                            theme,
                            label: "Edit",
                            id: Id::unique(("felrax_server_edit", &server.id)),
                            variant: ButtonVariant::Secondary,
                            content: ButtonContent::IconLeading(UiIcon::Pencil),
                            size: ButtonSize::Compact,
                            enabled: true,
                        },
                    ) {
                        action = ServerAction::Edit;
                    }
                    if ComponentButtons::action_button(
                        ui,
                        ActionButtonSpec {
                            theme,
                            label: "Remove",
                            id: Id::unique(("felrax_server_remove", &server.id)),
                            variant: ButtonVariant::Danger,
                            content: ButtonContent::IconLeading(UiIcon::Trash),
                            size: ButtonSize::Compact,
                            enabled: true,
                        },
                    ) {
                        action = ServerAction::Remove;
                    }
                });
            }
            if let Some(diagnostics) = diagnostics {
                ui.add_space(S6);
                ui.label(
                    RichText::new(format!(
                        "History: {} scanned · {} delivered · {} failed · {} server total",
                        diagnostics.scanned,
                        diagnostics
                            .cached_delivered
                            .saturating_add(diagnostics.replay_delivered),
                        diagnostics.decrypt_failed,
                        diagnostics.server_total,
                    ))
                    .size(F10)
                    .color(theme.text_muted)
                    .monospace(),
                );
            }
        });
    action
}

fn update_server(
    profile_store: &ProfileStoreHandle,
    id: &str,
    update: impl FnOnce(&mut FelraxServer),
) {
    profile_store.edit(|profile| {
        if let Some(server) = profile
            .settings
            .felrax_servers
            .iter_mut()
            .find(|server| server.id == id)
        {
            update(server);
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn empty_servers_card(ui: &mut Ui, theme: UiTheme) {
    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R8)
        .inner_margin(Margin::symmetric(12, 24))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("No Felrax servers configured yet")
                        .size(F11)
                        .color(theme.text_muted),
                );
            });
        });
}

#[cfg(not(target_arch = "wasm32"))]
fn input_theme(theme: UiTheme) -> UiTheme {
    let mut input = theme;
    input.input = theme.bg;
    input.input_hover = theme.card_hover;
    input
}

#[cfg(not(target_arch = "wasm32"))]
fn field_label(ui: &mut Ui, theme: UiTheme, label: &str) {
    ui.label(
        RichText::new(label)
            .size(F11)
            .color(theme.text_muted)
            .strong(),
    );
    ui.add_space(S4);
}

#[cfg(not(target_arch = "wasm32"))]
fn valid_endpoint(endpoint: &str) -> bool {
    let endpoint = endpoint.trim();
    !endpoint.is_empty() && endpoint.contains(':') && !endpoint.chars().any(char::is_whitespace)
}

#[cfg(not(target_arch = "wasm32"))]
fn full_width_button(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    id: Id,
    variant: ButtonVariant,
    content: ButtonContent,
    enabled: bool,
) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ButtonSize::Regular.height()));
    ComponentButtons::button(
        ui,
        ButtonSpec {
            rect,
            theme,
            label,
            id,
            variant,
            content,
            enabled,
        },
    )
}
