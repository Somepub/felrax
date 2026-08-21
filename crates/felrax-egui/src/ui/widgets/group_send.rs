use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentDisplay,
        ComponentIcons, UiIcon, UiTheme, tokens::*,
    },
    state::UiStateHandle,
};
use eframe::egui::{
    Align, Align2, Area, Color32, Frame, Id, Layout, Order, RichText, Sense, Stroke, StrokeKind,
    Ui, vec2,
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::{Feature, feature::Geom},
    group::{Group, GroupId},
    map::{FeatureInput, MapStateHandle},
    profile::ProfileStoreHandle,
};
use std::collections::HashSet;

pub struct GroupSendWidget {
    current: Option<Feature>,
    selected: HashSet<GroupId>,
}

impl Default for GroupSendWidget {
    fn default() -> Self {
        Self {
            current: None,
            selected: HashSet::new(),
        }
    }
}

impl GroupSendWidget {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        map_state: &MapStateHandle,
        profile_store: &ProfileStoreHandle,
        menu_state: &UiStateHandle,
        dispatcher: &DispatcherHandle,
    ) {
        if self.current.is_none() {
            self.current = map_state.read().pending_feature_shares.write().pop_front();
            self.selected.clear();
        }
        let Some(feature) = self.current.as_ref() else {
            return;
        };

        let theme = UiTheme::tactical_dark();
        let screen = ui.ctx().content_rect();
        let backdrop = ui.interact(screen, Id::new("group_send_backdrop"), Sense::click());
        ui.painter().rect_filled(screen, 0.0, theme.modal_scrim);
        if backdrop.clicked() {
            self.close();
            return;
        }

        let groups = {
            let profile = profile_store.profile();
            let profile = profile.read();
            let mut groups = profile.groups.entries.values().cloned().collect::<Vec<_>>();
            groups.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            groups
        };
        let sent_groups = {
            let state = map_state.read();
            state
                .object_info
                .read()
                .get(&feature.uid)
                .map(|info| info.groups.iter().copied().collect::<HashSet<_>>())
                .unwrap_or_default()
        };
        let object_label = feature_label(feature);
        let uid = feature.uid.clone();
        let mut close = false;
        let mut send = None;
        let mut open_groups = false;

        Area::new(Id::new("group_send_popup"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.set_width(320.0_f32.min(screen.width() - 24.0));
                Frame::new()
                    .fill(theme.card)
                    .stroke(Stroke::new(SW, theme.border))
                    .corner_radius(R14)
                    .inner_margin(0.0)
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            header(ui, theme, object_label, &mut close);
                            ui.separator();
                            ui.add_space(S6);

                            if groups.is_empty() {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(S16);
                                    ComponentIcons::paint(
                                        ui,
                                        ui.cursor().min + vec2(ui.available_width() * 0.5, 16.0),
                                        UiIcon::Users,
                                        theme.text_muted,
                                        28.0,
                                    );
                                    ui.add_space(38.0);
                                    ui.label(
                                        RichText::new("No secure groups yet")
                                            .size(FM)
                                            .color(theme.text),
                                    );
                                    ui.label(
                                        RichText::new("Create a group before sending this object.")
                                            .size(FS)
                                            .color(theme.text_muted),
                                    );
                                    ui.add_space(S12);
                                    if ComponentButtons::action_button(
                                        ui,
                                        theme,
                                        "Open Groups",
                                        Id::new("group_send_open_groups"),
                                        ButtonVariant::Secondary,
                                        ButtonContent::IconLeading(UiIcon::Users),
                                        ButtonSize::Regular,
                                        true,
                                    ) {
                                        open_groups = true;
                                        close = true;
                                    }
                                    ui.add_space(S8);
                                    if action_button(
                                        ui,
                                        theme,
                                        "Keep internal",
                                        UiIcon::CloudOff,
                                        true,
                                        false,
                                    )
                                    .on_hover_text("Keep this object only on this device")
                                    .clicked()
                                    {
                                        close = true;
                                    }
                                    ui.add_space(S12);
                                });
                            } else {
                                #[cfg(any(target_os = "android", feature = "android-preview"))]
                                let group_list_max_h = (screen.height() * 0.34).clamp(132.0, 280.0);
                                #[cfg(not(any(
                                    target_os = "android",
                                    feature = "android-preview"
                                )))]
                                let group_list_max_h = (screen.height() * 0.48).clamp(176.0, 420.0);

                                eframe::egui::ScrollArea::vertical()
                                    .id_salt("group_send_groups")
                                    .max_height(group_list_max_h)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        for group in &groups {
                                            let disabled_reason = group_disabled_reason(
                                                group,
                                                sent_groups.contains(&group.id),
                                            );
                                            let can_send = disabled_reason.is_none();
                                            let active = self.selected.contains(&group.id);
                                            let response = group_row(
                                                ui,
                                                theme,
                                                group,
                                                active,
                                                disabled_reason,
                                            );
                                            if can_send && response.clicked() {
                                                if !self.selected.insert(group.id) {
                                                    self.selected.remove(&group.id);
                                                }
                                            }
                                        }
                                    });

                                ui.add_space(S8);
                                ui.separator();
                                ui.add_space(S10);
                                let selected_count = self.selected.len();
                                let selected_label = if selected_count == 0 {
                                    "Select a group".to_owned()
                                } else {
                                    format!(
                                        "Send to {selected_count} group{}",
                                        if selected_count == 1 { "" } else { "s" }
                                    )
                                };
                                if action_button(
                                    ui,
                                    theme,
                                    &selected_label,
                                    UiIcon::Send,
                                    selected_count > 0,
                                    true,
                                )
                                .clicked()
                                {
                                    send = Some(self.selected.iter().copied().collect::<Vec<_>>());
                                }
                                let all = groups
                                    .iter()
                                    .filter(|group| {
                                        group_disabled_reason(
                                            group,
                                            sent_groups.contains(&group.id),
                                        )
                                        .is_none()
                                    })
                                    .map(|group| group.id)
                                    .collect::<Vec<_>>();
                                ui.add_space(S8);
                                if action_button(
                                    ui,
                                    theme,
                                    "Send to all groups",
                                    UiIcon::Send,
                                    !all.is_empty(),
                                    false,
                                )
                                .clicked()
                                {
                                    send = Some(all);
                                }
                                ui.add_space(S8);
                                if action_button(
                                    ui,
                                    theme,
                                    "Keep internal",
                                    UiIcon::CloudOff,
                                    true,
                                    false,
                                )
                                .on_hover_text("Keep this object only on this device")
                                .clicked()
                                {
                                    close = true;
                                }
                                ui.add_space(S10);
                            }
                        });
                    });
            });

        if open_groups {
            menu_state.write().show_groups = true;
        }
        if let Some(groups) = send {
            dispatcher.dispatch_feature(FeatureInput::Share {
                uid,
                groups,
                publication: None,
            });
            close = true;
        }
        if close {
            self.close();
        }
    }

    fn close(&mut self) {
        self.current = None;
        self.selected.clear();
    }
}

fn group_row(
    ui: &mut Ui,
    theme: UiTheme,
    group: &Group,
    active: bool,
    disabled_reason: Option<&'static str>,
) -> eframe::egui::Response {
    let can_send = disabled_reason.is_none();
    let sense = if can_send {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (allocated_rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 44.0), sense);
    let rect = allocated_rect.shrink2(vec2(S8, 0.0));
    let fill = if active {
        theme.primary.gamma_multiply(0.14)
    } else if response.hovered() && can_send {
        theme.card_hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, R10, fill);

    let check_rect = eframe::egui::Rect::from_center_size(
        rect.left_center() + vec2(20.0, 0.0),
        vec2(19.0, 19.0),
    );
    ui.painter().rect_filled(
        check_rect,
        R4,
        if active {
            theme.primary
        } else {
            Color32::TRANSPARENT
        },
    );
    ui.painter().rect_stroke(
        check_rect,
        R4,
        Stroke::new(
            1.5,
            if active {
                theme.primary
            } else if !can_send {
                theme.text_muted.gamma_multiply(0.35)
            } else {
                theme.border_active
            },
        ),
        StrokeKind::Inside,
    );
    if active {
        ComponentIcons::paint(
            ui,
            check_rect.center(),
            UiIcon::Check,
            theme.primary_text,
            12.0,
        );
    }

    let content_color = if can_send {
        if active { theme.primary } else { theme.text }
    } else {
        theme.text_muted.gamma_multiply(0.45)
    };
    let name_rect = eframe::egui::Rect::from_min_max(
        rect.left_top() + vec2(40.0, 0.0),
        rect.right_bottom() - vec2(72.0, 0.0),
    );
    let display_name = felrax_core::text::ellipsize(
        &group.name,
        ((name_rect.width() / 7.5).floor() as usize).max(2),
    );
    ui.painter().with_clip_rect(name_rect).text(
        rect.left_center() + vec2(40.0, 0.0),
        Align2::LEFT_CENTER,
        display_name,
        eframe::egui::FontId::proportional(FM),
        content_color,
    );
    ComponentDisplay::hover_or_tap_tooltip(
        ui,
        &response,
        Id::new(("group_send_name", group.id)),
        &group.name,
    );

    let tx_rect = eframe::egui::Rect::from_center_size(
        rect.right_center() - vec2(18.0, 0.0),
        vec2(26.0, 19.0),
    );
    let badges_active = can_send && group.enabled;
    paint_badge(
        ui,
        tx_rect,
        "TX",
        if group.send && badges_active {
            theme.toggle_tx_bg
        } else {
            theme.toggle_none_bg.gamma_multiply(0.35)
        },
        if group.send && badges_active {
            theme.toggle_tx_text
        } else {
            theme.text_muted.gamma_multiply(0.45)
        },
    );
    if group.receive {
        let rx_rect = tx_rect.translate(vec2(-32.0, 0.0));
        paint_badge(
            ui,
            rx_rect,
            "RX",
            if badges_active {
                theme.toggle_rx_bg
            } else {
                theme.toggle_none_bg.gamma_multiply(0.35)
            },
            if badges_active {
                theme.toggle_rx_text
            } else {
                theme.text_muted.gamma_multiply(0.45)
            },
        );
    }

    if can_send {
        response
    } else {
        response.on_hover_text(disabled_reason.unwrap_or("This group is unavailable"))
    }
}

fn group_disabled_reason(group: &Group, already_sent: bool) -> Option<&'static str> {
    if already_sent {
        Some("Already sent to this group")
    } else if !group.enabled {
        Some("This group is disabled")
    } else if !group.send {
        Some("TX is disabled for this group")
    } else {
        None
    }
}

fn paint_badge(ui: &Ui, rect: eframe::egui::Rect, text: &str, fill: Color32, color: Color32) {
    ui.painter().rect_filled(rect, R4, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        eframe::egui::FontId::proportional(F10),
        color,
    );
}

fn action_button(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    icon: UiIcon,
    enabled: bool,
    primary: bool,
) -> eframe::egui::Response {
    let (allocated_rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let rect = allocated_rect.shrink2(vec2(S10, 0.0));
    ComponentButtons::button_response(
        ui,
        rect,
        theme,
        label,
        Id::new(("group_send_action", label)),
        if primary {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        },
        ButtonContent::IconLeading(icon),
        enabled,
    )
}

fn header(ui: &mut Ui, theme: UiTheme, object_label: &str, close: &mut bool) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 54.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add_space(S12);
            let (icon_rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
            ui.painter()
                .rect_filled(icon_rect, R8, theme.primary.gamma_multiply(0.14));
            ComponentIcons::paint(ui, icon_rect.center(), UiIcon::Send, theme.primary, 16.0);
            ui.add_space(S10);
            ui.allocate_ui_with_layout(
                vec2((ui.available_width() - 38.0).max(100.0), 36.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.add_space(1.0);
                    ui.label(
                        RichText::new("Send to group")
                            .size(FM)
                            .strong()
                            .color(theme.text),
                    );
                    ui.label(RichText::new(object_label).size(FS).color(theme.text_muted));
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(S8);
                let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                if ComponentButtons::button(
                    ui,
                    rect,
                    theme,
                    "",
                    Id::new("group_send_close"),
                    ButtonVariant::Ghost,
                    ButtonContent::IconOnly(UiIcon::Close),
                    true,
                ) {
                    *close = true;
                }
            });
        },
    );
}

fn feature_label(feature: &Feature) -> &'static str {
    match feature.geom.as_ref() {
        Some(Geom::Dot(_)) => "Marker",
        Some(Geom::Milsymbol(_)) => "Military symbol",
        Some(Geom::PhosphorIcon(_)) => "Icon marker",
        Some(Geom::Milgraphic(_)) => "Military graphic",
        Some(Geom::Rectangle(_)) => "Rectangle",
        Some(Geom::Circle(_)) => "Circle",
        Some(Geom::Text(_)) => "Text",
        None => "Map object",
    }
}
