use super::*;

pub(super) fn passphrase_label(ui: &mut Ui, theme: UiTheme) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());

        ComponentIcons::paint(ui, rect.center(), UiIcon::Key, theme.text_muted, 12.0);

        ui.add_space(S4);

        ComponentLayout::section_title(ui, theme, "PASSPHRASE");
    });
}

pub(super) fn passphrase_row(
    ui: &mut Ui,
    theme: UiTheme,
    passphrase: &mut String,
    show_pass: &mut bool,
) -> bool {
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = S6;
        ui.set_min_height(38.0);
        let reload_width = 38.0;
        let input_width = (ui.available_width() - reload_width - S6).max(64.0);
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
                max_chars: None,
            },
            passphrase,
        );

        let eye_rect = Rect::from_min_size(
            pos2(input_min.x + input_width - 35.0, input_min.y + 4.0),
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

pub(super) fn create_channel_button(ui: &mut Ui, theme: UiTheme, enabled: bool) -> bool {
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

pub(super) fn group_row(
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
pub(super) fn rect_toggle_badge(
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

pub(super) fn rect_icon_button(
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
pub(super) fn rect_wide_toggle(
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

pub(super) fn secondary_action_button(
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

pub(super) fn generate_passphrase(length: usize) -> String {
    felrax_core::group::Group::generate_passphrase(length)
}

pub(super) fn back_to_groups_link(ui: &mut Ui, theme: UiTheme, _salt: &str) -> bool {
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
