//! Detail rows and metadata shown for the selected map object.

use super::{
    Align2, ButtonContent, ButtonSize, ButtonVariant, Color32, ComponentButtons, ComponentDisplay,
    F10, F11, F13, FS, FontFamily, FontId, Frame, GroupId, Id, Label, MapObjectInfo,
    MapObjectInfoStore, MapObjectPayload, Margin, Rgba, RichText, Sense, Stroke, UNSET, Ui, UiIcon,
    UiTheme, Vec2, vec2,
};
use crate::ui::components::{ActionButtonSpec, ButtonSpec};
use felrax_core::coordinates::format_coordinates;
use felrax_core::map::VehicleModelIdentity;
use felrax_core::profile::CoordinateFormat;
use felrax_core::text::ellipsize;

pub(super) fn detail_row(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    add_value: impl FnOnce(&mut Ui),
) {
    let compact = ui.available_width() < 360.0;
    Frame::new()
        .inner_margin(Margin::symmetric(4, 3))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if compact {
                ui.vertical(|ui| {
                    ui.label(RichText::new(label).size(F11).color(theme.text_muted));
                    ui.add_space(1.0);
                    ui.set_width(ui.available_width());
                    add_value(ui);
                });
            } else {
                ui.horizontal(|ui| {
                    let label_width = (ui.available_width() * 0.31).clamp(92.0, 136.0);
                    let (label_rect, _) =
                        ui.allocate_exact_size(vec2(label_width, 22.0), Sense::hover());
                    ui.painter().text(
                        label_rect.left_center(),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(FS),
                        theme.text_muted,
                    );
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        add_value(ui);
                    });
                });
            }
        });
}

pub(super) fn value_row(ui: &mut Ui, theme: UiTheme, label: &str, value: &str, mono: bool) {
    detail_row(ui, theme, label, |ui| {
        let mut text = RichText::new(value).size(FS).color(theme.text);
        if mono {
            text = text.font(FontId::new(11.0, FontFamily::Monospace));
        }
        ui.add(Label::new(text).wrap());
    });
}

pub(super) fn copy_row(ui: &mut Ui, theme: UiTheme, label: &str, value: &str, mono: bool) {
    copy_row_display(ui, theme, label, value, value, mono);
}

pub(super) fn copy_row_display(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    display_value: &str,
    copy_value: &str,
    mono: bool,
) {
    detail_row(ui, theme, label, |ui| {
        ui.horizontal(|ui| {
            let copy_id = Id::unique(("copy_info_value", label, copy_value));
            let copied = copy_feedback_active(ui, copy_id);
            let feedback_width = if copied { 48.0 } else { 0.0 };
            let value_width = (ui.available_width() - feedback_width - 34.0).max(40.0);
            let mut text = RichText::new(display_value).size(FS).color(theme.text);
            if mono {
                text = text.font(FontId::new(11.0, FontFamily::Monospace));
            }
            ui.vertical(|ui| {
                ui.set_min_width(value_width);
                ui.set_max_width(value_width);
                ui.add(Label::new(text).wrap());
            });
            if copied {
                ui.label(
                    RichText::new("Copied")
                        .size(F10)
                        .strong()
                        .color(theme.accent_green),
                );
            }
            let (_, rect) = ui.allocate_space(Vec2::splat(26.0));
            if ComponentButtons::icon_button(
                ui,
                rect,
                theme,
                if copied { UiIcon::Check } else { UiIcon::Copy },
                copy_id,
            ) {
                ui.ctx().copy_text(copy_value.to_owned());
                mark_copied(ui, copy_id);
            }
        });
    });
}

pub(super) fn group_chips(
    ui: &mut Ui,
    theme: UiTheme,
    object_id: &str,
    groups: &[GroupId],
    names: &[(GroupId, String)],
) {
    if groups.is_empty() {
        ui.label(RichText::new("None").size(F13).color(theme.text));
        return;
    }

    let expanded_id = eframe::egui::Id::unique(("object_groups_expanded", object_id));
    let expanded = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(expanded_id).unwrap_or(false));
    let visible_groups = if expanded || groups.len() <= 5 {
        groups
    } else {
        &groups[..5]
    };
    ui.horizontal_wrapped(|ui| {
        for id in visible_groups {
            let name = group_name(*id, names);
            let max_width = ui.available_width().clamp(56.0, 150.0);
            let desired = (name.chars().count() as f32 * 6.5 + 18.0).min(max_width);
            let (rect, response) = ui.allocate_exact_size(vec2(desired, 24.0), Sense::click());
            ui.painter().rect_filled(rect, 5.0, theme.secondary);
            ui.painter().rect_stroke(
                rect,
                5.0,
                Stroke::new(1.0, theme.border),
                eframe::egui::StrokeKind::Inside,
            );
            let text_rect = rect.shrink2(vec2(8.0, 0.0));
            let display = ellipsize(&name, ((text_rect.width() / 6.5).floor() as usize).max(2));
            ui.painter().with_clip_rect(text_rect).text(
                text_rect.left_center(),
                Align2::LEFT_CENTER,
                display,
                FontId::proportional(F11),
                theme.text,
            );
            ComponentDisplay::hover_or_tap_tooltip(
                ui,
                &response,
                Id::unique(("object_group", object_id, id)),
                &name,
            );
        }
        if !expanded && groups.len() > visible_groups.len() {
            let remaining = groups.len() - visible_groups.len();
            if ComponentButtons::action_button(
                ui,
                ActionButtonSpec {
                    theme,
                    label: &format!("+{remaining} more"),
                    id: expanded_id.with("more"),
                    variant: ButtonVariant::Secondary,
                    content: ButtonContent::Text,
                    size: ButtonSize::Compact,
                    enabled: true,
                },
            ) {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(expanded_id, true));
            }
        }
    });
}

pub(super) fn badge(ui: &mut Ui, theme: UiTheme, text: &str, primary: bool) {
    Frame::new()
        .fill(if primary {
            theme.primary_soft
        } else {
            theme.secondary
        })
        .stroke(Stroke::new(
            1.0,
            if primary {
                theme.border_active
            } else {
                theme.border
            },
        ))
        .corner_radius(4.0)
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text.to_uppercase())
                    .size(F10)
                    .strong()
                    .color(if primary {
                        theme.text
                    } else {
                        theme.text_muted
                    }),
            );
        });
}

pub(super) fn coordinate_actions(
    ui: &mut Ui,
    theme: UiTheme,
    lat: f64,
    lon: f64,
    uid: &str,
    format: CoordinateFormat,
) {
    let available_width = ui.available_width();
    let copy_id = Id::unique(("copy_coordinates", uid));
    let copied = copy_feedback_active(ui, copy_id);
    let (_, copy_rect) = ui.allocate_space(vec2(available_width, 38.0));
    if ComponentButtons::button(
        ui,
        ButtonSpec {
            rect: copy_rect,
            theme,
            label: if copied { "Copied" } else { "Copy coordinates" },
            id: copy_id,
            variant: ButtonVariant::Secondary,
            content: ButtonContent::IconLeading(if copied { UiIcon::Check } else { UiIcon::Copy }),
            enabled: true,
        },
    ) {
        ui.ctx().copy_text(format_coordinates(format, lat, lon));
        mark_copied(ui, copy_id);
    }
}

pub(super) fn copy_feedback_active(ui: &Ui, id: Id) -> bool {
    let now = ui.input(|input| input.time);
    let until = ui.ctx().data(|data| data.get_temp::<f64>(id));
    let active = until.is_some_and(|until| until > now);
    if active {
        ui.ctx().request_repaint();
    }
    active
}

pub(super) fn mark_copied(ui: &Ui, id: Id) {
    let until = ui.input(|input| input.time) + 1.5;
    ui.ctx().data_mut(|data| data.insert_temp(id, until));
    ui.ctx().request_repaint();
}

pub(super) fn color_row(ui: &mut Ui, theme: UiTheme, label: &str, rgba: Option<&Rgba>) {
    detail_row(ui, theme, label, |ui| {
        if let Some(rgba) = rgba {
            ui.horizontal(|ui| {
                let color = Color32::from_rgba_unmultiplied(
                    rgba.r as u8,
                    rgba.g as u8,
                    rgba.b as u8,
                    rgba.a as u8,
                );
                let (swatch, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                ui.painter().rect_filled(swatch, 3.0, color);
                let value_width = (ui.available_width() - 6.0).max(40.0);
                ui.vertical(|ui| {
                    ui.set_min_width(value_width);
                    ui.set_max_width(value_width);
                    ui.add(
                        Label::new(
                            RichText::new(format!(
                                "#{:02X}{:02X}{:02X}{:02X} ({}, {}, {}, {})",
                                rgba.r, rgba.g, rgba.b, rgba.a, rgba.r, rgba.g, rgba.b, rgba.a
                            ))
                            .font(FontId::new(12.0, FontFamily::Monospace))
                            .color(theme.text),
                        )
                        .wrap(),
                    );
                });
            });
        } else {
            ui.label(RichText::new("—").color(theme.text_muted));
        }
    });
}

pub(super) fn object_type(payload: &MapObjectPayload) -> &'static str {
    match payload {
        MapObjectPayload::Feature(_) => "Feature",
        MapObjectPayload::Pli(pli)
            if pli
                .symbol_icon
                .as_deref()
                .is_some_and(VehicleModelIdentity::is_icon_identifier) =>
        {
            "Vehicle"
        }
        MapObjectPayload::Pli(_) => "PLI",
        MapObjectPayload::SelfMarker(_) => "Self marker",
    }
}

pub(super) fn resolve_sender_callsign(
    info: &MapObjectInfo,
    objects: &MapObjectInfoStore,
    own_uid: &str,
    own_callsign: &str,
) -> Option<String> {
    if info.sender_uid == own_uid || info.internal {
        return Some(own_callsign.to_owned());
    }
    if let Some(callsign) = info
        .sender_callsign
        .as_deref()
        .filter(|callsign| !callsign.trim().is_empty())
    {
        return Some(callsign.to_owned());
    }
    if let MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) = &info.payload
        && !pli.callsign.is_empty()
    {
        return Some(pli.callsign.clone());
    }

    objects
        .all()
        .find_map(|candidate| match &candidate.payload {
            MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli)
                if (candidate.sender_uid == info.sender_uid || pli.uid == info.sender_uid)
                    && !pli.callsign.is_empty() =>
            {
                Some(pli.callsign.clone())
            }
            _ => None,
        })
}

pub(super) fn group_name(id: GroupId, names: &[(GroupId, String)]) -> String {
    if id == UNSET {
        return "Unset / direct".to_owned();
    }

    names
        .iter()
        .find(|(group_id, _)| *group_id == id)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| "Unknown".to_owned())
}

pub(super) fn yes_no(value: bool) -> &'static str {
    if value { "Yes" } else { "No" }
}

pub(super) fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes}B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1}KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1}MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
