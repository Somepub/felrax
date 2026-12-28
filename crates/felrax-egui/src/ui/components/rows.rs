//! Reusable row components for reusable UI components.

use super::tokens::{FM, FS, R8, R10, SW};
use super::{ComponentIcons, UiIcon, UiTheme};
use eframe::egui::{
    Align, Align2, Color32, FontId, Frame, Id, Label, Layout, Margin, Rect, RichText, Sense,
    Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};

#[derive(Clone, Copy, Debug)]
pub struct FieldRow<'a> {
    pub label: &'a str,
    pub label_width: f32,
    pub height: f32,
}

impl<'a> FieldRow<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            label_width: 110.0,
            height: 38.0,
        }
    }

    pub fn label_width(mut self, width: f32) -> Self {
        self.label_width = width;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ActionRow<'a> {
    pub icon: Option<UiIcon>,
    pub title: &'a str,
    pub subtitle: Option<&'a str>,
    pub height: f32,
}

impl<'a> ActionRow<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            icon: None,
            title,
            subtitle: None,
            height: 58.0,
        }
    }

    pub fn icon(mut self, icon: UiIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn subtitle(mut self, subtitle: &'a str) -> Self {
        self.subtitle = Some(subtitle);
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
}

pub struct ComponentRows;

impl ComponentRows {
    pub fn field_row(
        ui: &mut Ui,
        theme: UiTheme,
        row: FieldRow<'_>,
        add_field: impl FnOnce(&mut Ui),
    ) {
        ui.horizontal(|ui| {
            ui.set_min_height(row.height);

            ui.add_sized(
                [row.label_width, row.height],
                Label::new(RichText::new(row.label).size(13.0).color(theme.text_muted)),
            );

            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), row.height),
                Layout::left_to_right(Align::Center),
                add_field,
            );
        });
    }

    pub fn action_row(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash + std::fmt::Debug,
        row: ActionRow<'_>,
        add_action: impl FnOnce(&mut Ui),
    ) -> bool {
        Self::action_row_with_leading(
            ui,
            theme,
            id,
            row,
            |ui, rect| {
                if let Some(icon) = row.icon {
                    ComponentIcons::paint(ui, rect.center(), icon, theme.text, 15.0);
                }
            },
            add_action,
        )
    }

    pub fn action_row_with_leading(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash + std::fmt::Debug,
        row: ActionRow<'_>,
        paint_leading: impl FnOnce(&mut Ui, Rect),
        add_action: impl FnOnce(&mut Ui),
    ) -> bool {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, row.height), Sense::hover());
        let response = ui.interact(rect, ui.make_persistent_id(id), Sense::click());

        let fill = if response.hovered() {
            theme.card_hover
        } else {
            theme.card
        };

        ui.painter().rect_filled(rect, R10, fill);
        ui.painter().rect_stroke(
            rect,
            10.0,
            Stroke::new(SW, theme.border),
            eframe::egui::StrokeKind::Inside,
        );

        let content_rect = rect.shrink2(vec2(12.0, 8.0));
        let action_w = 96.0;

        let text_left = if row.icon.is_some() {
            let icon_rect = Rect::from_min_size(
                pos2(content_rect.left(), content_rect.center().y - 16.0),
                vec2(32.0, 32.0),
            );

            ui.painter().rect_filled(icon_rect, 8.0, theme.primary_soft);

            paint_leading(ui, icon_rect);

            icon_rect.right() + 10.0
        } else {
            content_rect.left()
        };

        let text_rect = Rect::from_min_max(
            pos2(text_left, content_rect.top()),
            pos2(content_rect.right() - action_w, content_rect.bottom()),
        );

        paint_action_text(ui, theme, text_rect, row.title, row.subtitle);

        let action_rect = Rect::from_min_max(
            pos2(content_rect.right() - action_w, content_rect.top()),
            content_rect.right_bottom(),
        );

        let mut action_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(action_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );

        add_action(&mut action_ui);

        response.clicked()
    }

    pub fn status_row(ui: &mut Ui, theme: UiTheme, label: &str, value: &str, active: bool) {
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);

            ui.label(RichText::new(label).size(FS).color(theme.text_muted));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let color = if active {
                    Color32::from_rgb(74, 222, 128)
                } else {
                    theme.text_muted
                };

                ui.label(RichText::new(value).size(FS).color(color));
            });
        });
    }

    pub fn toggle_card(
        ui: &mut Ui,
        theme: UiTheme,
        label: &str,
        description: &str,
        value: &mut bool,
        height: f32,
        active_border: bool,
    ) -> bool {
        Self::toggle_card_with_rect(ui, theme, label, description, value, height, active_border).0
    }

    pub(crate) fn toggle_card_with_rect(
        ui: &mut Ui,
        theme: UiTheme,
        label: &str,
        description: &str,
        value: &mut bool,
        height: f32,
        active_border: bool,
    ) -> (bool, Rect) {
        let width = ui.available_width();
        let text_width = (width - 73.0).max(1.0);
        let label_galley = ui.painter().layout(
            label.to_owned(),
            FontId::proportional(FM),
            theme.text,
            text_width,
        );
        let description_galley = (!description.is_empty()).then(|| {
            ui.painter().layout(
                description.to_owned(),
                FontId::proportional(10.0),
                theme.text_muted,
                text_width,
            )
        });
        let description_y = description_galley
            .as_ref()
            .map(|_| (10.0 + label_galley.size().y + 4.0).max(32.0));
        let content_height = description_galley
            .as_ref()
            .zip(description_y)
            .map_or(10.0 + label_galley.size().y + 10.0, |(galley, y)| {
                y + galley.size().y + 10.0
            });
        let card_height = height.max(content_height);
        let (_, rect) = ui.allocate_space(vec2(width, card_height));
        let response = ui.interact(
            rect,
            ui.scope_id().with(Id::unique(("toggle_card", label))),
            Sense::click(),
        );
        let enabled = *value;
        ui.painter().rect(
            rect,
            R8,
            if enabled {
                theme.card_hover
            } else {
                theme.card
            },
            Stroke::new(
                SW,
                if enabled && active_border {
                    theme.border_active
                } else {
                    theme.border
                },
            ),
            eframe::egui::StrokeKind::Inside,
        );
        ui.painter()
            .galley(rect.left_top() + vec2(12.0, 10.0), label_galley, theme.text);
        if let (Some(galley), Some(y)) = (description_galley, description_y) {
            ui.painter()
                .galley(rect.left_top() + vec2(12.0, y), galley, theme.text_muted);
        }
        let switch_rect =
            Rect::from_center_size(pos2(rect.right() - 28.0, rect.center().y), vec2(42.0, 24.0));
        ui.painter().rect(
            switch_rect,
            12.0,
            if enabled {
                theme.accent_green
            } else {
                theme.input
            },
            Stroke::new(
                SW,
                if enabled {
                    theme.accent_green
                } else {
                    theme.border
                },
            ),
            eframe::egui::StrokeKind::Inside,
        );
        ui.painter().circle_filled(
            pos2(
                if enabled {
                    switch_rect.right() - 12.0
                } else {
                    switch_rect.left() + 12.0
                },
                switch_rect.center().y,
            ),
            8.0,
            if enabled {
                theme.primary_text
            } else {
                theme.text_muted
            },
        );
        if response.clicked() {
            *value = !enabled;
            (true, rect)
        } else {
            (false, rect)
        }
    }

    pub fn custom_row(
        ui: &mut Ui,
        fill: Color32,
        stroke: Stroke,
        height: f32,
        add_contents: impl FnOnce(&mut Ui),
    ) {
        Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(R8)
            .inner_margin(Margin::symmetric(8, 7))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(height);
                add_contents(ui);
            });
    }
}

fn paint_action_text(ui: &Ui, theme: UiTheme, rect: Rect, title: &str, subtitle: Option<&str>) {
    let title_y = if subtitle.is_some() {
        rect.center().y - 8.0
    } else {
        rect.center().y
    };

    ui.painter().text(
        pos2(rect.left(), title_y),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(14.0),
        theme.text,
    );

    if let Some(subtitle) = subtitle {
        ui.painter().text(
            pos2(rect.left(), rect.center().y + 11.0),
            Align2::LEFT_CENTER,
            subtitle,
            FontId::proportional(11.0),
            theme.text_muted,
        );
    }
}
