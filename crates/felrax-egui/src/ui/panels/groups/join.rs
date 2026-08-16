use super::*;

pub(super) enum JoinResult {
    None,
    Back,
    Join {
        name: String,
        traffic_key: String,
        key_epoch: u64,
        group_id: GroupId,
        owner_device_id: String,
        members: std::collections::BTreeMap<String, felrax_core::group::GroupMember>,
        invite_id: String,
    },
}

pub(super) fn show_join_view(
    ui: &mut Ui,
    theme: UiTheme,
    mode: JoinMode,
    payload: &mut String,
    password_input: &mut String,
    pin_input: &mut String,
    error: &mut Option<String>,
) -> JoinResult {
    match mode {
        JoinMode::Qr => {
            if let Some(result) = platform_invites::poll_qr_scan() {
                match result {
                    Ok(contents) => {
                        *payload = contents;
                        password_input.zeroize();
                        pin_input.zeroize();
                        *error = None;
                    }
                    Err(message) => *error = Some(message),
                }
            }
        }
        JoinMode::File => {
            if let Some(result) = platform_invites::poll_file_import() {
                match result {
                    Ok(contents) => {
                        *payload = contents;
                        password_input.zeroize();
                        pin_input.zeroize();
                        *error = None;
                    }
                    Err(message) => *error = Some(message),
                }
            }
        }
    }

    if mode == JoinMode::File {
        let dropped = ui.input(|input| input.raw.dropped_files.clone());
        for file in dropped {
            if let Some(bytes) = file.bytes {
                if let Ok(contents) = std::str::from_utf8(&bytes) {
                    *payload = contents.to_owned();
                    password_input.zeroize();
                    pin_input.zeroize();
                    *error = None;
                    break;
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(path) = file.path
                && let Ok(contents) = std::fs::read_to_string(path)
            {
                *payload = contents;
                password_input.zeroize();
                pin_input.zeroize();
                *error = None;
                break;
            }
        }
    }

    if back_to_groups_link(
        ui,
        theme,
        match mode {
            JoinMode::Qr => "join_qr",
            JoinMode::File => "join_file",
        },
    ) {
        return JoinResult::Back;
    }
    ui.add_space(S12);
    ComponentLayout::section_title(
        ui,
        theme,
        match mode {
            JoinMode::Qr => "SCAN QR",
            JoinMode::File => "IMPORT .ENCFX",
        },
    );
    ui.add_space(S8);

    let expected_kind = match mode {
        JoinMode::Qr => InviteKind::Qr,
        JoinMode::File => InviteKind::File,
    };
    let selected = invite_kind(payload).is_ok_and(|kind| kind == expected_kind);

    match mode {
        JoinMode::Qr => {
            if join_source_card(
                ui,
                theme,
                UiIcon::QrCode,
                if selected {
                    "Encrypted QR scanned"
                } else {
                    "Waiting for encrypted QR"
                },
                if selected {
                    "Enter the PIN to decrypt it"
                } else {
                    "Scan the group invite to continue"
                },
                selected,
            ) && !selected
                && let Err(message) = platform_invites::start_qr_scan()
            {
                *error = Some(message);
            }
        }
        JoinMode::File => {
            if join_source_card(
                ui,
                theme,
                UiIcon::Upload,
                if selected {
                    "Encrypted file selected"
                } else {
                    "Drop an .encfx file here"
                },
                if selected {
                    "Enter its export password and PIN"
                } else {
                    "Credentials remain encrypted until verification"
                },
                selected,
            ) {
                match platform_invites::open_encfx_file() {
                    Ok(Some(contents)) => {
                        *payload = contents;
                        password_input.zeroize();
                        pin_input.zeroize();
                        *error = None;
                    }
                    Ok(None) => {}
                    Err(message) => *error = Some(message),
                }
            }
        }
    }

    if !payload.is_empty() && !selected {
        *error = Some("This is not a valid encrypted Felrax invite.".to_owned());
    }
    if !selected {
        if let Some(error) = error {
            ui.add_space(S8);
            ui.label(RichText::new(error.as_str()).size(FS).color(theme.danger));
        }
        return JoinResult::None;
    }

    let mut password_changed = false;
    if mode == JoinMode::File {
        ui.add_space(S14);
        ComponentLayout::section_title(ui, theme, "EXPORT PASSWORD");
        ui.add_space(S8);
        password_changed = ui
            .add_sized(
                [ui.available_width(), 36.0],
                TextEdit::singleline(password_input)
                    .id(Id::new("group_join_file_password"))
                    .password(true)
                    .hint_text("At least 16 characters"),
            )
            .changed();
        if password_input.chars().count() < MIN_PASSPHRASE_LENGTH {
            ui.add_space(S4);
            ui.label(
                RichText::new(format!(
                    "Enter the {MIN_PASSPHRASE_LENGTH}+ character password used during export."
                ))
                .size(10.0)
                .color(theme.text_muted),
            );
        }
    }

    ui.add_space(S14);
    ComponentLayout::section_title(ui, theme, "VERIFICATION PIN");
    ui.add_space(S8);
    let pin_response = ui.add_sized(
        [96.0, 34.0],
        TextEdit::singleline(pin_input)
            .id(Id::new(("group_join_pin", mode)))
            .font(eframe::egui::TextStyle::Monospace)
            .horizontal_align(Align::Center)
            .char_limit(8)
            .hint_text("00000000"),
    );
    pin_input.retain(|ch| ch.is_ascii_digit());

    let pin_changed = pin_response.changed();
    if pin_changed || password_changed {
        *error = None;
    }
    let password_ready =
        mode == JoinMode::Qr || password_input.chars().count() >= MIN_PASSPHRASE_LENGTH;
    if pin_input.len() != 8 || !password_ready {
        if let Some(error) = error {
            ui.add_space(S8);
            ui.label(RichText::new(error.as_str()).size(FS).color(theme.danger));
        }
        return JoinResult::None;
    }

    let should_attempt =
        pin_changed || password_changed || ui.input(|input| input.key_pressed(Key::Enter));
    if !should_attempt {
        if let Some(error) = error {
            ui.add_space(S8);
            ui.label(RichText::new(error.as_str()).size(FS).color(theme.danger));
        }
        return JoinResult::None;
    }

    let now = felrax_core::time::now_ts().seconds.max(0) as u64;
    let decrypt_password = if mode == JoinMode::File {
        password_input.as_str()
    } else {
        ""
    };
    let credentials = match decrypt_invite(payload, decrypt_password, pin_input, expected_kind, now)
    {
        Ok(credentials) => credentials,
        Err(invite_error) => {
            *error = Some(match invite_error {
                InviteError::Expired => {
                    "This QR invite has expired. Ask for a refreshed code.".to_owned()
                }
                InviteError::Decrypt => "Incorrect password or verification PIN.".to_owned(),
                _ => "This encrypted invite is invalid or has been modified.".to_owned(),
            });
            return JoinResult::None;
        }
    };

    if credentials.traffic_key.is_empty() {
        *error = Some("The decrypted group credentials are invalid.".to_owned());
        return JoinResult::None;
    }
    if credentials.group_id == felrax_core::group::UNSET {
        *error = Some("The encrypted invite has an invalid group identifier.".to_owned());
        return JoinResult::None;
    }

    JoinResult::Join {
        name: credentials.name,
        traffic_key: credentials.traffic_key,
        key_epoch: credentials.key_epoch,
        group_id: credentials.group_id,
        owner_device_id: credentials.owner_device_id,
        members: credentials.members,
        invite_id: credentials.invite_id,
    }
}

pub(super) fn join_source_card(
    ui: &mut Ui,
    theme: UiTheme,
    icon: UiIcon,
    title: &str,
    subtitle: &str,
    ready: bool,
) -> bool {
    ui.add_space(S10);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
    ui.painter().rect_filled(
        rect,
        9.0,
        if ready {
            theme.group_row_active
        } else {
            theme.card
        },
    );
    ui.painter().rect_stroke(
        rect,
        9.0,
        Stroke::new(
            SW,
            if ready {
                theme.group_row_active_border
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(rect.left_center() + vec2(31.0, 0.0), vec2(32.0, 32.0));
    ui.painter().rect_filled(
        icon_rect,
        R8,
        if ready {
            theme.primary.gamma_multiply(0.16)
        } else {
            theme.secondary
        },
    );
    ComponentIcons::paint(
        ui,
        icon_rect.center(),
        if ready { UiIcon::Check } else { icon },
        if ready {
            theme.primary
        } else {
            theme.text_muted
        },
        16.0,
    );
    ui.painter().text(
        pos2(icon_rect.right() + S10, rect.center().y - 8.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(FM),
        theme.text,
    );
    ui.painter().text(
        pos2(icon_rect.right() + S10, rect.center().y + 10.0),
        Align2::LEFT_CENTER,
        subtitle,
        FontId::proportional(FS),
        theme.text_muted,
    );
    response.clicked()
}
