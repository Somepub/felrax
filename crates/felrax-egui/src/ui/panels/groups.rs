use crate::ui::components::tokens::*;
use crate::ui::{
    components::{
        ComponentButtons, ComponentDisplay, ComponentIcons, ComponentInputs, ComponentLayout,
        EmptyStateContent, InputKind, InputWidth, PanelShell, TextInputSpec, UiIcon, UiTheme,
    },
    platform_invites,
    state::UiStateHandle,
    widgets::{Confirmation, ConfirmationResult},
};
use eframe::egui::{
    Align, Align2, Color32, FontId, Frame, Id, Key, Margin, Modifiers, Rect, RichText, Sense,
    Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};
use felrax_core::group::GroupId;
use felrax_core::group::invite::{
    InviteCredentials, InviteError, InviteKind, decrypt_invite, encrypt_invite, invite_kind,
};
use felrax_core::profile::ProfileStoreHandle;
use zeroize::{Zeroize, Zeroizing};

const MIN_PASSPHRASE_LENGTH: usize = 16;
const QR_INVITE_VALID_SECS: u64 = 10 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupRowAction {
    Delete,
    SetReceive(bool),
    SetSend(bool),
    SetEnabled(bool),
    SetAutoSend(bool),
    SetLocationSend(bool),
    ShowQr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum JoinMode {
    Qr,
    File,
}

pub struct GroupsPanel {
    menu_state: UiStateHandle,
    profile_store: ProfileStoreHandle,
    qr_group_id: Option<GroupId>,
    join_mode: Option<JoinMode>,
    join_payload: String,
    join_password: String,
    join_pin: String,
    join_error: Option<String>,
    pending_delete: Option<String>,
}

impl Drop for GroupsPanel {
    fn drop(&mut self) {
        self.join_password.zeroize();
        self.join_pin.zeroize();
    }
}

impl GroupsPanel {
    pub fn new(menu_state: UiStateHandle, profile_store: ProfileStoreHandle) -> Self {
        Self {
            menu_state,
            profile_store,
            qr_group_id: None,
            join_mode: None,
            join_payload: String::new(),
            join_password: String::new(),
            join_pin: String::new(),
            join_error: None,
            pending_delete: None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().show_groups {
            return;
        }

        let group_count = {
            let profile = self.profile_store.profile();
            profile.read().groups.entries.len()
        };

        let subtitle = format!(
            "{group_count} {}",
            if group_count == 1 {
                "channel"
            } else {
                "channels"
            }
        );

        let response = PanelShell::new("groups_panel")
            .title("Groups")
            .subtitle(subtitle)
            .icon(UiIcon::Users)
            .labeled_close_button(true)
            .show(ui, |ui, theme| {
                self.show_body(ui, theme);
            });

        if response.close_clicked {
            self.menu_state.write().show_groups = false;
        }
    }

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mut changed = false;

        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();
        let groups = &mut profile.groups;

        if let Some(group_id) = self.qr_group_id {
            if let Some(group) = groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
            {
                let (back, credentials_changed) = show_qr_view(ui, theme, group);
                if credentials_changed {
                    self.qr_group_id = Some(group.id);
                    changed = true;
                }
                if back {
                    self.qr_group_id = None;
                }
                if changed {
                    drop(profile);
                    self.profile_store.save();
                }
                return;
            }
            self.qr_group_id = None;
        }

        if let Some(mode) = self.join_mode {
            let result = show_join_view(
                ui,
                theme,
                mode,
                &mut self.join_payload,
                &mut self.join_password,
                &mut self.join_pin,
                &mut self.join_error,
            );
            match result {
                JoinResult::Back => {
                    self.join_mode = None;
                    self.join_error = None;
                }
                JoinResult::Join {
                    name,
                    passphrase,
                    pin,
                    group_id,
                } => {
                    let group_id = groups.add_with_id(group_id, name, passphrase);
                    if let Some(group) = groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                    {
                        group.pin = pin;
                    }
                    self.join_mode = None;
                    self.join_payload.clear();
                    self.join_password.zeroize();
                    self.join_pin.zeroize();
                    self.join_error = None;
                    changed = true;
                }
                JoinResult::None => {}
            }
            if changed {
                drop(profile);
                self.profile_store.save();
            }
            return;
        }

        let new_name_id = Id::new("groups_panel_new_name");
        let new_pass_id = Id::new("groups_panel_new_pass");
        let show_pass_id = Id::new("groups_panel_show_pass");

        let mut new_name: String = ui
            .ctx()
            .data(|data| data.get_temp(new_name_id).unwrap_or_default());

        let mut new_pass: Zeroizing<String> = ui.ctx().data_mut(|data| {
            if let Some(pass) = data.get_temp(new_pass_id) {
                pass
            } else {
                let pass = Zeroizing::new(generate_passphrase(24));
                data.insert_temp(new_pass_id, pass.clone());
                pass
            }
        });

        let mut show_pass: bool = ui
            .ctx()
            .data(|data| data.get_temp(show_pass_id).unwrap_or(false));

        ComponentLayout::section_title(ui, theme, "NEW CHANNEL");

        ui.add_space(S8);

        if ComponentInputs::text_input(
            ui,
            theme,
            TextInputSpec::text("new_channel", "Channel name..."),
            &mut new_name,
        ) {
            ui.ctx()
                .data_mut(|data| data.insert_temp(new_name_id, new_name.clone()));
        }

        let trimmed = new_name.trim().to_owned();

        let name_taken = groups
            .entries
            .keys()
            .any(|name| name.eq_ignore_ascii_case(&trimmed));

        let name_valid = !trimmed.is_empty() && !name_taken;

        if name_taken {
            ui.add_space(S4);

            ui.label(
                RichText::new("A channel with this name already exists.")
                    .size(11.0)
                    .color(theme.danger),
            );
        }

        ui.add_space(S12);

        passphrase_label(ui, theme);

        ui.add_space(S8);

        passphrase_row(ui, theme, &mut new_pass, &mut show_pass);

        ui.ctx().data_mut(|data| {
            data.insert_temp(new_pass_id, new_pass.clone());
            data.insert_temp(show_pass_id, show_pass);
        });

        ui.add_space(S6);

        let pass_valid = new_pass.chars().count() >= MIN_PASSPHRASE_LENGTH;

        ui.label(
            RichText::new(if pass_valid {
                "A passphrase is generated for you — share it only with trusted devices.".to_owned()
            } else {
                format!(
                    "Passphrase must be at least {MIN_PASSPHRASE_LENGTH} characters ({}/{MIN_PASSPHRASE_LENGTH}).",
                    new_pass.chars().count()
                )
            })
            .size(11.0)
            .color(if pass_valid {
                theme.text_muted
            } else {
                theme.danger
            }),
        );

        ui.add_space(S14);

        let can_add = name_valid && pass_valid;

        if create_channel_button(ui, theme, can_add)
            || ui.input(|input| {
                input.key_pressed(Key::Enter) && input.modifiers == Modifiers::NONE && can_add
            })
        {
            groups.add(&trimmed, &*new_pass);

            new_name.clear();
            new_pass = Zeroizing::new(generate_passphrase(24));
            show_pass = false;

            ui.ctx()
                .data_mut(|data| data.insert_temp(new_name_id, new_name));

            ui.ctx()
                .data_mut(|data| data.insert_temp(new_pass_id, new_pass));

            ui.ctx()
                .data_mut(|data| data.insert_temp(show_pass_id, show_pass));

            changed = true;
        }

        ui.add_space(S8);
        ui.horizontal(|ui| {
            let has_camera = platform_invites::camera_available();
            let width = if has_camera {
                ((ui.available_width() - S6) * 0.5).max(80.0)
            } else {
                ui.available_width()
            };
            if has_camera && secondary_action_button(ui, theme, width, UiIcon::QrCode, "Scan QR") {
                match platform_invites::start_qr_scan() {
                    Ok(()) => {
                        self.join_mode = Some(JoinMode::Qr);
                        self.join_payload.clear();
                        self.join_password.zeroize();
                        self.join_pin.zeroize();
                        self.join_error = None;
                    }
                    Err(error) => self.join_error = Some(error),
                }
            }
            if secondary_action_button(ui, theme, width, UiIcon::Upload, "Import file") {
                self.join_mode = Some(JoinMode::File);
                self.join_payload.clear();
                self.join_password.zeroize();
                self.join_pin.zeroize();
                self.join_error = None;
                match platform_invites::open_encfx_file() {
                    Ok(Some(contents)) => self.join_payload = contents,
                    Ok(None) => {}
                    Err(error) => self.join_error = Some(error),
                }
            }
        });

        ui.add_space(S18);
        ui.separator();
        ui.add_space(S16);

        let mut names: Vec<String> = groups.entries.keys().cloned().collect();

        names.sort_by_key(|name| name.to_lowercase());

        if names.is_empty() {
            ComponentDisplay::empty_state(
                ui,
                theme,
                EmptyStateContent {
                    icon: UiIcon::Radio,
                    title: "Create a secure channel to get started",
                    body: "PLI, markers, and drawings are exchanged only inside shared groups.",
                },
            );
        } else {
            let mut to_delete = None;
            let group_count = groups.entries.len();

            for name in names {
                let is_public = false;

                let Some(group) = groups.entries.get(&name) else {
                    continue;
                };

                if let Some(action) = group_row(
                    ui,
                    theme,
                    &name,
                    is_public,
                    group.receive,
                    group.send,
                    group.enabled,
                    group.auto_send,
                    group.location_send,
                    group_count,
                ) {
                    match action {
                        GroupRowAction::Delete => {
                            if !is_public {
                                self.pending_delete = Some(name.clone());
                            }
                        }
                        GroupRowAction::SetReceive(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.receive = value;
                                changed = true;
                            }
                        }
                        GroupRowAction::SetSend(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.send = value;
                                if !value && group_count > 1 {
                                    group.auto_send = false;
                                }
                                changed = true;
                            }
                        }
                        GroupRowAction::SetEnabled(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.enabled = value;
                                if !value && group_count > 1 {
                                    group.auto_send = false;
                                }
                                changed = true;
                            }
                        }
                        GroupRowAction::SetAutoSend(value) => {
                            let group_id = groups.entries.get(&name).map(|group| group.id);
                            if let Some(group_id) = group_id {
                                groups.set_auto_send(group_id, value);
                                changed = true;
                            }
                        }
                        GroupRowAction::SetLocationSend(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.location_send = value;
                                changed = true;
                            }
                        }
                        GroupRowAction::ShowQr => {
                            self.qr_group_id = groups.entries.get(&name).map(|group| group.id);
                        }
                    }
                }

                ui.add_space(S8);
            }

            if let Some(name) = self.pending_delete.clone() {
                match (Confirmation {
                    id: "delete_group_confirmation",
                    title: "Delete group?",
                    message: "This removes the group credentials from this device. Objects already sent to the group are not deleted.",
                    confirm_label: "Delete group",
                    destructive: true,
                })
                .show(ui.ctx())
                {
                    Some(ConfirmationResult::Confirmed) => {
                        to_delete = Some(name);
                        self.pending_delete = None;
                    }
                    Some(ConfirmationResult::Cancelled) => self.pending_delete = None,
                    None => {}
                }
            }
            if let Some(name) = to_delete {
                groups.remove(&name);
                changed = true;
            }
        }

        if changed {
            drop(profile);
            self.profile_store.save();
        }
    }
}

fn passphrase_label(ui: &mut Ui, theme: UiTheme) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());

        ComponentIcons::paint(ui, rect.center(), UiIcon::Key, theme.text_muted, 12.0);

        ui.add_space(S4);

        ComponentLayout::section_title(ui, theme, "PASSPHRASE");
    });
}

fn passphrase_row(
    ui: &mut Ui,
    theme: UiTheme,
    passphrase: &mut String,
    show_pass: &mut bool,
) -> bool {
    let mut changed = false;

    ui.horizontal(|ui| {
        let reload_width = 38.0;
        let input_width = (ui.available_width() - reload_width - S6).max(120.0);
        let input_kind = if *show_pass {
            InputKind::Text
        } else {
            InputKind::Password
        };
        let input_min = ui.cursor().min;

        changed |= ComponentInputs::text_field(
            ui,
            theme,
            TextInputSpec {
                ime_key: "groups_panel_passphrase_input",
                width: InputWidth::Exact(input_width),
                kind: input_kind,
                hint: "At least 16 characters",
            },
            passphrase,
        );

        let eye_rect = Rect::from_min_size(
            pos2(input_min.x + input_width - 35.0, input_min.y + 3.0),
            vec2(30.0, 30.0),
        );
        if ComponentButtons::icon_button(
            ui,
            eye_rect,
            theme,
            if *show_pass {
                UiIcon::EyeSlash
            } else {
                UiIcon::Eye
            },
            Id::new("groups_show_pass"),
        ) {
            *show_pass = !*show_pass;
        }

        let (reload_rect, reload_response) =
            ui.allocate_exact_size(vec2(reload_width, 38.0), Sense::click());
        ui.painter().rect_filled(
            reload_rect,
            R7,
            if reload_response.hovered() {
                theme.secondary_hover
            } else {
                theme.secondary
            },
        );
        ui.painter().rect_stroke(
            reload_rect,
            R7,
            Stroke::new(SW, theme.border),
            StrokeKind::Inside,
        );
        ComponentIcons::paint(
            ui,
            reload_rect.center(),
            UiIcon::Refresh,
            theme.text_muted,
            15.0,
        );
        if reload_response.clicked() {
            *passphrase = generate_passphrase(24);
            changed = true;
        }
    });

    changed
}

fn create_channel_button(ui: &mut Ui, theme: UiTheme, enabled: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());

    let fill = if enabled {
        if response.hovered() {
            theme.primary_hover
        } else {
            theme.primary
        }
    } else {
        theme.secondary
    };

    let text = if enabled {
        theme.primary_text
    } else {
        theme.text_muted
    };

    ui.painter().rect_filled(rect, R7, fill);

    ui.painter().text(
        pos2(rect.center().x - 54.0, rect.center().y),
        Align2::CENTER_CENTER,
        "+",
        FontId::proportional(FXL),
        text,
    );

    ui.painter().text(
        pos2(rect.center().x - 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Create channel",
        FontId::proportional(FM),
        text,
    );

    enabled && response.clicked()
}

fn group_row(
    ui: &mut Ui,
    theme: UiTheme,
    name: &str,
    _is_public: bool,
    receive: bool,
    send: bool,
    enabled: bool,
    auto_send: bool,
    location_send: bool,
    group_count: usize,
) -> Option<GroupRowAction> {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 102.0), Sense::hover());
    let fill = if enabled {
        theme.group_row_active
    } else {
        theme.card
    };
    let stroke_color = if enabled {
        theme.group_row_active_border
    } else {
        theme.border
    };
    ui.painter().rect_filled(rect, R10, fill);
    ui.painter()
        .rect_stroke(rect, R10, Stroke::new(SW, stroke_color), StrokeKind::Inside);

    let mut action = None;

    let top = Rect::from_min_max(
        rect.min + vec2(S10, S8),
        pos2(rect.right() - S8, rect.top() + 46.0),
    );
    let button_size = vec2(36.0, 36.0);
    let gap = S4;
    let controls_width = button_size.x * 5.0 + gap * 4.0;
    let controls_left = top.right() - controls_width;
    let name_rect = Rect::from_min_max(
        top.min,
        pos2((controls_left - S8).max(top.left()), top.bottom()),
    );
    ui.painter().text(
        name_rect.left_center(),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(FM),
        if enabled {
            theme.text
        } else {
            theme.text_muted
        },
    );

    let mut x = controls_left;
    let rx_rect = Rect::from_min_size(pos2(x, top.top()), button_size);
    x += button_size.x + gap;
    let tx_rect = Rect::from_min_size(pos2(x, top.top()), button_size);
    x += button_size.x + gap;
    let power_rect = Rect::from_min_size(pos2(x, top.top()), button_size);
    x += button_size.x + gap;
    let qr_rect = Rect::from_min_size(pos2(x, top.top()), button_size);
    x += button_size.x + gap;
    let delete_rect = Rect::from_min_size(pos2(x, top.top()), button_size);

    if rect_toggle_badge(
        ui,
        theme,
        Id::new(("group_rx", name)),
        rx_rect,
        "RX",
        receive,
        Color32::from_rgb(25, 82, 74),
        Color32::from_rgb(103, 232, 199),
    ) {
        action = Some(GroupRowAction::SetReceive(!receive));
    }
    if rect_toggle_badge(
        ui,
        theme,
        Id::new(("group_tx", name)),
        tx_rect,
        "TX",
        send,
        theme.toggle_tx_bg,
        theme.toggle_tx_text,
    ) {
        action = Some(GroupRowAction::SetSend(!send));
    }
    if rect_icon_button(
        ui,
        theme,
        Id::new(("group_power", name)),
        power_rect,
        UiIcon::Power,
        enabled,
        "Enable channel",
    ) {
        action = Some(GroupRowAction::SetEnabled(!enabled));
    }
    if rect_icon_button(
        ui,
        theme,
        Id::new(("group_qr", name)),
        qr_rect,
        UiIcon::Share,
        false,
        "Share channel",
    ) {
        action = Some(GroupRowAction::ShowQr);
    }
    if rect_icon_button(
        ui,
        theme,
        Id::new(("group_delete", name)),
        delete_rect,
        UiIcon::Trash,
        false,
        "Remove channel",
    ) {
        action = Some(GroupRowAction::Delete);
    }

    let bottom = Rect::from_min_max(
        pos2(rect.left() + S8, rect.top() + 56.0),
        rect.right_bottom() - vec2(S8, S8),
    );
    let half = (bottom.width() - S8) * 0.5;
    let auto_rect = Rect::from_min_size(bottom.min, vec2(half, bottom.height()));
    let location_rect = Rect::from_min_size(
        pos2(auto_rect.right() + S8, bottom.top()),
        vec2(half, bottom.height()),
    );
    if rect_wide_toggle(
        ui,
        theme,
        Id::new(("group_auto", name)),
        auto_rect,
        UiIcon::Refresh,
        "Auto send",
        auto_send,
        group_count == 1,
    ) {
        action = Some(GroupRowAction::SetAutoSend(!auto_send));
    }
    if rect_wide_toggle(
        ui,
        theme,
        Id::new(("group_location", name)),
        location_rect,
        UiIcon::MapPin,
        "Location",
        location_send,
        false,
    ) {
        action = Some(GroupRowAction::SetLocationSend(!location_send));
    }

    action
}

#[allow(clippy::too_many_arguments)]
fn rect_toggle_badge(
    ui: &mut Ui,
    theme: UiTheme,
    id: Id,
    rect: Rect,
    label: &str,
    active: bool,
    active_fill: Color32,
    active_text: Color32,
) -> bool {
    let response = ui.interact(rect, id, Sense::click());
    let fill = if active {
        active_fill
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        theme.input
    };

    let text = if active {
        active_text
    } else {
        theme.text_muted
    };

    ui.painter().rect_filled(rect, 5.0, fill);

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.0),
        text,
    );

    response.clicked()
}

fn rect_icon_button(
    ui: &mut Ui,
    theme: UiTheme,
    id: Id,
    rect: Rect,
    icon: UiIcon,
    active: bool,
    hover: &str,
) -> bool {
    let response = ui.interact(rect, id, Sense::click());
    let fill = if active {
        theme.create_btn_bg
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        Color32::TRANSPARENT
    };

    let color = if active {
        theme.create_btn_text
    } else {
        theme.text_muted
    };

    ui.painter().rect_filled(rect, R7, fill);

    ComponentIcons::paint(ui, rect.center(), icon, color, 16.0);

    response.on_hover_text(hover).clicked()
}

#[allow(clippy::too_many_arguments)]
fn rect_wide_toggle(
    ui: &mut Ui,
    theme: UiTheme,
    id: Id,
    rect: Rect,
    icon: UiIcon,
    label: &str,
    active: bool,
    locked: bool,
) -> bool {
    let response = ui.interact(
        rect,
        id,
        if locked {
            Sense::hover()
        } else {
            Sense::click()
        },
    );
    let color = if active {
        theme.toggle_tx_text
    } else {
        theme.text_muted
    };
    ui.painter().rect_filled(
        rect,
        R8,
        if active {
            theme.toggle_tx_bg
        } else if response.hovered() {
            theme.secondary_hover
        } else {
            theme.input
        },
    );
    let content_center = rect.center();
    ComponentIcons::paint(
        ui,
        pos2(content_center.x - 42.0, content_center.y),
        icon,
        color,
        16.0,
    );
    ui.painter().text(
        pos2(content_center.x - 27.0, content_center.y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(FM),
        color,
    );
    if locked {
        response.on_hover_text("Auto send is always enabled when this is the only channel.");
        false
    } else {
        response.clicked()
    }
}

fn secondary_action_button(
    ui: &mut Ui,
    theme: UiTheme,
    width: f32,
    icon: UiIcon,
    label: &str,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    ui.painter().rect_filled(
        rect,
        R7,
        if response.hovered() {
            theme.secondary_hover
        } else {
            theme.card
        },
    );
    ui.painter()
        .rect_stroke(rect, R7, Stroke::new(SW, theme.border), StrokeKind::Inside);
    ComponentIcons::paint(
        ui,
        pos2(rect.center().x - 43.0, rect.center().y),
        icon,
        theme.text_muted,
        14.0,
    );
    ui.painter().text(
        pos2(rect.center().x - 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(FS),
        theme.text,
    );
    response.clicked()
}

fn generate_passphrase(length: usize) -> String {
    felrax_core::group::Group::generate_passphrase(length)
}

fn back_to_groups_link(ui: &mut Ui, theme: UiTheme, _salt: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(118.0, 24.0), Sense::click());
    ComponentIcons::paint(
        ui,
        pos2(rect.left() + 7.0, rect.center().y),
        UiIcon::ArrowLeft,
        if response.hovered() {
            theme.text
        } else {
            theme.text_muted
        },
        12.0,
    );
    ui.painter().text(
        pos2(rect.left() + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Back to groups",
        FontId::proportional(FS),
        if response.hovered() {
            theme.text
        } else {
            theme.text_muted
        },
    );
    response.clicked()
}

fn show_qr_view(
    ui: &mut Ui,
    theme: UiTheme,
    group: &mut felrax_core::group::Group,
) -> (bool, bool) {
    if back_to_groups_link(ui, theme, "share") {
        return (true, false);
    }

    let mut credentials_changed = false;
    if group.pin.len() != 8
        || !group
            .pin
            .chars()
            .all(|character| character.is_ascii_digit())
    {
        group.pin = felrax_core::group::Group::generate_pin();
        credentials_changed = true;
    }

    let pass_edit_id = Id::new(("group_share_passphrase", &group.name));
    let pin_edit_id = Id::new(("group_share_pin", &group.name));
    let qr_expiry_id = Id::new(("group_share_qr_expiry", &group.name));
    let qr_cache_id = Id::new(("group_share_qr_ciphertext", &group.name));
    let export_status_id = Id::new(("group_share_export_status", &group.name));
    let mut pass_edit = ui.ctx().data_mut(|data| {
        data.get_temp::<Zeroizing<String>>(pass_edit_id)
            .unwrap_or_else(|| Zeroizing::new(generate_passphrase(24)))
    });
    let mut pin_edit = ui.ctx().data_mut(|data| {
        data.get_temp::<Zeroizing<String>>(pin_edit_id)
            .unwrap_or_else(|| Zeroizing::new(group.verification_pin()))
    });
    let now = felrax_core::time::now_ts().seconds.max(0) as u64;
    let mut qr_expires_at = ui.ctx().data_mut(|data| {
        data.get_temp::<u64>(qr_expiry_id)
            .unwrap_or(now + QR_INVITE_VALID_SECS)
    });
    let mut export_status = ui
        .ctx()
        .data_mut(|data| data.get_temp::<(String, bool)>(export_status_id));
    if let Some(result) = platform_invites::poll_file_export() {
        export_status = Some(match result {
            Ok(path) => (format!("Exported to {path}"), false),
            Err(error) => (error, true),
        });
    }
    ui.add_space(S12);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(&group.name)
                .size(FL)
                .strong()
                .color(theme.text),
        );
        ui.label(
            RichText::new("Share to let others join this channel")
                .size(FS)
                .color(theme.text_muted),
        );
    });
    ui.add_space(S16);

    let card_width = ui.available_width().min(320.0);
    ui.vertical_centered(|ui| {
        ui.set_width(card_width);
        Frame::new()
            .fill(theme.card)
            .stroke(Stroke::new(SW, theme.border))
            .corner_radius(R12)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                qr_section_title(ui, theme, UiIcon::QrCode, "JOIN VIA QR CODE", theme.primary);
                ui.add_space(S12);

                let credentials = InviteCredentials {
                    name: group.name.clone(),
                    passphrase: group.passphrase.clone(),
                    group_id: group.id,
                    expires_at: qr_expires_at,
                };
                let fingerprint = format!("{}:{}", group.id, qr_expires_at);
                let invite = ui.ctx().data_mut(|data| {
                    if let Some((cached_fingerprint, encoded)) =
                        data.get_temp::<(String, String)>(qr_cache_id)
                        && cached_fingerprint == fingerprint
                    {
                        return encoded;
                    }
                    let encoded = encrypt_invite(
                        &credentials,
                        "",
                        &group.verification_pin(),
                        InviteKind::Qr,
                    )
                    .unwrap_or_default();
                    data.insert_temp(qr_cache_id, (fingerprint.clone(), encoded.clone()));
                    encoded
                });
                ui.vertical_centered(|ui| {
                    if let Ok(code) = qrcode::QrCode::new(invite.as_bytes()) {
                        let outer_side = ui.available_width().min(236.0);
                        let (outer, _) =
                            ui.allocate_exact_size(vec2(outer_side, outer_side), Sense::hover());
                        ui.painter()
                            .rect_filled(outer, R12, Color32::from_rgb(224, 231, 238));
                        let rect = outer.shrink(12.0);
                        ui.painter()
                            .rect_filled(rect, R5, Color32::from_rgb(245, 248, 251));
                        let width = code.width();
                        let quiet = 2usize;
                        let module = rect.width() / (width + quiet * 2) as f32;
                        for y in 0..width {
                            for x in 0..width {
                                if code[(x, y)] == qrcode::Color::Dark {
                                    let min = rect.min
                                        + vec2(
                                            (x + quiet) as f32 * module,
                                            (y + quiet) as f32 * module,
                                        );
                                    ui.painter().rect_filled(
                                        Rect::from_min_size(min, vec2(module + 0.25, module + 0.25)),
                                        0.0,
                                        Color32::from_rgb(12, 17, 22),
                                    );
                                }
                            }
                        }
                    }
                });

                ui.add_space(S16);
                ui.horizontal(|ui| {
                    qr_section_title(
                        ui,
                        theme,
                        UiIcon::Hash,
                        "VERIFICATION PIN",
                        theme.text_muted,
                    );
                    ui.add_space(S6);
                    let response = ui.add_sized(
                        [96.0, 28.0],
                        TextEdit::singleline(&mut *pin_edit)
                            .id(pin_edit_id)
                            .font(eframe::egui::TextStyle::Monospace)
                            .horizontal_align(Align::Center)
                            .char_limit(8),
                    );
                    pin_edit.retain(|ch| ch.is_ascii_digit());
                    if response.changed() && pin_edit.len() == 8 {
                        group.pin.clone_from(&pin_edit);
                        qr_expires_at = now + QR_INVITE_VALID_SECS;
                        ui.ctx()
                            .data_mut(|data| data.remove::<(String, String)>(qr_cache_id));
                        credentials_changed = true;
                    }
                    if ui
                        .add_sized(
                            [28.0, 28.0],
                            eframe::egui::Button::new(UiIcon::Refresh.rich_text().size(13.0)),
                        )
                        .on_hover_text("Generate a new PIN and QR code")
                        .clicked()
                    {
                        pin_edit = Zeroizing::new(felrax_core::group::Group::generate_pin());
                        group.pin.clone_from(&pin_edit);
                        qr_expires_at = now + QR_INVITE_VALID_SECS;
                        ui.ctx()
                            .data_mut(|data| data.remove::<(String, String)>(qr_cache_id));
                        credentials_changed = true;
                    }
                });
                let remaining = qr_expires_at.saturating_sub(now);
                ui.add_space(5.0);
                ui.label(
                    RichText::new(format!(
                        "QR expires in {}:{:02}",
                        remaining / 60,
                        remaining % 60
                    ))
                    .size(10.0)
                    .color(theme.text_muted),
                );
                if remaining > 0 {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                }
            });

        ui.add_space(S16);
        Frame::new()
            .fill(theme.card)
            .stroke(Stroke::new(SW, theme.border))
            .corner_radius(R12)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                qr_section_title(
                    ui,
                    theme,
                    UiIcon::Download,
                    "JOIN VIA FILE",
                    theme.toggle_tx_text,
                );
                ui.add_space(S10);
                ui.label(
                    RichText::new(
                        "Export an encrypted .encfx file. The recipient needs both this export password and the verification PIN.",
                    )
                    .size(FS)
                    .color(theme.text_muted),
                );
                ui.add_space(S12);

                qr_section_title(
                    ui,
                    theme,
                    UiIcon::Key,
                    "FILE ENCRYPTION PASSWORD",
                    theme.text_muted,
                );
                ui.add_space(S6);
                ui.horizontal(|ui| {
                    let field_width = (ui.available_width() - 36.0).max(100.0);
                    ui.add_sized(
                        [field_width, 34.0],
                        TextEdit::singleline(&mut *pass_edit)
                            .id(pass_edit_id)
                            .font(eframe::egui::TextStyle::Monospace),
                    );
                    if ui
                        .add_sized(
                            [30.0, 34.0],
                            eframe::egui::Button::new(UiIcon::Refresh.rich_text().size(14.0)),
                        )
                        .on_hover_text("Generate a strong passphrase")
                        .clicked()
                    {
                        pass_edit = Zeroizing::new(generate_passphrase(24));
                    }
                });
                let file_pass_valid = pass_edit.chars().count() >= MIN_PASSPHRASE_LENGTH;
                ui.add_space(5.0);
                ui.label(
                    RichText::new(if file_pass_valid {
                            "This password encrypts the file and is not stored inside it.".to_owned()
                    } else {
                        format!(
                            "Use at least {MIN_PASSPHRASE_LENGTH} characters ({}/{MIN_PASSPHRASE_LENGTH}).",
                            pass_edit.chars().count()
                        )
                    })
                    .size(10.0)
                    .color(if file_pass_valid {
                        theme.text_muted
                    } else {
                        theme.danger
                    }),
                );
                ui.add_space(S12);

                if export_button(
                    ui,
                    theme,
                    &format!("Export {}.encfx", group.name),
                    file_pass_valid,
                ) {
                    let file_name = format!("{}.encfx", group.name);
                    let credentials = InviteCredentials {
                        name: group.name.clone(),
                        passphrase: group.passphrase.clone(),
                        group_id: group.id,
                        expires_at: 0,
                    };
                    export_status = match encrypt_invite(
                        &credentials,
                        &pass_edit,
                        &group.verification_pin(),
                        InviteKind::File,
                    ) {
                        Ok(file_invite) => {
                            match platform_invites::save_encfx_file(&file_name, &file_invite) {
                            Ok(true) => Some(("File exported.".to_owned(), false)),
                            Ok(false) => None,
                            Err(error) => {
                                log::warn!("{error}");
                                Some((error, true))
                            }
                            }
                        }
                        Err(error) => Some((error.to_string(), true)),
                    };
                }
                if let Some((message, is_error)) = &export_status {
                    ui.add_space(S6);
                    ui.label(
                        RichText::new(message)
                            .size(11.0)
                            .color(if *is_error {
                                theme.danger
                            } else {
                                theme.text_muted
                            }),
                    );
                }
            });
    });

    ui.ctx().data_mut(|data| {
        data.insert_temp(pass_edit_id, pass_edit);
        data.insert_temp(pin_edit_id, pin_edit);
        data.insert_temp(qr_expiry_id, qr_expires_at);
        if let Some(status) = export_status {
            data.insert_temp(export_status_id, status);
        } else {
            data.remove::<(String, bool)>(export_status_id);
        }
    });
    (false, credentials_changed)
}

fn qr_section_title(ui: &mut Ui, theme: UiTheme, icon: UiIcon, label: &str, color: Color32) {
    ui.horizontal(|ui| {
        let (icon_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        ComponentIcons::paint(ui, icon_rect.center(), icon, color, 13.0);
        ui.add_space(S4);
        ui.label(
            RichText::new(label)
                .size(11.0)
                .strong()
                .color(theme.text_muted),
        );
    });
}

fn export_button(ui: &mut Ui, theme: UiTheme, label: &str, enabled: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 40.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if !enabled {
        theme.secondary
    } else if response.hovered() {
        Color32::from_rgb(30, 112, 148)
    } else {
        Color32::from_rgb(24, 88, 122)
    };
    ui.painter().rect_filled(rect, R8, fill);
    ui.painter().rect_stroke(
        rect,
        R8,
        Stroke::new(SW, theme.toggle_tx_text.gamma_multiply(0.55)),
        StrokeKind::Inside,
    );
    let center = rect.center();
    ComponentIcons::paint(
        ui,
        pos2(center.x - 70.0, center.y),
        UiIcon::Download,
        theme.toggle_tx_text,
        15.0,
    );
    ui.painter().text(
        pos2(center.x - 54.0, center.y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(FM),
        theme.toggle_tx_text,
    );
    enabled && response.clicked()
}

enum JoinResult {
    None,
    Back,
    Join {
        name: String,
        passphrase: String,
        pin: String,
        group_id: GroupId,
    },
}

fn show_join_view(
    ui: &mut Ui,
    theme: UiTheme,
    mode: JoinMode,
    payload: &mut String,
    password_input: &mut String,
    pin_input: &mut String,
    error: &mut Option<String>,
) -> JoinResult {
    match mode {
        JoinMode::Qr => {
            if let Some(result) = platform_invites::poll_qr_scan() {
                match result {
                    Ok(contents) => {
                        *payload = contents;
                        password_input.zeroize();
                        pin_input.zeroize();
                        *error = None;
                    }
                    Err(message) => *error = Some(message),
                }
            }
        }
        JoinMode::File => {
            if let Some(result) = platform_invites::poll_file_import() {
                match result {
                    Ok(contents) => {
                        *payload = contents;
                        password_input.zeroize();
                        pin_input.zeroize();
                        *error = None;
                    }
                    Err(message) => *error = Some(message),
                }
            }
        }
    }

    if mode == JoinMode::File {
        let dropped = ui.input(|input| input.raw.dropped_files.clone());
        for file in dropped {
            if let Some(bytes) = file.bytes {
                if let Ok(contents) = std::str::from_utf8(&bytes) {
                    *payload = contents.to_owned();
                    password_input.zeroize();
                    pin_input.zeroize();
                    *error = None;
                    break;
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(path) = file.path
                && let Ok(contents) = std::fs::read_to_string(path)
            {
                *payload = contents;
                password_input.zeroize();
                pin_input.zeroize();
                *error = None;
                break;
            }
        }
    }

    if back_to_groups_link(
        ui,
        theme,
        match mode {
            JoinMode::Qr => "join_qr",
            JoinMode::File => "join_file",
        },
    ) {
        return JoinResult::Back;
    }
    ui.add_space(S12);
    ComponentLayout::section_title(
        ui,
        theme,
        match mode {
            JoinMode::Qr => "SCAN QR",
            JoinMode::File => "IMPORT .ENCFX",
        },
    );
    ui.add_space(S8);

    let expected_kind = match mode {
        JoinMode::Qr => InviteKind::Qr,
        JoinMode::File => InviteKind::File,
    };
    let selected = invite_kind(payload).is_ok_and(|kind| kind == expected_kind);

    match mode {
        JoinMode::Qr => {
            if join_source_card(
                ui,
                theme,
                UiIcon::QrCode,
                if selected {
                    "Encrypted QR scanned"
                } else {
                    "Waiting for encrypted QR"
                },
                if selected {
                    "Enter the PIN to decrypt it"
                } else {
                    "Scan the channel code to continue"
                },
                selected,
            ) && !selected
                && let Err(message) = platform_invites::start_qr_scan()
            {
                *error = Some(message);
            }
        }
        JoinMode::File => {
            if join_source_card(
                ui,
                theme,
                UiIcon::Upload,
                if selected {
                    "Encrypted file selected"
                } else {
                    "Drop an .encfx file here"
                },
                if selected {
                    "Enter its export password and PIN"
                } else {
                    "Credentials remain encrypted until verification"
                },
                selected,
            ) {
                match platform_invites::open_encfx_file() {
                    Ok(Some(contents)) => {
                        *payload = contents;
                        password_input.zeroize();
                        pin_input.zeroize();
                        *error = None;
                    }
                    Ok(None) => {}
                    Err(message) => *error = Some(message),
                }
            }
        }
    }

    if !payload.is_empty() && !selected {
        *error = Some("This is not a valid encrypted Felrax invite.".to_owned());
    }
    if !selected {
        if let Some(error) = error {
            ui.add_space(S8);
            ui.label(RichText::new(error.as_str()).size(FS).color(theme.danger));
        }
        return JoinResult::None;
    }

    let mut password_changed = false;
    if mode == JoinMode::File {
        ui.add_space(S14);
        ComponentLayout::section_title(ui, theme, "EXPORT PASSWORD");
        ui.add_space(S8);
        password_changed = ui
            .add_sized(
                [ui.available_width(), 36.0],
                TextEdit::singleline(password_input)
                    .id(Id::new("group_join_file_password"))
                    .password(true)
                    .hint_text("At least 16 characters"),
            )
            .changed();
        if password_input.chars().count() < MIN_PASSPHRASE_LENGTH {
            ui.add_space(S4);
            ui.label(
                RichText::new(format!(
                    "Enter the {MIN_PASSPHRASE_LENGTH}+ character password used during export."
                ))
                .size(10.0)
                .color(theme.text_muted),
            );
        }
    }

    ui.add_space(S14);
    ComponentLayout::section_title(ui, theme, "VERIFICATION PIN");
    ui.add_space(S8);
    let pin_response = ui.add_sized(
        [96.0, 34.0],
        TextEdit::singleline(pin_input)
            .id(Id::new(("group_join_pin", mode)))
            .font(eframe::egui::TextStyle::Monospace)
            .horizontal_align(Align::Center)
            .char_limit(8)
            .hint_text("00000000"),
    );
    pin_input.retain(|ch| ch.is_ascii_digit());

    let pin_changed = pin_response.changed();
    if pin_changed || password_changed {
        *error = None;
    }
    let password_ready =
        mode == JoinMode::Qr || password_input.chars().count() >= MIN_PASSPHRASE_LENGTH;
    if pin_input.len() != 8 || !password_ready {
        if let Some(error) = error {
            ui.add_space(S8);
            ui.label(RichText::new(error.as_str()).size(FS).color(theme.danger));
        }
        return JoinResult::None;
    }

    let should_attempt =
        pin_changed || password_changed || ui.input(|input| input.key_pressed(Key::Enter));
    if !should_attempt {
        if let Some(error) = error {
            ui.add_space(S8);
            ui.label(RichText::new(error.as_str()).size(FS).color(theme.danger));
        }
        return JoinResult::None;
    }

    let now = felrax_core::time::now_ts().seconds.max(0) as u64;
    let decrypt_password = if mode == JoinMode::File {
        password_input.as_str()
    } else {
        ""
    };
    let credentials = match decrypt_invite(payload, decrypt_password, pin_input, expected_kind, now)
    {
        Ok(credentials) => credentials,
        Err(invite_error) => {
            *error = Some(match invite_error {
                InviteError::Expired => {
                    "This QR invite has expired. Ask for a refreshed code.".to_owned()
                }
                InviteError::Decrypt => "Incorrect password or verification PIN.".to_owned(),
                _ => "This encrypted invite is invalid or has been modified.".to_owned(),
            });
            return JoinResult::None;
        }
    };

    if credentials.passphrase.chars().count() < MIN_PASSPHRASE_LENGTH {
        *error = Some("The decrypted group credentials are invalid.".to_owned());
        return JoinResult::None;
    }
    if credentials.group_id == felrax_core::group::UNSET {
        *error = Some("The encrypted invite has an invalid group identifier.".to_owned());
        return JoinResult::None;
    }

    JoinResult::Join {
        name: credentials.name,
        passphrase: credentials.passphrase,
        pin: pin_input.clone(),
        group_id: credentials.group_id,
    }
}

fn join_source_card(
    ui: &mut Ui,
    theme: UiTheme,
    icon: UiIcon,
    title: &str,
    subtitle: &str,
    ready: bool,
) -> bool {
    ui.add_space(S10);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
    ui.painter().rect_filled(
        rect,
        9.0,
        if ready {
            theme.group_row_active
        } else {
            theme.card
        },
    );
    ui.painter().rect_stroke(
        rect,
        9.0,
        Stroke::new(
            SW,
            if ready {
                theme.group_row_active_border
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(rect.left_center() + vec2(31.0, 0.0), vec2(32.0, 32.0));
    ui.painter().rect_filled(
        icon_rect,
        R8,
        if ready {
            theme.primary.gamma_multiply(0.16)
        } else {
            theme.secondary
        },
    );
    ComponentIcons::paint(
        ui,
        icon_rect.center(),
        if ready { UiIcon::Check } else { icon },
        if ready {
            theme.primary
        } else {
            theme.text_muted
        },
        16.0,
    );
    ui.painter().text(
        pos2(icon_rect.right() + S10, rect.center().y - 8.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(FM),
        theme.text,
    );
    ui.painter().text(
        pos2(icon_rect.right() + S10, rect.center().y + 10.0),
        Align2::LEFT_CENTER,
        subtitle,
        FontId::proportional(FS),
        theme.text_muted,
    );
    response.clicked()
}
