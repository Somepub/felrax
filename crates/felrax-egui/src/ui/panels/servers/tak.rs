//! TAK server controls.

use crate::ui::components::{ActionButtonSpec, ButtonSpec, ComponentRows};
use crate::ui::panels::plugins::{PluginsPanel, PluginsPanelTab, plugin_section_label};
use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentIcons,
        ComponentInputs, InputWidth, TextInputSpec, UiIcon, UiTheme, tokens::*,
    },
    toast::{Toast, Toasts},
};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{
    Align, Frame, Id, Layout, Margin, RichText, Sense, Stroke, StrokeKind, Ui, vec2,
};
use felrax_core::dispatcher::DispatcherEvent;
use felrax_core::profile::TakServerConnectionState;
use felrax_core::tak::TakServerImport;
use felrax_core::tak::import_tak_file;
use felrax_core::time::now_ts;
use felrax_core::{
    platform::try_get_platform_context,
    profile::{ProfileStoreHandle, TakServer, TakServerProtocol, TakServerStatus},
};
use std::cell::Cell;

#[cfg(target_arch = "wasm32")]
use crate::ui::platform::browser_file::pick_file;

#[cfg(target_os = "android")]
use felrax_core::platform::invite_io::{open_tak_file, poll_tak_file_selection};

#[cfg(target_arch = "wasm32")]
use crate::ui::panels::BrowserTakImportReceiver;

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

    fn begin_server_edit(&mut self, server: &TakServer) {
        self.editing_server_id = Some(server.id.clone());
        self.edit_tak_server_name.clone_from(&server.name);
        self.edit_tak_server_host.clone_from(&server.host);
        self.edit_tak_server_port = server.port.to_string();
        self.edit_tak_server_api_port = if server.api_port != 0 {
            server.api_port.to_string()
        } else {
            String::new()
        };
        self.edit_tak_server_protocol = server.protocol;
        self.edit_tak_server_verify_name = server.verify_name.clone().unwrap_or_default();
        self.edit_tak_server_callsign = server.tak_callsign.clone().unwrap_or_default();
    }

    fn show_server_editor(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        server: &TakServer,
        toasts: &mut Toasts,
    ) {
        let Some(context) = try_get_platform_context() else {
            return;
        };
        Frame::new()
            .fill(theme.accent_green.gamma_multiply(0.10))
            .stroke(Stroke::new(SW, theme.accent_green.gamma_multiply(0.65)))
            .corner_radius(R8)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                let mut input_theme = theme;
                input_theme.input = theme.bg;
                input_theme.input_hover = theme.card_hover;
                plugin_section_label(ui, theme, "Editing server");
                field_label(ui, theme, "Server name");
                ComponentInputs::text_input(
                    ui,
                    input_theme,
                    TextInputSpec::text("tak_edit_server_name", "Server name"),
                    &mut self.edit_tak_server_name,
                );
                ui.add_space(S10);
                field_label(ui, theme, "Address or hostname");
                ComponentInputs::text_input(
                    ui,
                    input_theme,
                    TextInputSpec::text("tak_edit_server_host", "tak.example.com"),
                    &mut self.edit_tak_server_host,
                );
                ui.add_space(S10);
                let field_width = ((ui.available_width() - S8) * 0.5).max(90.0);
                ui.columns(2, |columns| {
                    field_label(&mut columns[0], theme, "Protocol");
                    ComponentInputs::combo(
                        &mut columns[0],
                        "tak_edit_server_protocol",
                        self.edit_tak_server_protocol.label(),
                        InputWidth::Exact(field_width),
                        input_theme,
                        |ui| {
                            for protocol in TakServerProtocol::ALL {
                                if ui
                                    .selectable_label(
                                        *protocol == self.edit_tak_server_protocol,
                                        protocol.label(),
                                    )
                                    .clicked()
                                {
                                    let previous =
                                        self.edit_tak_server_protocol.default_port().to_string();
                                    self.edit_tak_server_protocol = *protocol;
                                    if self.edit_tak_server_port.is_empty()
                                        || self.edit_tak_server_port == previous
                                    {
                                        self.edit_tak_server_port =
                                            protocol.default_port().to_string();
                                    }
                                }
                            }
                        },
                    );
                    field_label(&mut columns[1], theme, "Port");
                    ComponentInputs::text_input(
                        &mut columns[1],
                        input_theme,
                        TextInputSpec::text("tak_edit_server_port", "8089")
                            .width(InputWidth::Exact(field_width)),
                        &mut self.edit_tak_server_port,
                    );
                });
                ui.add_space(S8);
                field_label(ui, theme, "Marti API HTTPS port (optional)");
                ComponentInputs::text_input(
                    ui,
                    input_theme,
                    TextInputSpec::text("tak_edit_server_api_port", "blank disables Marti API"),
                    &mut self.edit_tak_server_api_port,
                );
                ui.label(
                    RichText::new(
                        "Leave blank for TCP-only CoT. Marti groups and missions use HTTPS.",
                    )
                    .size(F9)
                    .color(theme.text_muted),
                );
                let needs_certificate = matches!(
                    self.edit_tak_server_protocol,
                    TakServerProtocol::Ssl | TakServerProtocol::Quic
                ) || !self.edit_tak_server_api_port.trim().is_empty();
                ui.add_space(S8);
                field_label(ui, theme, "TAK callsign (optional)");
                ComponentInputs::text_input(
                    ui,
                    input_theme,
                    TextInputSpec::text("tak_edit_server_callsign", "use Felrax callsign"),
                    &mut self.edit_tak_server_callsign,
                );
                if needs_certificate {
                    ui.add_space(S8);
                    field_label(ui, theme, "TLS certificate name (optional)");
                    ComponentInputs::text_input(
                        ui,
                        input_theme,
                        TextInputSpec::text(
                            "tak_edit_server_verify_name",
                            "defaults to server host",
                        ),
                        &mut self.edit_tak_server_verify_name,
                    );
                }
                ui.add_space(S10);
                let valid_port = self
                    .edit_tak_server_port
                    .parse::<u16>()
                    .ok()
                    .filter(|port| *port > 0);
                let valid_api_port = self
                    .edit_tak_server_api_port
                    .trim()
                    .parse::<u16>()
                    .ok()
                    .or_else(|| self.edit_tak_server_api_port.trim().is_empty().then_some(0));
                let valid = !self.edit_tak_server_name.trim().is_empty()
                    && !self.edit_tak_server_host.trim().is_empty()
                    && valid_port.is_some()
                    && valid_api_port.is_some();
                ui.horizontal(|ui| {
                    if ComponentButtons::action_button(
                        ui,
                        ActionButtonSpec {
                            theme,
                            label: "Save",
                            id: Id::unique(("tak_server_save", &server.id)),
                            variant: ButtonVariant::Accent,
                            content: ButtonContent::IconLeading(UiIcon::Check),
                            size: ButtonSize::Compact,
                            enabled: valid,
                        },
                    ) {
                        let name = self.edit_tak_server_name.trim().to_owned();
                        let host = self.edit_tak_server_host.trim().to_owned();
                        let port = valid_port.unwrap_or_default();
                        let api_port = valid_api_port.unwrap_or_default();
                        let protocol = self.edit_tak_server_protocol;
                        let verify_name = (!self.edit_tak_server_verify_name.trim().is_empty())
                            .then(|| self.edit_tak_server_verify_name.trim().to_owned());
                        let tak_callsign = (!self.edit_tak_server_callsign.trim().is_empty())
                            .then(|| self.edit_tak_server_callsign.trim().to_owned());
                        update_tak_server(&context.profile_store, &server.id, |entry| {
                            entry.name = name;
                            entry.host = host;
                            entry.port = port;
                            entry.api_port = api_port;
                            entry.protocol = protocol;
                            entry.verify_name = verify_name;
                            entry.tak_callsign = tak_callsign;
                        });
                        self.editing_server_id = None;
                        toasts.add(Toast::success("TAK server updated"));
                    }
                    if ComponentButtons::action_button(
                        ui,
                        ActionButtonSpec {
                            theme,
                            label: "Cancel",
                            id: Id::unique(("tak_server_cancel", &server.id)),
                            variant: ButtonVariant::Secondary,
                            content: ButtonContent::Text,
                            size: ButtonSize::Compact,
                            enabled: true,
                        },
                    ) {
                        self.editing_server_id = None;
                    }
                });
            });
    }

    fn accept_tak_import(
        &mut self,
        (name, imports): (String, Vec<TakServerImport>),
        toasts: &mut Toasts,
    ) {
        self.tak_server_certificate_package_name = Some(name);
        self.tak_server_imports = imports;
        self.tak_server_import_index = 0;
        self.tak_server_package_password.clear();
        if !self.tak_server_imports.is_empty() {
            self.apply_selected_tak_import();
        }
        let imported_count = self.tak_server_imports.len();
        let message = if imported_count > 1 {
            format!("Imported {imported_count} TAK server entries")
        } else {
            "TAK server credentials imported".to_owned()
        };
        toasts.add(Toast::success(message));
    }

    fn apply_selected_tak_import(&mut self) {
        let Some(imported) = self.tak_server_imports.get(self.tak_server_import_index) else {
            return;
        };
        if !imported.name.trim().is_empty() {
            self.tak_server_name.clone_from(&imported.name);
        }
        if let Some(host) = &imported.host {
            self.tak_server_host.clone_from(host);
        }
        if let Some(port) = imported.port {
            self.tak_server_port = port.to_string();
        }
        if let Some(protocol) = imported.protocol {
            self.tak_server_protocol = protocol;
        }
        if let Some(verify_name) = &imported.verify_name {
            self.tak_server_verify_name.clone_from(verify_name);
        }
        self.tak_server_client_certificate_pem = imported.client_certificate_pem.clone();
        self.tak_server_client_private_key_pem = imported.client_private_key_pem.clone();
        self.tak_server_ca_certificate_pem = imported.ca_certificate_pem.clone();
        self.tak_server_callsign = imported.callsign.clone().unwrap_or_default();
    }

    fn reset_tak_server_draft(&mut self) {
        self.tak_server_name.clear();
        self.tak_server_host.clear();
        self.tak_server_protocol = TakServerProtocol::Ssl;
        self.tak_server_port = self.tak_server_protocol.default_port().to_string();
        self.tak_server_api_port.clear();
        self.tak_server_verify_name.clear();
        self.tak_server_client_certificate_pem = None;
        self.tak_server_client_private_key_pem = None;
        self.tak_server_ca_certificate_pem = None;
        self.tak_server_callsign.clear();
        self.tak_server_certificate_package_name = None;
        self.tak_server_imports.clear();
        self.tak_server_import_index = 0;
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum TakServerCardAction {
    None,
    ToggleEnabled,
    ToggleSend,
    ToggleReceive,
    ToggleLocation,
    Edit,
    Remove,
}

fn tak_server_card(
    ui: &mut Ui,
    theme: UiTheme,
    server: &TakServer,
    status: Option<&TakServerStatus>,
    runtime: &UiRuntime,
) -> TakServerCardAction {
    let mut action = TakServerCardAction::None;
    let fill = if server.enabled {
        theme.accent_green.gamma_multiply(0.10)
    } else {
        theme.card
    };
    let stroke = if server.enabled {
        Stroke::new(SW, theme.accent_green.gamma_multiply(0.65))
    } else {
        Stroke::new(SW, theme.border)
    };
    Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(R8)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                ui.painter().rect_filled(
                    icon_rect,
                    R8,
                    if server.enabled {
                        theme.primary_soft
                    } else {
                        theme.secondary
                    },
                );
                ui.painter()
                    .rect_stroke(icon_rect, R8, stroke, StrokeKind::Inside);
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
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&server.name)
                                .size(FM)
                                .color(theme.text)
                                .strong(),
                        );
                        Frame::new()
                            .fill(theme.bg.gamma_multiply(0.75))
                            .stroke(Stroke::new(SW, theme.border))
                            .corner_radius(R4)
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(server.protocol.label())
                                        .size(F8)
                                        .color(theme.text_muted)
                                        .monospace(),
                                );
                            });
                    });
                    ui.label(
                        RichText::new(server.address())
                            .size(F10)
                            .color(theme.text_muted)
                            .monospace(),
                    );
                    if let Some(callsign) = server
                        .tak_callsign
                        .as_deref()
                        .filter(|callsign| !callsign.trim().is_empty())
                    {
                        ui.label(
                            RichText::new(format!("TAK callsign: {callsign}"))
                                .size(F9)
                                .color(theme.text_muted),
                        );
                    }
                    show_tak_server_details(ui, theme, server, status, runtime);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (_, toggle_rect) = ui.allocate_space(vec2(38.0, 22.0));
                    if ComponentButtons::toggle(
                        ui,
                        toggle_rect,
                        theme,
                        server.enabled,
                        Id::unique(("tak_server_enabled", &server.id)),
                        true,
                    ) {
                        action = TakServerCardAction::ToggleEnabled;
                    }
                });
            });
            ui.add_space(S10);
            ui.separator();
            ui.add_space(S6);
            server_toggle_row(
                ui,
                theme,
                "Send to server",
                server.send_to_tak,
                Id::unique(("tak_server_send", &server.id)),
                &mut action,
                TakServerCardAction::ToggleSend,
            );
            ui.add_space(S6);
            server_toggle_row(
                ui,
                theme,
                "Send location",
                server.send_location_to_tak,
                Id::unique(("tak_server_location", &server.id)),
                &mut action,
                TakServerCardAction::ToggleLocation,
            );
            ui.add_space(S6);
            server_toggle_row(
                ui,
                theme,
                "Receive from server",
                server.receive_from_tak,
                Id::unique(("tak_server_receive", &server.id)),
                &mut action,
                TakServerCardAction::ToggleReceive,
            );
            ui.add_space(S8);
            ui.horizontal(|ui| {
                if ComponentButtons::action_button(
                    ui,
                    ActionButtonSpec {
                        theme,
                        label: "Edit",
                        id: Id::unique(("tak_server_edit", &server.id)),
                        variant: ButtonVariant::Secondary,
                        content: ButtonContent::IconLeading(UiIcon::Pencil),
                        size: ButtonSize::Compact,
                        enabled: true,
                    },
                ) {
                    action = TakServerCardAction::Edit;
                }
                if ComponentButtons::action_button(
                    ui,
                    ActionButtonSpec {
                        theme,
                        label: "Remove",
                        id: Id::unique(("tak_server_remove", &server.id)),
                        variant: ButtonVariant::Danger,
                        content: ButtonContent::IconLeading(UiIcon::Trash),
                        size: ButtonSize::Compact,
                        enabled: true,
                    },
                ) {
                    action = TakServerCardAction::Remove;
                }
            });
        });
    action
}

fn show_tak_server_details(
    ui: &mut Ui,
    theme: UiTheme,
    server: &TakServer,
    status: Option<&TakServerStatus>,
    runtime: &UiRuntime,
) {
    let Some(status) = status else {
        if server.enabled {
            ui.label(
                RichText::new("Connection: starting…")
                    .size(F9)
                    .color(theme.text_muted),
            );
        } else {
            ui.label(
                RichText::new("Connection: disabled")
                    .size(F9)
                    .color(theme.text_muted),
            );
        }
        return;
    };
    let (connection_label, connection_color) = match status.connection {
        TakServerConnectionState::Disabled => ("Disabled", theme.text_muted),
        TakServerConnectionState::Connecting => ("Connecting", theme.text_muted),
        TakServerConnectionState::Connected => ("Connected", theme.accent_green),
        TakServerConnectionState::Reconnecting => ("Reconnecting", theme.danger),
    };
    ui.label(
        RichText::new(format!("Connection: {connection_label}"))
            .size(F9)
            .color(connection_color),
    );
    if let Some(error) = &status.last_error {
        ui.label(
            RichText::new(format!("Last connection error: {error}"))
                .size(F8)
                .color(theme.danger),
        );
    }
    if status.pending_outbound > 0 || status.dropped_outbound > 0 {
        ui.label(
            RichText::new(format!(
                "CoT queue: {} pending · {} dropped",
                status.pending_outbound, status.dropped_outbound
            ))
            .size(F8)
            .color(if status.dropped_outbound > 0 {
                theme.danger
            } else {
                theme.text_muted
            }),
        );
    }
    if status.last_received_at.is_some() || status.last_sent_at.is_some() {
        let now = now_ts().seconds.max(0) as u64;
        let received = status
            .last_received_at
            .map(|timestamp| format!("RX {}s ago", now.saturating_sub(timestamp)))
            .unwrap_or_else(|| "RX never".to_owned());
        let sent = status
            .last_sent_at
            .map(|timestamp| format!("TX {}s ago", now.saturating_sub(timestamp)))
            .unwrap_or_else(|| "TX never".to_owned());
        ui.label(
            RichText::new(format!("CoT activity: {received} · {sent}"))
                .size(F8)
                .color(theme.text_muted),
        );
    }

    if status.missions_checked {
        ui.collapsing(
            RichText::new(format!("Data Sync missions ({})", status.missions.len()))
                .size(F8)
                .color(theme.text_muted),
            |ui| {
                for mission in &status.missions {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&mission.name).size(F8));
                        if ui.small_button("Sync CoT").clicked() {
                            let _ = runtime.sync_tak_mission(&server.id, mission.name.clone());
                        }
                        if ui.small_button("Files").clicked() {
                            let _ =
                                runtime.list_tak_mission_files(&server.id, mission.name.clone());
                        }
                    });
                    if let Some(description) =
                        mission.description.as_deref().filter(|v| !v.is_empty())
                    {
                        ui.label(RichText::new(description).size(F8).color(theme.text_muted));
                    }
                    if let Some(contents) = status.mission_contents.get(&mission.name) {
                        if contents.is_empty() {
                            ui.label(
                                RichText::new("No mission files")
                                    .size(F8)
                                    .color(theme.text_muted),
                            );
                        }
                        for content in contents {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&content.name).size(F8));
                                if let Some(size) = content.size {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} KB",
                                            size.saturating_add(1023) / 1024
                                        ))
                                        .size(F8)
                                        .color(theme.text_muted),
                                    );
                                }
                                if ui.small_button("Download").clicked() {
                                    let _ = runtime.download_tak_mission_file(
                                        &server.id,
                                        mission.name.clone(),
                                        content.clone(),
                                    );
                                }
                            });
                        }
                    }
                }
            },
        );
    } else {
        ui.label(
            RichText::new("Data Sync missions: loading…")
                .size(F9)
                .color(theme.text_muted),
        );
    }
    if let Some(error) = &status.missions_error {
        ui.label(
            RichText::new(format!("Mission sync failed: {error}"))
                .size(F8)
                .color(theme.danger),
        );
    }
    if let Some(directory) = &status.package_directory {
        ui.label(
            RichText::new(format!("Mission files saved under: {directory}"))
                .size(F8)
                .color(theme.text_muted),
        );
    }
}

fn server_toggle_row(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    checked: bool,
    id: Id,
    action: &mut TakServerCardAction,
    clicked_action: TakServerCardAction,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(F11).color(theme.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (_, toggle_rect) = ui.allocate_space(vec2(38.0, 22.0));
            if ComponentButtons::toggle(ui, toggle_rect, theme, checked, id, true) {
                *action = clicked_action;
            }
        });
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
                    RichText::new("No TAK servers configured yet")
                        .size(F11)
                        .color(theme.text_muted),
                );
            });
        });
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

fn update_tak_server(
    profile_store: &ProfileStoreHandle,
    id: &str,
    update: impl FnOnce(&mut TakServer),
) {
    profile_store.edit(|profile| {
        if let Some(server) = profile
            .settings
            .tak_servers
            .iter_mut()
            .find(|server| server.id == id)
        {
            update(server);
        }
    });
}

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
fn import_tak_certificate_package(
    password: &str,
) -> Result<Option<(String, Vec<TakServerImport>)>, String> {
    let Some(path) = rfd::FileDialog::new()
        .add_filter(
            "TAK ZIP package or certificate",
            &["zip", "p12", "pfx", "pem", "crt", "cer", "key"],
        )
        .pick_file()
    else {
        return Ok(None);
    };
    Ok(Some(load_tak_file(&path, password)?))
}

#[cfg(not(target_arch = "wasm32"))]
fn load_tak_file(
    path: &std::path::Path,
    password: &str,
) -> Result<(String, Vec<TakServerImport>), String> {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("TAK certificate package")
        .to_owned();
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    load_tak_bytes(name, bytes, password)
}

fn load_tak_bytes(
    name: String,
    bytes: Vec<u8>,
    password: &str,
) -> Result<(String, Vec<TakServerImport>), String> {
    let imports = import_tak_file(&bytes, &name, password)?;
    Ok((name, imports))
}

#[cfg(target_arch = "wasm32")]
fn start_browser_tak_import(password: &str) -> Result<BrowserTakImportReceiver, String> {
    let file = pick_file(
        ".zip,.p12,.pfx,.pem,.crt,.cer,.key,application/zip,application/x-pkcs12,text/plain",
        64 * 1024 * 1024,
    )?;
    let password = password.to_owned();
    let (sender, receiver) = crossbeam_channel::bounded(1);
    wasm_bindgen_futures::spawn_local(async move {
        let result = match file.await {
            Ok(Some(file)) => load_tak_bytes(file.name, file.bytes, &password).map(Some),
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        };
        let _ = sender.send(result);
    });
    Ok(receiver)
}
