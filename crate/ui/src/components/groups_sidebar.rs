use eframe::egui::{
    Align2, Area, Button, Color32, FontId, Frame, Id, Order, RichText, Sense, Stroke, StrokeKind,
    Ui, vec2,
};
use felrax_core::device::Device;

use crate::components::group_panel::GroupDragPayload;

pub struct GroupsSidebar;

impl GroupsSidebar {
    pub fn show(ui: &mut Ui, device: &mut Device) {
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

        let pinned: Vec<String> = ui
            .ctx()
            .data_mut(|d| d.get_persisted(pinned_id).unwrap_or_default());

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

                        let mut pinned: Vec<String> = ui
                            .ctx()
                            .data_mut(|d| d.get_persisted(pinned_id).unwrap_or_default());

                        let mut to_unpin: Option<String> = None;
                        let mut changed = false;

                        for name in pinned.clone().iter() {
                            if !device.groups.contains_key(name) {
                                to_unpin = Some(name.clone());
                                continue;
                            }

                            let (receive, send, enabled) = device
                                .groups
                                .get(name)
                                .map(|g| (g.receive, g.send, g.enabled))
                                .unwrap_or((true, true, true));

                            let row_id = Id::new("groups_sidebar_row").with(name.as_str());
                            draw_group_row(ui, name, receive, send, enabled, row_id);

                            if let Some(action) = ui.ctx().data(|d| d.get_temp::<RowAction>(row_id))
                            {
                                ui.ctx().data_mut(|d| d.remove::<RowAction>(row_id.into()));
                                match action {
                                    RowAction::Unpin => to_unpin = Some(name.clone()),
                                    RowAction::SetReceive(v) => {
                                        if let Some(g) = device.groups.get_mut(name) {
                                            g.receive = v;
                                            changed = true;
                                        }
                                    }
                                    RowAction::SetSend(v) => {
                                        if let Some(g) = device.groups.get_mut(name) {
                                            g.send = v;
                                            changed = true;
                                        }
                                    }
                                    RowAction::SetEnabled(v) => {
                                        if let Some(g) = device.groups.get_mut(name) {
                                            g.enabled = v;
                                            changed = true;
                                        }
                                    }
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

                        if let Some(n) = to_unpin {
                            pinned.retain(|x| x != &n);
                            ui.ctx().data_mut(|d| d.insert_persisted(pinned_id, pinned));
                        }
                        if changed {
                            device.save();
                        }
                    });
            });
    }
}

#[derive(Clone)]
enum RowAction {
    Unpin,
    SetReceive(bool),
    SetSend(bool),
    SetEnabled(bool),
}

fn draw_group_row(ui: &mut Ui, name: &str, receive: bool, send: bool, enabled: bool, row_id: Id) {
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
                        Button::new(RichText::new("✕").color(Color32::from_white_alpha(140)))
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
                        Button::new(RichText::new(if enabled { "●" } else { "○" }).color(en_col))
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
