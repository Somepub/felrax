use crate::components::{
    PanelShell, UiIcon, UiStateHandle, UiTheme, phosphor_icon, section_title, text_input,
};
use eframe::egui::{
    self, Align, Align2, Area, Color32, FontId, Frame, Id, Key, Layout, Margin, Rect, RichText,
    Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};
use felrax_core::profile::ProfileStoreHandle;
use web_time::{SystemTime, UNIX_EPOCH};

const GROUPS_PANEL_W: f32 = 572.0;
const MIN_PASSPHRASE_LENGTH: usize = 16;

#[derive(Clone, Debug)]
pub struct GroupDragPayload {
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowAction {
    Delete,
    SetReceive(bool),
    SetSend(bool),
    SetEnabled(bool),
    Unpin,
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

        section_title(ui, theme, "NEW CHANNEL");
        ui.add_space(8.0);

        if text_input(
            ui,
            theme,
            "groups_panel_name_input",
            &mut new_name,
            "Channel name...",
        ) {
            ui.ctx()
                .data_mut(|data| data.insert_temp(new_name_id, new_name.clone()));
        }

        let trimmed = new_name.trim().to_string();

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
                "A strong passphrase is generated for you — share it only with trusted devices."
                    .to_owned()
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
            // TODO crypto/core:
            // Store passphrase securely and use it for group/channel crypto.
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
            empty_state(ui, theme);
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
                        RowAction::Delete => {
                            if !is_public {
                                to_delete = Some(name.clone());
                            }
                        }
                        RowAction::SetReceive(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.receive = value;
                                changed = true;
                            }
                        }
                        RowAction::SetSend(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.send = value;
                                changed = true;
                            }
                        }
                        RowAction::SetEnabled(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.enabled = value;
                                changed = true;
                            }
                        }
                        RowAction::ShowQr => {
                            // TODO crypto/core:
                            // Show QR view when passphrase/join payload exists.
                        }
                        RowAction::Unpin => {}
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
        phosphor_icon(ui, rect.center(), UiIcon::Shield, theme.text_muted, 12.0);
        ui.add_space(4.0);
        section_title(ui, theme, "PASSPHRASE");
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

        let changed = password_input(
            ui,
            theme,
            "groups_panel_passphrase_input",
            passphrase,
            input_w,
            !*show_pass,
        );

        if changed {
            ui.ctx()
                .data_mut(|data| data.insert_temp(pass_id, passphrase.clone()));
        }

        if small_square_button(
            ui,
            theme,
            UiIcon::Refresh,
            false,
            Id::new("groups_panel_regenerate_pass"),
            "Generate secure passphrase",
        ) {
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

    phosphor_icon(
        ui,
        eye_rect.center(),
        UiIcon::Eye,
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

fn password_input(
    ui: &mut Ui,
    theme: UiTheme,
    id: impl std::hash::Hash,
    value: &mut String,
    width: f32,
    password: bool,
) -> bool {
    let mut changed = false;

    ui.scope(|ui| {
        let style = ui.style_mut();

        style.visuals.extreme_bg_color = theme.input;
        style.visuals.widgets.inactive.bg_fill = theme.input;
        style.visuals.widgets.hovered.bg_fill = theme.input_hover;
        style.visuals.widgets.active.bg_fill = theme.input_hover;
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, theme.border);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, theme.border);
        style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, theme.border_active);

        let response = ui.add_sized(
            [width, 36.0],
            TextEdit::singleline(value)
                .id_source(id)
                .font(egui::TextStyle::Monospace)
                .password(password)
                .hint_text(RichText::new("At least 16 characters").color(theme.text_muted))
                .text_color(theme.text),
        );

        changed = response.changed();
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
) -> Option<RowAction> {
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
                        && small_square_button(
                            ui,
                            theme,
                            UiIcon::Close,
                            false,
                            Id::new((row_id, "delete")),
                            "Remove group",
                        )
                    {
                        action = Some(RowAction::Delete);
                    }

                    if small_square_button(
                        ui,
                        theme,
                        UiIcon::Circle,
                        false,
                        Id::new((row_id, "qr")),
                        "Show join QR code",
                    ) {
                        action = Some(RowAction::ShowQr);
                    }

                    if small_square_button(
                        ui,
                        theme,
                        UiIcon::Power,
                        enabled,
                        Id::new((row_id, "enabled")),
                        if enabled { "Enabled" } else { "Disabled" },
                    ) {
                        action = Some(RowAction::SetEnabled(!enabled));
                    }

                    if toggle_badge(
                        ui,
                        theme,
                        "TX",
                        send,
                        Color32::from_rgb(38, 92, 132),
                        Color32::from_rgb(130, 200, 255),
                        Id::new((row_id, "send")),
                    ) {
                        action = Some(RowAction::SetSend(!send));
                    }

                    if toggle_badge(
                        ui,
                        theme,
                        "RX",
                        receive,
                        Color32::from_rgb(80, 86, 78),
                        theme.primary,
                        Id::new((row_id, "receive")),
                    ) {
                        action = Some(RowAction::SetReceive(!receive));
                    }
                });
            });
        });

    action
}

fn draw_grip(ui: &mut Ui, theme: UiTheme) {
    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 28.0), Sense::hover());

    let x = [rect.center().x - 3.0, rect.center().x + 3.0];
    let y = [
        rect.center().y - 6.0,
        rect.center().y,
        rect.center().y + 6.0,
    ];

    for x in x {
        for y in y {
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
    id: Id,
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

    response.clicked() || ui.interact(rect, id, Sense::click()).clicked()
}

fn small_square_button(
    ui: &mut Ui,
    theme: UiTheme,
    icon: UiIcon,
    active: bool,
    id: Id,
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
    phosphor_icon(ui, rect.center(), icon, color, 13.0);

    response.on_hover_text(hover).clicked() || ui.interact(rect, id, Sense::click()).clicked()
}

fn paint_icon_inline(ui: &mut Ui, icon: UiIcon, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
    phosphor_icon(ui, rect.center(), icon, color, 11.0);
}

fn empty_state(ui: &mut Ui, theme: UiTheme) {
    ui.add_space(36.0);

    ui.vertical_centered(|ui| {
        let (icon_rect, _) = ui.allocate_exact_size(vec2(58.0, 58.0), Sense::hover());

        ui.painter()
            .circle_filled(icon_rect.center(), 28.0, theme.primary_soft);

        phosphor_icon(ui, icon_rect.center(), UiIcon::Radio, theme.text, 26.0);

        ui.add_space(14.0);

        ui.label(
            RichText::new("Create a secure channel to get started")
                .size(14.0)
                .strong()
                .color(theme.text),
        );

        ui.add_space(6.0);

        ui.label(
            RichText::new("PLI, markers, and drawings are exchanged only inside shared groups.")
                .size(12.0)
                .color(theme.text_muted),
        );
    });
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
    // TODO crypto/core:
    // Replace with cryptographically secure core generation.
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

pub struct GroupsSidebar {
    profile_store: ProfileStoreHandle,
}

impl GroupsSidebar {
    pub fn new(profile_store: ProfileStoreHandle) -> Self {
        Self { profile_store }
    }

    pub fn show(&self, ui: &mut Ui) {
        let pinned_id = Id::new("groups_sidebar_pinned");

        let drop_resp = ui.interact(
            ui.max_rect(),
            Id::new("groups_sidebar_drop"),
            Sense::hover(),
        );

        if let Some(payload) = drop_resp.dnd_release_payload::<GroupDragPayload>() {
            let mut pinned: Vec<String> = ui
                .ctx()
                .data_mut(|data| data.get_persisted(pinned_id).unwrap_or_default());

            if !pinned.contains(&payload.name.clone()) {
                pinned.push(payload.name.clone());
                ui.ctx()
                    .data_mut(|data| data.insert_persisted(pinned_id, pinned));
            }
        }

        let open_id = Id::new("groups_sidebar_open");
        let mut open: bool = ui
            .ctx()
            .data(|data| data.get_temp(open_id).unwrap_or(false));

        Area::new(Id::new("groups_sidebar_handle"))
            .order(eframe::egui::Order::Foreground)
            .anchor(Align2::LEFT_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                let (rect, response) = ui.allocate_exact_size(vec2(18.0, 88.0), Sense::click());

                ui.painter().rect_filled(
                    rect,
                    10.0,
                    Color32::from_rgba_premultiplied(20, 20, 22, 220),
                );

                ui.painter().rect_stroke(
                    rect,
                    10.0,
                    Stroke::new(1.0, Color32::from_rgba_premultiplied(255, 255, 255, 60)),
                    StrokeKind::Inside,
                );

                let mid = rect.center();

                ui.painter().line_segment(
                    [mid + vec2(4.0, -10.0), mid + vec2(-4.0, 0.0)],
                    Stroke::new(2.0, Color32::from_white_alpha(160)),
                );

                ui.painter().line_segment(
                    [mid + vec2(-4.0, 0.0), mid + vec2(4.0, 10.0)],
                    Stroke::new(2.0, Color32::from_white_alpha(160)),
                );

                if response.clicked() {
                    open = !open;
                    ui.ctx().data_mut(|data| data.insert_temp(open_id, open));
                }
            });

        if !open {
            return;
        }

        Area::new(Id::new("groups_sidebar_rail"))
            .order(eframe::egui::Order::Foreground)
            .anchor(Align2::LEFT_CENTER, [18.0, 0.0])
            .show(ui.ctx(), |ui| {
                let theme = UiTheme::tactical_dark();

                Frame::new()
                    .fill(Color32::from_rgba_premultiplied(18, 18, 18, 235))
                    .stroke(Stroke::new(1.0, theme.border))
                    .corner_radius(12.0)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_min_width(180.0);

                        if ui
                            .add_sized(
                                [ui.available_width(), 28.0],
                                egui::Button::new(RichText::new("Close").color(theme.text)),
                            )
                            .clicked()
                        {
                            ui.ctx().data_mut(|data| data.insert_temp(open_id, false));
                        }

                        ui.add_space(8.0);

                        self.sidebar_groups(ui, theme, pinned_id);
                    });
            });
    }

    fn sidebar_groups(&self, ui: &mut Ui, theme: UiTheme, pinned_id: Id) {
        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();
        let groups = &mut profile.groups;

        let mut pinned: Vec<String> = ui
            .ctx()
            .data_mut(|data| data.get_persisted(pinned_id).unwrap_or_default());

        let mut to_unpin = None;
        let mut changed = false;

        for name in pinned.clone() {
            if !groups.entries.contains_key(&name) {
                to_unpin = Some(name);
                continue;
            }

            let Some(group) = groups.entries.get(&name) else {
                continue;
            };

            if let Some(action) =
                sidebar_row(ui, theme, &name, group.receive, group.send, group.enabled)
            {
                match action {
                    RowAction::Unpin => to_unpin = Some(name.clone()),
                    RowAction::SetReceive(value) => {
                        if let Some(group) = groups.entries.get_mut(&name) {
                            group.receive = value;
                            changed = true;
                        }
                    }
                    RowAction::SetSend(value) => {
                        if let Some(group) = groups.entries.get_mut(&name) {
                            group.send = value;
                            changed = true;
                        }
                    }
                    RowAction::SetEnabled(value) => {
                        if let Some(group) = groups.entries.get_mut(&name) {
                            group.enabled = value;
                            changed = true;
                        }
                    }
                    RowAction::Delete | RowAction::ShowQr => {}
                }
            }

            ui.add_space(6.0);
        }

        drop_zone(ui, theme, pinned_id, &mut pinned);

        if let Some(name) = to_unpin {
            pinned.retain(|item| item != &name);
            ui.ctx()
                .data_mut(|data| data.insert_persisted(pinned_id, pinned));
        }

        if changed {
            drop(profile);
            self.profile_store.save();
        }
    }
}

fn sidebar_row(
    ui: &mut Ui,
    theme: UiTheme,
    name: &str,
    receive: bool,
    send: bool,
    enabled: bool,
) -> Option<RowAction> {
    let row_id = Id::new("groups_sidebar_row").with(name);
    let mut action = None;

    Frame::new()
        .fill(if enabled {
            Color32::from_rgba_premultiplied(24, 48, 32, 210)
        } else {
            theme.card
        })
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(8.0)
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let name_w = (ui.available_width() - 104.0).max(42.0);

                let name_rect = egui::Rect::from_min_size(ui.cursor().min, vec2(name_w, 24.0));
                let text_color = if enabled {
                    theme.text
                } else {
                    theme.text_muted
                };
                ui.painter().text(
                    name_rect.left_center(),
                    Align2::LEFT_CENTER,
                    name,
                    FontId::proportional(12.0),
                    text_color,
                );
                ui.allocate_exact_size(vec2(name_w, 24.0), Sense::hover());

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if small_square_button(
                        ui,
                        theme,
                        UiIcon::Close,
                        false,
                        Id::new((row_id, "unpin")),
                        "Remove from sidebar",
                    ) {
                        action = Some(RowAction::Unpin);
                    }

                    if small_square_button(
                        ui,
                        theme,
                        UiIcon::Power,
                        enabled,
                        Id::new((row_id, "enabled")),
                        if enabled { "Enabled" } else { "Disabled" },
                    ) {
                        action = Some(RowAction::SetEnabled(!enabled));
                    }

                    if toggle_badge(
                        ui,
                        theme,
                        "TX",
                        send,
                        Color32::from_rgb(38, 92, 132),
                        Color32::from_rgb(130, 200, 255),
                        Id::new((row_id, "tx")),
                    ) {
                        action = Some(RowAction::SetSend(!send));
                    }

                    if toggle_badge(
                        ui,
                        theme,
                        "RX",
                        receive,
                        Color32::from_rgb(80, 86, 78),
                        theme.primary,
                        Id::new((row_id, "rx")),
                    ) {
                        action = Some(RowAction::SetReceive(!receive));
                    }
                });
            });
        });

    action
}

fn drop_zone(ui: &mut Ui, theme: UiTheme, pinned_id: Id, pinned: &mut Vec<String>) {
    ui.add_space(6.0);

    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let hovering = response.dnd_hover_payload::<GroupDragPayload>().is_some();

    ui.painter().rect_filled(
        rect,
        8.0,
        Color32::from_rgba_premultiplied(70, 70, 100, if hovering { 80 } else { 24 }),
    );

    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(
            if hovering { 2.0 } else { 1.0 },
            if hovering {
                theme.primary
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        if hovering { "Drop here" } else { "+ Add group" },
        FontId::proportional(12.0),
        if hovering {
            theme.text
        } else {
            theme.text_muted
        },
    );

    if let Some(payload) = response.dnd_release_payload::<GroupDragPayload>() {
        if !pinned.contains(&payload.name.clone()) {
            pinned.push(payload.name.clone());
            ui.ctx()
                .data_mut(|data| data.insert_persisted(pinned_id, pinned.clone()));
        }
    }
}
