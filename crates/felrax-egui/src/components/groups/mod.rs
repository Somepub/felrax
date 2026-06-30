use eframe::egui::{
    Align, Align2, Area, Button, Color32, FontId, Frame, Id, Key, Layout, Modifiers, Order,
    RichText, Sense, Stroke, StrokeKind, Ui, Window, vec2,
};
use felrax_core::profile::ProfileStoreHandle;

use crate::{components::UiStateHandle, util::input::group_name_input};

#[derive(Clone, Debug)]
pub struct GroupDragPayload {
    pub name: String,
}

pub struct GroupsPanel {
    menu_state: UiStateHandle,
    profile_store: ProfileStoreHandle,
}

impl GroupsPanel {
    pub fn new(menu_state: UiStateHandle, profile_store: ProfileStoreHandle) -> Self {
        Self {
            menu_state,
            profile_store,
        }
    }

    pub fn show(&self, ui: &mut Ui) {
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

                let mut changed = false;
                let profile_handle = self.profile_store.profile();
                let mut profile = profile_handle.write();
                let groups = &mut profile.groups;

                let new_name_id = Id::new("groups_panel_new_name");
                let mut new_name: String = ui
                    .ctx()
                    .data(|d| d.get_temp(new_name_id).unwrap_or_default());

                ui.horizontal(|ui| {
                    let w = ui.available_width() - 64.0;
                    group_name_input(ui, &mut new_name, w);

                    let trimmed = new_name.trim().to_string();
                    let can_add = !trimmed.is_empty() && !groups.entries.contains_key(&trimmed);

                    let enter =
                        ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers == Modifiers::NONE);

                    if ui.add_enabled(can_add, Button::new("+ Add")).clicked() || (can_add && enter)
                    {
                        groups.add(&trimmed);
                        new_name.clear();
                        changed = true;
                    }
                });

                ui.ctx().data_mut(|d| d.insert_temp(new_name_id, new_name));

                ui.add_space(4.0);
                ui.separator();
                ui.add_space(2.0);

                let mut to_delete: Option<String> = None;

                let mut names: Vec<String> = groups.entries.keys().cloned().collect();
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

                            let (receive, send, enabled) = groups
                                .entries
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
                                ui.ctx().data_mut(|d| d.remove::<RowAction>(row_id));

                                if let Some(g) = groups.entries.get_mut(name) {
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
                                        RowAction::Unpin => {}
                                    }
                                }
                            }

                            ui.add_space(3.0);
                        }
                    });

                if let Some(name) = to_delete {
                    groups.remove(&name);
                    changed = true;
                }

                if changed {
                    drop(profile);
                    self.profile_store.save();
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new(" Drag # into the sidebar ->")
                        .small()
                        .color(Color32::from_white_alpha(90)),
                );
            });

        if !open {
            self.menu_state.write().show_groups = false;
        }
    }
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
        // Grip - drag source only, but when dragging we draw the full row inside it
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
                            RichText::new(if enabled { "*" } else { "O" })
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
                            Button::new(RichText::new("").color(Color32::from_rgb(200, 70, 70)))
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
                        Button::new(RichText::new(if enabled { "*" } else { "O" }).color(en_col))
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

#[derive(Clone)]
enum RowAction {
    Delete,
    SetReceive(bool),
    SetSend(bool),
    SetEnabled(bool),
    Unpin,
}

pub struct GroupsSidebar {
    profile_store: ProfileStoreHandle,
}

impl GroupsSidebar {
    pub fn new(profile_store: ProfileStoreHandle) -> Self {
        Self { profile_store }
    }

    pub fn show(&self, ui: &mut Ui) {
        let pinned_id = Id::new("groups_sidebar_pinned");

        let drop_resp = ui.interact(
            ui.max_rect(),
            Id::new("groups_sidebar_drop"),
            Sense::hover(),
        );

        if let Some(payload) = drop_resp.dnd_release_payload::<GroupDragPayload>() {
            let mut pinned: Vec<String> = ui
                .ctx()
                .data_mut(|d| d.get_persisted(pinned_id).unwrap_or_default());

            if !pinned.contains(&payload.name.clone()) {
                pinned.push(payload.name.clone());
                ui.ctx().data_mut(|d| d.insert_persisted(pinned_id, pinned));
            }
        }

        let handle_id = Id::new("groups_sidebar_handle");
        let open_id = Id::new("groups_sidebar_open");
        let mut open: bool = ui.ctx().data(|d| d.get_temp(open_id).unwrap_or(false));

        Area::new(handle_id)
            .order(Order::Foreground)
            .anchor(Align2::LEFT_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                let (rect, resp) = ui.allocate_exact_size(vec2(18.0, 88.0), Sense::click());

                ui.painter().rect_filled(
                    rect,
                    10.0,
                    Color32::from_rgba_unmultiplied(80, 80, 80, 200),
                );
                ui.painter().rect_stroke(
                    rect,
                    10.0,
                    Stroke::new(1.0, Color32::from_white_alpha(80)),
                    StrokeKind::Inside,
                );

                let mid = rect.center();
                let dx = 4.0;

                ui.painter().line_segment(
                    [mid + vec2(dx, -10.0), mid + vec2(-dx, 0.0)],
                    Stroke::new(2.0, Color32::from_white_alpha(160)),
                );
                ui.painter().line_segment(
                    [mid + vec2(-dx, 0.0), mid + vec2(dx, 10.0)],
                    Stroke::new(2.0, Color32::from_white_alpha(160)),
                );

                if resp.clicked() {
                    open = !open;
                    ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
                    ui.ctx().request_repaint();
                }
            });

        if !open {
            return;
        }

        Area::new(Id::new("groups_sidebar_rail"))
            .order(Order::Foreground)
            .anchor(Align2::LEFT_CENTER, [18.0, 0.0])
            .show(ui.ctx(), |ui| {
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(25, 25, 28, 200))
                    .stroke(Stroke::new(1.0, Color32::from_white_alpha(40)))
                    .corner_radius(12.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.set_min_width(140.0);

                        let w = ui.available_width();

                        if ui.add_sized([w, 24.0], Button::new("Close")).clicked() {
                            ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
                        }

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        let profile_handle = self.profile_store.profile();
                        let mut profile = profile_handle.write();
                        let groups = &mut profile.groups;

                        let mut pinned: Vec<String> = ui
                            .ctx()
                            .data_mut(|d| d.get_persisted(pinned_id).unwrap_or_default());

                        let mut to_unpin: Option<String> = None;
                        let mut changed = false;

                        for name in pinned.clone().iter() {
                            if !groups.entries.contains_key(name) {
                                to_unpin = Some(name.clone());
                                continue;
                            }

                            let (receive, send, enabled) = groups
                                .entries
                                .get(name)
                                .map(|g| (g.receive, g.send, g.enabled))
                                .unwrap_or((true, true, true));

                            let row_id = Id::new("groups_sidebar_row").with(name.as_str());
                            draw_sidebar_row(ui, name, receive, send, enabled, row_id);

                            if let Some(action) = ui.ctx().data(|d| d.get_temp::<RowAction>(row_id))
                            {
                                ui.ctx().data_mut(|d| d.remove::<RowAction>(row_id));

                                match action {
                                    RowAction::Unpin => to_unpin = Some(name.clone()),
                                    RowAction::SetReceive(v) => {
                                        if let Some(g) = groups.entries.get_mut(name) {
                                            g.receive = v;
                                            changed = true;
                                        }
                                    }
                                    RowAction::SetSend(v) => {
                                        if let Some(g) = groups.entries.get_mut(name) {
                                            g.send = v;
                                            changed = true;
                                        }
                                    }
                                    RowAction::SetEnabled(v) => {
                                        if let Some(g) = groups.entries.get_mut(name) {
                                            g.enabled = v;
                                            changed = true;
                                        }
                                    }
                                    RowAction::Delete => {}
                                }
                            }

                            ui.add_space(3.0);
                        }

                        ui.add_space(4.0);

                        let (rect, resp) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());

                        let hovering = resp.dnd_hover_payload::<GroupDragPayload>().is_some();

                        ui.painter().rect_filled(
                            rect,
                            6.0,
                            Color32::from_rgba_unmultiplied(
                                70,
                                70,
                                100,
                                if hovering { 80 } else { 20 },
                            ),
                        );

                        ui.painter().rect_stroke(
                            rect,
                            6.0,
                            Stroke::new(
                                if hovering { 2.0 } else { 1.0 },
                                if hovering {
                                    Color32::from_white_alpha(140)
                                } else {
                                    Color32::from_white_alpha(35)
                                },
                            ),
                            StrokeKind::Inside,
                        );

                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            if hovering { "Drop here" } else { "+ Add group" },
                            FontId::proportional(11.0),
                            Color32::from_white_alpha(if hovering { 200 } else { 80 }),
                        );

                        if let Some(payload) = resp.dnd_release_payload::<GroupDragPayload>() {
                            if !pinned.contains(&payload.name.clone()) {
                                pinned.push(payload.name.clone());
                                ui.ctx()
                                    .data_mut(|d| d.insert_persisted(pinned_id, pinned.clone()));
                            }
                        }

                        if let Some(name) = to_unpin {
                            pinned.retain(|x| x != &name);
                            ui.ctx().data_mut(|d| d.insert_persisted(pinned_id, pinned));
                        }

                        if changed {
                            drop(profile);
                            self.profile_store.save();
                        }
                    });
            });
    }
}

fn draw_sidebar_row(ui: &mut Ui, name: &str, receive: bool, send: bool, enabled: bool, row_id: Id) {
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
        let name_col = if enabled {
            Color32::from_white_alpha(230)
        } else {
            Color32::from_white_alpha(90)
        };
        ui.add_sized(
            [50.0, 22.0],
            eframe::egui::Label::new(
                RichText::new(name)
                    .color(name_col)
                    .font(FontId::proportional(12.0)),
            )
            .truncate(),
        );

        ui.with_layout(
            eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
            |ui| {
                if ui
                    .add(
                        Button::new(RichText::new("X").color(Color32::from_white_alpha(140)))
                            .min_size(vec2(24.0, 24.0)),
                    )
                    .on_hover_text("Remove from sidebar")
                    .clicked()
                {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(row_id, RowAction::Unpin));
                }

                let en_col = if enabled {
                    Color32::from_rgb(80, 210, 80)
                } else {
                    Color32::from_white_alpha(80)
                };
                if ui
                    .add(
                        Button::new(RichText::new(if enabled { "*" } else { "O" }).color(en_col))
                            .min_size(vec2(24.0, 24.0)),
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
                    Color32::from_white_alpha(80)
                };
                if ui
                    .add(Button::new(RichText::new("TX").color(tx_col)).min_size(vec2(28.0, 24.0)))
                    .on_hover_text(if send { "Send: On" } else { "Send: Off" })
                    .clicked()
                {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(row_id, RowAction::SetSend(!send)));
                }

                let rx_col = if receive {
                    Color32::from_rgb(255, 200, 70)
                } else {
                    Color32::from_white_alpha(80)
                };
                if ui
                    .add(Button::new(RichText::new("RX").color(rx_col)).min_size(vec2(28.0, 24.0)))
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
            },
        );
    });
}
