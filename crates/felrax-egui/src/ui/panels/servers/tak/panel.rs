//! TAK server panel and tab navigation.

use super::cards::{
    TakServerCardAction, empty_servers_card, field_label, full_width_button, tak_server_card,
};
use super::editor::update_tak_server;
use crate::ui::components::tokens::{F9, R8, S4, S8, S10, S12, SW};
use crate::ui::components::{
    ButtonContent, ButtonSpec, ButtonVariant, ComponentButtons, ComponentInputs, ComponentRows,
    InputWidth, TextInputSpec, UiIcon, UiTheme,
};
use crate::ui::panels::plugins::{PluginsPanel, PluginsPanelTab, plugin_section_label};
use crate::ui::toast::{Toast, Toasts};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{Frame, Id, Margin, RichText, Stroke, Ui, vec2};
use felrax_core::dispatcher::DispatcherEvent;
use felrax_core::platform::try_get_platform_context;
use felrax_core::profile::{TakServer, TakServerProtocol};
use std::cell::Cell;

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
use super::editor::import_tak_certificate_package;
#[cfg(target_os = "android")]
use super::editor::load_tak_file;
#[cfg(target_arch = "wasm32")]
use super::editor::start_browser_tak_import;
#[cfg(target_os = "android")]
use felrax_core::platform::invite_io::{open_tak_file, poll_tak_file_selection};

impl PluginsPanel {
    pub(crate) fn show_tak_servers(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        toasts: &mut Toasts,
        runtime: &UiRuntime,
    ) {
        let Some(context) = try_get_platform_context() else {
            ui.label("TAK servers require an initialized runtime.");
            return;
        };

        #[cfg(target_arch = "wasm32")]
        ui.colored_label(
            theme.text_muted,
            "TAK package import and saved settings are available here, but live TAK connections are disabled in browsers because they require raw TCP/UDP sockets. Use the native app to connect.",
        );

        #[cfg(target_arch = "wasm32")]
        if let Some(result) = self
            .tak_browser_import_result
            .as_ref()
            .map(crossbeam_channel::Receiver::try_recv)
        {
            match result {
                Ok(result) => {
                    self.tak_browser_import_result = None;
                    match result {
                        Ok(Some(import)) => self.accept_tak_import(import, toasts),
                        Ok(None) => {}
                        Err(error) => {
                            toasts.add(Toast::error(format!("TAK import failed: {error}")));
                        }
                    }
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.tak_browser_import_result = None;
                    toasts.add(Toast::error(
                        "TAK import failed while reading the selected file",
                    ));
                }
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(33));
                }
            }
        }

        #[cfg(target_os = "android")]
        if self.tak_import_pending
            && let Some(result) = poll_tak_file_selection()
        {
            self.tak_import_pending = false;
            match result {
                Ok(path) => {
                    let imported = load_tak_file(
                        std::path::Path::new(&path),
                        &self.tak_server_package_password,
                    );
                    let _ = std::fs::remove_file(&path);
                    match imported {
                        Ok(import) => self.accept_tak_import(import, toasts),
                        Err(error) => {
                            toasts.add(Toast::error(format!("TAK import failed: {error}")));
                        }
                    }
                }
                Err(error) => {
                    toasts.add(Toast::error(format!("TAK import failed: {error}")));
                }
            }
        }

        let servers = context.profile.read().settings.tak_servers.clone();
        let mut persist_tak_objects = context.profile.read().settings.tak_objects_persistent;
        if ComponentRows::toggle_card(
            ui,
            theme,
            "Persist received TAK objects",
            "Save items received from TAK so they return after restart. Previously cached items stay visible when disabled.",
            &mut persist_tak_objects,
            58.0,
            false,
        ) {
            context
                .profile_store
                .edit(|profile| profile.settings.tak_objects_persistent = persist_tak_objects);
            runtime
                .dispatcher()
                .dispatch(DispatcherEvent::ProfileChanged);
        }
        ui.add_space(S12);

        plugin_section_label(ui, theme, "Configured servers");
        if servers.is_empty() {
            empty_servers_card(ui, theme);
        } else {
            for server in servers {
                if self.editing_server_id.as_deref() == Some(server.id.as_str()) {
                    self.show_server_editor(ui, theme, &server, toasts);
                    ui.add_space(S10);
                    continue;
                }

                let server_status = runtime.tak_server_status(&server.id);
                match tak_server_card(ui, theme, &server, server_status.as_ref(), runtime) {
                    TakServerCardAction::ToggleEnabled => {
                        update_tak_server(&context.profile_store, &server.id, |entry| {
                            entry.enabled = !entry.enabled;
                        });
                    }
                    TakServerCardAction::ToggleSend => {
                        update_tak_server(&context.profile_store, &server.id, |entry| {
                            entry.send_to_tak = !entry.send_to_tak;
                        });
                    }
                    TakServerCardAction::ToggleReceive => {
                        update_tak_server(&context.profile_store, &server.id, |entry| {
                            entry.receive_from_tak = !entry.receive_from_tak;
                        });
                    }
                    TakServerCardAction::ToggleLocation => {
                        update_tak_server(&context.profile_store, &server.id, |entry| {
                            entry.send_location_to_tak = !entry.send_location_to_tak;
                        });
                    }
                    TakServerCardAction::Edit => self.begin_server_edit(&server),
                    TakServerCardAction::Remove => {
                        let id = server.id.clone();
                        context.profile_store.edit(|profile| {
                            profile.settings.tak_servers.retain(|entry| entry.id != id);
                        });
                        toasts.add(Toast::success("TAK server removed"));
                    }
                    TakServerCardAction::None => {}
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
                let mut input_theme = theme;
                input_theme.input = theme.bg;
                input_theme.input_hover = theme.card_hover;
                plugin_section_label(ui, theme, "Add TAK server");
                if self.tak_server_imports.len() > 1 {
                    let selected_name = self
                        .tak_server_imports
                        .get(self.tak_server_import_index)
                        .map(|import| import.name.as_str())
                        .unwrap_or("TAK server");
                    let mut selected_index = self.tak_server_import_index;
                    ComponentInputs::combo(
                        ui,
                        "tak_server_import_selection",
                        selected_name,
                        InputWidth::Fill,
                        input_theme,
                        |ui| {
                            for (index, import) in self.tak_server_imports.iter().enumerate() {
                                if ui
                                    .selectable_label(index == selected_index, &import.name)
                                    .clicked()
                                {
                                    selected_index = index;
                                }
                            }
                        },
                    );
                    if selected_index != self.tak_server_import_index {
                        self.tak_server_import_index = selected_index;
                        self.apply_selected_tak_import();
                    }
                    ui.add_space(S8);
                }
                field_label(ui, theme, "Server name");
                ComponentInputs::text_input(
                    ui,
                    input_theme,
                    TextInputSpec::text("tak_server_name", "Operations server"),
                    &mut self.tak_server_name,
                );
                ui.add_space(S10);
                field_label(ui, theme, "Address or hostname");
                ComponentInputs::text_input(
                    ui,
                    input_theme,
                    TextInputSpec::text("tak_server_host", "tak.example.com"),
                    &mut self.tak_server_host,
                );
                ui.add_space(S10);
                let field_width = ((ui.available_width() - S8) * 0.5).max(90.0);
                ui.columns(2, |columns| {
                    field_label(&mut columns[0], theme, "Protocol");
                    ComponentInputs::combo(
                        &mut columns[0],
                        "tak_server_protocol",
                        self.tak_server_protocol.label(),
                        InputWidth::Exact(field_width),
                        input_theme,
                        |ui| {
                            for protocol in TakServerProtocol::ALL {
                                if ui
                                    .selectable_label(
                                        *protocol == self.tak_server_protocol,
                                        protocol.label(),
                                    )
                                    .clicked()
                                {
                                    let previous_default =
                                        self.tak_server_protocol.default_port().to_string();
                                    self.tak_server_protocol = *protocol;
                                    if self.tak_server_port.is_empty()
                                        || self.tak_server_port == previous_default
                                    {
                                        self.tak_server_port = protocol.default_port().to_string();
                                    }
                                }
                            }
                        },
                    );
                    field_label(&mut columns[1], theme, "Port");
                    ComponentInputs::text_input(
                        &mut columns[1],
                        input_theme,
                        TextInputSpec::text("tak_server_port", "8089")
                            .width(InputWidth::Exact(field_width)),
                        &mut self.tak_server_port,
                    );
                });
                ui.add_space(S8);
                field_label(ui, theme, "Marti API HTTPS port (optional)");
                ComponentInputs::text_input(
                    ui,
                    input_theme,
                    TextInputSpec::text("tak_server_api_port", "blank disables Marti API"),
                    &mut self.tak_server_api_port,
                );
                ui.label(
                    RichText::new(
                        "Leave blank for TCP-only CoT. Marti groups and missions use HTTPS.",
                    )
                    .size(F9)
                    .color(theme.text_muted),
                );
                let needs_certificate = matches!(
                    self.tak_server_protocol,
                    TakServerProtocol::Ssl | TakServerProtocol::Quic
                ) || !self.tak_server_api_port.trim().is_empty();
                ui.add_space(S8);
                field_label(ui, theme, "TAK callsign (optional)");
                ComponentInputs::text_input(
                    ui,
                    input_theme,
                    TextInputSpec::text("tak_server_callsign", "use Felrax callsign"),
                    &mut self.tak_server_callsign,
                );
                ui.label(
                    RichText::new(
                        "CoT location reports keep the Felrax UID and use this callsign.",
                    )
                    .size(F9)
                    .color(theme.text_muted),
                );
                if needs_certificate {
                    ui.add_space(S8);
                    field_label(ui, theme, "TLS certificate name (optional)");
                    ComponentInputs::text_input(
                        ui,
                        input_theme,
                        TextInputSpec::text("tak_server_verify_name", "defaults to server host"),
                        &mut self.tak_server_verify_name,
                    );
                }
                ui.add_space(S8);
                if needs_certificate {
                    field_label(ui, theme, "Package password");
                    ComponentInputs::password_input(
                        ui,
                        input_theme,
                        "tak_server_package_password",
                        &mut self.tak_server_package_password,
                        InputWidth::Fill,
                        "atakatak",
                    );
                    ui.add_space(S8);
                }
                if needs_certificate
                    && full_width_button(
                        ui,
                        theme,
                        "Import TAK ZIP package or certificate",
                        Id::unique("tak_server_import_package"),
                        ButtonVariant::Secondary,
                        ButtonContent::IconLeading(UiIcon::Upload),
                        true,
                    )
                {
                    #[cfg(target_os = "android")]
                    {
                        match open_tak_file() {
                            Ok(()) => self.tak_import_pending = true,
                            Err(error) => {
                                toasts.add(Toast::error(format!("TAK import failed: {error}")));
                            }
                        }
                    }
                    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
                    match import_tak_certificate_package(&self.tak_server_package_password) {
                        Ok(Some(import)) => self.accept_tak_import(import, toasts),
                        Ok(None) => {}
                        Err(error) => {
                            toasts.add(Toast::error(format!("TAK import failed: {error}")));
                        }
                    }
                    #[cfg(target_arch = "wasm32")]
                    match start_browser_tak_import(&self.tak_server_package_password) {
                        Ok(receiver) => self.tak_browser_import_result = Some(receiver),
                        Err(error) => {
                            toasts.add(Toast::error(format!("TAK import failed: {error}")));
                        }
                    }
                }
                if let Some(name) = &self.tak_server_certificate_package_name {
                    ui.label(
                        eframe::egui::RichText::new(name)
                            .size(F9)
                            .color(theme.accent_green),
                    );
                }
                ui.add_space(S8);
                let valid_port = self
                    .tak_server_port
                    .parse::<u16>()
                    .ok()
                    .filter(|port| *port > 0);
                let valid_api_port = self
                    .tak_server_api_port
                    .trim()
                    .parse::<u16>()
                    .ok()
                    .or_else(|| self.tak_server_api_port.trim().is_empty().then_some(0));
                let valid = !self.tak_server_name.trim().is_empty()
                    && !self.tak_server_host.trim().is_empty()
                    && valid_port.is_some()
                    && valid_api_port.is_some();
                if full_width_button(
                    ui,
                    theme,
                    "Add server",
                    Id::unique("tak_server_add"),
                    ButtonVariant::Accent,
                    ButtonContent::IconLeading(UiIcon::Plus),
                    valid,
                ) {
                    let server = TakServer {
                        id: uuid::Uuid::new_v4().to_string(),
                        name: self.tak_server_name.trim().to_owned(),
                        host: self.tak_server_host.trim().to_owned(),
                        port: valid_port.unwrap_or_default(),
                        api_port: valid_api_port.unwrap_or_default(),
                        protocol: self.tak_server_protocol,
                        enabled: true,
                        send_to_tak: true,
                        receive_from_tak: true,
                        send_location_to_tak: true,
                        tak_broadcast_chat_enabled: true,
                        certificate_package: None,
                        certificate_package_name: self.tak_server_certificate_package_name.clone(),
                        verify_name: (!self.tak_server_verify_name.trim().is_empty())
                            .then(|| self.tak_server_verify_name.trim().to_owned()),
                        client_certificate_pem: self.tak_server_client_certificate_pem.take(),
                        client_private_key_pem: self.tak_server_client_private_key_pem.take(),
                        ca_certificate_pem: self.tak_server_ca_certificate_pem.take(),
                        tak_callsign: (!self.tak_server_callsign.trim().is_empty())
                            .then(|| self.tak_server_callsign.trim().to_owned()),
                    };
                    context.profile_store.edit(|profile| {
                        profile.settings.tak_servers.push(server);
                    });
                    #[cfg(not(target_arch = "wasm32"))]
                    if !self.tak_server_imports.is_empty() {
                        self.tak_server_imports.remove(self.tak_server_import_index);
                        self.tak_server_import_index = 0;
                        if self.tak_server_imports.is_empty() {
                            self.reset_tak_server_draft();
                        } else {
                            self.apply_selected_tak_import();
                        }
                    } else {
                        self.reset_tak_server_draft();
                    }
                    #[cfg(target_arch = "wasm32")]
                    self.reset_tak_server_draft();
                    toasts.add(Toast::success("TAK server added"));
                }
            });
    }
}

pub(crate) fn servers_tabs(
    ui: &mut Ui,
    theme: UiTheme,
    selected: &Cell<PluginsPanelTab>,
    felrax_server_count: usize,
    server_count: usize,
    plugin_count: usize,
    show_plugins: bool,
) {
    Frame::new()
        .fill(theme.secondary.gamma_multiply(0.55))
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R8)
        .inner_margin(Margin::same(4))
        .show(ui, |ui| {
            let columns = if show_plugins { 3.0 } else { 2.0 };
            let width = ((ui.available_width() - S8) / columns).max(1.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = S4;
                let (_, felrax_rect) = ui.allocate_space(vec2(width, 32.0));
                if ComponentButtons::button(
                    ui,
                    ButtonSpec {
                        rect: felrax_rect,
                        theme,
                        label: &format!("Servers  {felrax_server_count}"),
                        id: Id::unique("plugins_servers_tab_felrax"),
                        variant: if selected.get() == PluginsPanelTab::FelraxServers {
                            ButtonVariant::Accent
                        } else {
                            ButtonVariant::Ghost
                        },
                        content: ButtonContent::IconLeading(UiIcon::NetworkWeb),
                        enabled: true,
                    },
                ) {
                    selected.set(PluginsPanelTab::FelraxServers);
                }
                let (_, servers_rect) = ui.allocate_space(vec2(width, 32.0));
                if ComponentButtons::button(
                    ui,
                    ButtonSpec {
                        rect: servers_rect,
                        theme,
                        label: &if cfg!(target_arch = "wasm32") {
                            "TAK Servers".to_owned()
                        } else {
                            format!("TAK Servers  {server_count}")
                        },
                        id: Id::unique("plugins_servers_tab_servers"),
                        variant: if selected.get() == PluginsPanelTab::TakServers {
                            ButtonVariant::Accent
                        } else {
                            ButtonVariant::Ghost
                        },
                        content: ButtonContent::IconLeading(UiIcon::NetworkWeb),
                        enabled: !cfg!(target_arch = "wasm32"),
                    },
                ) {
                    selected.set(PluginsPanelTab::TakServers);
                }
                if show_plugins {
                    let (_, plugins_rect) = ui.allocate_space(vec2(width, 32.0));
                    if ComponentButtons::button(
                        ui,
                        ButtonSpec {
                            rect: plugins_rect,
                            theme,
                            label: &format!("Plugins  {plugin_count}"),
                            id: Id::unique("plugins_servers_tab_plugins"),
                            variant: if selected.get() == PluginsPanelTab::Plugins {
                                ButtonVariant::Accent
                            } else {
                                ButtonVariant::Ghost
                            },
                            content: ButtonContent::IconLeading(UiIcon::Puzzle),
                            enabled: true,
                        },
                    ) {
                        selected.set(PluginsPanelTab::Plugins);
                    }
                }
            });
        });
    #[cfg(target_arch = "wasm32")]
    ui.colored_label(
        theme.text_muted,
        "TAK server connections require the native app. Browsers cannot open TAK TCP/UDP sockets.",
    );
}
