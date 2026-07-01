use crate::components::UiStateHandle;
use eframe::egui::{
    self, Align, Align2, Area, Color32, ComboBox, DragValue, FontId, Frame, Id, Layout, Margin,
    Order, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, pos2, vec2,
};
use felrax_core::profile::{LocationSource, ProfileStoreHandle, ReportingRate};

#[cfg(target_os = "android")]
use felrax_core::profile::ScreenOrientation;

#[cfg(target_os = "android")]
use felrax_core::util::orientation::set_orientation;

const SETTINGS_PANEL_W: f32 = 430.0;
const HEADER_H: f32 = 76.0;
const FOOTER_H: f32 = 64.0;
const PORTRAIT_HEIGHT_FRACTION: f32 = 0.45;

#[derive(Clone, Copy)]
struct SettingsColors {
    bg: Color32,
    header: Color32,
    card: Color32,
    input: Color32,
    input_hover: Color32,
    border: Color32,
    border_soft: Color32,
    text: Color32,
    text_muted: Color32,
    section: Color32,
    primary: Color32,
    primary_soft: Color32,
    primary_text: Color32,
    danger: Color32,
    danger_bg: Color32,
    danger_border: Color32,
    secondary: Color32,
    secondary_hover: Color32,
}

impl SettingsColors {
    fn v0() -> Self {
        Self {
            bg: Color32::from_rgb(18, 18, 18),
            header: Color32::from_rgb(18, 18, 18),
            card: Color32::from_rgb(23, 23, 23),
            input: Color32::from_rgb(64, 64, 64),
            input_hover: Color32::from_rgb(75, 75, 75),
            border: Color32::from_rgb(54, 54, 54),
            border_soft: Color32::from_rgba_premultiplied(255, 255, 255, 18),
            text: Color32::from_rgb(245, 245, 245),
            text_muted: Color32::from_rgb(161, 161, 170),
            section: Color32::from_rgb(176, 190, 204),
            primary: Color32::from_rgb(235, 236, 238),
            primary_soft: Color32::from_rgb(43, 45, 51),
            primary_text: Color32::from_rgb(18, 18, 18),
            danger: Color32::from_rgb(255, 132, 140),
            danger_bg: Color32::from_rgb(58, 21, 27),
            danger_border: Color32::from_rgb(140, 56, 64),
            secondary: Color32::from_rgb(34, 34, 34),
            secondary_hover: Color32::from_rgb(43, 43, 43),
        }
    }
}

#[derive(Clone, Copy)]
enum SettingsIcon {
    Settings,
    Radio,
    MapPin,
    Check,
    Close,
}

pub struct SettingsPanel {
    menu_state: UiStateHandle,
    profile_store: ProfileStoreHandle,
}

impl SettingsPanel {
    pub fn new(menu_state: UiStateHandle, profile_store: ProfileStoreHandle) -> Self {
        Self {
            menu_state,
            profile_store,
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        if !self.menu_state.read().show_settings {
            return;
        }

        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let colors = SettingsColors::v0();
        let portrait = screen.height() > screen.width();

        let panel_rect = if portrait {
            let height = (screen.height() * PORTRAIT_HEIGHT_FRACTION).clamp(300.0, screen.height());

            Rect::from_min_max(
                pos2(screen.left(), screen.bottom() - height),
                pos2(screen.right(), screen.bottom()),
            )
        } else {
            let width = SETTINGS_PANEL_W.min(screen.width());

            Rect::from_min_max(
                pos2(screen.right() - width, screen.top()),
                pos2(screen.right(), screen.bottom()),
            )
        };

        Area::new(Id::new("settings_panel"))
            .order(Order::Foreground)
            .fixed_pos(panel_rect.min)
            .show(&ctx, |ui| {
                ui.set_min_size(panel_rect.size());
                ui.set_max_size(panel_rect.size());

                Frame::new()
                    .fill(colors.bg)
                    .inner_margin(Margin::same(0))
                    .show(ui, |ui| {
                        ui.set_min_size(panel_rect.size());
                        ui.set_max_size(panel_rect.size());

                        let full = ui.max_rect();

                        if portrait {
                            let handle = Rect::from_center_size(
                                pos2(full.center().x, full.top() + 10.0),
                                vec2(42.0, 4.0),
                            );

                            ui.painter().rect_filled(
                                handle,
                                2.0,
                                Color32::from_rgba_premultiplied(255, 255, 255, 44),
                            );
                        }

                        self.show_main(ui, full, colors);
                    });
            });
    }

    fn show_main(&self, ui: &mut Ui, rect: Rect, colors: SettingsColors) {
        let header_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + HEADER_H));
        let footer_rect = Rect::from_min_max(
            pos2(rect.left(), rect.bottom() - FOOTER_H),
            pos2(rect.right(), rect.bottom()),
        );
        let body_rect = Rect::from_min_max(
            pos2(rect.left(), header_rect.bottom()),
            pos2(rect.right(), footer_rect.top()),
        );

        self.show_header(ui, header_rect, colors);
        self.show_body(ui, body_rect, colors);
        self.show_footer(ui, footer_rect, colors);
    }

    fn show_header(&self, ui: &mut Ui, rect: Rect, colors: SettingsColors) {
        let header_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Min)),
        );

        header_ui.painter().rect_filled(rect, 0.0, colors.header);
        header_ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, colors.border_soft),
        );

        let icon_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 21.0),
            vec2(34.0, 34.0),
        );

        header_ui
            .painter()
            .rect_filled(icon_rect, 8.0, colors.primary_soft);

        header_ui.painter().rect_stroke(
            icon_rect,
            8.0,
            Stroke::new(1.0, colors.border),
            egui::StrokeKind::Inside,
        );

        paint_icon(
            &header_ui,
            icon_rect.center(),
            SettingsIcon::Settings,
            colors.text,
            16.0,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 10.0, rect.top() + 30.0),
            Align2::LEFT_CENTER,
            "Settings",
            FontId::proportional(15.0),
            colors.text,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 10.0, rect.top() + 49.0),
            Align2::LEFT_CENTER,
            "Device & reporting",
            FontId::proportional(12.0),
            colors.text_muted,
        );

        let close_rect = Rect::from_min_size(
            pos2(rect.right() - 94.0, rect.top() + 22.0),
            vec2(78.0, 32.0),
        );

        if danger_button(
            &header_ui,
            close_rect,
            colors,
            "Close",
            Id::new("settings_panel_close"),
        ) {
            self.menu_state.write().show_settings = false;
        }
    }

    fn show_body(&self, ui: &mut Ui, rect: Rect, colors: SettingsColors) {
        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );

        body_ui.painter().rect_filled(rect, 0.0, colors.bg);

        Frame::new()
            .fill(colors.bg)
            .inner_margin(Margin {
                left: 16,
                right: 24,
                top: 18,
                bottom: 18,
            })
            .show(&mut body_ui, |ui| {
                let body_width = (rect.width() - 40.0).max(0.0);

                ui.set_min_width(body_width);
                ui.set_max_width(body_width);

                ScrollArea::vertical()
                    .id_salt("settings_panel_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        let mut changed = false;
                        let profile_handle = self.profile_store.profile();
                        let mut profile = profile_handle.write();

                        card(ui, colors, |ui| {
                            section_header(ui, colors, SettingsIcon::Radio, "DEVICE");
                            ui.add_space(14.0);

                            ui.label(
                                RichText::new("Callsign")
                                    .size(12.0)
                                    .color(colors.text_muted),
                            );

                            ui.add_space(6.0);

                            changed |= text_input(
                                ui,
                                colors,
                                "settings.callsign",
                                &mut profile.identity.callsign,
                                "e.g. Echo18",
                            );
                        });

                        ui.add_space(18.0);

                        card(ui, colors, |ui| {
                            section_header(ui, colors, SettingsIcon::MapPin, "LOCATION REPORTING");
                            ui.add_space(14.0);

                            changed |= enabled_toggle(
                                ui,
                                colors,
                                "Enabled",
                                &mut profile.settings.location_enabled,
                            );

                            ui.add_space(16.0);

                            let enabled = profile.settings.location_enabled;

                            ui.add_enabled_ui(enabled, |ui| {
                                let before_source = profile.settings.location_source;

                                select_row(ui, colors, "Source", |ui| {
                                    styled_combo(
                                        ui,
                                        "settings.source",
                                        profile.settings.location_source.label(),
                                        colors,
                                        |ui| {
                                            ui.selectable_value(
                                                &mut profile.settings.location_source,
                                                LocationSource::Auto,
                                                LocationSource::Auto.label(),
                                            );

                                            ui.selectable_value(
                                                &mut profile.settings.location_source,
                                                LocationSource::GpsOnly,
                                                LocationSource::GpsOnly.label(),
                                            );

                                            ui.selectable_value(
                                                &mut profile.settings.location_source,
                                                LocationSource::NetworkOnly,
                                                LocationSource::NetworkOnly.label(),
                                            );
                                        },
                                    );
                                });

                                if profile.settings.location_source != before_source {
                                    changed = true;
                                }

                                ui.add_space(12.0);

                                let before_rate = profile.settings.reporting_rate;

                                select_row(ui, colors, "Rate", |ui| {
                                    styled_combo(
                                        ui,
                                        "settings.rate",
                                        profile.settings.reporting_rate.label(),
                                        colors,
                                        |ui| {
                                            for &rate in ReportingRate::ALL {
                                                ui.selectable_value(
                                                    &mut profile.settings.reporting_rate,
                                                    rate,
                                                    rate.label(),
                                                );
                                            }
                                        },
                                    );
                                });

                                if profile.settings.reporting_rate != before_rate {
                                    changed = true;
                                }

                                if profile.settings.reporting_rate == ReportingRate::Manual {
                                    ui.add_space(12.0);

                                    select_row(ui, colors, "Interval", |ui| {
                                        let response = ui.add_sized(
                                            [180.0, 34.0],
                                            DragValue::new(
                                                &mut profile.settings.manual_interval_seconds,
                                            )
                                            .range(5..=3600)
                                            .speed(1.0)
                                            .suffix(" s"),
                                        );

                                        if response.changed() {
                                            changed = true;
                                        }
                                    });
                                }
                            });
                        });

                        #[cfg(target_os = "android")]
                        {
                            ui.add_space(18.0);

                            card(ui, colors, |ui| {
                                section_header(ui, colors, SettingsIcon::Settings, "DISPLAY");
                                ui.add_space(14.0);

                                let before = profile.settings.screen_orientation;

                                select_row(ui, colors, "Orientation", |ui| {
                                    styled_combo(
                                        ui,
                                        "settings.orientation",
                                        profile.settings.screen_orientation.label(),
                                        colors,
                                        |ui| {
                                            ui.selectable_value(
                                                &mut profile.settings.screen_orientation,
                                                ScreenOrientation::Auto,
                                                ScreenOrientation::Auto.label(),
                                            );

                                            ui.selectable_value(
                                                &mut profile.settings.screen_orientation,
                                                ScreenOrientation::Landscape,
                                                ScreenOrientation::Landscape.label(),
                                            );

                                            ui.selectable_value(
                                                &mut profile.settings.screen_orientation,
                                                ScreenOrientation::Portrait,
                                                ScreenOrientation::Portrait.label(),
                                            );
                                        },
                                    );
                                });

                                if profile.settings.screen_orientation != before {
                                    changed = true;
                                    set_orientation(profile.settings.screen_orientation);
                                }
                            });
                        }

                        if changed {
                            drop(profile);
                            self.profile_store.save();
                        }
                    });
            });
    }

    fn show_footer(&self, ui: &mut Ui, rect: Rect, colors: SettingsColors) {
        let footer_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Center)),
        );

        footer_ui.painter().rect_filled(rect, 0.0, colors.header);
        footer_ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, colors.border_soft),
        );

        let reset_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 14.0),
            vec2(82.0, 36.0),
        );

        if secondary_button(
            &footer_ui,
            reset_rect,
            colors,
            "Reset",
            Id::new("settings_panel_reset"),
        ) {
            let profile_handle = self.profile_store.profile();
            let mut profile = profile_handle.write();

            profile.settings.location_enabled = true;
            profile.settings.location_source = LocationSource::Auto;
            profile.settings.reporting_rate = ReportingRate::Default;
            profile.settings.manual_interval_seconds = 30;

            #[cfg(target_os = "android")]
            {
                profile.settings.screen_orientation = ScreenOrientation::Auto;
                set_orientation(ScreenOrientation::Auto);
            }

            drop(profile);
            self.profile_store.save();
        }

        let save_rect = Rect::from_min_size(
            pos2(rect.right() - 104.0, rect.top() + 14.0),
            vec2(88.0, 36.0),
        );

        if primary_button(
            &footer_ui,
            save_rect,
            colors,
            "Save",
            Id::new("settings_panel_save"),
        ) {
            self.profile_store.save();
            self.menu_state.write().show_settings = false;
        }
    }
}

fn card(ui: &mut Ui, colors: SettingsColors, add_contents: impl FnOnce(&mut Ui)) {
    let outer_width = ui.available_width();

    Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(10.0)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width((outer_width - 32.0).max(0.0));
            ui.set_max_width((outer_width - 32.0).max(0.0));

            add_contents(ui);
        });
}

fn section_header(ui: &mut Ui, colors: SettingsColors, icon: SettingsIcon, title: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());

        paint_icon(ui, rect.center(), icon, colors.text_muted, 14.0);

        ui.add_space(4.0);

        ui.label(
            RichText::new(title)
                .size(12.0)
                .strong()
                .color(colors.section),
        );
    });
}

fn select_row(
    ui: &mut Ui,
    colors: SettingsColors,
    label: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.set_min_height(38.0);

        ui.add_sized(
            [82.0, 22.0],
            egui::Label::new(RichText::new(label).size(14.0).color(colors.text_muted)),
        );

        add_contents(ui);
    });
}

fn text_input(
    ui: &mut Ui,
    colors: SettingsColors,
    id: &'static str,
    value: &mut String,
    hint: &str,
) -> bool {
    let mut changed = false;

    ui.scope(|ui| {
        let style = ui.style_mut();

        style.visuals.extreme_bg_color = colors.input;
        style.visuals.widgets.inactive.bg_fill = colors.input;
        style.visuals.widgets.hovered.bg_fill = colors.input_hover;
        style.visuals.widgets.active.bg_fill = colors.input_hover;
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, colors.border);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, colors.border);

        let response = ui.add_sized(
            [ui.available_width(), 38.0],
            TextEdit::singleline(value)
                .id_source(id)
                .hint_text(RichText::new(hint).color(colors.text_muted))
                .text_color(colors.text)
                .frame(
                    Frame::new()
                        .fill(colors.input)
                        .stroke(Stroke::new(1.0, colors.border))
                        .corner_radius(7.0)
                        .inner_margin(Margin::symmetric(10, 7)),
                ),
        );

        changed |= response.changed();
    });

    changed
}

fn styled_combo(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    selected_text: &str,
    colors: SettingsColors,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.scope(|ui| {
        let style = ui.style_mut();

        style.spacing.interact_size.y = 36.0;
        style.visuals.widgets.inactive.bg_fill = colors.input;
        style.visuals.widgets.hovered.bg_fill = colors.input_hover;
        style.visuals.widgets.active.bg_fill = colors.input_hover;

        style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, colors.text);
        style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, colors.text);
        style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, colors.text);

        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, colors.border);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, colors.border);

        ComboBox::from_id_salt(id)
            .selected_text(RichText::new(selected_text).color(colors.text).size(14.0))
            .width(180.0)
            .show_ui(ui, add_contents);
    });
}

fn enabled_toggle(ui: &mut Ui, colors: SettingsColors, label: &str, value: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());

    let box_rect = Rect::from_min_size(pos2(rect.left(), rect.center().y - 10.0), vec2(20.0, 20.0));

    let fill = if *value { colors.primary } else { colors.input };
    let stroke = if *value {
        Stroke::new(1.0, colors.primary)
    } else {
        Stroke::new(1.0, colors.border)
    };

    ui.painter().rect_filled(box_rect, 5.0, fill);
    ui.painter()
        .rect_stroke(box_rect, 5.0, stroke, egui::StrokeKind::Inside);

    if *value {
        paint_icon(
            ui,
            box_rect.center(),
            SettingsIcon::Check,
            colors.primary_text,
            13.0,
        );
    }

    ui.painter().text(
        pos2(box_rect.right() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        colors.text,
    );

    ui.painter().text(
        pos2(rect.right(), rect.center().y),
        Align2::RIGHT_CENTER,
        if *value { "On" } else { "Off" },
        FontId::proportional(12.0),
        colors.text_muted,
    );

    if response.clicked() {
        *value = !*value;
        return true;
    }

    false
}

fn danger_button(ui: &Ui, rect: Rect, colors: SettingsColors, label: &str, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        Color32::from_rgb(72, 28, 34)
    } else {
        colors.danger_bg
    };

    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, colors.danger_border),
        egui::StrokeKind::Inside,
    );

    paint_icon(
        ui,
        pos2(rect.left() + 17.0, rect.center().y),
        SettingsIcon::Close,
        colors.danger,
        12.0,
    );

    ui.painter().text(
        pos2(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        colors.danger,
    );

    response.clicked()
}

fn secondary_button(ui: &Ui, rect: Rect, colors: SettingsColors, label: &str, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        colors.secondary_hover
    } else {
        colors.secondary
    };

    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, colors.border),
        egui::StrokeKind::Inside,
    );

    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(14.0),
        colors.text,
    );

    response.clicked()
}

fn primary_button(ui: &Ui, rect: Rect, colors: SettingsColors, label: &str, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        Color32::from_rgb(250, 250, 252)
    } else {
        colors.primary
    };

    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().text(
        pos2(rect.left() + 21.0, rect.center().y),
        Align2::CENTER_CENTER,
        "✓",
        FontId::proportional(13.0),
        colors.primary_text,
    );

    ui.painter().text(
        pos2(rect.left() + 39.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        colors.primary_text,
    );

    response.clicked()
}

fn paint_icon(ui: &Ui, center: egui::Pos2, icon: SettingsIcon, color: Color32, size: f32) {
    let painter = ui.painter();
    let stroke = Stroke::new(1.6, color);
    let s = size * 0.5;

    match icon {
        SettingsIcon::Settings => {
            painter.circle_stroke(center, s * 0.52, stroke);

            for i in 0..6 {
                let a = i as f32 * std::f32::consts::TAU / 6.0;
                let inner = pos2(center.x + a.cos() * s * 0.72, center.y + a.sin() * s * 0.72);
                let outer = pos2(center.x + a.cos() * s, center.y + a.sin() * s);

                painter.line_segment([inner, outer], stroke);
            }

            painter.circle_filled(center, 1.5, color);
        }

        SettingsIcon::Radio => {
            painter.circle_stroke(center, s * 0.62, stroke);
            painter.line_segment(
                [
                    pos2(center.x - s * 0.7, center.y + s * 0.8),
                    pos2(center.x + s * 0.7, center.y + s * 0.8),
                ],
                stroke,
            );
            painter.circle_filled(center, 1.5, color);
        }

        SettingsIcon::MapPin => {
            painter.circle_stroke(pos2(center.x, center.y - s * 0.25), s * 0.38, stroke);
            painter.circle_filled(pos2(center.x, center.y - s * 0.25), 1.2, color);

            painter.line_segment(
                [
                    pos2(center.x, center.y + s * 0.1),
                    pos2(center.x, center.y + s * 0.9),
                ],
                stroke,
            );
        }

        SettingsIcon::Check => {
            painter.line_segment(
                [
                    pos2(center.x - s * 0.55, center.y),
                    pos2(center.x - s * 0.15, center.y + s * 0.42),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x - s * 0.15, center.y + s * 0.42),
                    pos2(center.x + s * 0.62, center.y - s * 0.45),
                ],
                stroke,
            );
        }

        SettingsIcon::Close => {
            painter.line_segment(
                [
                    pos2(center.x - s * 0.55, center.y - s * 0.55),
                    pos2(center.x + s * 0.55, center.y + s * 0.55),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x + s * 0.55, center.y - s * 0.55),
                    pos2(center.x - s * 0.55, center.y + s * 0.55),
                ],
                stroke,
            );
        }
    }
}
