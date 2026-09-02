use super::*;
use felrax_core::group::GroupProtocol;

pub(super) fn create_group_button(ui: &mut Ui, theme: UiTheme, enabled: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    ComponentButtons::button(
        ui,
        rect,
        theme,
        "Create group",
        Id::new("create_group"),
        ButtonVariant::Primary,
        ButtonContent::IconLeading(UiIcon::Plus),
        enabled,
    )
}

pub(super) fn group_row(
    ui: &mut Ui,
    theme: UiTheme,
    name: &str,
    protocol: GroupProtocol,
    _is_public: bool,
    receive: bool,
    send: bool,
    enabled: bool,
    auto_send: bool,
    location_send: bool,
    group_count: usize,
    delete_mode: bool,
    selected_for_delete: bool,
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
    let name_response = ui.interact(name_rect, Id::new(("group_name", name)), Sense::hover());
    let display_name =
        felrax_core::text::ellipsize(name, ((name_rect.width() / 7.5).floor() as usize).max(2));
    ui.painter().with_clip_rect(name_rect).text(
        pos2(name_rect.left(), name_rect.top() + 12.0),
        Align2::LEFT_CENTER,
        display_name,
        FontId::proportional(FM),
        if enabled {
            theme.text
        } else {
            theme.text_muted
        },
    );
    ui.painter().with_clip_rect(name_rect).text(
        pos2(name_rect.left(), name_rect.top() + 30.0),
        Align2::LEFT_CENTER,
        protocol.compact_label(),
        FontId::proportional(FS),
        theme.text_muted,
    );
    name_response.on_hover_text(name);

    let mut x = controls_left;
    let rx_rect = Rect::from_min_size(pos2(x, top.top()), button_size);
    x += button_size.x + gap;
    let tx_rect = Rect::from_min_size(pos2(x, top.top()), button_size);
    x += button_size.x + gap;
    let power_rect = Rect::from_min_size(pos2(x, top.top()), button_size);
    x += button_size.x + gap;
    let members_rect = Rect::from_min_size(pos2(x, top.top()), button_size);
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
        "Enable group",
    ) {
        action = Some(GroupRowAction::SetEnabled(!enabled));
    }
    if rect_icon_button(
        ui,
        theme,
        Id::new(("group_members", name)),
        members_rect,
        UiIcon::Users,
        false,
        "Members and discovered devices",
    ) {
        action = Some(GroupRowAction::ShowMembers);
    }
    if rect_icon_button(
        ui,
        theme,
        Id::new(("group_delete", name)),
        delete_rect,
        if selected_for_delete {
            UiIcon::Check
        } else {
            UiIcon::Trash
        },
        selected_for_delete,
        if delete_mode {
            "Select group for deletion"
        } else {
            "Remove group"
        },
    ) {
        action = Some(if delete_mode {
            GroupRowAction::SelectForDelete(!selected_for_delete)
        } else {
            GroupRowAction::Delete
        });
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
        FontId::proportional(F11),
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
    ComponentButtons::button_response(
        ui,
        rect,
        theme,
        "",
        id,
        if active {
            ButtonVariant::Selected
        } else {
            ButtonVariant::Secondary
        },
        ButtonContent::IconOnly(icon),
        true,
    )
    .on_hover_text(hover)
    .clicked()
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
    let response = ComponentButtons::button_response(
        ui,
        rect,
        theme,
        label,
        id,
        if active {
            ButtonVariant::Accent
        } else {
            ButtonVariant::Secondary
        },
        ButtonContent::IconLeading(icon),
        !locked,
    );
    if locked {
        response.on_hover_text("Auto send is always enabled when this is the only group.");
        false
    } else {
        response.clicked()
    }
}

// ---------------------------------------------------------------------------
// Invitation card — v0 redesign
// ---------------------------------------------------------------------------

pub(super) fn invitation_card(
    ui: &mut Ui,
    theme: UiTheme,
    group_name: &str,
    inviter_hex: &str,
    request_id: &str,
) -> Option<bool> {
    let width = ui.available_width();
    let card_h = 62.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, card_h), Sense::hover());

    ui.painter()
        .rect_filled(rect, R10, Color32::from_rgba_unmultiplied(74, 222, 128, 10));
    ui.painter().rect_stroke(
        rect,
        R10,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(126, 210, 150, 125)),
        StrokeKind::Inside,
    );

    // Avatar circle
    let avatar_center = pos2(rect.left() + 26.0, rect.center().y);
    draw_avatar_circle(ui.painter(), avatar_center, 18.0, group_name);

    // Text
    let text_left = rect.left() + 52.0;
    let text_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 7.0),
        pos2(rect.right() - 138.0, rect.bottom() - 7.0),
    );
    let name_response = ui.interact(
        text_clip,
        Id::new(("invite_name", request_id)),
        Sense::hover(),
    );
    let display_group_name = felrax_core::text::ellipsize(
        group_name,
        ((text_clip.width() / 7.5).floor() as usize).max(2),
    );
    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, rect.top() + 21.0),
        Align2::LEFT_CENTER,
        display_group_name,
        FontId::proportional(FM),
        theme.text,
    );
    name_response.on_hover_text(group_name);

    // "Invited by" with envelope icon
    ComponentIcons::paint(
        ui,
        pos2(text_left, rect.top() + 43.0),
        UiIcon::Envelope,
        theme.text_muted,
        10.0,
    );
    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left + 14.0, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        format!("Invited by {inviter_hex}"),
        FontId::proportional(FS),
        theme.text_muted,
    );

    // Decline button
    let decline_rect = Rect::from_min_size(
        pos2(rect.right() - 130.0, rect.center().y - 14.0),
        vec2(56.0, 28.0),
    );
    let decline_response = ui.interact(
        decline_rect,
        Id::new(("invite_decline", request_id)),
        Sense::click(),
    );
    let d_fill = if decline_response.hovered() {
        theme.secondary_hover
    } else {
        theme.secondary
    };
    ui.painter().rect_filled(decline_rect, R6, d_fill);
    ui.painter().rect_stroke(
        decline_rect,
        R6,
        Stroke::new(SW, theme.border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        decline_rect.center(),
        Align2::CENTER_CENTER,
        "Decline",
        FontId::proportional(FS),
        theme.text_muted,
    );

    // Join button
    let join_rect = Rect::from_min_size(
        pos2(rect.right() - 68.0, rect.center().y - 14.0),
        vec2(56.0, 28.0),
    );
    let join_response = ui.interact(
        join_rect,
        Id::new(("invite_join", request_id)),
        Sense::click(),
    );
    let j_fill = if join_response.hovered() {
        theme.primary_hover
    } else {
        theme.primary
    };
    ui.painter().rect_filled(join_rect, R6, j_fill);
    ui.painter().text(
        join_rect.center(),
        Align2::CENTER_CENTER,
        "Join",
        FontId::proportional(FS),
        theme.primary_text,
    );

    if decline_response.clicked() {
        Some(false)
    } else if join_response.clicked() {
        Some(true)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Avatar helper (shared with members.rs)
// ---------------------------------------------------------------------------

fn avatar_palette(seed: &str) -> (Color32, Color32, Color32) {
    let mut h: u32 = 0;
    for b in seed.as_bytes() {
        h = h.wrapping_mul(31).wrapping_add(*b as u32);
    }
    AVATAR_PALETTES[(h as usize) % AVATAR_PALETTES.len()]
}

pub(super) fn draw_avatar_circle(
    painter: &eframe::egui::Painter,
    center: eframe::egui::Pos2,
    radius: f32,
    name: &str,
) {
    let (bg, text, ring) = avatar_palette(name);
    painter.circle_filled(center, radius, bg);
    painter.circle_stroke(center, radius, Stroke::new(SW, ring));

    let initials: String = name
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let font_size = (radius * 0.85).max(8.0);
    painter.text(
        center,
        Align2::CENTER_CENTER,
        initials,
        FontId::proportional(font_size),
        text,
    );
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
