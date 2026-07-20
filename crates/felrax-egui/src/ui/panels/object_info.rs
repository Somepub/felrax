#[cfg(target_os = "android")]
use crate::ui::components::DEFAULT_LANDSCAPE_WIDTH_FRACTION;
#[cfg(not(target_os = "android"))]
use crate::ui::components::DEFAULT_PANEL_W;
use crate::ui::{
    components::{
        ButtonContent, ButtonVariant, ComponentButtons, ComponentIcons, ComponentLayout,
        DEFAULT_PORTRAIT_HEIGHT_FRACTION, PanelShell, SectionHeader, UiIcon, UiTheme,
    },
    state::{Panel, UiStateHandle},
};
use eframe::egui::{
    Color32, FontFamily, FontId, Frame, Id, Label, Margin, RichText, Sense, Stroke, Ui, Vec2, vec2,
};
use felrax_core::{
    felrax_message::{Rgba, Style, feature::Geom},
    group::UNSET,
    map::{MapObjectInfo, MapObjectPayload},
    runtime::RuntimeHandle,
    time::{format_device_last_report, format_timestamp_utc},
};
use galileo_types::{
    cartesian::Point2,
    geo::{NewGeoPoint as _, impls::GeoPoint2d},
};
use std::time::Duration;

pub struct ObjectInfoPanel {
    menu_state: UiStateHandle,
    active_uid: Option<String>,
}

impl ObjectInfoPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            menu_state,
            active_uid: None,
        }
    }

    pub fn open(&mut self, uid: String) {
        self.active_uid = Some(uid);
        self.menu_state.write().open_panel(Panel::ObjectInfo);
    }

    pub fn show(&mut self, ui: &mut Ui, runtime: &RuntimeHandle) {
        if !self.menu_state.read().is_open(Panel::ObjectInfo) {
            return;
        }

        let Some(uid) = self.active_uid.clone() else {
            self.menu_state.write().close_panel(Panel::ObjectInfo);
            return;
        };

        let info = {
            let state = runtime.map_state();
            let state = state.read();
            let info = state.object_info.read().get(&uid).cloned();
            info
        };
        let group_names = {
            let profile = runtime.profile();
            let profile = profile.read();
            profile
                .groups
                .entries
                .values()
                .map(|group| (group.id, group.name.clone()))
                .collect::<Vec<_>>()
        };

        let subtitle = info
            .as_ref()
            .map(|info| match &info.payload {
                MapObjectPayload::Feature(_) => "Feature details",
                MapObjectPayload::Pli(_) => "PLI details",
                MapObjectPayload::SelfMarker(_) => "Self-marker details",
            })
            .unwrap_or("Metadata unavailable");

        let response = PanelShell::new("object_info_panel")
            .title("Object information")
            .subtitle(subtitle)
            .icon(UiIcon::Info)
            .show(ui, |ui, theme| match info.as_ref() {
                Some(info) => show_object_info(ui, info, &group_names, theme, runtime),
                None => {
                    ui.label(format!("No metadata is available for object {uid}."));
                }
            });

        if response.close_clicked {
            self.menu_state.write().close_panel(Panel::ObjectInfo);
            self.active_uid = None;
        }
    }
}

fn show_object_info(
    ui: &mut Ui,
    info: &MapObjectInfo,
    group_names: &[(u32, String)],
    theme: UiTheme,
    runtime: &RuntimeHandle,
) {
    let (updated_age, repaint_after) = format_device_last_report(info.updated_at);
    ui.ctx().request_repaint_after(repaint_after);

    summary_strip(ui, info, theme, &updated_age);
    ui.add_space(16.0);

    ComponentLayout::card(ui, theme, |ui| {
        ComponentLayout::section_header(
            ui,
            theme,
            SectionHeader {
                icon: UiIcon::Identification,
                title: "IDENTITY",
            },
        );
        ui.add_space(8.0);

        copy_row(ui, theme, "Object ID", &info.object_id, true);
        value_row(ui, theme, "Type", object_type(&info.payload), false);
        copy_row(
            ui,
            theme,
            "Sender",
            &if info.internal {
                format!("Self ({})", info.sender_uid)
            } else {
                info.sender_uid.clone()
            },
            true,
        );
        detail_row(ui, theme, "Internal / mine", |ui| {
            badge(ui, theme, yes_no(info.internal), info.internal);
        });
        detail_row(ui, theme, "Groups", |ui| {
            group_chips(ui, theme, &info.groups, group_names);
        });
        value_row(
            ui,
            theme,
            "Created",
            &format_timestamp_utc(info.created_at),
            true,
        );
        value_row(
            ui,
            theme,
            "Updated",
            &format_timestamp_utc(info.updated_at),
            true,
        );
        value_row(
            ui,
            theme,
            "Protobuf payload",
            &format_bytes(info.encoded_size),
            true,
        );
    });

    ui.add_space(16.0);

    match &info.payload {
        MapObjectPayload::Feature(feature) => show_feature_card(ui, feature, theme, runtime),
        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => {
            let (last_report, repaint_after) = format_device_last_report(pli.ts);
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
                ui.add_space(8.0);

                value_row(ui, theme, "Callsign", &pli.callsign, false);
                if let Some(pos) = &pli.pos {
                    copy_row(ui, theme, "Latitude", &format!("{:.7}", pos.lat), true);
                    copy_row(ui, theme, "Longitude", &format!("{:.7}", pos.lon), true);
                    value_row(
                        ui,
                        theme,
                        "PLI timestamp",
                        &format_timestamp_utc(pli.ts),
                        true,
                    );
                    value_row(ui, theme, "Last report", &last_report, false);
                    ui.add_space(10.0);
                    coordinate_actions(ui, theme, runtime, pos.lat, pos.lon, &info.object_id);
                } else {
                    value_row(ui, theme, "Coordinates", "—", false);
                }
            });
        }
    }
}

fn show_feature_card(
    ui: &mut Ui,
    feature: &felrax_core::felrax_message::Feature,
    theme: UiTheme,
    runtime: &RuntimeHandle,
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
        ui.add_space(8.0);

        let coordinates = feature.pos.as_ref().map(|pos| (pos.lat, pos.lon));

        if let Some(pos) = &feature.pos {
            copy_row(ui, theme, "Latitude", &format!("{:.7}", pos.lat), true);
            copy_row(ui, theme, "Longitude", &format!("{:.7}", pos.lon), true);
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
            Some(Geom::Text(text)) => {
                value_row(ui, theme, "Geometry", "Text", false);
                value_row(ui, theme, "Text", &text.value, false);
            }
            Some(Geom::Milsymbol(symbol)) => {
                value_row(ui, theme, "Geometry", "Military symbol", false);
                copy_row(ui, theme, "SIDC", &symbol.sidc, true);
                value_row(ui, theme, "Standard", &symbol.standard.to_string(), true);
            }
            Some(Geom::Milgraphic(graphic)) => {
                value_row(ui, theme, "Geometry", "Military graphic", false);
                copy_row(ui, theme, "SIDC", &graphic.sidc, true);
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
                        &format!("{:.7}, {:.7}", point.lat, point.lon),
                        true,
                    );
                }
            }
            None => value_row(ui, theme, "Geometry", "—", false),
        }

        if let Some((lat, lon)) = coordinates {
            ui.add_space(10.0);
            coordinate_actions(ui, theme, runtime, lat, lon, &feature.uid);
        }
    });

    if let Some(style) = &feature.style {
        ui.add_space(16.0);
        show_style_card(ui, style, theme);
    }
}

fn show_style_card(ui: &mut Ui, style: &Style, theme: UiTheme) {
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

fn summary_strip(ui: &mut Ui, info: &MapObjectInfo, theme: UiTheme, updated_age: &str) {
    let callsign = match &info.payload {
        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => pli.callsign.as_str(),
        MapObjectPayload::Feature(_) => object_type(&info.payload),
    };

    Frame::new()
        .fill(theme.secondary)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(8.0)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                ui.painter().rect_filled(icon_rect, 8.0, theme.primary_soft);
                ui.painter().rect_stroke(
                    icon_rect,
                    8.0,
                    Stroke::new(1.0, theme.border_active),
                    eframe::egui::StrokeKind::Inside,
                );
                ComponentIcons::paint(ui, icon_rect.center(), UiIcon::UserFocus, theme.text, 20.0);

                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(callsign)
                            .size(16.0)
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

fn detail_row(ui: &mut Ui, theme: UiTheme, label: &str, add_value: impl FnOnce(&mut Ui)) {
    let compact = ui.available_width() < 360.0;
    Frame::new()
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if compact {
                ui.vertical(|ui| {
                    ui.label(RichText::new(label).size(12.0).color(theme.text_muted));
                    ui.add_space(2.0);
                    ui.set_width(ui.available_width());
                    add_value(ui);
                });
            } else {
                ui.horizontal(|ui| {
                    let label_width = (ui.available_width() * 0.34).clamp(105.0, 152.0);
                    ui.add_sized(
                        [label_width, 22.0],
                        Label::new(RichText::new(label).size(13.0).color(theme.text_muted)),
                    );
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        add_value(ui);
                    });
                });
            }
        });
}

fn value_row(ui: &mut Ui, theme: UiTheme, label: &str, value: &str, mono: bool) {
    detail_row(ui, theme, label, |ui| {
        let mut text = RichText::new(value).size(13.0).color(theme.text);
        if mono {
            text = text.font(FontId::new(13.0, FontFamily::Monospace));
        }
        ui.add(Label::new(text).wrap());
    });
}

fn copy_row(ui: &mut Ui, theme: UiTheme, label: &str, value: &str, mono: bool) {
    detail_row(ui, theme, label, |ui| {
        ui.horizontal(|ui| {
            let copy_id = Id::new(("copy_info_value", label, value));
            let copied = copy_feedback_active(ui, copy_id);
            let feedback_width = if copied { 48.0 } else { 0.0 };
            let value_width = (ui.available_width() - feedback_width - 34.0).max(40.0);
            let mut text = RichText::new(value).size(13.0).color(theme.text);
            if mono {
                text = text.font(FontId::new(13.0, FontFamily::Monospace));
            }
            ui.vertical(|ui| {
                ui.set_min_width(value_width);
                ui.set_max_width(value_width);
                ui.add(Label::new(text).wrap());
            });
            if copied {
                ui.label(
                    RichText::new("Copied")
                        .size(10.0)
                        .strong()
                        .color(theme.accent_green),
                );
            }
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
            if ComponentButtons::icon_button(
                ui,
                rect,
                theme,
                if copied { UiIcon::Check } else { UiIcon::Copy },
                copy_id,
            ) {
                ui.ctx().copy_text(value.to_owned());
                mark_copied(ui, copy_id);
            }
        });
    });
}

fn group_chips(ui: &mut Ui, theme: UiTheme, groups: &[u32], names: &[(u32, String)]) {
    if groups.is_empty() {
        ui.label(RichText::new("None").size(13.0).color(theme.text));
        return;
    }

    ui.horizontal_wrapped(|ui| {
        for id in groups {
            let name = group_name(*id, names);
            Frame::new()
                .fill(theme.secondary)
                .stroke(Stroke::new(1.0, theme.border))
                .corner_radius(5.0)
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).size(11.0).color(theme.text));
                        ui.label(
                            RichText::new(id.to_string())
                                .font(FontId::new(10.0, FontFamily::Monospace))
                                .color(theme.text_muted),
                        );
                    });
                });
        }
    });
}

fn badge(ui: &mut Ui, theme: UiTheme, text: &str, primary: bool) {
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
                    .size(10.0)
                    .strong()
                    .color(if primary {
                        theme.text
                    } else {
                        theme.text_muted
                    }),
            );
        });
}

fn coordinate_actions(
    ui: &mut Ui,
    theme: UiTheme,
    runtime: &RuntimeHandle,
    lat: f64,
    lon: f64,
    uid: &str,
) {
    let spacing = 8.0;
    let available_width = ui.available_width();
    let copy_button = |ui: &mut Ui, width| {
        let copy_id = Id::new(("copy_coordinates", uid));
        let copied = copy_feedback_active(ui, copy_id);
        let (copy_rect, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
        if ComponentButtons::button(
            ui,
            copy_rect,
            theme,
            if copied { "Copied" } else { "Copy coordinates" },
            copy_id,
            ButtonVariant::Secondary,
            ButtonContent::IconLeading(if copied { UiIcon::Check } else { UiIcon::Copy }),
            true,
        ) {
            ui.ctx().copy_text(format!("{lat:.7}, {lon:.7}"));
            mark_copied(ui, copy_id);
        }
    };

    let center_button = |ui: &mut Ui, width| {
        let (center_rect, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
        if ComponentButtons::button(
            ui,
            center_rect,
            theme,
            "Center on map",
            Id::new(("center_object", uid)),
            ButtonVariant::Primary,
            ButtonContent::IconLeading(UiIcon::Crosshair),
            true,
        ) {
            let map_handle = runtime.map();
            let mut map = map_handle.write();
            let centered = map
                .view()
                .clone()
                .with_position(&GeoPoint2d::latlon(lat, lon));
            let size = centered.size();
            let view_center = Point2::new(size.half_width(), size.half_height());
            let visible_center = visible_map_center(size.width(), size.height());
            let target = match (
                centered.screen_to_map(view_center),
                centered.screen_to_map(visible_center),
            ) {
                (Some(from), Some(to)) => centered.translate(to - from),
                _ => centered,
            };
            map.animate_to(target, Duration::from_millis(350));
            map.redraw();
        }
    };

    if available_width < 248.0 {
        copy_button(ui, available_width);
        ui.add_space(spacing);
        center_button(ui, available_width);
    } else {
        let button_width = (available_width - spacing) * 0.5;
        ui.horizontal(|ui| {
            copy_button(ui, button_width);
            ui.add_space(spacing);
            center_button(ui, button_width);
        });
    }
}

fn visible_map_center(width: f64, height: f64) -> Point2 {
    if height > width {
        return Point2::new(
            width * 0.5,
            height * (1.0 - DEFAULT_PORTRAIT_HEIGHT_FRACTION as f64) * 0.5,
        );
    }

    #[cfg(target_os = "android")]
    let visible_width = width * (1.0 - DEFAULT_LANDSCAPE_WIDTH_FRACTION as f64);
    #[cfg(not(target_os = "android"))]
    let visible_width = (width - (DEFAULT_PANEL_W as f64).min(width)).max(0.0);

    Point2::new(visible_width * 0.5, height * 0.5)
}

fn copy_feedback_active(ui: &Ui, id: Id) -> bool {
    let now = ui.input(|input| input.time);
    let until = ui.ctx().data(|data| data.get_temp::<f64>(id));
    let active = until.is_some_and(|until| until > now);
    if active {
        ui.ctx().request_repaint();
    }
    active
}

fn mark_copied(ui: &Ui, id: Id) {
    let until = ui.input(|input| input.time) + 1.5;
    ui.ctx().data_mut(|data| data.insert_temp(id, until));
    ui.ctx().request_repaint();
}

fn color_row(ui: &mut Ui, theme: UiTheme, label: &str, rgba: Option<&Rgba>) {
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

fn object_type(payload: &MapObjectPayload) -> &'static str {
    match payload {
        MapObjectPayload::Feature(_) => "Feature",
        MapObjectPayload::Pli(_) => "PLI",
        MapObjectPayload::SelfMarker(_) => "Self marker",
    }
}

fn group_name(id: u32, names: &[(u32, String)]) -> String {
    if id == UNSET {
        return "Unset / direct".to_owned();
    }

    names
        .iter()
        .find(|(group_id, _)| *group_id == id)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| "Unknown".to_owned())
}

fn yes_no(value: bool) -> &'static str {
    if value { "Yes" } else { "No" }
}

fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
