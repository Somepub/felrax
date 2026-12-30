//! Main content shown in the selected map object panel.

use super::{
    ComponentIcons, ComponentLayout, F13, FS, Frame, Geom, GroupId, Label, MapObjectInfo,
    MapObjectPayload, Margin, RichText, SectionHeader, Sense, Stroke, Style, Ui, UiIcon, UiTheme,
    badge, color_row, coordinate_actions, copy_row, copy_row_display, detail_row, format_bytes,
    format_device_last_report, format_sidc, format_timestamp_local, group_chips, object_type,
    short_object_id, value_row, vec2, yes_no,
};
use crate::ui::panels::map_objects;
use felrax_core::coordinates::format_coordinates;
use felrax_core::felrax_message::Feature;
use felrax_core::felrax_message::drawing::Kind;
use felrax_core::map::VehicleModelIdentity;
use felrax_core::profile::CoordinateFormat;

pub(super) fn show_object_info(
    ui: &mut Ui,
    info: &MapObjectInfo,
    sender_callsign: &str,
    group_names: &[(GroupId, String)],
    tak_delivery: &[String],
    theme: UiTheme,
    coordinate_format: CoordinateFormat,
) {
    let (updated_age, repaint_after) = format_device_last_report(info.last_report_at());
    ui.ctx().request_repaint_after(repaint_after);

    summary_strip(ui, info, sender_callsign, theme, &updated_age);
    ui.add_space(10.0);

    ComponentLayout::card(ui, theme, |ui| {
        ComponentLayout::section_header(
            ui,
            theme,
            SectionHeader {
                icon: UiIcon::Identification,
                title: "IDENTITY",
            },
        );
        ui.add_space(5.0);

        copy_row_display(
            ui,
            theme,
            "Object ID",
            &short_object_id(&info.object_id),
            &info.object_id,
            true,
        );
        value_row(ui, theme, "Type", object_type(&info.payload), false);
        value_row(ui, theme, "Sender", sender_callsign, false);
        detail_row(ui, theme, "Mine", |ui| {
            badge(ui, theme, yes_no(info.internal), info.internal);
        });
        if info.internal && matches!(info.payload, MapObjectPayload::Feature(_)) {
            if !tak_delivery.is_empty() {
                detail_row(ui, theme, "Delivery", |ui| {
                    ui.horizontal(|ui| {
                        let (icon_rect, _) =
                            ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        ComponentIcons::paint(
                            ui,
                            icon_rect.center(),
                            UiIcon::NetworkWeb,
                            theme.accent_green,
                            15.0,
                        );
                        ui.label(
                            RichText::new(format!("Sent to {}", tak_delivery.join(", ")))
                                .size(12.0)
                                .strong()
                                .color(theme.accent_green),
                        );
                    });
                });
            } else if !info.has_delivery_history() {
                detail_row(ui, theme, "Delivery", |ui| {
                    ui.horizontal(|ui| {
                        let (icon_rect, _) =
                            ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        ComponentIcons::paint(
                            ui,
                            icon_rect.center(),
                            UiIcon::CloudOff,
                            theme.danger,
                            15.0,
                        );
                        ui.label(
                            RichText::new("Mine · Not sent to any group or TAK server")
                                .size(12.0)
                                .strong()
                                .color(theme.danger),
                        );
                    });
                });
            }
        }
        if !info.groups.is_empty() {
            detail_row(ui, theme, "Felrax groups", |ui| {
                group_chips(ui, theme, &info.object_id, &info.groups, group_names);
            });
        }
        if !tak_delivery.is_empty() {
            detail_row(ui, theme, "TAK groups", |ui| {
                ui.add(
                    Label::new(
                        RichText::new(tak_delivery.join(", "))
                            .size(FS)
                            .color(theme.text),
                    )
                    .wrap(),
                );
            });
        }
        if info.groups.is_empty() && tak_delivery.is_empty() {
            detail_row(ui, theme, "Groups", |ui| {
                ui.label(RichText::new("None").size(F13).color(theme.text));
            });
        }
        value_row(
            ui,
            theme,
            "Created",
            &format_timestamp_local(info.created_at),
            true,
        );
        value_row(
            ui,
            theme,
            "Updated",
            &format_timestamp_local(info.updated_at),
            true,
        );
        value_row(
            ui,
            theme,
            "Envelope bytes",
            &format_bytes(info.encoded_size),
            true,
        );
    });

    ui.add_space(10.0);

    match &info.payload {
        MapObjectPayload::Feature(feature) => {
            show_feature_card(ui, feature, theme, coordinate_format)
        }
        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => {
            let (last_report, repaint_after) = format_device_last_report(info.last_report_at());
            ui.ctx().request_repaint_after(repaint_after);

            ComponentLayout::card(ui, theme, |ui| {
                ComponentLayout::section_header(
                    ui,
                    theme,
                    SectionHeader {
                        icon: UiIcon::Cube,
                        title: "OBJECT DATA",
                    },
                );
                ui.add_space(5.0);

                value_row(ui, theme, "Callsign", &pli.callsign, false);
                if let Some(model) = pli
                    .symbol_icon
                    .as_deref()
                    .and_then(VehicleModelIdentity::from_icon_identifier)
                {
                    value_row(
                        ui,
                        theme,
                        "Vehicle class",
                        model.category.display_name(),
                        false,
                    );
                    value_row(ui, theme, "Vehicle model", &model.name, false);
                }
                if let Some(pos) = &pli.pos {
                    copy_row(
                        ui,
                        theme,
                        "Coordinates",
                        &format_coordinates(coordinate_format, pos.lat, pos.lon),
                        true,
                    );
                    value_row(
                        ui,
                        theme,
                        "PLI timestamp",
                        &format_timestamp_local(pli.ts),
                        true,
                    );
                    value_row(ui, theme, "Last report", &last_report, false);
                    ui.add_space(6.0);
                    coordinate_actions(
                        ui,
                        theme,
                        pos.lat,
                        pos.lon,
                        &info.object_id,
                        coordinate_format,
                    );
                } else {
                    value_row(ui, theme, "Coordinates", "—", false);
                }
            });
        }
    }

    ui.add_space(10.0);
    ComponentLayout::card(ui, theme, |ui| {
        ComponentLayout::section_header(
            ui,
            theme,
            SectionHeader {
                icon: UiIcon::Map,
                title: "PREVIEW",
            },
        );
        ui.add_space(6.0);
        let width = ui.available_width();
        let height = (width * 0.30).clamp(76.0, 112.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        map_objects::paint_object_preview(ui, theme, rect, info, true);
    });
}

pub(super) fn show_feature_card(
    ui: &mut Ui,
    feature: &Feature,
    theme: UiTheme,
    coordinate_format: CoordinateFormat,
) {
    ComponentLayout::card(ui, theme, |ui| {
        ComponentLayout::section_header(
            ui,
            theme,
            SectionHeader {
                icon: UiIcon::Cube,
                title: "OBJECT DATA",
            },
        );
        ui.add_space(5.0);

        let coordinates = feature.pos.as_ref().map(|pos| (pos.lat, pos.lon));

        if let Some(pos) = &feature.pos {
            copy_row(
                ui,
                theme,
                "Coordinates",
                &format_coordinates(coordinate_format, pos.lat, pos.lon),
                true,
            );
        } else {
            value_row(ui, theme, "Coordinates", "—", false);
        }

        match feature.geom.as_ref() {
            Some(Geom::Dot(_)) => value_row(ui, theme, "Geometry", "Dot", false),
            Some(Geom::Rectangle(rectangle)) => {
                value_row(ui, theme, "Geometry", "Rectangle", false);
                value_row(
                    ui,
                    theme,
                    "Width",
                    &format!("{} m", rectangle.width_m),
                    true,
                );
                value_row(
                    ui,
                    theme,
                    "Height",
                    &format!("{} m", rectangle.height_m),
                    true,
                );
            }
            Some(Geom::Circle(circle)) => {
                value_row(ui, theme, "Geometry", "Circle", false);
                value_row(ui, theme, "Radius", &format!("{} m", circle.radius_m), true);
            }
            Some(Geom::Drawing(drawing)) => {
                let kind = Kind::try_from(drawing.kind).ok();
                let label = match kind {
                    Some(Kind::Ellipse) => "Ellipse",
                    Some(Kind::Shape) => "Shape",
                    Some(Kind::Freehand) => "Freehand",
                    Some(Kind::Line) => "Line",
                    _ => "Drawing",
                };
                value_row(ui, theme, "Geometry", label, false);
                if kind == Some(Kind::Ellipse) {
                    value_row(ui, theme, "Width", &format!("{} m", drawing.width_m), true);
                    value_row(
                        ui,
                        theme,
                        "Height",
                        &format!("{} m", drawing.height_m),
                        true,
                    );
                } else {
                    value_row(ui, theme, "Points", &drawing.points.len().to_string(), true);
                }
            }
            Some(Geom::Text(text)) => {
                value_row(ui, theme, "Geometry", "Text", false);
                value_row(ui, theme, "Text", &text.value, false);
            }
            Some(Geom::Milsymbol(symbol)) => {
                value_row(ui, theme, "Geometry", "Military symbol", false);
                copy_row(ui, theme, "SIDC", &format_sidc(&symbol.sidc), true);
                if let Some(callsign) = symbol
                    .text_fields
                    .get("unique_designation")
                    .filter(|callsign| !callsign.trim().is_empty())
                {
                    value_row(ui, theme, "Callsign", callsign, false);
                }
                if let Some(number) = symbol
                    .text_fields
                    .get("target_number")
                    .filter(|number| !number.trim().is_empty())
                {
                    value_row(ui, theme, "Target number", number, false);
                }
                if let Some(remarks) = symbol
                    .text_fields
                    .get("additional_information")
                    .filter(|remarks| !remarks.trim().is_empty())
                {
                    value_row(ui, theme, "REMARKS", remarks, false);
                }
            }
            Some(Geom::PhosphorIcon(icon)) => {
                if let Some(model) = VehicleModelIdentity::from_icon_identifier(&icon.name) {
                    value_row(ui, theme, "Geometry", "Vehicle model", false);
                    value_row(ui, theme, "Class", model.category.display_name(), false);
                    value_row(ui, theme, "Model", &model.name, false);
                    if let Some(course) = model.course_degrees {
                        value_row(ui, theme, "Heading", &format!("{course}°"), false);
                    }
                } else {
                    value_row(ui, theme, "Geometry", "Icon", false);
                    value_row(ui, theme, "Icon", &icon.name, false);
                    if !icon.label.is_empty() {
                        value_row(ui, theme, "Label", &icon.label, false);
                    }
                }
            }
            Some(Geom::Image(image)) => {
                value_row(ui, theme, "Geometry", "Image", false);
                value_row(ui, theme, "Image", &image.title, false);
                value_row(
                    ui,
                    theme,
                    "Dimensions",
                    &format!("{} × {}", image.width, image.height),
                    true,
                );
            }
            Some(Geom::Milgraphic(graphic)) => {
                value_row(ui, theme, "Geometry", "Military graphic", false);
                copy_row(ui, theme, "SIDC", &format_sidc(&graphic.sidc), true);
                value_row(
                    ui,
                    theme,
                    "Control points",
                    &graphic.control_points.len().to_string(),
                    true,
                );
                for (index, point) in graphic.control_points.iter().enumerate() {
                    copy_row(
                        ui,
                        theme,
                        &format!("Point {}", index + 1),
                        &format_coordinates(coordinate_format, point.lat, point.lon),
                        true,
                    );
                }
            }
            None => value_row(ui, theme, "Geometry", "—", false),
        }

        if let Some((lat, lon)) = coordinates {
            ui.add_space(6.0);
            coordinate_actions(ui, theme, lat, lon, &feature.uid, coordinate_format);
        }
    });

    if let Some(style) = &feature.style {
        ui.add_space(10.0);
        show_style_card(ui, style, theme);
    }
}

pub(super) fn show_style_card(ui: &mut Ui, style: &Style, theme: UiTheme) {
    ComponentLayout::card(ui, theme, |ui| {
        ComponentLayout::section_header(
            ui,
            theme,
            SectionHeader {
                icon: UiIcon::Identification,
                title: "STYLE",
            },
        );
        ui.add_space(8.0);

        color_row(ui, theme, "Color", style.rgba.as_ref());
        value_row(ui, theme, "Stroke", &style.stroke.to_string(), true);
        value_row(ui, theme, "Size", &style.size.to_string(), true);
        detail_row(ui, theme, "Fill enabled", |ui| {
            badge(ui, theme, yes_no(style.fill), style.fill);
        });
        color_row(ui, theme, "Fill color", style.fill_rgba.as_ref());
    });
}

pub(super) fn summary_strip(
    ui: &mut Ui,
    info: &MapObjectInfo,
    sender_callsign: &str,
    theme: UiTheme,
    updated_age: &str,
) {
    let callsign = match &info.payload {
        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => pli.callsign.as_str(),
        MapObjectPayload::Feature(_) => sender_callsign,
    };

    Frame::new()
        .fill(theme.secondary)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(8.0)
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                ui.painter().rect_filled(icon_rect, 8.0, theme.primary_soft);
                ui.painter().rect_stroke(
                    icon_rect,
                    8.0,
                    Stroke::new(1.0, theme.border_active),
                    eframe::egui::StrokeKind::Inside,
                );
                ComponentIcons::paint(ui, icon_rect.center(), UiIcon::UserFocus, theme.text, 16.0);

                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(callsign)
                            .size(14.0)
                            .strong()
                            .color(theme.text),
                    );
                    ui.horizontal_wrapped(|ui| {
                        badge(ui, theme, object_type(&info.payload), true);
                        if info.internal {
                            badge(ui, theme, "MINE", false);
                        }
                        ui.label(
                            RichText::new(format!("Updated {updated_age}"))
                                .size(11.0)
                                .color(theme.text_muted),
                        );
                    });
                });
            });
        });
}
