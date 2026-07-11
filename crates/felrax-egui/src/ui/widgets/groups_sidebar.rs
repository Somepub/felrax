use crate::ui::components::tokens::*;
use crate::ui::components::{ComponentIcons, UiIcon, UiTheme};
use eframe::egui::{
    self, Align, Align2, Area, Color32, FontId, Frame, Id, Layout, Margin, Sense, Stroke,
    StrokeKind, Ui, vec2,
};
use felrax_core::profile::ProfileStoreHandle;

#[derive(Clone, Debug)]
pub struct GroupDragPayload {
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarAction {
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

        self.accept_global_drop(ui, pinned_id);

        let open_id = Id::new("groups_sidebar_open");
        let mut open = ui
            .ctx()
            .data(|data| data.get_temp(open_id).unwrap_or(false));

        self.show_handle(ui, open_id, &mut open);

        if !open {
            return;
        }

        self.show_rail(ui, open_id, pinned_id);
    }

    fn accept_global_drop(&self, ui: &mut Ui, pinned_id: Id) {
        let drop_response = ui.interact(
            ui.max_rect(),
            Id::new("groups_sidebar_drop"),
            Sense::hover(),
        );

        if let Some(payload) = drop_response.dnd_release_payload::<GroupDragPayload>() {
            let mut pinned: Vec<String> = ui
                .ctx()
                .data_mut(|data| data.get_persisted(pinned_id).unwrap_or_default());

            if !pinned.contains(&payload.name.clone()) {
                pinned.push(payload.name.clone());
                ui.ctx()
                    .data_mut(|data| data.insert_persisted(pinned_id, pinned));
            }
        }
    }

    fn show_handle(&self, ui: &mut Ui, open_id: Id, open: &mut bool) {
        Area::new(Id::new("groups_sidebar_handle"))
            .order(egui::Order::Foreground)
            .anchor(Align2::LEFT_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                let (rect, response) = ui.allocate_exact_size(vec2(18.0, 88.0), Sense::click());

                ui.painter().rect_filled(
                    rect,
                    10.0,
                    Color32::from_rgba_premultiplied(20, 20, 22, 220),
                );

                ui.painter().rect_stroke(
                    rect,
                    10.0,
                    Stroke::new(SW, Color32::from_rgba_premultiplied(255, 255, 255, 60)),
                    StrokeKind::Inside,
                );

                let mid = rect.center();

                ui.painter().line_segment(
                    [mid + vec2(4.0, -10.0), mid + vec2(-4.0, 0.0)],
                    Stroke::new(2.0, Color32::from_white_alpha(160)),
                );

                ui.painter().line_segment(
                    [mid + vec2(-4.0, 0.0), mid + vec2(4.0, 10.0)],
                    Stroke::new(2.0, Color32::from_white_alpha(160)),
                );

                if response.clicked() {
                    *open = !*open;
                    ui.ctx().data_mut(|data| data.insert_temp(open_id, *open));
                }
            });
    }

    fn show_rail(&self, ui: &mut Ui, open_id: Id, pinned_id: Id) {
        Area::new(Id::new("groups_sidebar_rail"))
            .order(egui::Order::Foreground)
            .anchor(Align2::LEFT_CENTER, [18.0, 0.0])
            .show(ui.ctx(), |ui| {
                let theme = UiTheme::tactical_dark();

                Frame::new()
                    .fill(Color32::from_rgba_premultiplied(18, 18, 18, 235))
                    .stroke(Stroke::new(SW, theme.border))
                    .corner_radius(R12)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_min_width(180.0);

                        if close_button(ui, theme) {
                            ui.ctx().data_mut(|data| data.insert_temp(open_id, false));
                        }

                        ui.add_space(S8);

                        self.show_groups(ui, theme, pinned_id);
                    });
            });
    }

    fn show_groups(&self, ui: &mut Ui, theme: UiTheme, pinned_id: Id) {
        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();
        let groups = &mut profile.groups;

        let mut pinned: Vec<String> = ui
            .ctx()
            .data_mut(|data| data.get_persisted(pinned_id).unwrap_or_default());

        let mut to_unpin = None;
        let mut changed = false;

        for name in pinned.clone() {
            if !groups.entries.contains_key(&name) {
                to_unpin = Some(name);
                continue;
            }

            let Some(group) = groups.entries.get(&name) else {
                continue;
            };

            if let Some(action) =
                sidebar_row(ui, theme, &name, group.receive, group.send, group.enabled)
            {
                match action {
                    SidebarAction::Unpin => {
                        to_unpin = Some(name.clone());
                    }
                    SidebarAction::SetReceive(value) => {
                        if let Some(group) = groups.entries.get_mut(&name) {
                            group.receive = value;
                            changed = true;
                        }
                    }
                    SidebarAction::SetSend(value) => {
                        if let Some(group) = groups.entries.get_mut(&name) {
                            group.send = value;
                            changed = true;
                        }
                    }
                    SidebarAction::SetEnabled(value) => {
                        if let Some(group) = groups.entries.get_mut(&name) {
                            group.enabled = value;
                            changed = true;
                        }
                    }
                }
            }

            ui.add_space(S6);
        }

        drop_zone(ui, theme, pinned_id, &mut pinned);

        if let Some(name) = to_unpin {
            pinned.retain(|item| item != &name);
            ui.ctx()
                .data_mut(|data| data.insert_persisted(pinned_id, pinned));
        }

        if changed {
            drop(profile);
            self.profile_store.save();
        }
    }
}

fn close_button(ui: &mut Ui, theme: UiTheme) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());

    let fill = if response.hovered() {
        theme.secondary_hover
    } else {
        theme.secondary
    };

    ui.painter().rect_filled(rect, R7, fill);
    ui.painter().rect_stroke(
        rect,
        7.0,
        Stroke::new(SW, theme.border),
        StrokeKind::Inside,
    );

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "Close",
        FontId::proportional(FS),
        theme.text,
    );

    response.clicked()
}

fn sidebar_row(
    ui: &mut Ui,
    theme: UiTheme,
    name: &str,
    receive: bool,
    send: bool,
    enabled: bool,
) -> Option<SidebarAction> {
    let row_id = Id::new("groups_sidebar_row").with(name);
    let mut action = None;

    Frame::new()
        .fill(if enabled {
            Color32::from_rgba_premultiplied(24, 48, 32, 210)
        } else {
            theme.card
        })
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R8)
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let name_w = (ui.available_width() - 104.0).max(42.0);

                let name_rect = egui::Rect::from_min_size(ui.cursor().min, vec2(name_w, 24.0));
                let text_color = if enabled {
                    theme.text
                } else {
                    theme.text_muted
                };

                ui.painter().text(
                    name_rect.left_center(),
                    Align2::LEFT_CENTER,
                    name,
                    FontId::proportional(FS),
                    text_color,
                );

                ui.allocate_exact_size(vec2(name_w, 24.0), Sense::hover());

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if small_square_button(
                        ui,
                        theme,
                        UiIcon::Close,
                        false,
                        Id::new((row_id, "unpin")),
                        "Remove from sidebar",
                    ) {
                        action = Some(SidebarAction::Unpin);
                    }

                    if small_square_button(
                        ui,
                        theme,
                        UiIcon::Power,
                        enabled,
                        Id::new((row_id, "enabled")),
                        if enabled { "Enabled" } else { "Disabled" },
                    ) {
                        action = Some(SidebarAction::SetEnabled(!enabled));
                    }

                    if toggle_badge(
                        ui,
                        theme,
                        "TX",
                        send,
                        Color32::from_rgb(38, 92, 132),
                        Color32::from_rgb(130, 200, 255),
                        Id::new((row_id, "tx")),
                    ) {
                        action = Some(SidebarAction::SetSend(!send));
                    }

                    if toggle_badge(
                        ui,
                        theme,
                        "RX",
                        receive,
                        Color32::from_rgb(80, 86, 78),
                        theme.primary,
                        Id::new((row_id, "rx")),
                    ) {
                        action = Some(SidebarAction::SetReceive(!receive));
                    }
                });
            });
        });

    action
}

fn drop_zone(ui: &mut Ui, theme: UiTheme, pinned_id: Id, pinned: &mut Vec<String>) {
    ui.add_space(S6);

    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let hovering = response.dnd_hover_payload::<GroupDragPayload>().is_some();

    ui.painter().rect_filled(
        rect,
        8.0,
        Color32::from_rgba_premultiplied(70, 70, 100, if hovering { 80 } else { 24 }),
    );

    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(
            if hovering { 2.0 } else { 1.0 },
            if hovering {
                theme.primary
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        if hovering { "Drop here" } else { "+ Add group" },
        FontId::proportional(FS),
        if hovering {
            theme.text
        } else {
            theme.text_muted
        },
    );

    if let Some(payload) = response.dnd_release_payload::<GroupDragPayload>() {
        if !pinned.contains(&payload.name.clone()) {
            pinned.push(payload.name.clone());
            ui.ctx()
                .data_mut(|data| data.insert_persisted(pinned_id, pinned.clone()));
        }
    }
}

fn toggle_badge(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    active: bool,
    active_fill: Color32,
    active_text: Color32,
    id: Id,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 24.0), Sense::click());

    let fill = if active {
        active_fill
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        theme.input
    };

    let text = if active {
        active_text
    } else {
        theme.text_muted
    };

    ui.painter().rect_filled(rect, 5.0, fill);

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.0),
        text,
    );

    response.clicked() || ui.interact(rect, id, Sense::click()).clicked()
}

fn small_square_button(
    ui: &mut Ui,
    theme: UiTheme,
    icon: UiIcon,
    active: bool,
    id: Id,
    hover: &str,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());

    let fill = if active {
        Color32::from_rgb(18, 92, 54)
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        Color32::TRANSPARENT
    };

    let color = if active {
        Color32::from_rgb(102, 245, 156)
    } else {
        theme.text_muted
    };

    ui.painter().rect_filled(rect, 6.0, fill);
    ComponentIcons::paint(ui, rect.center(), icon, color, 13.0);

    response.on_hover_text(hover).clicked() || ui.interact(rect, id, Sense::click()).clicked()
}
