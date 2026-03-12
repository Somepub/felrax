use eframe::egui::{
    Align, Align2, Area, Button, Color32, FontId, Frame, Id, Key, Layout, Modifiers, RichText,
    Sense, Stroke, StrokeKind, TextEdit, Ui, vec2,
};
use felrax_core::device::Device;

use crate::components::UiStateHandle;

#[derive(Clone, Debug)]
pub struct GroupDragPayload {
    pub name: String,
}

pub struct GroupsPanel {
    menu_state: UiStateHandle,
}

impl GroupsPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self { menu_state }
    }

    pub fn show(&self, ui: &mut Ui, device: &mut Device) {
        if !self.menu_state.read().show_groups {
            return;
        }

        let panel_id = Id::new("groups_panel");

        Area::new(panel_id)
            .movable(true)
            .default_width(300.0)
            .anchor(Align2::LEFT_CENTER, [80.0, 0.0])
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(280.0);

                    ui.horizontal(|ui| {
                        ui.heading("📡 Groups");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("✕").clicked() {
                                self.menu_state.write().show_groups = false;
                            }
                        });
                    });
                    ui.separator();

                    let new_name_id = panel_id.with("new_name");
                    let mut new_name: String = ui
                        .ctx()
                        .data(|d| d.get_temp(new_name_id).unwrap_or_default());

                    ui.horizontal(|ui| {
                        let w = ui.available_width() - 64.0;
                        ui.add(
                            TextEdit::singleline(&mut new_name)
                                .desired_width(w)
                                .hint_text("New group name…"),
                        );
                        let trimmed = new_name.trim().to_string();
                        let can_add = !trimmed.is_empty() && !device.groups.contains_key(&trimmed);
                        let enter = ui
                            .input(|i| i.key_pressed(Key::Enter) && i.modifiers == Modifiers::NONE);
                        if ui.add_enabled(can_add, Button::new("➕ Add")).clicked()
                            || (can_add && enter)
                        {
                            device.add_group(&trimmed);
                            new_name.clear();
                        }
                    });
                    ui.ctx().data_mut(|d| d.insert_temp(new_name_id, new_name));

                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(2.0);

                    let mut to_delete: Option<String> = None;
                    let mut changed = false;

                    let mut names: Vec<String> = device.groups.keys().cloned().collect();
                    names.sort_by(|a, b| {
                        let a_pub = a.eq_ignore_ascii_case(felrax_core::group::PUBLIC_NAME);
                        let b_pub = b.eq_ignore_ascii_case(felrax_core::group::PUBLIC_NAME);
                        b_pub.cmp(&a_pub).then(a.cmp(b))
                    });

                    eframe::egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for name in &names {
                                let is_public =
                                    name.eq_ignore_ascii_case(felrax_core::group::PUBLIC_NAME);
                                let (receive, send, enabled) = device
                                    .groups
                                    .get(name)
                                    .map(|g| (g.receive, g.send, g.enabled))
                                    .unwrap_or((true, true, true));

                                let drag_id = panel_id.with(("drag", name.as_str()));
                                let payload = GroupDragPayload { name: name.clone() };

                                draw_group_row(
                                    ui, panel_id, drag_id, payload, name, is_public, receive, send,
                                    enabled,
                                );

                                let row_id = panel_id.with(("row_action", name.as_str()));
                                if let Some(action) =
                                    ui.ctx().data(|d| d.get_temp::<RowAction>(row_id))
                                {
                                    ui.ctx().data_mut(|d| {
                                        d.remove::<RowAction>(row_id.into());
                                    });
                                    if let Some(g) = device.groups.get_mut(name) {
                                        match action {
                                            RowAction::Delete => to_delete = Some(name.clone()),
                                            RowAction::SetReceive(v) => {
                                                g.receive = v;
                                                changed = true;
                                            }
                                            RowAction::SetSend(v) => {
                                                g.send = v;
                                                changed = true;
                                            }
                                            RowAction::SetEnabled(v) => {
                                                g.enabled = v;
                                                changed = true;
                                            }
                                        }
                                    }
                                }

                                ui.add_space(3.0);
                            }
                        });

                    if let Some(name) = to_delete {
                        device.remove_group(&name);
                        changed = true;
                    }
                    if changed {
                        device.save();
                    }

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("💡 Drag a group into the sidebar →")
                            .small()
                            .color(Color32::from_white_alpha(90)),
                    );
                });
            });
    }
}

#[derive(Clone)]
enum RowAction {
    Delete,
    SetReceive(bool),
    SetSend(bool),
    SetEnabled(bool),
}

fn draw_group_row(
    ui: &mut Ui,
    panel_id: Id,
    drag_id: Id,
    payload: GroupDragPayload,
    name: &str,
    is_public: bool,
    receive: bool,
    send: bool,
    enabled: bool,
) {
    let row_id = panel_id.with(("row_action", name));
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());

    let bg = if enabled {
        Color32::from_rgba_unmultiplied(35, 55, 35, 170)
    } else {
        Color32::from_rgba_unmultiplied(35, 35, 35, 110)
    };
    ui.painter().rect_filled(rect, 6.0, bg);
    ui.painter().rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, Color32::from_white_alpha(35)),
        StrokeKind::Inside,
    );

    let mut child = ui.child_ui(rect.shrink(4.0), *ui.layout(), None);
    child.horizontal(|ui| {
        // Only the grip initiates drag — everything else is freely clickable
        ui.dnd_drag_source(drag_id, payload, |ui| {
            ui.label(
                RichText::new("⠿")
                    .color(Color32::from_white_alpha(70))
                    .font(FontId::proportional(14.0)),
            );
        });

        let name_col = if enabled {
            Color32::from_white_alpha(230)
        } else {
            Color32::from_white_alpha(90)
        };
        ui.add_sized(
            [110.0, 22.0],
            eframe::egui::Label::new(
                RichText::new(name)
                    .color(name_col)
                    .font(FontId::proportional(13.0)),
            )
            .truncate(),
        );

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !is_public {
                if ui
                    .add(
                        Button::new(RichText::new("🗑").color(Color32::from_rgb(200, 70, 70)))
                            .small(),
                    )
                    .on_hover_text("Remove group")
                    .clicked()
                {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(row_id, RowAction::Delete));
                }
            } else {
                ui.add_space(22.0);
            }

            let en_col = if enabled {
                Color32::from_rgb(80, 210, 80)
            } else {
                Color32::from_white_alpha(55)
            };
            if ui
                .add(
                    Button::new(RichText::new(if enabled { "●" } else { "○" }).color(en_col))
                        .small(),
                )
                .on_hover_text(if enabled {
                    "Enabled — click to disable"
                } else {
                    "Disabled — click to enable"
                })
                .clicked()
            {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(row_id, RowAction::SetEnabled(!enabled)));
            }

            let tx_col = if send {
                Color32::from_rgb(100, 180, 255)
            } else {
                Color32::from_white_alpha(55)
            };
            if ui
                .add(Button::new(RichText::new("TX").color(tx_col)).small())
                .on_hover_text(if send { "Send: On" } else { "Send: Off" })
                .clicked()
            {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(row_id, RowAction::SetSend(!send)));
            }

            let rx_col = if receive {
                Color32::from_rgb(255, 200, 70)
            } else {
                Color32::from_white_alpha(55)
            };
            if ui
                .add(Button::new(RichText::new("RX").color(rx_col)).small())
                .on_hover_text(if receive {
                    "Receive: On"
                } else {
                    "Receive: Off"
                })
                .clicked()
            {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(row_id, RowAction::SetReceive(!receive)));
            }
        });
    });
}
