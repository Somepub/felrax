use super::*;

pub(super) fn show_qr_view(
    ui: &mut Ui,
    theme: UiTheme,
    group: &mut felrax_core::group::Group,
) -> (bool, bool) {
    if back_to_groups_link(ui, theme, "share") {
        return (true, false);
    }

    let mut credentials_changed = false;

    let pass_edit_id = Id::new(("group_share_passphrase", &group.name));
    let pin_edit_id = Id::new(("group_share_pin", &group.name));
    let qr_expiry_id = Id::new(("group_share_qr_expiry", &group.name));
    let qr_cache_id = Id::new(("group_share_qr_ciphertext", &group.name));
    let invite_id_id = Id::new(("group_share_invite_id", &group.name));
    let export_status_id = Id::new(("group_share_export_status", &group.name));
    let mut pass_edit = ui.ctx().data_mut(|data| {
        data.get_temp::<Zeroizing<String>>(pass_edit_id)
            .unwrap_or_else(|| Zeroizing::new(generate_passphrase(24)))
    });
    let mut pin_edit = ui.ctx().data_mut(|data| {
        data.get_temp::<Zeroizing<String>>(pin_edit_id)
            .unwrap_or_else(|| Zeroizing::new(felrax_core::group::Group::generate_pin()))
    });
    let now = felrax_core::time::now_ts().seconds.max(0) as u64;
    let mut invite_id = ui.ctx().data_mut(|data| {
        data.get_temp::<String>(invite_id_id)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
    });
    let mut qr_expires_at = ui.ctx().data_mut(|data| {
        data.get_temp::<u64>(qr_expiry_id)
            .unwrap_or(now + QR_INVITE_VALID_SECS)
    });
    if group
        .pending_invites
        .insert(invite_id.clone(), qr_expires_at)
        != Some(qr_expires_at)
    {
        credentials_changed = true;
    }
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
            RichText::new("Invite trusted devices to this group")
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
                    traffic_key: group.traffic_key.clone(),
                    key_epoch: group.key_epoch,
                    group_id: group.id,
                    owner_device_id: group.owner_device_id.clone(),
                    members: group.members.clone(),
                    invite_id: invite_id.clone(),
                    issued_at: now,
                    expires_at: qr_expires_at,
                };
                let fingerprint = format!("{}:{}:{}", group.id, qr_expires_at, invite_id);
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
                        &pin_edit,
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
                        qr_expires_at = now + QR_INVITE_VALID_SECS;
                        ui.ctx()
                            .data_mut(|data| data.remove::<(String, String)>(qr_cache_id));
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
                        invite_id = uuid::Uuid::new_v4().to_string();
                        group.pending_invites.insert(invite_id.clone(), qr_expires_at);
                        qr_expires_at = now + QR_INVITE_VALID_SECS;
                        ui.ctx()
                            .data_mut(|data| data.remove::<(String, String)>(qr_cache_id));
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
                    ui.ctx().request_repaint_after(web_time::Duration::from_secs(1));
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
                        traffic_key: group.traffic_key.clone(),
                        key_epoch: group.key_epoch,
                        group_id: group.id,
                        owner_device_id: group.owner_device_id.clone(),
                        members: group.members.clone(),
                        invite_id: uuid::Uuid::new_v4().to_string(),
                        issued_at: now,
                        expires_at: 0,
                    };
                    export_status = match encrypt_invite(
                        &credentials,
                        &pass_edit,
                        &pin_edit,
                        InviteKind::File,
                    ) {
                        Ok(file_invite) => {
                            group.pending_invites.insert(credentials.invite_id.clone(), 0);
                            credentials_changed = true;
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
        data.insert_temp(invite_id_id, invite_id);
        if let Some(status) = export_status {
            data.insert_temp(export_status_id, status);
        } else {
            data.remove::<(String, bool)>(export_status_id);
        }
    });
    (false, credentials_changed)
}

pub(super) fn qr_section_title(
    ui: &mut Ui,
    theme: UiTheme,
    icon: UiIcon,
    label: &str,
    color: Color32,
) {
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

pub(super) fn export_button(ui: &mut Ui, theme: UiTheme, label: &str, enabled: bool) -> bool {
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
