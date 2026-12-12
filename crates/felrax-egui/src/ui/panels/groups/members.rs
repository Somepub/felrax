//! Group member list and membership actions.

use super::{
    Align2, ButtonContent, ButtonVariant, Color32, ComponentButtons, ComponentDisplay,
    ComponentIcons, ComponentLayout, FL, FM, FMONO, FS, FontId, Id, R6, R10, R14, Rect, RichText,
    S6, S8, S12, S16, SW, Sense, Stroke, StrokeKind, Ui, UiIcon, UiTheme, back_to_groups_link,
    draw_avatar_circle, pos2, vec2,
};
use crate::ui::components::ButtonSpec;
use felrax_core::group::discovery::NearbyDevice;
use felrax_core::group::discovery::{invite_workflow_snapshot, visible};
use felrax_core::group::{Group, GroupAuditAction};
use felrax_core::group::{MemberRole, MemberStatus, presence::PRESENCE_OFFLINE_AFTER_SECS};
use felrax_core::text::ellipsize;
use felrax_core::time::{format_device_last_report, now_ts};

pub(super) enum MemberViewAction {
    None,
    Back,
    Remove(String),
    RetryInvite(String),
    Invite(NearbyDevice),
    SetRole { device_id: String, role: MemberRole },
}

pub(super) fn short_device_id(device_id: &str) -> String {
    device_id.chars().take(8).collect()
}

pub(super) fn show_members_view(
    ui: &mut Ui,
    theme: UiTheme,
    group: &mut Group,
    local_device_id: &str,
) -> MemberViewAction {
    if back_to_groups_link(ui, theme, "members") {
        return MemberViewAction::Back;
    }
    ui.add_space(S12);

    let header_width = ui.available_width();
    let header_h = 44.0;
    let (header_rect, _) = ui.allocate_exact_size(vec2(header_width, header_h), Sense::hover());

    let group_avatar = pos2(header_rect.left() + 22.0, header_rect.center().y);
    ui.painter()
        .circle_filled(group_avatar, 20.0, Color32::from_gray(58));
    ui.painter().text(
        group_avatar,
        Align2::CENTER_CENTER,
        group
            .name
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .to_string(),
        FontId::proportional(FS),
        Color32::WHITE,
    );

    let group_name_rect = Rect::from_min_max(
        pos2(header_rect.left() + 52.0, header_rect.top()),
        header_rect.right_bottom(),
    );
    let group_name_response = ui.interact(
        group_name_rect,
        ui.scope_id().with(("member_group_name", group.id)),
        Sense::hover(),
    );
    let display_group_name = ellipsize(
        &group.name,
        ((group_name_rect.width() / 8.0).floor() as usize).max(2),
    );
    ui.painter().with_clip_rect(group_name_rect).text(
        pos2(header_rect.left() + 52.0, header_rect.top() + 16.0),
        Align2::LEFT_CENTER,
        display_group_name,
        FontId::proportional(FL),
        theme.text,
    );
    ComponentDisplay::hover_or_tap_tooltip(
        ui,
        &group_name_response,
        Id::unique(("member_group_name_tooltip", group.id)),
        &group.name,
    );

    let member_count = group
        .members
        .values()
        .filter(|member| member.status == MemberStatus::Active)
        .count();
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
    let can_change_role = group.members.get(local_device_id).is_some_and(|member| {
        member.status == MemberStatus::Active && member.role == MemberRole::Owner
    });
    let mut remove = None;

    for member in group
        .members
        .values()
        .filter(|member| member.status == MemberStatus::Active)
    {
        let is_this_device = member.device_id == local_device_id;
        let now = now_ts().seconds.max(0) as u64;

        let last_seen_label = if member.status == MemberStatus::Pending {
            "Waiting for acceptance".to_owned()
        } else if is_this_device {
            "This device".to_owned()
        } else {
            member.last_seen.map_or_else(
                || "Offline · never seen".to_owned(),
                |last_seen| {
                    let (age, repaint) = format_device_last_report(last_seen);
                    ui.ctx().request_repaint_after(repaint);
                    let elapsed = now.saturating_sub(last_seen);
                    let is_live = member
                        .live_until
                        .is_some_and(|live_until| now <= live_until);
                    if let Some(live_until) = member.live_until.filter(|_| is_live) {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_secs(
                                live_until.saturating_sub(now).saturating_add(1),
                            ));
                    }
                    if is_live {
                        format!("Live · {age}")
                    } else if member.live_until.is_some() && elapsed <= PRESENCE_OFFLINE_AFTER_SECS
                    {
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
            MemberRowState {
                display_name: &member.display_name,
                role: member.role,
                status: member.status,
                is_this_device,
                last_seen_label: &last_seen_label,
                is_owner: is_owner_member,
                can_manage,
                can_change_role,
                device_id: &member.device_id,
                invite_id: None,
            },
        );
        match action {
            MemberRowAction::Remove(id) => remove = Some(id),
            MemberRowAction::SetRole { device_id, role } => {
                return MemberViewAction::SetRole { device_id, role };
            }
            MemberRowAction::RetryInvite(_) | MemberRowAction::None => {}
        }
        ui.add_space(S6);
    }

    let pending_members = group
        .members
        .values()
        .filter(|member| member.status == MemberStatus::Pending)
        .collect::<Vec<_>>();
    if !pending_members.is_empty() {
        let now = now_ts().seconds.max(0) as u64;
        let workflow = invite_workflow_snapshot(group.id, now);
        ui.add_space(S16);
        ComponentLayout::section_title(ui, theme, "PENDING INVITES");
        ui.add_space(S8);
        for member in pending_members {
            let retry_at = member
                .invite_id
                .as_deref()
                .and_then(|invite_id| workflow.retry_at(invite_id));
            if retry_at.is_some_and(|retry_at| retry_at > now) {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
            }
            let status = match retry_at {
                Some(retry_at) if retry_at > now => {
                    format!("Waiting · retry in {}s", retry_at.saturating_sub(now))
                }
                Some(_) => "No response · retry now".to_owned(),
                None if now.saturating_sub(member.joined_at) >= 600 => {
                    "Invite expired · remove and invite again".to_owned()
                }
                None => "Waiting for acceptance".to_owned(),
            };
            let action = member_row(
                ui,
                theme,
                MemberRowState {
                    display_name: &member.display_name,
                    role: member.role,
                    status: member.status,
                    is_this_device: false,
                    last_seen_label: &status,
                    is_owner: false,
                    can_manage,
                    can_change_role: false,
                    device_id: &member.device_id,
                    invite_id: member.invite_id.as_deref(),
                },
            );
            match action {
                MemberRowAction::RetryInvite(device_id) => {
                    return MemberViewAction::RetryInvite(device_id);
                }
                MemberRowAction::Remove(device_id) => {
                    return MemberViewAction::Remove(device_id);
                }
                MemberRowAction::SetRole { .. } => {}
                MemberRowAction::None => {}
            }
            ui.add_space(S6);
        }
    }

    if let Some(device_id) = remove {
        return MemberViewAction::Remove(device_id);
    }
    if can_manage {
        ui.add_space(S16);
        ComponentLayout::section_title(ui, theme, "DISCOVERED DEVICES");
        ui.add_space(S8);

        let now = now_ts().seconds.max(0) as u64;
        let discovered: Vec<_> = visible(now)
            .into_iter()
            .filter(|device| {
                device.device_id != local_device_id
                    && !group
                        .members
                        .get(&device.device_id)
                        .is_some_and(|member| member.status != MemberStatus::Revoked)
            })
            .collect();

        if discovered.is_empty() {
            let empty_width = ui.available_width();
            let empty_h = 48.0;
            let (empty_rect, _) =
                ui.allocate_exact_size(vec2(empty_width, empty_h), Sense::hover());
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
                "No discovered devices are currently available.",
                FontId::proportional(FS),
                theme.text_muted,
            );
        } else {
            let mut invite = None;
            let now = now_ts().seconds.max(0) as u64;
            let workflow = invite_workflow_snapshot(group.id, now);
            for device in &discovered {
                if workflow.is_pending(&device.discovery_id) {
                    let width = ui.available_width();
                    let (rect, _) = ui.allocate_exact_size(vec2(width, 58.0), Sense::hover());
                    ui.painter().rect_filled(rect, R10, theme.card);
                    ui.painter().rect_stroke(
                        rect,
                        R10,
                        Stroke::new(SW, theme.border),
                        StrokeKind::Inside,
                    );

                    let avatar_center = pos2(rect.left() + 24.0, rect.center().y);
                    let avatar_bg = Color32::from_rgba_unmultiplied(255, 255, 255, 15);
                    ui.painter().circle_filled(avatar_center, 18.0, avatar_bg);
                    ui.painter()
                        .circle_stroke(avatar_center, 18.0, Stroke::new(SW, theme.border));
                    ComponentIcons::paint(
                        ui,
                        avatar_center,
                        UiIcon::WifiHigh,
                        theme.text_muted,
                        14.0,
                    );

                    let text_left = rect.left() + 52.0;
                    ui.painter().text(
                        pos2(text_left, rect.top() + 19.0),
                        Align2::LEFT_CENTER,
                        &device.display_name,
                        FontId::proportional(FM),
                        theme.text,
                    );
                    ui.painter().text(
                        pos2(text_left, rect.top() + 40.0),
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
    }

    if can_manage && !group.audit_log.is_empty() {
        ui.add_space(S16);
        ComponentLayout::section_title(ui, theme, "MEMBERSHIP LOG");
        ui.add_space(S8);
        for entry in group.audit_log.iter().rev().take(20) {
            let action = match entry.action {
                GroupAuditAction::MemberInvited => "invited",
                GroupAuditAction::MemberRemoved => "removed",
                GroupAuditAction::MemberRoleChanged => "changed role of",
            };
            let target = if entry.target_display_name.is_empty() {
                short_device_id(&entry.target_device_id)
            } else {
                entry.target_display_name.clone()
            };
            let role_detail = entry.role.map_or_else(String::new, |role| {
                format!(
                    " ({})",
                    match role {
                        MemberRole::Owner => "Owner",
                        MemberRole::Admin => "Admin",
                        MemberRole::Member => "Member",
                        MemberRole::Observer => "Observer",
                    }
                )
            });
            ui.label(
                RichText::new(format!(
                    "{} {} {}{}",
                    entry.actor_display_name, action, target, role_detail
                ))
                .size(FS)
                .color(theme.text_muted),
            );
        }
    }

    MemberViewAction::None
}

pub(super) enum MemberRowAction {
    None,
    Remove(String),
    RetryInvite(String),
    SetRole { device_id: String, role: MemberRole },
}

fn draw_status_dot(
    painter: &eframe::egui::Painter,
    center: eframe::egui::Pos2,
    color: Color32,
    glow: bool,
) {
    let radius = 3.0;
    if glow {
        painter.circle_filled(
            center,
            radius + 2.5,
            Color32::from_rgba_unmultiplied(74, 222, 128, 70),
        );
    }
    painter.circle_filled(center, radius, color);
}

pub(super) struct MemberRowState<'a> {
    pub display_name: &'a str,
    pub role: MemberRole,
    pub status: MemberStatus,
    pub is_this_device: bool,
    pub last_seen_label: &'a str,
    pub is_owner: bool,
    pub can_manage: bool,
    pub can_change_role: bool,
    pub device_id: &'a str,
    pub invite_id: Option<&'a str>,
}

pub(super) fn member_row(
    ui: &mut Ui,
    theme: UiTheme,
    state: MemberRowState<'_>,
) -> MemberRowAction {
    let MemberRowState {
        display_name,
        role,
        status,
        is_this_device,
        last_seen_label,
        is_owner,
        can_manage,
        can_change_role,
        device_id,
        invite_id,
    } = state;
    let width = ui.available_width();
    let card_h = 62.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, card_h), Sense::hover());

    ui.painter().rect_filled(rect, R10, theme.card);
    ui.painter()
        .rect_stroke(rect, R10, Stroke::new(SW, theme.border), StrokeKind::Inside);

    let avatar_center = pos2(rect.left() + 26.0, rect.center().y);
    draw_avatar_circle(ui.painter(), avatar_center, 18.0, display_name);

    let text_left = rect.left() + 52.0;

    let role_label = match role {
        MemberRole::Owner => "Owner",
        MemberRole::Admin => "Admin",
        MemberRole::Member => "Member",
        MemberRole::Observer => "Observer",
    };
    let (role_bg, role_text_color, role_icon) = match role {
        MemberRole::Owner => (
            Color32::from_rgba_unmultiplied(251, 191, 36, 30),
            Color32::from_rgb(251, 191, 36),
            UiIcon::Shield,
        ),
        MemberRole::Admin => (
            Color32::from_rgba_unmultiplied(56, 189, 248, 30),
            Color32::from_rgb(56, 189, 248),
            UiIcon::ShieldCheck,
        ),
        _ => (
            Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            theme.text_muted,
            UiIcon::Users,
        ),
    };

    let role_badge_w = match role {
        MemberRole::Observer => 64.0,
        MemberRole::Member => 59.0,
        _ => 52.0,
    };
    let role_badge_rect = Rect::from_min_size(
        pos2(
            rect.right()
                - role_badge_w
                - if !is_owner && can_manage {
                    if status == MemberStatus::Pending {
                        74.0
                    } else {
                        42.0
                    }
                } else {
                    10.0
                },
            rect.top() + 13.0,
        ),
        vec2(role_badge_w, 16.0),
    );
    let role_response = ui.interact(
        role_badge_rect,
        ui.scope_id().with(("member_role", device_id)),
        if can_change_role && !is_owner && status == MemberStatus::Active {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let mut action = MemberRowAction::None;
    let name_rect = Rect::from_min_max(
        pos2(text_left, rect.top() + 8.0),
        pos2(
            (role_badge_rect.left() - 7.0).max(text_left),
            rect.top() + 31.0,
        ),
    );
    let name_response = ui.interact(
        name_rect,
        ui.scope_id().with(("member_name", device_id)),
        Sense::hover(),
    );
    let display_member_name = ellipsize(
        display_name,
        ((name_rect.width() / 7.5).floor() as usize).max(2),
    );
    ui.painter().with_clip_rect(name_rect).text(
        pos2(text_left, rect.top() + 21.0),
        Align2::LEFT_CENTER,
        display_member_name,
        FontId::proportional(FM),
        theme.text,
    );
    name_response.on_hover_text(display_name);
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
    if can_change_role && !is_owner && status == MemberStatus::Active {
        role_response
            .clone()
            .on_hover_text(if role == MemberRole::Admin {
                "Remove member-management role"
            } else {
                "Grant member-management role"
            });
        if role_response.clicked() {
            action = MemberRowAction::SetRole {
                device_id: device_id.to_owned(),
                role: if role == MemberRole::Admin {
                    MemberRole::Member
                } else {
                    MemberRole::Admin
                },
            };
        }
    }

    let (status_color, glow) = if status == MemberStatus::Pending {
        (Color32::from_rgb(235, 184, 100), false)
    } else if is_this_device || last_seen_label.starts_with("Live") {
        (theme.accent_green, true)
    } else if last_seen_label.starts_with("Away") {
        (Color32::from_rgb(235, 184, 100), false)
    } else {
        (theme.danger, false)
    };
    let dot_center = pos2(text_left + 5.0, rect.top() + 43.0);
    draw_status_dot(ui.painter(), dot_center, status_color, glow);
    ui.painter().text(
        pos2(text_left + 14.0, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        last_seen_label,
        FontId::proportional(FS),
        status_color,
    );

    if status == MemberStatus::Pending && can_manage && invite_id.is_some() {
        let retry_rect = Rect::from_min_size(
            pos2(rect.right() - S8 - 26.0 - S8 - 26.0, rect.center().y - 13.0),
            vec2(26.0, 26.0),
        );
        let retry_response = ui.interact(
            retry_rect,
            ui.scope_id().with(("member_retry_invite", device_id)),
            Sense::click(),
        );
        let retry_fill = if retry_response.hovered() {
            Color32::from_rgba_unmultiplied(74, 222, 128, 30)
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(retry_rect, R6, retry_fill);
        ComponentIcons::paint(
            ui,
            retry_rect.center(),
            UiIcon::Refresh,
            theme.accent_green,
            12.0,
        );
        retry_response
            .clone()
            .on_hover_text("Resend invite when the timeout has elapsed");
        if retry_response.clicked() && invite_id.is_some() {
            action = MemberRowAction::RetryInvite(device_id.to_owned());
        }
    }

    if !is_owner && can_manage && status != MemberStatus::Revoked {
        let btn_right = rect.right() - S8;
        let trash_w = 26.0;
        let trash_left = btn_right - trash_w;
        let trash_rect = Rect::from_min_size(
            pos2(trash_left, rect.center().y - trash_w / 2.0),
            vec2(trash_w, trash_w),
        );
        let trash_response = ui.interact(
            trash_rect,
            ui.scope_id().with(("member_remove", device_id)),
            Sense::click(),
        );
        let t_fill = if trash_response.hovered() {
            Color32::from_rgba_unmultiplied(255, 132, 140, 30)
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

pub(super) fn discovered_device_row(ui: &mut Ui, theme: UiTheme, device: &NearbyDevice) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 58.0), Sense::hover());

    ui.painter().rect_filled(rect, R10, theme.card);
    ui.painter()
        .rect_stroke(rect, R10, Stroke::new(SW, theme.border), StrokeKind::Inside);

    let avatar_center = pos2(rect.left() + 24.0, rect.center().y);
    let avatar_bg = Color32::from_rgba_unmultiplied(255, 255, 255, 15);
    ui.painter().circle_filled(avatar_center, 18.0, avatar_bg);
    ui.painter()
        .circle_stroke(avatar_center, 18.0, Stroke::new(SW, theme.border));
    ComponentIcons::paint(ui, avatar_center, UiIcon::WifiHigh, theme.text_muted, 14.0);

    let text_left = rect.left() + 52.0;
    let button_rect = Rect::from_min_size(
        pos2(rect.right() - 86.0, rect.center().y - 15.0),
        vec2(74.0, 30.0),
    );
    let name_rect = Rect::from_min_max(
        pos2(text_left, rect.top() + 6.0),
        pos2(button_rect.left() - S8, rect.top() + 31.0),
    );
    let display_name = ellipsize(
        &device.display_name,
        ((name_rect.width() / 7.5).floor() as usize).max(2),
    );
    ui.painter().with_clip_rect(name_rect).text(
        pos2(text_left, rect.top() + 19.0),
        Align2::LEFT_CENTER,
        display_name,
        FontId::proportional(FM),
        theme.text,
    );

    let short_id = short_device_id(&device.device_id);
    ui.painter().text(
        pos2(text_left, rect.top() + 40.0),
        Align2::LEFT_CENTER,
        short_id,
        FontId::monospace(FMONO),
        Color32::from_rgba_unmultiplied(255, 255, 255, 80),
    );

    let name_response = ui.interact(
        name_rect,
        ui.scope_id()
            .with(("discovered_device_name", &device.device_id)),
        Sense::click(),
    );
    ComponentDisplay::hover_or_tap_tooltip(
        ui,
        &name_response,
        ui.scope_id()
            .with(("discovered_device_name_tooltip", &device.device_id)),
        &device.display_name,
    );
    let btn_response = ComponentButtons::button_response(
        ui,
        ButtonSpec {
            rect: button_rect,
            theme,
            label: "Invite",
            id: ui.scope_id().with(("device_invite", &device.device_id)),
            variant: ButtonVariant::Secondary,
            content: ButtonContent::IconLeading(UiIcon::UserPlus),
            enabled: true,
        },
    );

    btn_response.clicked()
}

pub(super) fn selectable_discovered_device_row(
    ui: &mut Ui,
    theme: UiTheme,
    device: &NearbyDevice,
    selected: bool,
) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 58.0), Sense::click());
    let fill = if selected {
        Color32::from_rgba_unmultiplied(74, 222, 128, 12)
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        theme.card
    };
    let border = if selected {
        Color32::from_rgba_unmultiplied(126, 210, 150, 130)
    } else {
        theme.border
    };
    ui.painter().rect_filled(rect, R10, fill);
    ui.painter()
        .rect_stroke(rect, R10, Stroke::new(SW, border), StrokeKind::Inside);

    let avatar_center = pos2(rect.left() + 24.0, rect.center().y);
    ui.painter().circle_filled(
        avatar_center,
        18.0,
        Color32::from_rgba_unmultiplied(255, 255, 255, 15),
    );
    ui.painter()
        .circle_stroke(avatar_center, 18.0, Stroke::new(SW, theme.border));
    ComponentIcons::paint(ui, avatar_center, UiIcon::WifiHigh, theme.text_muted, 14.0);

    let text_left = rect.left() + 52.0;
    let button_rect = Rect::from_min_size(
        pos2(rect.right() - 86.0, rect.center().y - 15.0),
        vec2(74.0, 30.0),
    );
    let name_rect = Rect::from_min_max(
        pos2(text_left, rect.top() + 6.0),
        pos2(button_rect.left() - S8, rect.top() + 31.0),
    );
    let display_name = ellipsize(
        &device.display_name,
        ((name_rect.width() / 7.5).floor() as usize).max(2),
    );
    ui.painter().with_clip_rect(name_rect).text(
        pos2(text_left, rect.top() + 19.0),
        Align2::LEFT_CENTER,
        display_name,
        FontId::proportional(FM),
        theme.text,
    );
    let short_id = short_device_id(&device.device_id);
    ui.painter().text(
        pos2(text_left, rect.top() + 40.0),
        Align2::LEFT_CENTER,
        short_id,
        FontId::monospace(FMONO),
        theme.text_muted,
    );

    ComponentDisplay::hover_or_tap_tooltip(
        ui,
        &response,
        ui.scope_id()
            .with(("new_group_device_name", &device.device_id)),
        &device.display_name,
    );

    let button_response = ComponentButtons::button_response(
        ui,
        ButtonSpec {
            rect: button_rect,
            theme,
            label: if selected { "Added" } else { "Add" },
            id: ui
                .scope_id()
                .with(("new_group_device_add", &device.device_id)),
            variant: if selected {
                ButtonVariant::Selected
            } else {
                ButtonVariant::Secondary
            },
            content: ButtonContent::IconLeading(if selected {
                UiIcon::Check
            } else {
                UiIcon::UserPlus
            }),
            enabled: true,
        },
    );

    response.clicked() || button_response.clicked()
}
