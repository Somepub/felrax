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
    ComponentLayout::section_title(ui, theme, "MEMBERS");
    ui.add_space(S8);

    let can_manage = group.members.get(local_device_id).is_some_and(|member| {
        member.status == MemberStatus::Active && member.role.can_manage_members()
    });
    let is_owner = group.owner_device_id == local_device_id;
    let mut remove = None;
    let mut role_change = None;
    for member in group.members.values() {
        let role = match member.role {
            MemberRole::Owner => "Owner",
            MemberRole::Admin => "Admin",
            MemberRole::Member => "Member",
            MemberRole::Observer => "Observer",
        };
        Frame::new()
            .fill(theme.card)
            .stroke(Stroke::new(SW, theme.border))
            .corner_radius(R8)
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(&member.display_name)
                                .strong()
                                .color(theme.text),
                        );
                        let now = felrax_core::time::now_ts().seconds.max(0) as u64;
                        let (activity, activity_color) = if member.device_id == local_device_id {
                            (format!("{role} · this device · live"), theme.accent_green)
                        } else if member.status == MemberStatus::Revoked {
                            (format!("{role} · removed"), theme.danger)
                        } else {
                            member.last_seen.map_or_else(
                                || (format!("{role} · offline · never seen"), theme.danger),
                                |last_seen| {
                                    let (age, repaint) =
                                        felrax_core::time::format_device_last_report(last_seen);
                                    ui.ctx().request_repaint_after(repaint);
                                    let elapsed = now.saturating_sub(last_seen);
                                    if elapsed <= 90 {
                                        (format!("{role} · live · {age}"), theme.accent_green)
                                    } else if elapsed <= 600 {
                                        (
                                            format!("{role} · away · {age}"),
                                            Color32::from_rgb(235, 184, 74),
                                        )
                                    } else {
                                        (format!("{role} · offline · {age}"), theme.danger)
                                    }
                                },
                            )
                        };
                        ui.label(RichText::new(activity).size(FS).color(activity_color));
                    });
                    if can_manage
                        && member.device_id != group.owner_device_id
                        && member.status == MemberStatus::Active
                        && ui
                            .button(UiIcon::Trash.rich_text().color(theme.danger))
                            .on_hover_text("Remove device and rotate group key")
                            .clicked()
                    {
                        remove = Some(member.device_id.clone());
                    }
                    if is_owner
                        && member.device_id != group.owner_device_id
                        && member.status == MemberStatus::Active
                    {
                        let (label, role) = if member.role == MemberRole::Admin {
                            ("Make member", MemberRole::Member)
                        } else {
                            ("Make admin", MemberRole::Admin)
                        };
                        if ui.small_button(label).clicked() {
                            role_change = Some((member.device_id.clone(), role));
                        }
                    }
                });
            });
        ui.add_space(S6);
    }
    if let Some(device_id) = remove {
        return MemberViewAction::Remove(device_id);
    }
    if let Some((device_id, role)) = role_change {
        return MemberViewAction::SetRole(device_id, role);
    }

    ui.add_space(S12);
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
        ui.label(
            RichText::new("No discovered Felrax devices are available to add to this group.")
                .size(FS)
                .color(theme.text_muted),
        );
    } else {
        let mut invite = None;
        for device in nearby {
            let pending = felrax_core::group::discovery::invite_workflow_pending(
                &device.discovery_id,
                group.id,
            );
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(&device.display_name).color(theme.text));
                    ui.label(
                        RichText::new(format!("{} · available to add", device.device_id))
                            .size(FS)
                            .color(theme.text_muted),
                    );
                });
                if can_manage
                    && ui
                        .add_enabled(
                            !pending,
                            Button::new(if pending { "Inviting…" } else { "Invite" }),
                        )
                        .clicked()
                {
                    invite = Some(device.clone());
                }
            });
            ui.add_space(S6);
        }
        if let Some(device) = invite {
            return MemberViewAction::Invite(device);
        }
    }
    MemberViewAction::None
}
