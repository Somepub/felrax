use crate::ui::{
    components::{
        ComponentDisplay, ComponentIcons, ComponentInputs, ComponentLayout, EmptyStateContent,
        InputKind, InputWidth, PanelShell, TextInputSpec, UiIcon, UiTheme,
    },
    state::UiStateHandle,
    widgets::GroupDragPayload,
};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Frame, Id, Key, Layout, Margin, Rect, RichText, Sense,
    Stroke, Ui, pos2, vec2,
};
use felrax_core::profile::ProfileStoreHandle;
use web_time::{SystemTime, UNIX_EPOCH};

const GROUPS_PANEL_W: f32 = 572.0;
const MIN_PASSPHRASE_LENGTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupRowAction {
    Delete,
    SetReceive(bool),
    SetSend(bool),
    SetEnabled(bool),
    ShowQr,
}

pub struct GroupsPanel {
    menu_state: UiStateHandle,
    profile_store: ProfileStoreHandle,
}

impl GroupsPanel {
    pub fn new(menu_state: UiStateHandle, profile_store: ProfileStoreHandle) -> Self {
        Self {
            menu_state,
            profile_store,
        }
    }

    pub fn show(&self, ui: &mut Ui) {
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
            .width(GROUPS_PANEL_W)
            .header_height(64.0)
            .right_margin(10)
            .show_with_footer(
                ui,
                |ui, theme| {
                    self.show_body(ui, theme);
                },
                |ui, theme| {
                    footer_hint(ui, theme);
                },
            );

        if response.close_clicked {
            self.menu_state.write().show_groups = false;
        }
    }

    fn show_body(&self, ui: &mut Ui, theme: UiTheme) {
        let mut changed = false;

        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();
        let groups = &mut profile.groups;

        let new_name_id = Id::new("groups_panel_new_name");
        let new_pass_id = Id::new("groups_panel_new_pass");
        let show_pass_id = Id::new("groups_panel_show_pass");

        let mut new_name: String = ui
            .ctx()
            .data(|data| data.get_temp(new_name_id).unwrap_or_default());

        let mut new_pass: String = ui.ctx().data_mut(|data| {
            if let Some(pass) = data.get_temp(new_pass_id) {
                pass
            } else {
                let pass = generate_passphrase(24);
                data.insert_temp(new_pass_id, pass.clone());
                pass
            }
        });

        let mut show_pass: bool = ui
            .ctx()
            .data(|data| data.get_temp(show_pass_id).unwrap_or(false));

        ComponentLayout::section_title(ui, theme, "NEW CHANNEL");

        ui.add_space(8.0);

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
            ui.add_space(4.0);

            ui.label(
                RichText::new("A channel with this name already exists.")
                    .size(11.0)
                    .color(theme.danger),
            );
        }

        ui.add_space(12.0);

        passphrase_label(ui, theme);

        ui.add_space(8.0);

        passphrase_row(
            ui,
            theme,
            &mut new_pass,
            &mut show_pass,
            new_pass_id,
            show_pass_id,
        );

        ui.add_space(6.0);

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

        ui.add_space(14.0);

        let can_add = name_valid && pass_valid;

        if create_channel_button(ui, theme, can_add)
            || ui.input(|input| {
                input.key_pressed(Key::Enter) && input.modifiers == egui::Modifiers::NONE && can_add
            })
        {
            groups.add(&trimmed);

            new_name.clear();
            new_pass = generate_passphrase(24);
            show_pass = false;

            ui.ctx()
                .data_mut(|data| data.insert_temp(new_name_id, new_name));

            ui.ctx()
                .data_mut(|data| data.insert_temp(new_pass_id, new_pass));

            ui.ctx()
                .data_mut(|data| data.insert_temp(show_pass_id, show_pass));

            changed = true;
        }

        ui.add_space(18.0);
        ui.separator();
        ui.add_space(16.0);

        let mut names: Vec<String> = groups.entries.keys().cloned().collect();

        names.sort_by(|a, b| {
            let a_public = a.eq_ignore_ascii_case(felrax_core::group::PUBLIC_NAME);
            let b_public = b.eq_ignore_ascii_case(felrax_core::group::PUBLIC_NAME);

            b_public.cmp(&a_public).then(a.cmp(b))
        });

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

            for name in names {
                let is_public = name.eq_ignore_ascii_case(felrax_core::group::PUBLIC_NAME);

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
                ) {
                    match action {
                        GroupRowAction::Delete => {
                            if !is_public {
                                to_delete = Some(name.clone());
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
                                changed = true;
                            }
                        }
                        GroupRowAction::SetEnabled(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.enabled = value;
                                changed = true;
                            }
                        }
                        GroupRowAction::ShowQr => {}
                    }
                }

                ui.add_space(8.0);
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

        ComponentIcons::paint(ui, rect.center(), UiIcon::Shield, theme.text_muted, 12.0);

        ui.add_space(4.0);

        ComponentLayout::section_title(ui, theme, "PASSPHRASE");
    });
}

fn passphrase_row(
    ui: &mut Ui,
    theme: UiTheme,
    passphrase: &mut String,
    show_pass: &mut bool,
    pass_id: Id,
    show_pass_id: Id,
) {
    ui.horizontal(|ui| {
        let button_w = 36.0;
        let gap = 8.0;
        let input_w = (ui.available_width() - button_w - gap).max(80.0);

        let input_kind = if *show_pass {
            InputKind::Text
        } else {
            InputKind::Password
        };

        let changed = ComponentInputs::text_field(
            ui,
            theme,
            TextInputSpec {
                ime_key: "groups_panel_passphrase_input",
                width: InputWidth::Exact(input_w),
                kind: input_kind,
                hint: "At least 16 characters",
            },
            passphrase,
        );

        if changed {
            ui.ctx()
                .data_mut(|data| data.insert_temp(pass_id, passphrase.clone()));
        }

        if small_square_button(ui, theme, UiIcon::Refresh, false, "Generate passphrase") {
            *passphrase = generate_passphrase(24);
            *show_pass = false;

            ui.ctx()
                .data_mut(|data| data.insert_temp(pass_id, passphrase.clone()));

            ui.ctx()
                .data_mut(|data| data.insert_temp(show_pass_id, *show_pass));
        }
    });

    let eye_rect = Rect::from_min_size(
        pos2(ui.min_rect().right() - 74.0, ui.cursor().min.y - 32.0),
        vec2(26.0, 26.0),
    );

    let response = ui.interact(eye_rect, Id::new("groups_panel_show_pass"), Sense::click());

    if response.hovered() {
        ui.painter()
            .rect_filled(eye_rect, 6.0, theme.secondary_hover);
    }

    let icon = if *show_pass {
        UiIcon::EyeSlash
    } else {
        UiIcon::Eye
    };

    ComponentIcons::paint(
        ui,
        eye_rect.center(),
        icon,
        if *show_pass {
            theme.primary
        } else {
            theme.text_muted
        },
        14.0,
    );

    if response.clicked() {
        *show_pass = !*show_pass;

        ui.ctx()
            .data_mut(|data| data.insert_temp(show_pass_id, *show_pass));
    }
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

    ui.painter().rect_filled(rect, 7.0, fill);

    ui.painter().text(
        pos2(rect.center().x - 54.0, rect.center().y),
        Align2::CENTER_CENTER,
        "+",
        FontId::proportional(18.0),
        text,
    );

    ui.painter().text(
        pos2(rect.center().x - 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Create channel",
        FontId::proportional(14.0),
        text,
    );

    enabled && response.clicked()
}

fn group_row(
    ui: &mut Ui,
    theme: UiTheme,
    name: &str,
    is_public: bool,
    receive: bool,
    send: bool,
    enabled: bool,
) -> Option<GroupRowAction> {
    let row_id = Id::new("groups_panel_row").with(name);

    let payload = GroupDragPayload {
        name: name.to_owned(),
    };

    let fill = if enabled {
        Color32::from_rgba_premultiplied(24, 48, 32, 210)
    } else {
        Color32::from_rgba_premultiplied(28, 28, 28, 210)
    };

    let stroke = if enabled {
        Stroke::new(1.0, Color32::from_rgba_premultiplied(126, 210, 150, 105))
    } else {
        Stroke::new(1.0, theme.border)
    };

    let mut action = None;

    Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(8.0)
        .inner_margin(Margin::symmetric(8, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            ui.horizontal(|ui| {
                ui.dnd_drag_source(row_id.with("drag"), payload, |ui| {
                    draw_grip(ui, theme);
                });

                let controls_w = if is_public { 128.0 } else { 158.0 };
                let name_w = (ui.available_width() - controls_w).max(80.0);

                ui.allocate_ui_with_layout(
                    vec2(name_w, 38.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.add_sized(
                            [name_w, 18.0],
                            egui::Label::new(RichText::new(name).size(14.0).strong().color(
                                if enabled {
                                    theme.text
                                } else {
                                    theme.text_muted
                                },
                            ))
                            .truncate(),
                        );

                        ui.horizontal(|ui| {
                            paint_icon_inline(ui, UiIcon::Shield, Color32::from_rgb(88, 220, 133));

                            ui.label(
                                RichText::new("Encrypted")
                                    .size(11.0)
                                    .color(theme.text_muted),
                            );
                        });
                    },
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !is_public
                        && small_square_button(ui, theme, UiIcon::Close, false, "Remove group")
                    {
                        action = Some(GroupRowAction::Delete);
                    }

                    if small_square_button(ui, theme, UiIcon::Circle, false, "Show join QR code") {
                        action = Some(GroupRowAction::ShowQr);
                    }

                    if small_square_button(
                        ui,
                        theme,
                        UiIcon::Power,
                        enabled,
                        if enabled { "Enabled" } else { "Disabled" },
                    ) {
                        action = Some(GroupRowAction::SetEnabled(!enabled));
                    }

                    if toggle_badge(
                        ui,
                        theme,
                        "TX",
                        send,
                        Color32::from_rgb(38, 92, 132),
                        Color32::from_rgb(130, 200, 255),
                    ) {
                        action = Some(GroupRowAction::SetSend(!send));
                    }

                    if toggle_badge(
                        ui,
                        theme,
                        "RX",
                        receive,
                        Color32::from_rgb(80, 86, 78),
                        theme.primary,
                    ) {
                        action = Some(GroupRowAction::SetReceive(!receive));
                    }
                });
            });
        });

    action
}

fn draw_grip(ui: &mut Ui, theme: UiTheme) {
    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 28.0), Sense::hover());

    let xs = [rect.center().x - 3.0, rect.center().x + 3.0];
    let ys = [
        rect.center().y - 6.0,
        rect.center().y,
        rect.center().y + 6.0,
    ];

    for x in xs {
        for y in ys {
            ui.painter()
                .circle_filled(pos2(x, y), 1.35, theme.text_muted);
        }
    }
}

fn toggle_badge(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    active: bool,
    active_fill: Color32,
    active_text: Color32,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 24.0), Sense::click());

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

fn small_square_button(
    ui: &mut Ui,
    theme: UiTheme,
    icon: UiIcon,
    active: bool,
    hover: &str,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());

    let fill = if active {
        Color32::from_rgb(18, 92, 54)
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        Color32::TRANSPARENT
    };

    let color = if active {
        Color32::from_rgb(102, 245, 156)
    } else {
        theme.text_muted
    };

    ui.painter().rect_filled(rect, 6.0, fill);

    ComponentIcons::paint(ui, rect.center(), icon, color, 13.0);

    response.on_hover_text(hover).clicked()
}

fn paint_icon_inline(ui: &mut Ui, icon: UiIcon, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());

    ComponentIcons::paint(ui, rect.center(), icon, color, 11.0);
}

fn footer_hint(ui: &mut Ui, theme: UiTheme) {
    ui.horizontal(|ui| {
        draw_grip(ui, theme);

        ui.label(
            RichText::new("Drag a group into the sidebar to pin it")
                .size(12.0)
                .color(theme.text_muted),
        );
    });
}

fn generate_passphrase(length: usize) -> String {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0xA5A5_1234_9876_FEDC);

    let mut out = String::with_capacity(length);

    for _ in 0..length {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;

        let idx = (seed as usize) % alphabet.len();
        out.push(alphabet[idx] as char);
    }

    out
}
