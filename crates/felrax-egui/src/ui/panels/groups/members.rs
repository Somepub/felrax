use super::*;
use felrax_core::group::{MemberRole, MemberStatus};

pub(super) fn show_members_view(
    ui: &mut Ui,
    theme: UiTheme,
    group: &mut felrax_core::group::Group,
    local_device_id: &str,
) -> bool {
    if back_to_groups_link(ui, theme, "members") {
        return true;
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
                        let activity = if member.device_id == local_device_id {
                            format!("{role} · this device")
                        } else if member.status == MemberStatus::Revoked {
                            format!("{role} · removed")
                        } else {
                            member.last_seen.map_or_else(
                                || format!("{role} · not seen recently"),
                                |last_seen| {
                                    let (age, repaint) =
                                        felrax_core::time::format_device_last_report(last_seen);
                                    ui.ctx().request_repaint_after(repaint);
                                    format!("{role} · active {age}")
                                },
                            )
                        };
                        ui.label(RichText::new(activity).size(FS).color(theme.text_muted));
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
    if let Some(device_id) = remove
        && let Err(error) = group.remove_member(local_device_id, &device_id)
    {
        log::warn!("Unable to remove group member: {error}");
    }
    if let Some((device_id, role)) = role_change
        && let Err(error) = group.set_member_role(local_device_id, &device_id, role)
    {
        log::warn!("Unable to change group member role: {error}");
    }

    ui.add_space(S12);
    ComponentLayout::section_title(ui, theme, "NEARBY DEVICES");
    ui.add_space(S8);
    let now = felrax_core::time::now_ts().seconds.max(0) as u64;
    let nearby = felrax_core::group::discovery::visible(now);
    if nearby.is_empty() {
        ui.label(
            RichText::new("No discoverable Felrax devices nearby. Discovery plugins can announce devices here.")
                .size(FS)
                .color(theme.text_muted),
        );
    } else {
        for device in nearby {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(&device.display_name).color(theme.text));
                    ui.label(
                        RichText::new(format!("{} · available to invite", device.discovery_id))
                            .size(FS)
                            .color(theme.text_muted),
                    );
                });
                if can_manage && ui.button("Invite").clicked() {
                    group.add_or_update_member(felrax_core::group::GroupMember {
                        device_id: device.device_id.clone(),
                        display_name: device.display_name.clone(),
                        signing_public_key: device.signing_public_key,
                        encryption_public_key: device.encryption_public_key,
                        role: MemberRole::Member,
                        status: MemberStatus::Active,
                        joined_at: now,
                        revoked_at: None,
                        last_seen: None,
                    });
                    let credentials = InviteCredentials {
                        name: group.name.clone(),
                        traffic_key: group.traffic_key.clone(),
                        key_epoch: group.key_epoch,
                        group_id: group.id,
                        owner_device_id: group.owner_device_id.clone(),
                        members: group.members.clone(),
                        invite_id: uuid::Uuid::new_v4().to_string(),
                        issued_at: now,
                        expires_at: now + QR_INVITE_VALID_SECS,
                    };
                    match felrax_core::group::invite::encrypt_direct_invite(
                        &credentials,
                        device.encryption_public_key,
                    ) {
                        Ok(encrypted_invite) => felrax_core::group::discovery::request_invite(
                            felrax_core::group::discovery::NearbyInviteRequest {
                                request_id: uuid::Uuid::new_v4().to_string(),
                                discovery_id: device.discovery_id.clone(),
                                encrypted_invite,
                            },
                        ),
                        Err(error) => log::warn!("Unable to create nearby invite: {error}"),
                    }
                }
            });
            ui.add_space(S6);
        }
    }
    false
}
