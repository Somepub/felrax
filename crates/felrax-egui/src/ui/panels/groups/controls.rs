//! Group panel controls for group application panels.

use super::{
    AVATAR_PALETTES, Align2, ButtonContent, ButtonVariant, Color32, ComponentButtons,
    ComponentIcons, FM, FS, FontId, GroupRowAction, Id, R10, Rect, S4, S8, S10, SW, Sense, Stroke,
    StrokeKind, Ui, UiIcon, UiTheme, pos2, vec2,
};
use crate::ui::components::ButtonSpec;
use felrax_core::group::GroupId;
use felrax_core::text::ellipsize;

pub(super) fn create_group_button(ui: &mut Ui, theme: UiTheme, enabled: bool) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 40.0));
    ComponentButtons::button(
        ui,
        ButtonSpec {
            rect,
            theme,
            label: "Create group",
            id: Id::unique("create_group"),
            variant: ButtonVariant::Primary,
            content: ButtonContent::IconLeading(UiIcon::Plus),
            enabled,
        },
    )
}

pub(super) struct GroupRowState<'a> {
    pub(super) group_id: GroupId,
    pub(super) name: &'a str,
    pub(super) online_members: usize,
    pub(super) total_members: usize,
    pub(super) enabled: bool,
    pub(super) auto_send: bool,
    pub(super) location_send: bool,
    pub(super) has_unread_chat: bool,
    pub(super) is_only_group: bool,
    pub(super) delete_mode: bool,
    pub(super) selected_for_delete: bool,
}

pub(super) fn group_row(
    ui: &mut Ui,
    theme: UiTheme,
    state: GroupRowState<'_>,
) -> Option<GroupRowAction> {
    let GroupRowState {
        group_id,
        name,
        online_members,
        total_members,
        enabled,
        auto_send,
        location_send,
        has_unread_chat,
        is_only_group,
        delete_mode,
        selected_for_delete,
    } = state;
    let (rect, mut action) = group_header(
        ui,
        theme,
        GroupHeader {
            group_id: ui.scope_id().with(group_id),
            name,
            subtitle: &format!("{online_members}/{total_members} online"),
            enabled,
            toggle: Some(true),
            show_members: true,
            removable: true,
            has_unread_chat,
            delete_mode,
            selected_for_delete,
            height: 102.0,
        },
    );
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
        WideToggleState {
            id: ui.scope_id().with(("group_auto", group_id)),
            rect: auto_rect,
            icon: UiIcon::Refresh,
            label: "Default group",
            hover: "Preselect this group in the map-object send dialog. You still press Send.",
            active: auto_send,
            locked: is_only_group,
        },
    ) {
        action = Some(GroupRowAction::SetAutoSend(!auto_send));
    }
    if rect_wide_toggle(
        ui,
        theme,
        WideToggleState {
            id: ui.scope_id().with(("group_location", group_id)),
            rect: location_rect,
            icon: UiIcon::MapPin,
            label: "Location",
            hover: "Send your reported position to this group.",
            active: location_send,
            locked: false,
        },
    ) {
        action = Some(GroupRowAction::SetLocationSend(!location_send));
    }

    action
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
        ButtonSpec {
            rect,
            theme,
            label: "",
            id,
            variant: if active {
                ButtonVariant::Selected
            } else {
                ButtonVariant::Secondary
            },
            content: ButtonContent::IconOnly(icon),
            enabled: true,
        },
    )
    .on_hover_text(hover)
    .clicked()
}

pub(super) struct WideToggleState<'a> {
    id: Id,
    rect: Rect,
    icon: UiIcon,
    label: &'a str,
    hover: &'a str,
    active: bool,
    locked: bool,
}

pub(super) fn rect_wide_toggle(ui: &mut Ui, theme: UiTheme, state: WideToggleState<'_>) -> bool {
    let WideToggleState {
        id,
        rect,
        icon,
        label,
        hover,
        active,
        locked,
    } = state;
    let response = ComponentButtons::button_response(
        ui,
        ButtonSpec {
            rect,
            theme,
            label,
            id,
            variant: if active {
                ButtonVariant::Accent
            } else {
                ButtonVariant::Secondary
            },
            content: ButtonContent::IconLeading(icon),
            enabled: !locked,
        },
    );
    if locked {
        response.on_hover_text("This is the only group, so it stays the default destination.");
        false
    } else {
        response.on_hover_text(hover).clicked()
    }
}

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

    let avatar_center = pos2(rect.left() + 26.0, rect.center().y);
    draw_avatar_circle(ui.painter(), avatar_center, 18.0, group_name);

    let text_left = rect.left() + 52.0;
    let text_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 7.0),
        pos2(rect.right() - 138.0, rect.bottom() - 7.0),
    );
    let name_response = ui.interact(
        text_clip,
        ui.scope_id().with(("invite_name", request_id)),
        Sense::hover(),
    );
    let display_group_name = ellipsize(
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

    let decline_rect = Rect::from_min_size(
        pos2(rect.right() - 130.0, rect.center().y - 14.0),
        vec2(56.0, 28.0),
    );
    let decline_clicked = ComponentButtons::button(
        ui,
        ButtonSpec {
            rect: decline_rect,
            theme,
            label: "Decline",
            id: ui.scope_id().with(("invite_decline", request_id)),
            variant: ButtonVariant::Secondary,
            content: ButtonContent::Text,
            enabled: true,
        },
    );
    let join_rect = Rect::from_min_size(
        pos2(rect.right() - 68.0, rect.center().y - 14.0),
        vec2(56.0, 28.0),
    );
    let join_clicked = ComponentButtons::button(
        ui,
        ButtonSpec {
            rect: join_rect,
            theme,
            label: "Join",
            id: ui.scope_id().with(("invite_join", request_id)),
            variant: ButtonVariant::Primary,
            content: ButtonContent::Text,
            enabled: true,
        },
    );

    if decline_clicked {
        Some(false)
    } else if join_clicked {
        Some(true)
    } else {
        None
    }
}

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

pub(super) struct GroupHeader<'a> {
    pub group_id: Id,
    pub name: &'a str,
    pub subtitle: &'a str,
    pub enabled: bool,
    pub toggle: Option<bool>,
    pub show_members: bool,
    pub removable: bool,
    pub has_unread_chat: bool,
    pub delete_mode: bool,
    pub selected_for_delete: bool,
    pub height: f32,
}

pub(super) fn group_header(
    ui: &mut Ui,
    theme: UiTheme,
    header: GroupHeader<'_>,
) -> (Rect, Option<GroupRowAction>) {
    let GroupHeader {
        group_id,
        name,
        subtitle,
        enabled,
        toggle,
        show_members,
        removable,
        has_unread_chat,
        delete_mode,
        selected_for_delete,
        height,
    } = header;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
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
    let chat_width = button_size.x;
    let controls_width = chat_width
        + if show_members {
            gap + button_size.x
        } else {
            0.0
        }
        + if removable { gap + button_size.x } else { 0.0 }
        + if toggle.is_some() { 44.0 + gap } else { 0.0 };
    let controls_left = top.right() - controls_width;
    let name_rect = Rect::from_min_max(
        top.min,
        pos2((controls_left - S8).max(top.left()), top.bottom()),
    );
    let name_response = ui.interact(
        name_rect,
        ui.scope_id().with(("group_name", group_id)),
        Sense::hover(),
    );
    let display_name = ellipsize(name, ((name_rect.width() / 7.5).floor() as usize).max(2));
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
        ellipsize(
            subtitle,
            ((name_rect.width() / 6.5).floor() as usize).max(2),
        ),
        FontId::proportional(FS),
        theme.text_muted,
    );
    name_response.on_hover_text(format!("{name}\n{subtitle}"));

    let mut x = controls_left;
    let power_rect = Rect::from_min_size(pos2(x, top.top() + 6.0), vec2(44.0, 24.0));
    if toggle.is_some() {
        x += 44.0 + gap;
    }
    let chat_rect = Rect::from_min_size(pos2(x, top.top()), vec2(chat_width, button_size.y));
    x += chat_width + gap;
    let members_rect = Rect::from_min_size(pos2(x, top.top()), button_size);
    if show_members {
        x += button_size.x + gap;
    }
    let delete_rect = Rect::from_min_size(pos2(x, top.top()), button_size);

    if let Some(available) = toggle
        && ComponentButtons::toggle(
            ui,
            power_rect,
            theme,
            enabled,
            ui.scope_id().with(("group_enabled", group_id)),
            available,
        )
    {
        action = Some(GroupRowAction::SetEnabled(!enabled));
    }
    if ComponentButtons::button_response(
        ui,
        ButtonSpec {
            rect: chat_rect,
            theme,
            label: "",
            id: ui.scope_id().with(("group_chat", group_id)),
            variant: ButtonVariant::Secondary,
            content: ButtonContent::IconOnly(UiIcon::Chat),
            enabled: true,
        },
    )
    .on_hover_text("Group chat")
    .clicked()
    {
        action = Some(GroupRowAction::ShowChat);
    }
    if has_unread_chat {
        ui.painter().circle_filled(
            chat_rect.right_top() + vec2(-3.0, 3.0),
            5.0,
            theme.toolbar_badge,
        );
    }
    if show_members
        && rect_icon_button(
            ui,
            theme,
            ui.scope_id().with(("group_members", group_id)),
            members_rect,
            UiIcon::Users,
            false,
            "Members and discovered devices",
        )
    {
        action = Some(GroupRowAction::ShowMembers);
    }
    if removable
        && rect_icon_button(
            ui,
            theme,
            ui.scope_id().with(("group_delete", group_id)),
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
        )
    {
        action = Some(if delete_mode {
            GroupRowAction::SelectForDelete(!selected_for_delete)
        } else {
            GroupRowAction::Delete
        });
    }

    (rect, action)
}
