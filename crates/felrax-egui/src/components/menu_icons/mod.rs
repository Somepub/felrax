use eframe::egui::{
    self, Align2, Area, Color32, CornerRadius, FontId, Id, RichText, Sense, Stroke, Ui, vec2,
};
use egui_phosphor_icons::{add_fonts, icons};

use crate::components::{Panel, UiStateHandle};

struct ToolbarItem {
    panel: Panel,
    icon: fn() -> RichText,
    label: &'static str,
}

static TOOLBAR: &[ToolbarItem] = &[
    ToolbarItem {
        panel: Panel::Marker,
        icon: || icons::MAP_PIN.regular(),
        label: "Add to Map",
    },
    ToolbarItem {
        panel: Panel::Camera,
        icon: || icons::VIDEO_CAMERA.regular(),
        label: "Camera Feed",
    },
    ToolbarItem {
        panel: Panel::Tiles,
        icon: || icons::STACK.regular(),
        label: "Map Tiles",
    },
    ToolbarItem {
        panel: Panel::Plugins,
        icon: || icons::PUZZLE_PIECE.regular(),
        label: "Plugins",
    },
    ToolbarItem {
        panel: Panel::Groups,
        icon: || icons::USERS_THREE.regular(),
        label: "Groups",
    },
    ToolbarItem {
        panel: Panel::Settings,
        icon: || icons::GEAR_SIX.regular(),
        label: "Settings",
    },
];

fn active_color() -> Color32 {
    Color32::from_rgb(212, 175, 55)
}
fn muted_color() -> Color32 {
    Color32::from_rgb(161, 161, 170)
}

pub struct MenuIcons {
    ui_state: UiStateHandle,
    active_streams: usize,
}

impl MenuIcons {
    pub fn new(ui_state: UiStateHandle, active_streams: usize) -> Self {
        Self {
            ui_state,
            active_streams,
        }
    }

    pub fn install_fonts(ctx: &eframe::egui::Context) {
        let mut fonts = egui::FontDefinitions::default();
        add_fonts(&mut fonts);
        ctx.set_fonts(fonts);
    }

    pub fn show(&self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let state = self.ui_state.read();

        let active_panel = if state.show_marker_selection {
            Some(Panel::Marker)
        } else if state.show_camera_feed {
            Some(Panel::Camera)
        } else if state.show_tiles_overlay {
            Some(Panel::Tiles)
        } else if state.show_plugins_selection {
            Some(Panel::Plugins)
        } else if state.show_settings {
            Some(Panel::Settings)
        } else if state.show_groups {
            Some(Panel::Groups)
        } else {
            None
        };

        drop(state);

        let bg = Color32::from_rgba_premultiplied(18, 18, 18, 200);
        let border = Color32::from_rgba_premultiplied(54, 54, 54, 180);
        let active_bg = Color32::from_rgba_premultiplied(212, 175, 55, 40);
        let hover_bg = Color32::from_rgba_premultiplied(255, 255, 255, 15);
        let icon_size = 44.0;
        let gap = 4.0;
        let pad = 6.0;
        let cnt = TOOLBAR.len() as f32;
        let total_w = icon_size * cnt + gap * (cnt + pad * 2.0);
        let total_h = icon_size + pad;

        Area::new(Id::new("menu_icons"))
            .anchor(Align2::LEFT_TOP, [12.0, super::get_top_margin()])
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
                    for item in TOOLBAR {
                        let active = active_panel == Some(item.panel);
                        let badge = item.panel == Panel::Camera && self.active_streams > 0;

                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(icon_size, icon_size), Sense::click());

                        let fill = if active {
                            active_bg
                        } else if resp.hovered() {
                            hover_bg
                        } else {
                            Color32::TRANSPARENT
                        };
                        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);

                        let color = if active {
                            active_color()
                        } else {
                            muted_color()
                        };
                        let color = if active {
                            active_color()
                        } else {
                            muted_color()
                        };
                        let icon_rt = (item.icon)().color(color).size(20.0);
                        ui.put(rect, egui::Label::new(icon_rt).selectable(false));

                        if badge {
                            let dc = rect.right_top() + vec2(-6.0, 6.0);
                            ui.painter()
                                .circle_filled(dc, 5.0, Color32::from_rgb(220, 50, 50));
                            ui.painter()
                                .circle_stroke(dc, 5.0, Stroke::new(1.5, Color32::WHITE));
                        }

                        resp.clone().on_hover_text(item.label);

                        if resp.clicked() {
                            let mut state = self.ui_state.write();
                            state.toggle_panel(item.panel);
                        }

                        ui.add_space(gap);
                    }
                });
            });
    }
}
