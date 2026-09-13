use super::{PluginsPanel, plugin_section_label};
use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentIcons,
        ComponentInputs, InputWidth, TextInputSpec, UiIcon, UiTheme, tokens::*,
    },
    toast::{Toast, Toasts},
};
use eframe::egui::{Align, Frame, Id, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use felrax_core::{
    platform::try_get_platform_context,
    profile::{FelraxServer, ProfileStoreHandle},
};

impl PluginsPanel {
    pub(super) fn show_felrax_servers(&mut self, ui: &mut Ui, theme: UiTheme, toasts: &mut Toasts) {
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
                    match server_card(ui, theme, &server, diagnostics) {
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
                field_label(ui, theme, "Access token");
                ComponentInputs::password_input(
                    ui,
                    input_theme,
                    "felrax_server_token",
                    &mut self.felrax_server_token,
                    InputWidth::Fill,
                    "Optional bearer token",
                );
                ui.add_space(S10);
                field_label(ui, theme, "Subscription token");
                ComponentInputs::password_input(
                    ui,
                    input_theme,
                    "felrax_server_subscription_token",
                    &mut self.felrax_server_subscription_token,
                    InputWidth::Fill,
                    "Optional public-server group token",
                );
                ui.add_space(S10);
                let valid = !self.felrax_server_name.trim().is_empty()
                    && valid_endpoint(&self.felrax_server_endpoint);
                if full_width_button(
                    ui,
                    theme,
                    "Add server",
                    Id::new("felrax_server_add"),
                    ButtonVariant::Accent,
                    ButtonContent::IconLeading(UiIcon::Plus),
                    valid,
                ) {
                    context.profile_store.edit(|profile| {
                        profile.settings.felrax_servers.push(FelraxServer {
                            id: uuid::Uuid::new_v4().to_string(),
                            name: self.felrax_server_name.trim().to_owned(),
                            endpoint: self.felrax_server_endpoint.trim().to_owned(),
                            access_token: self.felrax_server_token.clone(),
                            subscription_token: self.felrax_server_subscription_token.clone(),
                            enabled: true,
                        });
                    });
                    self.felrax_server_name.clear();
                    self.felrax_server_endpoint.clear();
                    self.felrax_server_token.clear();
                    self.felrax_server_subscription_token.clear();
                    toasts.add(Toast::success("Felrax server added"));
                }
            });
    }

    fn begin_felrax_server_edit(&mut self, server: &FelraxServer) {
        self.editing_felrax_server_id = Some(server.id.clone());
        self.edit_felrax_server_name.clone_from(&server.name);
        self.edit_felrax_server_endpoint
            .clone_from(&server.endpoint);
        self.edit_felrax_server_token
            .clone_from(&server.access_token);
        self.edit_felrax_server_subscription_token
            .clone_from(&server.subscription_token);
    }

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
                field_label(ui, theme, "Access token");
                ComponentInputs::password_input(
                    ui,
                    input_theme,
                    "felrax_edit_server_token",
                    &mut self.edit_felrax_server_token,
                    InputWidth::Fill,
                    "Optional bearer token",
                );
                ui.add_space(S10);
                field_label(ui, theme, "Subscription token");
                ComponentInputs::password_input(
                    ui,
                    input_theme,
                    "felrax_edit_server_subscription_token",
                    &mut self.edit_felrax_server_subscription_token,
                    InputWidth::Fill,
                    "Optional public-server group token",
                );
                ui.add_space(S10);
                ui.horizontal(|ui| {
                    let valid = !self.edit_felrax_server_name.trim().is_empty()
                        && valid_endpoint(&self.edit_felrax_server_endpoint);
                    if ComponentButtons::action_button(
                        ui,
                        theme,
                        "Save",
                        Id::new(("felrax_server_save", &server.id)),
                        ButtonVariant::Accent,
                        ButtonContent::IconLeading(UiIcon::Check),
                        ButtonSize::Compact,
                        valid,
                    ) {
                        let name = self.edit_felrax_server_name.trim().to_owned();
                        let endpoint = self.edit_felrax_server_endpoint.trim().to_owned();
                        let token = self.edit_felrax_server_token.clone();
                        let subscription_token = self.edit_felrax_server_subscription_token.clone();
                        update_server(&context.profile_store, &server.id, |entry| {
                            entry.name = name;
                            entry.endpoint = endpoint;
                            entry.access_token = token;
                            entry.subscription_token = subscription_token;
                        });
                        self.editing_felrax_server_id = None;
                        toasts.add(Toast::success("Felrax server updated"));
                    }
                    if ComponentButtons::action_button(
                        ui,
                        theme,
                        "Cancel",
                        Id::new(("felrax_server_cancel", &server.id)),
                        ButtonVariant::Secondary,
                        ButtonContent::Text,
                        ButtonSize::Compact,
                        true,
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
    Edit,
    Remove,
}

fn server_card(
    ui: &mut Ui,
    theme: UiTheme,
    server: &FelraxServer,
    diagnostics: Option<felrax_core::network::bus::ServerReplayDiagnostics>,
) -> ServerAction {
    let mut action = ServerAction::None;
    let stroke = Stroke::new(
        SW,
        if server.enabled {
            theme.accent_green.gamma_multiply(0.65)
        } else {
            theme.border
        },
    );
    Frame::new()
        .fill(if server.enabled {
            theme.accent_green.gamma_multiply(0.10)
        } else {
            theme.card
        })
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
                    if server.enabled {
                        theme.accent_green
                    } else {
                        theme.text_muted
                    },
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
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (_, rect) = ui.allocate_space(vec2(38.0, 22.0));
                    if ComponentButtons::toggle(
                        ui,
                        rect,
                        theme,
                        server.enabled,
                        Id::new(("felrax_server_enabled", &server.id)),
                        true,
                    ) {
                        action = ServerAction::Toggle;
                    }
                });
            });
            ui.add_space(S8);
            ui.horizontal(|ui| {
                if ComponentButtons::action_button(
                    ui,
                    theme,
                    "Edit",
                    Id::new(("felrax_server_edit", &server.id)),
                    ButtonVariant::Secondary,
                    ButtonContent::IconLeading(UiIcon::Pencil),
                    ButtonSize::Compact,
                    true,
                ) {
                    action = ServerAction::Edit;
                }
                if ComponentButtons::action_button(
                    ui,
                    theme,
                    "Remove",
                    Id::new(("felrax_server_remove", &server.id)),
                    ButtonVariant::Danger,
                    ButtonContent::IconLeading(UiIcon::Trash),
                    ButtonSize::Compact,
                    true,
                ) {
                    action = ServerAction::Remove;
                }
            });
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

fn input_theme(theme: UiTheme) -> UiTheme {
    let mut input = theme;
    input.input = theme.bg;
    input.input_hover = theme.card_hover;
    input
}

fn field_label(ui: &mut Ui, theme: UiTheme, label: &str) {
    ui.label(
        RichText::new(label)
            .size(F11)
            .color(theme.text_muted)
            .strong(),
    );
    ui.add_space(S4);
}

fn valid_endpoint(endpoint: &str) -> bool {
    let endpoint = endpoint.trim();
    !endpoint.is_empty() && endpoint.contains(':') && !endpoint.chars().any(char::is_whitespace)
}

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
    ComponentButtons::button(ui, rect, theme, label, id, variant, content, enabled)
}
