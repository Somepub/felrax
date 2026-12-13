//! TAK server editing and import helpers.

use super::cards::field_label;
use crate::ui::components::tokens::{F9, R8, S8, S10, SW};
use crate::ui::components::{
    ActionButtonSpec, ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentInputs,
    InputWidth, TextInputSpec, UiIcon, UiTheme,
};
use crate::ui::panels::plugins::{PluginsPanel, plugin_section_label};
use crate::ui::toast::{Toast, Toasts};
use eframe::egui::{Frame, Id, Margin, RichText, Stroke, Ui};
use felrax_core::platform::try_get_platform_context;
use felrax_core::profile::{ProfileStoreHandle, TakServer, TakServerProtocol};
use felrax_core::tak::{TakServerImport, import_tak_file};

#[cfg(target_arch = "wasm32")]
use crate::ui::panels::BrowserTakImportReceiver;
#[cfg(target_arch = "wasm32")]
use crate::ui::platform::browser_file::pick_file;

impl PluginsPanel {
    pub(super) fn begin_server_edit(&mut self, server: &TakServer) {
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

    pub(super) fn show_server_editor(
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

    pub(super) fn accept_tak_import(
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

    pub(super) fn apply_selected_tak_import(&mut self) {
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

    pub(super) fn reset_tak_server_draft(&mut self) {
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

pub(super) fn update_tak_server(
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
pub(super) fn import_tak_certificate_package(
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
pub(super) fn load_tak_file(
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
pub(super) fn start_browser_tak_import(password: &str) -> Result<BrowserTakImportReceiver, String> {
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
