use crate::ui::{
    components::{
        ButtonContent, ButtonVariant, ComponentButtons, ComponentIcons, ComponentLayout,
        PanelShell, SectionHeader, UiIcon, UiTheme,
    },
    format::{format_sidc, short_object_id},
    state::{Panel, UiStateHandle},
};
use eframe::egui::{
    Color32, FontFamily, FontId, Frame, Id, Label, Margin, RichText, Sense, Stroke, Ui, Vec2, vec2,
};
use felrax_core::group::GroupId;
use felrax_core::{
    felrax_message::{Rgba, Style, feature::Geom},
    group::UNSET,
    map::{MapObjectInfo, MapObjectInfoStore, MapObjectPayload},
    runtime::RuntimeHandle,
    time::{format_device_last_report, format_timestamp_local},
};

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

    pub fn close(&mut self) {
        self.active_uid = None;
        self.menu_state.write().close_panel(Panel::ObjectInfo);
    }

    pub fn active_uid(&self) -> Option<&str> {
        self.menu_state
            .read()
            .is_open(Panel::ObjectInfo)
            .then(|| self.active_uid.as_deref())
            .flatten()
    }

    pub fn show(&mut self, ui: &mut Ui, runtime: &RuntimeHandle) {
        if !self.menu_state.read().is_open(Panel::ObjectInfo) {
            return;
        }

        let Some(uid) = self.active_uid.clone() else {
            self.menu_state.write().close_panel(Panel::ObjectInfo);
            return;
        };

        let (group_names, own_uid, own_callsign) = {
            let profile = runtime.profile();
            let profile = profile.read();
            (
                profile
                    .groups
                    .entries
                    .values()
                    .map(|group| (group.id, group.name.clone()))
                    .collect::<Vec<_>>(),
                profile.identity.uid.clone(),
                profile.identity.callsign.clone(),
            )
        };
        let (info, sender_callsign) = {
            let state = runtime.map_state();
            let state = state.read();
            let objects = state.object_info.read();
            let info = objects.get(&uid).cloned();
            let sender_callsign = info
                .as_ref()
                .map(|info| resolve_sender_callsign(info, &objects, &own_uid, &own_callsign));
            (info, sender_callsign)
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
                Some(info) => show_object_info(
                    ui,
                    info,
                    sender_callsign.as_deref().unwrap_or("Unknown sender"),
                    &group_names,
                    theme,
                ),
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
    sender_callsign: &str,
    group_names: &[(GroupId, String)],
    theme: UiTheme,
) {
    let (updated_age, repaint_after) = format_device_last_report(info.updated_at);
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
        if info.internal
            && info.groups.is_empty()
            && matches!(info.payload, MapObjectPayload::Feature(_))
        {
            detail_row(ui, theme, "Delivery", |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    ComponentIcons::paint(
                        ui,
                        icon_rect.center(),
                        UiIcon::CloudOff,
                        theme.danger,
                        15.0,
                    );
                    ui.label(
                        RichText::new("Mine · Not sent to any group")
                            .size(12.0)
                            .strong()
                            .color(theme.danger),
                    );
                });
            });
        }
        detail_row(ui, theme, "Groups", |ui| {
            group_chips(ui, theme, &info.groups, group_names);
        });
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
        MapObjectPayload::Feature(feature) => show_feature_card(ui, feature, theme),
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
                ui.add_space(5.0);

                value_row(ui, theme, "Callsign", &pli.callsign, false);
                if let Some(pos) = &pli.pos {
                    copy_row(ui, theme, "Latitude", &format!("{:.7}", pos.lat), true);
                    copy_row(ui, theme, "Longitude", &format!("{:.7}", pos.lon), true);
                    value_row(
                        ui,
                        theme,
                        "PLI timestamp",
                        &format_timestamp_local(pli.ts),
                        true,
                    );
                    value_row(ui, theme, "Last report", &last_report, false);
                    ui.add_space(6.0);
                    coordinate_actions(ui, theme, pos.lat, pos.lon, &info.object_id);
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
        super::map_objects::paint_object_preview(ui, theme, rect, info, true);
    });
}

fn show_feature_card(ui: &mut Ui, feature: &felrax_core::felrax_message::Feature, theme: UiTheme) {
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
                copy_row(ui, theme, "SIDC", &format_sidc(&symbol.sidc), true);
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
                        &format!("{:.7}, {:.7}", point.lat, point.lon),
                        true,
                    );
                }
            }
            None => value_row(ui, theme, "Geometry", "—", false),
        }

        if let Some((lat, lon)) = coordinates {
            ui.add_space(6.0);
            coordinate_actions(ui, theme, lat, lon, &feature.uid);
        }
    });

    if let Some(style) = &feature.style {
        ui.add_space(10.0);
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

fn summary_strip(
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

fn detail_row(ui: &mut Ui, theme: UiTheme, label: &str, add_value: impl FnOnce(&mut Ui)) {
    let compact = ui.available_width() < 360.0;
    Frame::new()
        .inner_margin(Margin::symmetric(4, 3))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if compact {
                ui.vertical(|ui| {
                    ui.label(RichText::new(label).size(11.0).color(theme.text_muted));
                    ui.add_space(1.0);
                    ui.set_width(ui.available_width());
                    add_value(ui);
                });
            } else {
                ui.horizontal(|ui| {
                    let label_width = (ui.available_width() * 0.31).clamp(92.0, 136.0);
                    ui.add_sized(
                        [label_width, 22.0],
                        Label::new(RichText::new(label).size(12.0).color(theme.text_muted)),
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
        let mut text = RichText::new(value).size(12.0).color(theme.text);
        if mono {
            text = text.font(FontId::new(11.0, FontFamily::Monospace));
        }
        ui.add(Label::new(text).wrap());
    });
}

fn copy_row(ui: &mut Ui, theme: UiTheme, label: &str, value: &str, mono: bool) {
    copy_row_display(ui, theme, label, value, value, mono);
}

fn copy_row_display(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    display_value: &str,
    copy_value: &str,
    mono: bool,
) {
    detail_row(ui, theme, label, |ui| {
        ui.horizontal(|ui| {
            let copy_id = Id::new(("copy_info_value", label, copy_value));
            let copied = copy_feedback_active(ui, copy_id);
            let feedback_width = if copied { 48.0 } else { 0.0 };
            let value_width = (ui.available_width() - feedback_width - 34.0).max(40.0);
            let mut text = RichText::new(display_value).size(12.0).color(theme.text);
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
                ui.ctx().copy_text(copy_value.to_owned());
                mark_copied(ui, copy_id);
            }
        });
    });
}

fn group_chips(ui: &mut Ui, theme: UiTheme, groups: &[GroupId], names: &[(GroupId, String)]) {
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
                    ui.label(RichText::new(name).size(11.0).color(theme.text));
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

fn coordinate_actions(ui: &mut Ui, theme: UiTheme, lat: f64, lon: f64, uid: &str) {
    let available_width = ui.available_width();
    let copy_id = Id::new(("copy_coordinates", uid));
    let copied = copy_feedback_active(ui, copy_id);
    let (copy_rect, _) = ui.allocate_exact_size(vec2(available_width, 38.0), Sense::hover());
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

fn resolve_sender_callsign(
    info: &MapObjectInfo,
    objects: &MapObjectInfoStore,
    own_uid: &str,
    own_callsign: &str,
) -> String {
    if info.sender_uid == own_uid || info.internal {
        return own_callsign.to_owned();
    }
    if let MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) = &info.payload
        && !pli.callsign.is_empty()
    {
        return pli.callsign.clone();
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
        .unwrap_or_else(|| "Unknown sender".to_owned())
}

fn group_name(id: GroupId, names: &[(GroupId, String)]) -> String {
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
        format!("{bytes}B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1}KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1}MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
