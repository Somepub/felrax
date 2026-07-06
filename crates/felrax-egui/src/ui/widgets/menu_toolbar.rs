use crate::ui::{
    components::{ComponentIcons, UiIcon},
    platform_margin::get_top_margin,
    state::{Panel, UiStateHandle},
};
use eframe::egui::{self, Align2, Area, Color32, CornerRadius, Id, Sense, Stroke, Ui, vec2};

#[derive(Clone, Copy, Debug)]
struct ToolbarItem {
    panel: Panel,
    icon: UiIcon,
    label: &'static str,
}

const TOOLBAR: &[ToolbarItem] = &[
    ToolbarItem {
        panel: Panel::Marker,
        icon: UiIcon::MapPin,
        label: "Add to Map",
    },
    ToolbarItem {
        panel: Panel::Camera,
        icon: UiIcon::Camera,
        label: "Camera Feed",
    },
    ToolbarItem {
        panel: Panel::Tiles,
        icon: UiIcon::Stack,
        label: "Map Tiles",
    },
    ToolbarItem {
        panel: Panel::Plugins,
        icon: UiIcon::Puzzle,
        label: "Plugins",
    },
    ToolbarItem {
        panel: Panel::Groups,
        icon: UiIcon::Users,
        label: "Groups",
    },
    ToolbarItem {
        panel: Panel::Settings,
        icon: UiIcon::Settings,
        label: "Settings",
    },
];

pub struct MenuToolbar {
    ui_state: UiStateHandle,
    active_streams: usize,
}

impl MenuToolbar {
    pub fn new(ui_state: UiStateHandle, active_streams: usize) -> Self {
        Self {
            ui_state,
            active_streams,
        }
    }

    pub fn install_fonts(ctx: &eframe::egui::Context) {
        ComponentIcons::install_fonts(ctx);
    }

    pub fn show(&self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let active_panel = self.ui_state.read().active_panel();

        let bg = Color32::from_rgba_premultiplied(18, 18, 18, 200);
        let border = Color32::from_rgba_premultiplied(54, 54, 54, 180);
        let active_bg = Color32::from_rgba_premultiplied(212, 175, 55, 40);
        let hover_bg = Color32::from_rgba_premultiplied(255, 255, 255, 15);

        let icon_size = 44.0;
        let gap = 4.0;
        let pad = 6.0;
        let count = TOOLBAR.len() as f32;

        let total_w = pad * 2.0 + icon_size * count + gap * (count - 1.0);
        let total_h = pad * 2.0 + icon_size;

        let mut clicked_panel = None;

        Area::new(Id::new("menu_toolbar"))
            .order(egui::Order::Foreground)
            .anchor(Align2::LEFT_TOP, [12.0, get_top_margin()])
            .show(&ctx, |ui| {
                let outer = egui::Rect::from_min_size(ui.cursor().min, vec2(total_w, total_h));

                ui.painter().rect_filled(outer, CornerRadius::same(12), bg);

                ui.painter().rect_stroke(
                    outer,
                    CornerRadius::same(12),
                    Stroke::new(1.0, border),
                    egui::StrokeKind::Inside,
                );

                ui.horizontal(|ui| {
                    ui.add_space(pad);

                    for (index, item) in TOOLBAR.iter().enumerate() {
                        let active = active_panel == Some(item.panel);
                        let badge = item.panel == Panel::Camera && self.active_streams > 0;

                        let (rect, response) =
                            ui.allocate_exact_size(vec2(icon_size, icon_size), Sense::click());

                        let fill = if active {
                            active_bg
                        } else if response.hovered() {
                            hover_bg
                        } else {
                            Color32::TRANSPARENT
                        };

                        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);

                        let icon_color = if active {
                            active_color()
                        } else {
                            muted_color()
                        };

                        ComponentIcons::paint(ui, rect.center(), item.icon, icon_color, 20.0);

                        if badge {
                            let badge_center = rect.right_top() + vec2(-8.0, 8.0);

                            ui.painter().circle_filled(
                                badge_center,
                                5.0,
                                Color32::from_rgb(255, 90, 90),
                            );

                            if self.active_streams < 10 {
                                ui.painter().text(
                                    badge_center,
                                    Align2::CENTER_CENTER,
                                    self.active_streams.to_string(),
                                    eframe::egui::FontId::proportional(8.0),
                                    Color32::WHITE,
                                );
                            }
                        }

                        if response.clicked() {
                            clicked_panel = Some(item.panel);
                        }

                        response.on_hover_text(item.label);

                        if index + 1 < TOOLBAR.len() {
                            ui.add_space(gap);
                        }
                    }

                    ui.add_space(pad);
                });
            });

        if let Some(panel) = clicked_panel {
            self.ui_state.write().toggle_panel(panel);
        }
    }
}

fn active_color() -> Color32 {
    Color32::from_rgb(212, 175, 55)
}

fn muted_color() -> Color32 {
    Color32::from_rgb(161, 161, 170)
}
