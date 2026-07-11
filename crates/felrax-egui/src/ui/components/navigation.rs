use super::tokens::*;
use super::{ComponentIcons, UiIcon, UiTheme};
use eframe::egui::{Align, Color32, Layout, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, vec2};

#[derive(Clone, Copy, Debug)]
pub struct NavRailItem<T> {
    pub value: T,
    pub icon: UiIcon,
    pub label: &'static str,
}

pub struct ComponentNavigation;

impl ComponentNavigation {
    pub fn icon_rail<T>(
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        selected: &mut T,
        items: &[NavRailItem<T>],
    ) -> bool
    where
        T: Copy + PartialEq,
    {
        let mut changed = false;

        let mut rail_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Center)),
        );

        rail_ui.painter().rect_filled(rect, 0.0, theme.rail);

        rail_ui.add_space(S14);

        for item in items {
            let active = *selected == item.value;

            if Self::nav_button(&mut rail_ui, theme, active, item.icon, item.label) {
                *selected = item.value;
                changed = true;
            }

            rail_ui.add_space(S20);
        }

        changed
    }

    pub fn nav_button(
        ui: &mut Ui,
        theme: UiTheme,
        active: bool,
        icon: UiIcon,
        label: &'static str,
    ) -> bool {
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ICON_BTN, ICON_BTN), Sense::click());

        let fill = if active {
            theme.nav_active_bg
        } else if response.hovered() {
            theme.nav_hover_bg
        } else {
            Color32::TRANSPARENT
        };

        ui.painter().rect_filled(rect, R10, fill);

        if active {
            ui.painter().rect_stroke(
                rect,
                10.0,
                Stroke::new(SW, theme.border),
                eframe::egui::StrokeKind::Inside,
            );
        }

        ComponentIcons::paint(
            ui,
            rect.center(),
            icon,
            if active { theme.text } else { theme.text_muted },
            NAV_ICON,
        );

        response.on_hover_text(label).clicked()
    }

    pub fn compact_nav_row<T>(
        ui: &mut Ui,
        theme: UiTheme,
        selected: &mut T,
        items: &[NavRailItem<T>],
    ) -> bool
    where
        T: Copy + PartialEq,
    {
        let mut changed = false;

        ui.horizontal(|ui| {
            for item in items {
                let active = *selected == item.value;
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ICON_BTN, ROW_H), Sense::click());

                let fill = if active {
                    theme.card_active
                } else if response.hovered() {
                    theme.card_hover
                } else {
                    theme.card
                };

                ui.painter().rect_filled(rect, R8, fill);
                ui.painter().rect_stroke(
                    rect,
                    R8,
                    Stroke::new(SW, theme.border),
                    eframe::egui::StrokeKind::Inside,
                );

                ComponentIcons::paint(
                    ui,
                    rect.center(),
                    item.icon,
                    if active { theme.text } else { theme.text_muted },
                    17.0,
                );

                if response.on_hover_text(item.label).clicked() {
                    *selected = item.value;
                    changed = true;
                }
            }
        });

        changed
    }
}
