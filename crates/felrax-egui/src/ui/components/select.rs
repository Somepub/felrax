//! Selection controls for reusable UI components.

use super::UiTheme;
use super::tokens::{FM, S8, SW};
use eframe::egui::{
    Align, Button, ComboBox, Id, Label, Layout, Popup, PopupCloseBehavior, Rect, RichText, Sense,
    Stroke, Ui, vec2,
};
use felrax_core::ui_profile;
use std::hash::Hash;

const FIELD_H: f32 = 38.0;

pub struct ComponentSelect;

struct ComboSpec<'a> {
    id: Id,
    selected_text: &'a str,
    field_width: f32,
    popup_height: f32,
    close_behavior: PopupCloseBehavior,
}

impl ComponentSelect {
    pub fn field_row(
        ui: &mut Ui,
        label: &str,
        theme: UiTheme,
        label_width: f32,
        field_height: f32,
        add_field: impl FnOnce(&mut Ui),
    ) {
        if ui_profile::compact_ui() {
            ui.vertical(|ui| {
                ui.label(RichText::new(label).size(FM).color(theme.text_muted));
                ui.add_space(4.0);
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), field_height),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(ui.available_width());
                        add_field(ui);
                    },
                );
            });
            ui.add_space(S8);
            return;
        }

        ui.horizontal(|ui| {
            ui.set_min_height(field_height);
            ui.add_sized(
                [label_width, 22.0],
                Label::new(RichText::new(label).size(FM).color(theme.text_muted)),
            );
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                vec2(width, field_height),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.set_max_width(ui.available_width());
                    add_field(ui);
                },
            );
        });
    }

    pub fn combo(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash + std::fmt::Debug,
        selected_text: &str,
        popup_height: f32,
        add_contents: impl FnOnce(&mut Ui),
    ) {
        let field_width = ui.available_width();
        Self::combo_with_width(
            ui,
            theme,
            id,
            selected_text,
            field_width,
            popup_height,
            add_contents,
        );
    }

    pub fn searchable_combo(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl Hash + std::fmt::Debug,
        selected_text: &str,
        popup_height: f32,
        add_contents: impl FnOnce(&mut Ui),
    ) {
        let spec = ComboSpec {
            id: Id::unique(id),
            selected_text,
            field_width: ui.available_width(),
            popup_height,
            close_behavior: PopupCloseBehavior::CloseOnClickOutside,
        };
        Self::show_combo(ui, theme, spec, add_contents);
    }

    pub fn combo_with_width(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl Hash + std::fmt::Debug,
        selected_text: &str,
        field_width: f32,
        popup_height: f32,
        add_contents: impl FnOnce(&mut Ui),
    ) {
        let spec = ComboSpec {
            id: Id::unique(id),
            selected_text,
            field_width,
            popup_height,
            close_behavior: PopupCloseBehavior::CloseOnClick,
        };
        Self::show_combo(ui, theme, spec, add_contents);
    }

    fn show_combo(
        ui: &mut Ui,
        theme: UiTheme,
        spec: ComboSpec<'_>,
        add_contents: impl FnOnce(&mut Ui),
    ) {
        let ComboSpec {
            id,
            selected_text,
            field_width,
            popup_height,
            close_behavior,
        } = spec;
        let button_id = ui.make_persistent_id(id);

        ui.scope(|ui| {
            let style = ui.style_mut();
            style.spacing.interact_size.y = FIELD_H;
            style.visuals.widgets.inactive.bg_fill = theme.input;
            style.visuals.widgets.hovered.bg_fill = theme.input_hover;
            style.visuals.widgets.active.bg_fill = theme.input_hover;
            style.visuals.widgets.inactive.fg_stroke = Stroke::new(SW, theme.text);
            style.visuals.widgets.hovered.fg_stroke = Stroke::new(SW, theme.text);
            style.visuals.widgets.active.fg_stroke = Stroke::new(SW, theme.text);
            style.visuals.widgets.inactive.bg_stroke = Stroke::new(SW, theme.border);
            style.visuals.widgets.hovered.bg_stroke = Stroke::new(SW, theme.border_active);

            ui.set_min_width(field_width);
            ui.set_max_width(field_width);
            ComboBox::from_id_salt(id)
                .selected_text(RichText::new(selected_text).color(theme.text).size(FM))
                .width(field_width)
                .height(popup_height)
                .close_behavior(close_behavior)
                .show_ui(ui, add_contents);

            if close_behavior == PopupCloseBehavior::CloseOnClick
                && ui_profile::compact_ui()
                && ComboBox::is_open(ui.ctx(), button_id)
                && ui.input(|input| {
                    input.pointer.is_decidedly_dragging()
                        || input.smooth_scroll_delta().length_sq() > 0.0
                })
            {
                Popup::close_id(ui.ctx(), button_id.with("popup"));
            }
        });
    }

    pub fn option_row(
        ui: &mut Ui,
        id: impl std::hash::Hash + std::fmt::Debug,
        selected: bool,
        label: &str,
        paint_preview: impl FnOnce(&mut Ui, Rect),
    ) -> bool {
        let id = Id::unique(id);
        ui.horizontal(|ui| {
            let (preview_rect, _) = ui.allocate_exact_size(vec2(44.0, 32.0), Sense::hover());
            let preview_response = ui.interact(
                preview_rect,
                ui.scope_id().with(("component_select_preview", id)),
                Sense::click(),
            );
            paint_preview(ui, preview_rect);
            let label_clicked = ui
                .add_sized(
                    [ui.available_width().max(1.0), 32.0],
                    Button::selectable(selected, label).truncate(),
                )
                .on_hover_text(label)
                .clicked();
            preview_response.clicked() || label_clicked
        })
        .inner
    }

    pub fn choice_tile(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash + std::fmt::Debug,
        label: &str,
        selected: bool,
        size: f32,
        paint_preview: impl FnOnce(&mut Ui, Rect),
    ) -> eframe::egui::Response {
        let id = Id::unique(id);
        let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        let response = ui
            .interact(
                rect,
                ui.scope_id().with(("component_select_tile", id)),
                Sense::click(),
            )
            .on_hover_text(label);
        ui.painter().rect_filled(
            rect,
            7.0,
            if selected {
                theme.primary_soft
            } else if response.hovered() {
                theme.secondary_hover
            } else {
                theme.secondary
            },
        );
        ui.painter().rect_stroke(
            rect,
            7.0,
            Stroke::new(
                1.0_f32,
                if selected {
                    theme.primary
                } else {
                    theme.border
                },
            ),
            eframe::egui::StrokeKind::Inside,
        );
        paint_preview(ui, rect.shrink(2.0));
        response
    }
}
