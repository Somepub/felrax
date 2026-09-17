use crate::ui::panels::plugins::{PluginsPanel, PluginsPanelTab, plugin_section_label};
use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentIcons,
        ComponentInputs, InputWidth, TextInputSpec, UiIcon, UiTheme, tokens::*,
    },
    toast::{Toast, Toasts},
};
use eframe::egui::{
    Align, Frame, Id, Layout, Margin, RichText, Sense, Stroke, StrokeKind, Ui, vec2,
};
use felrax_core::{
    platform::try_get_platform_context,
    profile::{ProfileStoreHandle, TakServer, TakServerProtocol},
};
use std::cell::Cell;

impl PluginsPanel {
    pub(crate) fn show_tak_servers(&mut self, ui: &mut Ui, theme: UiTheme, toasts: &mut Toasts) {
        let Some(context) = try_get_platform_context() else {
            ui.label("TAK servers require an initialized runtime.");
            return;
        };

        #[cfg(target_os = "android")]
        if self.tak_import_pending
            && let Some(result) = felrax_core::platform::invite_io::poll_tak_file_selection()
        {
            self.tak_import_pending = false;
            match result {
                Ok(path) => {
                    let imported = load_tak_file(std::path::Path::new(&path));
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

                match tak_server_card(ui, theme, &server) {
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
                if matches!(
                    self.tak_server_protocol,
                    TakServerProtocol::Ssl | TakServerProtocol::Quic
                ) && full_width_button(
                    ui,
                    theme,
                    "Import certificate file or TAK package",
                    Id::new("tak_server_import_package"),
                    ButtonVariant::Secondary,
                    ButtonContent::IconLeading(UiIcon::Upload),
                    true,
                ) {
                    #[cfg(target_os = "android")]
                    {
                        match felrax_core::platform::invite_io::open_tak_file() {
                            Ok(()) => self.tak_import_pending = true,
                            Err(error) => {
                                toasts.add(Toast::error(format!("TAK import failed: {error}")));
                            }
                        }
                    }
                    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
                    match import_tak_certificate_package() {
                        Ok(Some(import)) => self.accept_tak_import(import, toasts),
                        Ok(None) => {}
                        Err(error) => {
                            toasts.add(Toast::error(format!("TAK import failed: {error}")));
                        }
                    }
                    #[cfg(target_arch = "wasm32")]
                    toasts.add(Toast::error(
                        "TAK file import is unavailable in the web build",
                    ));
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
                let valid = !self.tak_server_name.trim().is_empty()
                    && !self.tak_server_host.trim().is_empty()
                    && valid_port.is_some();
                if full_width_button(
                    ui,
                    theme,
                    "Add server",
                    Id::new("tak_server_add"),
                    ButtonVariant::Accent,
                    ButtonContent::IconLeading(UiIcon::Plus),
                    valid,
                ) {
                    let server = TakServer {
                        id: uuid::Uuid::new_v4().to_string(),
                        name: self.tak_server_name.trim().to_owned(),
                        host: self.tak_server_host.trim().to_owned(),
                        port: valid_port.unwrap_or_default(),
                        protocol: self.tak_server_protocol,
                        enabled: true,
                        send_to_tak: true,
                        receive_from_tak: true,
                        certificate_package: self.tak_server_certificate_package.take(),
                        certificate_package_name: self.tak_server_certificate_package_name.take(),
                    };
                    context.profile_store.edit(|profile| {
                        profile.settings.tak_servers.push(server);
                    });
                    self.tak_server_name.clear();
                    self.tak_server_host.clear();
                    self.tak_server_port = "8089".to_owned();
                    self.tak_server_protocol = TakServerProtocol::Ssl;
                    toasts.add(Toast::success("TAK server added"));
                }
            });
    }

    fn begin_server_edit(&mut self, server: &TakServer) {
        self.editing_server_id = Some(server.id.clone());
        self.edit_tak_server_name.clone_from(&server.name);
        self.edit_tak_server_host.clone_from(&server.host);
        self.edit_tak_server_port = server.port.to_string();
        self.edit_tak_server_protocol = server.protocol;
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
                ui.add_space(S10);
                let valid_port = self
                    .edit_tak_server_port
                    .parse::<u16>()
                    .ok()
                    .filter(|port| *port > 0);
                let valid = !self.edit_tak_server_name.trim().is_empty()
                    && !self.edit_tak_server_host.trim().is_empty()
                    && valid_port.is_some();
                ui.horizontal(|ui| {
                    if ComponentButtons::action_button(
                        ui,
                        theme,
                        "Save",
                        Id::new(("tak_server_save", &server.id)),
                        ButtonVariant::Accent,
                        ButtonContent::IconLeading(UiIcon::Check),
                        ButtonSize::Compact,
                        valid,
                    ) {
                        let name = self.edit_tak_server_name.trim().to_owned();
                        let host = self.edit_tak_server_host.trim().to_owned();
                        let port = valid_port.unwrap_or_default();
                        let protocol = self.edit_tak_server_protocol;
                        update_tak_server(&context.profile_store, &server.id, |entry| {
                            entry.name = name;
                            entry.host = host;
                            entry.port = port;
                            entry.protocol = protocol;
                        });
                        self.editing_server_id = None;
                        toasts.add(Toast::success("TAK server updated"));
                    }
                    if ComponentButtons::action_button(
                        ui,
                        theme,
                        "Cancel",
                        Id::new(("tak_server_cancel", &server.id)),
                        ButtonVariant::Secondary,
                        ButtonContent::Text,
                        ButtonSize::Compact,
                        true,
                    ) {
                        self.editing_server_id = None;
                    }
                });
            });
    }

    fn accept_tak_import(
        &mut self,
        (name, bytes, imported): (String, Vec<u8>, Option<ImportedTakServer>),
        toasts: &mut Toasts,
    ) {
        self.tak_server_certificate_package_name = Some(name);
        self.tak_server_certificate_package = Some(bytes);
        if let Some(imported) = imported {
            if self.tak_server_name.trim().is_empty() {
                self.tak_server_name = imported.name;
            }
            if self.tak_server_host.trim().is_empty() {
                self.tak_server_host = imported.host;
            }
            if self.tak_server_port.is_empty()
                || self.tak_server_port == self.tak_server_protocol.default_port().to_string()
            {
                self.tak_server_port = imported.port.to_string();
            }
            self.tak_server_protocol = imported.protocol;
        }
        toasts.add(Toast::success("TAK certificate package imported"));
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
                    felrax_rect,
                    theme,
                    &format!("Servers  {felrax_server_count}"),
                    Id::new("plugins_servers_tab_felrax"),
                    if selected.get() == PluginsPanelTab::FelraxServers {
                        ButtonVariant::Accent
                    } else {
                        ButtonVariant::Ghost
                    },
                    ButtonContent::IconLeading(UiIcon::NetworkWeb),
                    true,
                ) {
                    selected.set(PluginsPanelTab::FelraxServers);
                }
                let (_, servers_rect) = ui.allocate_space(vec2(width, 32.0));
                if ComponentButtons::button(
                    ui,
                    servers_rect,
                    theme,
                    &format!("TAK Servers  {server_count}"),
                    Id::new("plugins_servers_tab_servers"),
                    if selected.get() == PluginsPanelTab::TakServers {
                        ButtonVariant::Accent
                    } else {
                        ButtonVariant::Ghost
                    },
                    ButtonContent::IconLeading(UiIcon::NetworkWeb),
                    true,
                ) {
                    selected.set(PluginsPanelTab::TakServers);
                }
                if show_plugins {
                    let (_, plugins_rect) = ui.allocate_space(vec2(width, 32.0));
                    if ComponentButtons::button(
                        ui,
                        plugins_rect,
                        theme,
                        &format!("Plugins  {plugin_count}"),
                        Id::new("plugins_servers_tab_plugins"),
                        if selected.get() == PluginsPanelTab::Plugins {
                            ButtonVariant::Accent
                        } else {
                            ButtonVariant::Ghost
                        },
                        ButtonContent::IconLeading(UiIcon::Puzzle),
                        true,
                    ) {
                        selected.set(PluginsPanelTab::Plugins);
                    }
                }
            });
        });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TakServerCardAction {
    None,
    ToggleEnabled,
    ToggleSend,
    ToggleReceive,
    Edit,
    Remove,
}

fn tak_server_card(ui: &mut Ui, theme: UiTheme, server: &TakServer) -> TakServerCardAction {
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
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (_, toggle_rect) = ui.allocate_space(vec2(38.0, 22.0));
                    if ComponentButtons::toggle(
                        ui,
                        toggle_rect,
                        theme,
                        server.enabled,
                        Id::new(("tak_server_enabled", &server.id)),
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
                Id::new(("tak_server_send", &server.id)),
                &mut action,
                TakServerCardAction::ToggleSend,
            );
            ui.add_space(S6);
            server_toggle_row(
                ui,
                theme,
                "Receive from server",
                server.receive_from_tak,
                Id::new(("tak_server_receive", &server.id)),
                &mut action,
                TakServerCardAction::ToggleReceive,
            );
            ui.add_space(S8);
            ui.horizontal(|ui| {
                if ComponentButtons::action_button(
                    ui,
                    theme,
                    "Edit",
                    Id::new(("tak_server_edit", &server.id)),
                    ButtonVariant::Secondary,
                    ButtonContent::IconLeading(UiIcon::Pencil),
                    ButtonSize::Compact,
                    true,
                ) {
                    action = TakServerCardAction::Edit;
                }
                if ComponentButtons::action_button(
                    ui,
                    theme,
                    "Remove",
                    Id::new(("tak_server_remove", &server.id)),
                    ButtonVariant::Danger,
                    ButtonContent::IconLeading(UiIcon::Trash),
                    ButtonSize::Compact,
                    true,
                ) {
                    action = TakServerCardAction::Remove;
                }
            });
        });
    action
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
    ComponentButtons::button(ui, rect, theme, label, id, variant, content, enabled)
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

#[derive(Debug)]
struct ImportedTakServer {
    name: String,
    host: String,
    port: u16,
    protocol: TakServerProtocol,
}

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
fn import_tak_certificate_package()
-> Result<Option<(String, Vec<u8>, Option<ImportedTakServer>)>, String> {
    let Some(path) = rfd::FileDialog::new()
        .add_filter(
            "TAK package or certificate",
            &["zip", "p12", "pem", "crt", "key"],
        )
        .pick_file()
    else {
        return Ok(None);
    };
    Ok(Some(load_tak_file(&path)?))
}

#[cfg(not(target_arch = "wasm32"))]
fn load_tak_file(
    path: &std::path::Path,
) -> Result<(String, Vec<u8>, Option<ImportedTakServer>), String> {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("TAK certificate package")
        .to_owned();
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    if bytes.len() > 32 * 1024 * 1024 {
        return Err("certificate package is larger than 32 MiB".to_owned());
    }
    let imported = path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("zip"))
        .then(|| parse_tak_package(&bytes).ok())
        .flatten();
    Ok((name, bytes, imported))
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_tak_package(bytes: &[u8]) -> Result<ImportedTakServer, String> {
    use std::io::{Cursor, Read};
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    let mut config = String::new();
    for index in 0..archive.len() {
        let file = archive.by_index(index).map_err(|error| error.to_string())?;
        let name = file.name().to_ascii_lowercase();
        if name.ends_with(".pref") || name.ends_with(".xml") || name.ends_with(".json") {
            let mut contents = Vec::new();
            file.take(2 * 1024 * 1024 + 1)
                .read_to_end(&mut contents)
                .map_err(|error| error.to_string())?;
            if contents.len() <= 2 * 1024 * 1024 {
                if let Ok(contents) = String::from_utf8(contents) {
                    config.push_str(&contents);
                    config.push('\n');
                }
            }
        }
    }
    let endpoint = entry_value(&config, &["connectString", "connectionString"])
        .and_then(|value| parse_tak_endpoint(&value));
    let protocol = endpoint
        .as_ref()
        .map(|endpoint| endpoint.protocol)
        .or_else(|| {
            attribute(&config, &["protocol", "streamingProtocol"]).map(|value| {
                match value.to_ascii_lowercase().as_str() {
                    "tls" | "ssl" => TakServerProtocol::Ssl,
                    "quic" => TakServerProtocol::Quic,
                    _ => TakServerProtocol::Tcp,
                }
            })
        })
        .unwrap_or_else(|| {
            if config.to_ascii_lowercase().contains("quic") {
                TakServerProtocol::Quic
            } else {
                TakServerProtocol::Ssl
            }
        });
    let host = endpoint
        .as_ref()
        .map(|endpoint| endpoint.host.clone())
        .or_else(|| attribute(&config, &["hostname", "host", "address", "server"]))
        .ok_or_else(|| "TAK package does not contain a server address".to_owned())?;
    let port = endpoint
        .as_ref()
        .and_then(|endpoint| endpoint.port)
        .or_else(|| {
            attribute(&config, &["port", "serverPort"]).and_then(|value| value.parse().ok())
        })
        .unwrap_or_else(|| protocol.default_port());
    let name = entry_value(&config, &["description", "name"])
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| host.clone());
    Ok(ImportedTakServer {
        name,
        host,
        port,
        protocol,
    })
}

#[derive(Debug)]
#[cfg(not(target_arch = "wasm32"))]
struct TakEndpoint {
    protocol: TakServerProtocol,
    host: String,
    port: Option<u16>,
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_tak_endpoint(value: &str) -> Option<TakEndpoint> {
    let (scheme, authority) = value.split_once("://")?;
    let protocol = match scheme.to_ascii_lowercase().as_str() {
        "ssl" | "tls" => TakServerProtocol::Ssl,
        "quic" => TakServerProtocol::Quic,
        "tcp" => TakServerProtocol::Tcp,
        _ => return None,
    };
    let authority = authority
        .split_once('/')
        .map_or(authority, |(authority, _)| authority)
        .split_once('?')
        .map_or(authority, |(authority, _)| authority);
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let (host, port) = if let Some(host) = authority.strip_prefix('[') {
        let (host, rest) = host.split_once(']')?;
        let port = rest.strip_prefix(':').and_then(|port| port.parse().ok());
        (host.to_owned(), port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (host.to_owned(), port.parse().ok())
    } else {
        (authority.to_owned(), None)
    };
    (!host.is_empty()).then_some(TakEndpoint {
        protocol,
        host,
        port,
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn entry_value(text: &str, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| {
        let mut offset = 0;
        while let Some(relative) = text[offset..].find(name) {
            let start = offset + relative;
            let after = &text[start..];
            if let Some(value_start) = after.find("value=") {
                let value = &after[value_start + "value=".len()..];
                let quote = value.chars().next()?;
                if quote == '\"' || quote == '\'' {
                    let value = &value[quote.len_utf8()..];
                    let end = value.find(quote)?;
                    let value = value[..end].trim();
                    if !value.is_empty() {
                        return Some(value.to_owned());
                    }
                }
            }
            if let Some(tag_end) = after.find('>') {
                let value = &after[tag_end + 1..];
                if let Some(end) = value.find("</entry>") {
                    let value = value[..end].trim();
                    if !value.is_empty() && !value.contains('<') {
                        return Some(value.to_owned());
                    }
                }
            }
            if let Some(colon) = after.find(':') {
                if let Some(value) = quoted_value(after[colon + 1..].trim_start()) {
                    return Some(value);
                }
            }
            offset = start + name.len();
        }
        None
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn quoted_value(value: &str) -> Option<String> {
    let quote = value.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let value = &value[quote.len_utf8()..];
    let end = value.find(quote)?;
    let value = value[..end].trim();
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn attribute(text: &str, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| {
        [format!("{name}=\""), format!("{name}='")]
            .into_iter()
            .find_map(|prefix| {
                text.find(&prefix).and_then(|start| {
                    let value = &text[start + prefix.len()..];
                    let end = value.find(['\"', '\''])?;
                    let value = value[..end].trim();
                    (!value.is_empty()).then(|| value.to_owned())
                })
            })
    })
}
