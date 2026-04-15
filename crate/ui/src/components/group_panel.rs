use eframe::egui::{
    Align, Button, Color32, FontId, Id, Key, Layout, Modifiers, RichText, Sense, Stroke,
    StrokeKind, Ui, Window,
};
use felrax_core::device::Device;

use crate::{components::UiStateHandle, util::input::group_name_input};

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
        let mut open = self.menu_state.read().show_groups;
        if !open {
            return;
        }

        Window::new("Groups")
            .id(Id::new("groups_panel_win"))
            .open(&mut open)
            .movable(true)
            .resizable(false)
            .default_pos([80.0, 200.0])
            .default_width(300.0)
            .show(ui.ctx(), |ui| {
                ui.set_min_width(280.0);

                let new_name_id = Id::new("groups_panel_new_name");
                let mut new_name: String = ui
                    .ctx()
                    .data(|d| d.get_temp(new_name_id).unwrap_or_default());

                ui.horizontal(|ui| {
                    let w = ui.available_width() - 64.0;
                    group_name_input(ui, &mut new_name, w);
                    let trimmed = new_name.trim().to_string();
                    let can_add = !trimmed.is_empty() && !device.groups.contains_key(&trimmed);
                    let enter =
                        ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers == Modifiers::NONE);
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
                    .id_salt("groups_panel_scroll")
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for name in names.iter() {
                            let is_public =
                                name.eq_ignore_ascii_case(felrax_core::group::PUBLIC_NAME);
                            let (receive, send, enabled) = device
                                .groups
                                .get(name)
                                .map(|g| (g.receive, g.send, g.enabled))
                                .unwrap_or((true, true, true));

                            let row_id = Id::new("groups_panel_row").with(name.as_str());
                            let payload = GroupDragPayload { name: name.clone() };

                            draw_group_row(
                                ui, row_id, payload, name, is_public, receive, send, enabled,
                            );

                            if let Some(action) = ui.ctx().data(|d| d.get_temp::<RowAction>(row_id))
                            {
                                ui.ctx().data_mut(|d| d.remove::<RowAction>(row_id.into()));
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
                    RichText::new("💡 Drag ⠿ into the sidebar →")
                        .small()
                        .color(Color32::from_white_alpha(90)),
                );
            });

        if !open {
            self.menu_state.write().show_groups = false;
        }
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
    row_id: Id,
    payload: GroupDragPayload,
    name: &str,
    is_public: bool,
    receive: bool,
    send: bool,
    enabled: bool,
) {
    let bg = if enabled {
        Color32::from_rgba_unmultiplied(35, 55, 35, 170)
    } else {
        Color32::from_rgba_unmultiplied(35, 35, 35, 110)
    };
    let is_dragging = ui.ctx().is_being_dragged(row_id.with("drag"));

    let bg_slot = ui.painter().add(eframe::egui::Shape::Noop);
    let stroke_slot = ui.painter().add(eframe::egui::Shape::Noop);

    let row = ui.horizontal(|ui| {
        // Grip — drag source only, but when dragging we draw the full row inside it
        ui.dnd_drag_source(row_id.with("drag"), payload, |ui| {
            if is_dragging {
                // Draw the full row content inside the drag source so the preview shows everything
                ui.horizontal(|ui| {
                    let (grip_rect, _) =
                        ui.allocate_exact_size(eframe::egui::vec2(16.0, 24.0), Sense::hover());
                    let col_x = [grip_rect.center().x - 3.0, grip_rect.center().x + 3.0];
                    let row_y = [
                        grip_rect.center().y - 6.0,
                        grip_rect.center().y,
                        grip_rect.center().y + 6.0,
                    ];
                    for x in col_x {
                        for y in row_y {
                            ui.painter().circle_filled(
                                eframe::egui::pos2(x, y),
                                1.8,
                                Color32::from_white_alpha(210),
                            );
                        }
                    }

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

                    // Placeholder buttons (non-interactive during drag)
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(22.0); // delete placeholder
                        let en_col = if enabled {
                            Color32::from_rgb(80, 210, 80)
                        } else {
                            Color32::from_white_alpha(55)
                        };
                        ui.label(
                            RichText::new(if enabled { "●" } else { "○" })
                                .color(en_col)
                                .small(),
                        );
                        let tx_col = if send {
                            Color32::from_rgb(100, 180, 255)
                        } else {
                            Color32::from_white_alpha(55)
                        };
                        ui.label(RichText::new("TX").color(tx_col).small());
                        let rx_col = if receive {
                            Color32::from_rgb(255, 200, 70)
                        } else {
                            Color32::from_white_alpha(55)
                        };
                        ui.label(RichText::new("RX").color(rx_col).small());
                    });
                });
            } else {
                // Normal: just the grip dots
                let (grip_rect, grip_resp) =
                    ui.allocate_exact_size(eframe::egui::vec2(16.0, 24.0), Sense::hover());
                let dot_col = if grip_resp.hovered() {
                    Color32::from_white_alpha(210)
                } else {
                    Color32::from_white_alpha(90)
                };
                let col_x = [grip_rect.center().x - 3.0, grip_rect.center().x + 3.0];
                let row_y = [
                    grip_rect.center().y - 6.0,
                    grip_rect.center().y,
                    grip_rect.center().y + 6.0,
                ];
                for x in col_x {
                    for y in row_y {
                        ui.painter()
                            .circle_filled(eframe::egui::pos2(x, y), 1.8, dot_col);
                    }
                }
            }
        });

        if !is_dragging {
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
                    .on_hover_text(if enabled { "Enabled" } else { "Disabled" })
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
        }
    });

    let rect = row.response.rect.expand(2.0);

    ui.painter().set(
        bg_slot,
        eframe::egui::Shape::rect_filled(
            rect,
            6.0,
            if is_dragging {
                Color32::from_rgba_unmultiplied(60, 100, 180, 200)
            } else {
                bg
            },
        ),
    );
    ui.painter().set(
        stroke_slot,
        eframe::egui::Shape::rect_stroke(
            rect,
            6.0,
            Stroke::new(
                if is_dragging { 2.0 } else { 1.0 },
                if is_dragging {
                    Color32::from_rgba_unmultiplied(120, 180, 255, 220)
                } else {
                    Color32::from_white_alpha(35)
                },
            ),
            StrokeKind::Inside,
        ),
    );
}
