use super::*;
use felrax_core::group::{MemberRole, MemberStatus};

pub(super) enum MemberViewAction {
    None,
    Back,
    Remove(String),
    SetRole(String, MemberRole),
    Invite(felrax_core::group::discovery::NearbyDevice),
}

pub(super) fn show_members_view(
    ui: &mut Ui,
    theme: UiTheme,
    group: &mut felrax_core::group::Group,
    local_device_id: &str,
) -> MemberViewAction {
    if back_to_groups_link(ui, theme, "members") {
        return MemberViewAction::Back;
    }
    ui.add_space(S12);

    // Header: avatar + group name + member count
    let header_width = ui.available_width();
    let header_h = 44.0;
    let (header_rect, _) = ui.allocate_exact_size(vec2(header_width, header_h), Sense::hover());

    draw_avatar_circle(
        ui.painter(),
        pos2(header_rect.left() + 22.0, header_rect.center().y),
        22.0,
        &group.name,
    );

    ui.painter().text(
        pos2(header_rect.left() + 52.0, header_rect.top() + 16.0),
        Align2::LEFT_CENTER,
        &group.name,
        FontId::proportional(FL),
        theme.text,
    );

    let member_count = group.members.len();
    ui.painter().text(
        pos2(header_rect.left() + 52.0, header_rect.top() + 34.0),
        Align2::LEFT_CENTER,
        format!(
            "{} {}",
            member_count,
            if member_count == 1 {
                "member"
            } else {
                "members"
            }
        ),
        FontId::proportional(FS),
        theme.text_muted,
    );

    ui.add_space(S16);

    ComponentLayout::section_title(ui, theme, "MEMBERS");
    ui.add_space(S8);

    let can_manage = group.members.get(local_device_id).is_some_and(|member| {
        member.status == MemberStatus::Active && member.role.can_manage_members()
    });
    let mut remove = None;
    let mut role_change = None;

    for member in group.members.values() {
        let is_this_device = member.device_id == local_device_id;
        let now = felrax_core::time::now_ts().seconds.max(0) as u64;

        let last_seen_label = if is_this_device {
            "This device".to_owned()
        } else if member.status == MemberStatus::Revoked {
            "Removed".to_owned()
        } else {
            member.last_seen.map_or_else(
                || "Offline · never seen".to_owned(),
                |last_seen| {
                    let (age, repaint) = felrax_core::time::format_device_last_report(last_seen);
                    ui.ctx().request_repaint_after(repaint);
                    let elapsed = now.saturating_sub(last_seen);
                    if elapsed <= 90 {
                        format!("Live · {age}")
                    } else if elapsed <= 600 {
                        format!("Away · {age}")
                    } else {
                        format!("Offline · {age}")
                    }
                },
            )
        };

        let is_owner_member = member.device_id == group.owner_device_id;

        let action = member_row(
            ui,
            theme,
            &member.display_name,
            member.role,
            member.status,
            is_this_device,
            &last_seen_label,
            is_owner_member,
            can_manage,
            &member.device_id,
        );
        match action {
            MemberRowAction::Remove(id) => remove = Some(id),
            MemberRowAction::SetRole(id, role) => role_change = Some((id, role)),
            MemberRowAction::None => {}
        }
        ui.add_space(S6);
    }

    if let Some(device_id) = remove {
        return MemberViewAction::Remove(device_id);
    }
    if let Some((device_id, role)) = role_change {
        return MemberViewAction::SetRole(device_id, role);
    }

    ui.add_space(S16);
    ComponentLayout::section_title(ui, theme, "DISCOVERED DEVICES");
    ui.add_space(S8);

    let now = felrax_core::time::now_ts().seconds.max(0) as u64;
    let nearby: Vec<_> = felrax_core::group::discovery::visible(now)
        .into_iter()
        .filter(|device| {
            device.device_id != local_device_id && !group.members.contains_key(&device.device_id)
        })
        .collect();

    if nearby.is_empty() {
        let empty_width = ui.available_width();
        let empty_h = 48.0;
        let (empty_rect, _) = ui.allocate_exact_size(vec2(empty_width, empty_h), Sense::hover());
        ui.painter().rect_filled(empty_rect, R10, theme.card);
        ui.painter().rect_stroke(
            empty_rect,
            R10,
            Stroke::new(1.0, theme.border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            empty_rect.center(),
            Align2::CENTER_CENTER,
            "No nearby devices available to add to this group.",
            FontId::proportional(FS),
            theme.text_muted,
        );
    } else {
        let mut invite = None;
        for device in &nearby {
            let pending = felrax_core::group::discovery::invite_workflow_pending(
                &device.discovery_id,
                group.id,
            );
            if pending {
                let width = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(vec2(width, 52.0), Sense::hover());
                ui.painter().rect_filled(rect, R10, theme.card);
                ui.painter().rect_stroke(
                    rect,
                    R10,
                    Stroke::new(SW, theme.border),
                    StrokeKind::Inside,
                );

                let avatar_center = pos2(rect.left() + 22.0, rect.center().y);
                let avatar_bg = Color32::from_rgba_premultiplied(255, 255, 255, 15);
                ui.painter().circle_filled(avatar_center, 16.0, avatar_bg);
                ui.painter()
                    .circle_stroke(avatar_center, 16.0, Stroke::new(SW, theme.border));
                ComponentIcons::paint(ui, avatar_center, UiIcon::WifiHigh, theme.text_muted, 14.0);

                let text_left = rect.left() + 44.0;
                ui.painter().text(
                    pos2(text_left, rect.top() + 16.0),
                    Align2::LEFT_CENTER,
                    &device.display_name,
                    FontId::proportional(FM),
                    theme.text,
                );
                ui.painter().text(
                    pos2(text_left, rect.top() + 36.0),
                    Align2::LEFT_CENTER,
                    "Inviting…",
                    FontId::proportional(FS),
                    theme.text_muted,
                );
            } else {
                if discovered_device_row(ui, theme, device) {
                    invite = Some(device.clone());
                }
            }
            ui.add_space(S6);
        }
        if let Some(device) = invite {
            return MemberViewAction::Invite(device);
        }
    }

    MemberViewAction::None
}

// ---------------------------------------------------------------------------
// Member row — v0 redesign
// ---------------------------------------------------------------------------

pub(super) enum MemberRowAction {
    None,
    Remove(String),
    SetRole(String, MemberRole),
}

fn draw_status_dot(painter: &eframe::egui::Painter, center: eframe::egui::Pos2, live: bool) {
    let radius = 3.0;
    if live {
        painter.circle_filled(
            center,
            radius + 2.5,
            Color32::from_rgba_premultiplied(74, 222, 128, 80),
        );
    }
    let color = if live {
        Color32::from_rgb(74, 222, 128)
    } else {
        Color32::from_gray(120)
    };
    painter.circle_filled(center, radius, color);
}

pub(super) fn member_row(
    ui: &mut Ui,
    theme: UiTheme,
    display_name: &str,
    role: MemberRole,
    status: MemberStatus,
    is_this_device: bool,
    last_seen_label: &str,
    is_owner: bool,
    can_manage: bool,
    device_id: &str,
) -> MemberRowAction {
    let width = ui.available_width();
    let card_h = 52.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, card_h), Sense::hover());

    ui.painter().rect_filled(rect, R10, theme.card);
    ui.painter()
        .rect_stroke(rect, R10, Stroke::new(SW, theme.border), StrokeKind::Inside);

    // Avatar
    let avatar_center = pos2(rect.left() + 22.0, rect.center().y);
    draw_avatar_circle(ui.painter(), avatar_center, 16.0, display_name);

    // Name
    let text_left = rect.left() + 44.0;
    ui.painter().text(
        pos2(text_left, rect.top() + 16.0),
        Align2::LEFT_CENTER,
        display_name,
        FontId::proportional(FM),
        theme.text,
    );

    // Role badge (inline pill)
    let role_label = match role {
        MemberRole::Owner => "Owner",
        MemberRole::Admin => "Admin",
        MemberRole::Member => "Member",
        MemberRole::Observer => "Observer",
    };
    let (role_bg, role_text_color, role_icon) = match role {
        MemberRole::Owner => (
            Color32::from_rgba_premultiplied(251, 191, 36, 30),
            Color32::from_rgb(251, 191, 36),
            UiIcon::Crown,
        ),
        MemberRole::Admin => (
            Color32::from_rgba_premultiplied(56, 189, 248, 30),
            Color32::from_rgb(56, 189, 248),
            UiIcon::ShieldCheck,
        ),
        _ => (
            Color32::from_rgba_premultiplied(255, 255, 255, 10),
            theme.text_muted,
            UiIcon::Users,
        ),
    };

    let estimated_name_w = display_name.len() as f32 * 8.0;
    let role_badge_rect = Rect::from_min_size(
        pos2(text_left + estimated_name_w + 6.0, rect.top() + 8.0),
        vec2(52.0, 16.0),
    );
    ui.painter().rect_filled(role_badge_rect, R14, role_bg);
    ComponentIcons::paint(
        ui,
        pos2(role_badge_rect.left() + 7.0, role_badge_rect.center().y),
        role_icon,
        role_text_color,
        9.0,
    );
    ui.painter().text(
        pos2(role_badge_rect.left() + 18.0, role_badge_rect.center().y),
        Align2::LEFT_CENTER,
        role_label,
        FontId::proportional(9.0),
        role_text_color,
    );

    // Status line
    let status_color = if is_this_device || status == MemberStatus::Active {
        theme.accent_green
    } else {
        theme.text_muted
    };
    let dot_center = pos2(text_left + 5.0, rect.top() + 36.0);
    draw_status_dot(
        ui.painter(),
        dot_center,
        is_this_device || status == MemberStatus::Active,
    );
    ui.painter().text(
        pos2(text_left + 14.0, rect.top() + 36.0),
        Align2::LEFT_CENTER,
        last_seen_label,
        FontId::proportional(FS),
        status_color,
    );

    let mut action = MemberRowAction::None;

    if !is_owner && can_manage {
        let btn_right = rect.right() - S8;
        let btn_h = 26.0;

        let toggle_label = if role == MemberRole::Admin {
            "Remove admin"
        } else {
            "Make admin"
        };
        let btn_w = 80.0;
        let btn_rect = Rect::from_min_size(
            pos2(btn_right - btn_w, rect.center().y - btn_h / 2.0),
            vec2(btn_w, btn_h),
        );
        let btn_response = ui.interact(
            btn_rect,
            Id::new(("member_role", device_id)),
            Sense::click(),
        );
        let b_fill = if btn_response.hovered() {
            theme.secondary_hover
        } else {
            theme.secondary
        };
        ui.painter().rect_filled(btn_rect, R6, b_fill);
        ui.painter().rect_stroke(
            btn_rect,
            R6,
            Stroke::new(SW, theme.border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            btn_rect.center(),
            Align2::CENTER_CENTER,
            toggle_label,
            FontId::proportional(FS),
            theme.text_muted,
        );
        if btn_response.clicked() {
            let new_role = if role == MemberRole::Admin {
                MemberRole::Member
            } else {
                MemberRole::Admin
            };
            action = MemberRowAction::SetRole(device_id.to_owned(), new_role);
        }

        let trash_w = 26.0;
        let trash_rect = Rect::from_min_size(
            pos2(btn_right - trash_w, rect.center().y - trash_w / 2.0),
            vec2(trash_w, trash_w),
        );
        let trash_response = ui.interact(
            trash_rect,
            Id::new(("member_remove", device_id)),
            Sense::click(),
        );
        let t_fill = if trash_response.hovered() {
            Color32::from_rgba_premultiplied(255, 132, 140, 30)
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(trash_rect, R6, t_fill);
        ComponentIcons::paint(ui, trash_rect.center(), UiIcon::Trash, theme.danger, 12.0);
        if trash_response.clicked() {
            action = MemberRowAction::Remove(device_id.to_owned());
        }
    }

    action
}

// ---------------------------------------------------------------------------
// Discovered device row — v0 redesign
// ---------------------------------------------------------------------------

pub(super) fn discovered_device_row(
    ui: &mut Ui,
    theme: UiTheme,
    device: &felrax_core::group::discovery::NearbyDevice,
) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 52.0), Sense::hover());

    ui.painter().rect_filled(rect, R10, theme.card);
    ui.painter()
        .rect_stroke(rect, R10, Stroke::new(SW, theme.border), StrokeKind::Inside);

    let avatar_center = pos2(rect.left() + 22.0, rect.center().y);
    let avatar_bg = Color32::from_rgba_premultiplied(255, 255, 255, 15);
    ui.painter().circle_filled(avatar_center, 16.0, avatar_bg);
    ui.painter()
        .circle_stroke(avatar_center, 16.0, Stroke::new(SW, theme.border));
    ComponentIcons::paint(ui, avatar_center, UiIcon::WifiHigh, theme.text_muted, 14.0);

    let text_left = rect.left() + 44.0;
    ui.painter().text(
        pos2(text_left, rect.top() + 16.0),
        Align2::LEFT_CENTER,
        &device.display_name,
        FontId::proportional(FM),
        theme.text,
    );

    let short_id = if device.device_id.len() > 12 {
        format!("{}…", &device.device_id[..12])
    } else {
        device.device_id.clone()
    };
    ui.painter().text(
        pos2(text_left, rect.top() + 36.0),
        Align2::LEFT_CENTER,
        short_id,
        FontId::monospace(FMONO),
        Color32::from_rgba_premultiplied(255, 255, 255, 80),
    );

    let btn_rect = Rect::from_min_size(
        pos2(rect.right() - 70.0, rect.center().y - 14.0),
        vec2(60.0, 28.0),
    );
    let btn_response = ui.interact(
        btn_rect,
        Id::new(("device_invite", &device.device_id)),
        Sense::click(),
    );
    let b_fill = if btn_response.hovered() {
        Color32::from_rgba_premultiplied(235, 184, 100, 40)
    } else {
        Color32::from_rgba_premultiplied(235, 184, 100, 25)
    };
    ui.painter().rect_filled(btn_rect, R6, b_fill);
    ComponentIcons::paint(
        ui,
        pos2(btn_rect.left() + 10.0, btn_rect.center().y),
        UiIcon::UserPlus,
        theme.text,
        11.0,
    );
    ui.painter().text(
        pos2(btn_rect.left() + 24.0, btn_rect.center().y),
        Align2::LEFT_CENTER,
        "Invite",
        FontId::proportional(FS),
        theme.text,
    );

    btn_response.clicked()
}
