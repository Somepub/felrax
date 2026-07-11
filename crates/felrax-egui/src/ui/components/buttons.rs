use super::tokens::*;
use super::{UiIcon, UiTheme, phosphor_icon};
use eframe::egui::{Align2, Color32, FontId, Id, Rect, Sense, Stroke, Ui, pos2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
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

pub struct ComponentButtons;

impl ComponentButtons {
    pub fn toolbar_button(
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        icon: UiIcon,
        label: &str,
        id: Id,
    ) -> bool {
        let response = ui.interact(rect, id, Sense::click());

        let fill = if response.hovered() {
            theme.secondary_hover
        } else {
            theme.secondary
        };

        ui.painter().rect_filled(rect, R7, fill);

        ui.painter().rect_stroke(
            rect,
            R7,
            Stroke::new(SW, theme.border),
            eframe::egui::StrokeKind::Inside,
        );

        phosphor_icon(
            ui,
            pos2(rect.left() + 20.0, rect.center().y),
            icon,
            theme.text,
            BTN_ICON,
        );

        ui.painter().text(
            pos2(rect.left() + 36.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(FMS),
            theme.text,
        );

        response.clicked()
    }

    pub fn icon_button(ui: &mut Ui, rect: Rect, theme: UiTheme, icon: UiIcon, id: Id) -> bool {
        let response = ui.interact(rect, id, Sense::click());

        let fill = if response.hovered() {
            theme.secondary_hover
        } else {
            Color32::TRANSPARENT
        };

        ui.painter().rect_filled(rect, R7, fill);

        phosphor_icon(ui, rect.center(), icon, theme.text_muted, SECTION_ICON);

        response.clicked()
    }

    pub fn primary_button(ui: &mut Ui, rect: Rect, theme: UiTheme, label: &str, id: Id) -> bool {
        Self::button(
            ui,
            rect,
            theme,
            label,
            id,
            ButtonVariant::Primary,
            ButtonContent::IconLeading(UiIcon::Check),
            true,
        )
    }

    pub fn secondary_button(ui: &mut Ui, rect: Rect, theme: UiTheme, label: &str, id: Id) -> bool {
        Self::button(
            ui,
            rect,
            theme,
            label,
            id,
            ButtonVariant::Secondary,
            ButtonContent::Text,
            true,
        )
    }

    pub fn danger_button(ui: &mut Ui, rect: Rect, theme: UiTheme, label: &str, id: Id) -> bool {
        Self::button(
            ui,
            rect,
            theme,
            label,
            id,
            ButtonVariant::Danger,
            ButtonContent::Text,
            true,
        )
    }

    pub fn button(
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        label: &str,
        id: Id,
        variant: ButtonVariant,
        content: ButtonContent,
        enabled: bool,
    ) -> bool {
        let response = ui.interact(rect, id, Sense::click());

        let fill = match variant {
            ButtonVariant::Primary if enabled && response.hovered() => theme.primary_hover,
            ButtonVariant::Primary if enabled => theme.primary,
            ButtonVariant::Primary => theme.secondary,

            ButtonVariant::Secondary if response.hovered() => theme.secondary_hover,
            ButtonVariant::Secondary => theme.secondary,

            ButtonVariant::Ghost if response.hovered() => theme.secondary_hover,
            ButtonVariant::Ghost => Color32::TRANSPARENT,

            ButtonVariant::Danger if response.hovered() => theme.danger_bg_hover,
            ButtonVariant::Danger => theme.danger_bg,
        };

        let text = match variant {
            ButtonVariant::Primary if enabled => theme.primary_text,
            ButtonVariant::Danger => theme.danger,
            _ if enabled => theme.text,
            _ => theme.text_muted,
        };

        ui.painter().rect_filled(rect, R8, fill);

        if matches!(variant, ButtonVariant::Secondary | ButtonVariant::Danger) {
            let stroke = match variant {
                ButtonVariant::Danger => Stroke::new(SW, theme.danger_border),
                _ => Stroke::new(SW, theme.border),
            };

            ui.painter()
                .rect_stroke(rect, R8, stroke, eframe::egui::StrokeKind::Inside);
        }

        match content {
            ButtonContent::Text => {
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(FM),
                    text,
                );
            }
            ButtonContent::IconLeading(icon) => {
                phosphor_icon(
                    ui,
                    pos2(rect.left() + 21.0, rect.center().y),
                    icon,
                    text,
                    BTN_ICON,
                );

                ui.painter().text(
                    pos2(rect.left() + 39.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(FM),
                    text,
                );
            }
            ButtonContent::IconOnly(icon) => {
                phosphor_icon(ui, rect.center(), icon, text, SECTION_ICON);
            }
        }

        enabled && response.clicked()
    }

    pub fn checkbox_tile(ui: &mut Ui, rect: Rect, theme: UiTheme, checked: bool, id: Id) -> bool {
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
