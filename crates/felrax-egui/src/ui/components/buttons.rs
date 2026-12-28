//! Reusable button components for reusable UI components.

use super::tokens::{
    BTN_ICON, BUTTON_H_COMPACT, BUTTON_H_LARGE, BUTTON_H_REGULAR, F9, FM, FS, R4, R8, S4, S8, S10,
    SECTION_ICON, SW, button_h_tiny,
};
use super::{ComponentDisplay, UiIcon, UiTheme, phosphor_icon};
use eframe::egui::{Align2, Color32, FontId, Id, Rect, Response, Sense, Stroke, Ui, pos2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Selected,
    Accent,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonContent {
    Text,
    IconLeading(UiIcon),
    IconOnly(UiIcon),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    Tiny,
    Compact,
    Regular,
    Large,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkAction {
    None,
    Cancel,
    Delete,
}

impl ButtonSize {
    pub fn height(self) -> f32 {
        match self {
            Self::Tiny => button_h_tiny(),
            Self::Compact => BUTTON_H_COMPACT,
            Self::Regular => BUTTON_H_REGULAR,
            Self::Large => BUTTON_H_LARGE,
        }
    }

    const fn font_size(self) -> f32 {
        match self {
            Self::Tiny => F9,
            _ => FM,
        }
    }
}

/// Visual and interaction inputs for a positioned button.
pub struct ButtonSpec<'a> {
    /// The button bounds in the current UI.
    pub rect: Rect,
    /// Theme used to paint the button.
    pub theme: UiTheme,
    /// Visible button text.
    pub label: &'a str,
    /// Stable egui identity for the button.
    pub id: Id,
    /// Visual style of the button.
    pub variant: ButtonVariant,
    /// Text and icon arrangement.
    pub content: ButtonContent,
    /// Whether the button accepts interaction.
    pub enabled: bool,
}

/// Inputs for a button that allocates its own horizontal space.
pub struct ActionButtonSpec<'a> {
    /// Theme used to paint the button.
    pub theme: UiTheme,
    /// Visible button text.
    pub label: &'a str,
    /// Stable egui identity for the button.
    pub id: Id,
    /// Visual style of the button.
    pub variant: ButtonVariant,
    /// Text and icon arrangement.
    pub content: ButtonContent,
    /// Height and text size preset.
    pub size: ButtonSize,
    /// Whether the button accepts interaction.
    pub enabled: bool,
}

pub struct ComponentButtons;

impl ComponentButtons {
    pub fn toggle(
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        checked: bool,
        id: Id,
        enabled: bool,
    ) -> bool {
        let id = ui.scope_id().with(id);
        let response = ui.interact(rect, id, Sense::click());
        let track = if checked {
            theme.accent_green
        } else if response.hovered() {
            theme.input_hover
        } else {
            theme.input
        };
        let stroke = if checked {
            theme.accent_green
        } else {
            theme.border
        };
        let radius = rect.height() * 0.5;
        ui.painter().rect_filled(rect, radius, track);
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(SW, stroke),
            eframe::egui::StrokeKind::Inside,
        );
        let knob_radius = (rect.height() - 6.0).max(4.0) * 0.5;
        let knob_x = if checked {
            rect.right() - 3.0 - knob_radius
        } else {
            rect.left() + 3.0 + knob_radius
        };
        ui.painter().circle_filled(
            pos2(knob_x, rect.center().y),
            knob_radius,
            if checked {
                theme.primary_text
            } else {
                theme.text_muted
            },
        );
        enabled && response.clicked()
    }

    pub fn action_button(ui: &mut Ui, spec: ActionButtonSpec<'_>) -> bool {
        let ActionButtonSpec {
            theme,
            label,
            id,
            variant,
            content,
            size,
            enabled,
        } = spec;
        let font_size = size.font_size();
        let text_width = ui
            .painter()
            .layout_no_wrap(
                label.to_owned(),
                FontId::proportional(font_size),
                theme.text,
            )
            .size()
            .x;
        let horizontal_padding = if size == ButtonSize::Tiny { S10 } else { 24.0 };
        let min_width = match content {
            ButtonContent::IconOnly(_) => size.height(),
            ButtonContent::IconLeading(_) => horizontal_padding + BTN_ICON + S8 + text_width,
            ButtonContent::Text => horizontal_padding + text_width,
        };
        let width = min_width.min(ui.available_width().max(size.height()));
        let (_, rect) = ui.allocate_space(eframe::egui::vec2(width, size.height()));
        Self::button(
            ui,
            ButtonSpec {
                rect,
                theme,
                label,
                id,
                variant,
                content,
                enabled,
            },
        )
    }

    pub fn select_all_button(
        ui: &mut Ui,
        theme: UiTheme,
        all_selected: bool,
        total: usize,
        id: Id,
    ) -> bool {
        Self::action_button(
            ui,
            ActionButtonSpec {
                theme,
                label: if all_selected {
                    "Clear all"
                } else {
                    "Select all"
                },
                id,
                variant: ButtonVariant::Secondary,
                content: ButtonContent::IconLeading(if all_selected {
                    UiIcon::Close
                } else {
                    UiIcon::Check
                }),
                size: ButtonSize::Regular,
                enabled: total > 0,
            },
        )
    }

    pub fn bulk_action_row(ui: &mut Ui, theme: UiTheme, selected: usize, id: Id) -> BulkAction {
        let available = ui.available_width();
        let gap = S8;
        let width = ((available - gap) * 0.5).max(1.0);
        let mut action = BulkAction::None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let (cancel_rect, _) = ui.allocate_exact_size(
                eframe::egui::vec2(width, ButtonSize::Large.height()),
                Sense::hover(),
            );
            if Self::button(
                ui,
                ButtonSpec {
                    rect: cancel_rect,
                    theme,
                    label: "Cancel",
                    id: id.with("cancel"),
                    variant: ButtonVariant::Secondary,
                    content: ButtonContent::Text,
                    enabled: true,
                },
            ) {
                action = BulkAction::Cancel;
            }
            let (delete_rect, _) = ui.allocate_exact_size(
                eframe::egui::vec2(width, ButtonSize::Large.height()),
                Sense::hover(),
            );
            if Self::button(
                ui,
                ButtonSpec {
                    rect: delete_rect,
                    theme,
                    label: &format!("Delete {selected}"),
                    id: id.with("delete"),
                    variant: ButtonVariant::Danger,
                    content: ButtonContent::IconLeading(UiIcon::Trash),
                    enabled: selected > 0,
                },
            ) {
                action = BulkAction::Delete;
            }
        });
        action
    }
    pub fn toolbar_button(
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        icon: UiIcon,
        label: &str,
        id: Id,
    ) -> bool {
        Self::button(
            ui,
            ButtonSpec {
                rect,
                theme,
                label,
                id,
                variant: ButtonVariant::Secondary,
                content: ButtonContent::IconLeading(icon),
                enabled: true,
            },
        )
    }

    pub fn icon_button(ui: &mut Ui, rect: Rect, theme: UiTheme, icon: UiIcon, id: Id) -> bool {
        Self::button(
            ui,
            ButtonSpec {
                rect,
                theme,
                label: "",
                id,
                variant: ButtonVariant::Ghost,
                content: ButtonContent::IconOnly(icon),
                enabled: true,
            },
        )
    }

    pub fn primary_button(ui: &mut Ui, rect: Rect, theme: UiTheme, label: &str, id: Id) -> bool {
        Self::button(
            ui,
            ButtonSpec {
                rect,
                theme,
                label,
                id,
                variant: ButtonVariant::Primary,
                content: ButtonContent::IconLeading(UiIcon::Check),
                enabled: true,
            },
        )
    }

    pub fn secondary_button(ui: &mut Ui, rect: Rect, theme: UiTheme, label: &str, id: Id) -> bool {
        Self::button(
            ui,
            ButtonSpec {
                rect,
                theme,
                label,
                id,
                variant: ButtonVariant::Secondary,
                content: ButtonContent::Text,
                enabled: true,
            },
        )
    }

    pub fn danger_button(ui: &mut Ui, rect: Rect, theme: UiTheme, label: &str, id: Id) -> bool {
        Self::button(
            ui,
            ButtonSpec {
                rect,
                theme,
                label,
                id,
                variant: ButtonVariant::Danger,
                content: ButtonContent::Text,
                enabled: true,
            },
        )
    }

    pub fn button(ui: &mut Ui, spec: ButtonSpec<'_>) -> bool {
        let enabled = spec.enabled;
        let response = Self::button_response(ui, spec);
        enabled && response.clicked()
    }

    pub fn button_response(ui: &mut Ui, spec: ButtonSpec<'_>) -> Response {
        let ButtonSpec {
            rect,
            theme,
            label,
            id,
            variant,
            content,
            enabled,
        } = spec;
        let id = ui.scope_id().with(id);
        let response = ui.interact(rect, id, Sense::click());

        let fill = match variant {
            ButtonVariant::Primary if enabled && response.hovered() => theme.primary_hover,
            ButtonVariant::Primary if enabled => theme.primary,
            ButtonVariant::Primary => theme.secondary,

            ButtonVariant::Selected if response.hovered() => {
                theme.primary_soft.gamma_multiply(1.18)
            }
            ButtonVariant::Selected => theme.primary_soft,

            ButtonVariant::Accent if response.hovered() => theme.toggle_tx_bg.gamma_multiply(1.18),
            ButtonVariant::Accent => theme.toggle_tx_bg,

            ButtonVariant::Secondary if response.hovered() => theme.secondary_hover,
            ButtonVariant::Secondary => theme.secondary,

            ButtonVariant::Ghost if response.hovered() => theme.secondary_hover,
            ButtonVariant::Ghost => Color32::TRANSPARENT,

            ButtonVariant::Danger if response.hovered() => theme.danger_bg_hover,
            ButtonVariant::Danger => theme.danger_bg,
        };

        let text = match variant {
            ButtonVariant::Primary if enabled => theme.primary_text,
            ButtonVariant::Selected if enabled => theme.primary,
            ButtonVariant::Accent if enabled => theme.toggle_tx_text,
            ButtonVariant::Danger => theme.danger,
            _ if enabled => theme.text,
            _ => theme.text_muted,
        };

        ui.painter().rect_filled(rect, R8, fill);

        if matches!(
            variant,
            ButtonVariant::Selected
                | ButtonVariant::Accent
                | ButtonVariant::Secondary
                | ButtonVariant::Danger
        ) {
            let stroke = match variant {
                ButtonVariant::Danger => Stroke::new(SW, theme.danger_border),
                ButtonVariant::Selected => Stroke::new(SW, theme.border_active),
                ButtonVariant::Accent => Stroke::new(SW, theme.toggle_tx_text),
                _ => Stroke::new(SW, theme.border),
            };

            ui.painter()
                .rect_stroke(rect, R8, stroke, eframe::egui::StrokeKind::Inside);
        }

        let tiny = rect.height() <= button_h_tiny() + 0.5;
        let font_size = if tiny { F9 } else { FM };
        let clip = rect.shrink2(eframe::egui::vec2(if tiny { S4 } else { S8 }, 1.0));
        let painter = ui.painter().with_clip_rect(clip);
        let mut truncated = false;
        match content {
            ButtonContent::Text => {
                let display = fit_label(ui, label, clip.width(), font_size);
                truncated = display != label;
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    display,
                    FontId::proportional(font_size),
                    text,
                );
            }
            ButtonContent::IconLeading(icon) => {
                let font = FontId::proportional(font_size);
                let label_width = (clip.width() - BTN_ICON - S8).max(1.0);
                let display = fit_label(ui, label, label_width, font_size);
                truncated = display != label;
                let galley = ui
                    .painter()
                    .layout_no_wrap(display.clone(), font.clone(), text);
                let content_width = BTN_ICON + S8 + galley.size().x;
                let icon_center = pos2(
                    rect.center().x - content_width * 0.5 + BTN_ICON * 0.5,
                    rect.center().y,
                );
                phosphor_icon(ui, icon_center, icon, text, BTN_ICON);

                painter.text(
                    pos2(icon_center.x + BTN_ICON * 0.5 + S8, rect.center().y),
                    Align2::LEFT_CENTER,
                    display,
                    font,
                    text,
                );
            }
            ButtonContent::IconOnly(icon) => {
                phosphor_icon(
                    ui,
                    rect.center(),
                    icon,
                    text,
                    if tiny { BTN_ICON } else { SECTION_ICON },
                );
            }
        }

        if truncated {
            ComponentDisplay::hover_or_tap_tooltip(ui, &response, id.with("full_label"), label);
        }

        response
    }

    pub fn checkbox_tile(ui: &mut Ui, rect: Rect, theme: UiTheme, checked: bool, id: Id) -> bool {
        let id = ui.scope_id().with(id);
        let response = ui.interact(rect, id, Sense::click());

        let fill = if checked {
            theme.primary
        } else if response.hovered() {
            theme.input_hover
        } else {
            theme.input
        };

        let stroke = if checked {
            Stroke::new(SW, theme.primary)
        } else {
            Stroke::new(SW, theme.border)
        };

        ui.painter().rect_filled(rect, R4, fill);

        ui.painter()
            .rect_stroke(rect, R4, stroke, eframe::egui::StrokeKind::Inside);

        if checked {
            phosphor_icon(ui, rect.center(), UiIcon::Check, theme.primary_text, FS);
        }

        response.clicked()
    }
}

pub(crate) fn fit_label(ui: &Ui, label: &str, max_width: f32, font_size: f32) -> String {
    let font = FontId::proportional(font_size);
    if ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE)
        .size()
        .x
        <= max_width
    {
        return label.to_owned();
    }

    let mut chars = label.chars().collect::<Vec<_>>();
    while !chars.is_empty() {
        chars.pop();
        let candidate = format!("{}…", chars.iter().collect::<String>());
        if ui
            .painter()
            .layout_no_wrap(candidate.clone(), font.clone(), Color32::WHITE)
            .size()
            .x
            <= max_width
        {
            return candidate;
        }
    }

    "…".to_owned()
}
