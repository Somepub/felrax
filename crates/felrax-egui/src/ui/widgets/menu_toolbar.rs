use crate::ui::components::tokens::*;
use crate::ui::{
    components::{ComponentIcons, UiIcon, UiTheme},
    platform::margin::safe_insets,
    state::{Panel, UiStateHandle},
    widget_margin::MapWidget,
};
use eframe::egui::{
    self, Align2, Area, Color32, CornerRadius, Frame, Id, Margin, Sense, Stroke, Ui, vec2,
};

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
        panel: Panel::MapObjects,
        icon: UiIcon::Stack,
        label: "Map Objects",
    },
    ToolbarItem {
        panel: Panel::Tiles,
        icon: UiIcon::Map,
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

    pub fn show(&self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let active_panel = self.ui_state.read().active_panel();

        let theme = UiTheme::tactical_dark();
        let margins = MapWidget::MenuToolbar.margins(&ctx);
        let (safe_top, _, safe_left, _) = safe_insets();

        let bg = theme.toolbar_bg;
        let border = theme.toolbar_border;
        let active_bg = theme.toolbar_active_bg;
        let hover_bg = theme.toolbar_hover_bg;

        #[cfg(not(any(target_os = "android", feature = "android-preview")))]
        let icon_size = 44.0;

        #[cfg(any(target_os = "android", feature = "android-preview"))]
        let icon_size = 32.0;

        let gap = 4.0;
        let pad = 6.0;

        let mut clicked_panel = None;

        Area::new(Id::new("menu_toolbar"))
            .order(egui::Order::Foreground)
            .anchor(
                Align2::LEFT_TOP,
                [safe_left + margins.left, safe_top + margins.top],
            )
            .show(&ctx, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(SW, border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(pad as i8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (index, item) in TOOLBAR.iter().enumerate() {
                                let active = active_panel == Some(item.panel);
                                let badge = item.panel == Panel::Camera && self.active_streams > 0;

                                let (rect, response) = ui.allocate_exact_size(
                                    vec2(icon_size, icon_size),
                                    Sense::click(),
                                );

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

                                ComponentIcons::paint(
                                    ui,
                                    rect.center(),
                                    item.icon,
                                    icon_color,
                                    20.0,
                                );

                                if badge {
                                    let badge_center = rect.right_top() + vec2(-8.0, 8.0);
                                    ui.painter().circle_filled(
                                        badge_center,
                                        5.0,
                                        theme.toolbar_badge,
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
                        });
                    });
            });

        if let Some(panel) = clicked_panel {
            self.ui_state.write().toggle_panel(panel);
        }
    }
}

fn active_color() -> Color32 {
    UiTheme::tactical_dark().primary
}
fn muted_color() -> Color32 {
    UiTheme::tactical_dark().text_muted
}
