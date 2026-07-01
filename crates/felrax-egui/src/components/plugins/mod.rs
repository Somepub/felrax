use crate::{components::UiStateHandle, storage::AppStorage};
use eframe::egui::{
    self, Align, Align2, Area, Color32, FontId, Frame, Id, Layout, Margin, Order, Rect, RichText,
    ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use felrax_core::platform::extensions::{Extension, ExtensionManager};

const PLUGINS_PANEL_W: f32 = 572.0;
const HEADER_H: f32 = 54.0;
const TOOLBAR_H: f32 = 50.0;
const PORTRAIT_HEIGHT_FRACTION: f32 = 0.45;

#[derive(Clone, Copy)]
struct PluginColors {
    bg: Color32,
    header: Color32,
    card: Color32,
    card_hover: Color32,
    card_active: Color32,
    chip: Color32,
    input: Color32,
    border: Color32,
    border_active: Color32,
    border_soft: Color32,
    text: Color32,
    text_muted: Color32,
    primary: Color32,
    primary_text: Color32,
    secondary: Color32,
    secondary_hover: Color32,
    danger: Color32,
}

impl PluginColors {
    fn v0() -> Self {
        Self {
            bg: Color32::from_rgb(18, 18, 18),
            header: Color32::from_rgb(18, 18, 18),
            card: Color32::from_rgb(23, 23, 23),
            card_hover: Color32::from_rgb(30, 30, 30),
            card_active: Color32::from_rgb(34, 34, 34),
            chip: Color32::from_rgb(34, 34, 34),
            input: Color32::from_rgb(64, 64, 64),
            border: Color32::from_rgb(54, 54, 54),
            border_active: Color32::from_rgb(100, 100, 100),
            border_soft: Color32::from_rgba_premultiplied(255, 255, 255, 18),
            text: Color32::from_rgb(245, 245, 245),
            text_muted: Color32::from_rgb(161, 161, 170),
            primary: Color32::from_rgb(235, 236, 238),
            primary_text: Color32::from_rgb(18, 18, 18),
            secondary: Color32::from_rgb(34, 34, 34),
            secondary_hover: Color32::from_rgb(43, 43, 43),
            danger: Color32::from_rgb(255, 132, 140),
        }
    }
}

#[derive(Clone, Copy)]
enum PluginIcon {
    Puzzle,
    Refresh,
    Power,
    Close,
}

pub struct Plugins {
    plugins: Vec<Extension>,
    menu_state: UiStateHandle,
}

impl Plugins {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            plugins: ExtensionManager::discover(),
            menu_state,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, storage: &mut AppStorage) {
        if !self.menu_state.read().show_plugins_selection {
            return;
        }

        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let colors = PluginColors::v0();
        let portrait = screen.height() > screen.width();

        let panel_rect = if portrait {
            let height = (screen.height() * PORTRAIT_HEIGHT_FRACTION).clamp(300.0, screen.height());

            Rect::from_min_max(
                pos2(screen.left(), screen.bottom() - height),
                pos2(screen.right(), screen.bottom()),
            )
        } else {
            let width = PLUGINS_PANEL_W.min(screen.width());

            Rect::from_min_max(
                pos2(screen.right() - width, screen.top()),
                pos2(screen.right(), screen.bottom()),
            )
        };

        Area::new(Id::new("plugins_panel"))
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

                        self.show_main(ui, full, storage, colors);
                    });
            });
    }

    fn show_main(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        storage: &mut AppStorage,
        colors: PluginColors,
    ) {
        let header_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + HEADER_H));

        let toolbar_rect = Rect::from_min_max(
            pos2(rect.left(), header_rect.bottom()),
            pos2(rect.right(), header_rect.bottom() + TOOLBAR_H),
        );

        let body_rect = Rect::from_min_max(pos2(rect.left(), toolbar_rect.bottom()), rect.max);

        self.show_header(ui, header_rect, storage, colors);
        self.show_toolbar(ui, toolbar_rect, colors);
        self.show_body(ui, body_rect, storage, colors);
    }

    fn show_header(&mut self, ui: &mut Ui, rect: Rect, storage: &AppStorage, colors: PluginColors) {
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

        let active_count = self
            .plugins
            .iter()
            .filter(|plugin| storage.is_plugin_enabled(&plugin.id))
            .count();

        let icon_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 10.0),
            vec2(32.0, 32.0),
        );

        header_ui
            .painter()
            .rect_filled(icon_rect, 7.0, Color32::from_rgb(43, 45, 51));

        header_ui.painter().rect_stroke(
            icon_rect,
            7.0,
            Stroke::new(1.0, colors.border),
            egui::StrokeKind::Inside,
        );

        paint_icon(
            &header_ui,
            icon_rect.center(),
            PluginIcon::Puzzle,
            colors.text,
            15.0,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 12.0, rect.top() + 18.0),
            Align2::LEFT_CENTER,
            "Plugins",
            FontId::proportional(15.0),
            colors.text,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 12.0, rect.top() + 36.0),
            Align2::LEFT_CENTER,
            format!("{active_count} of {} active", self.plugins.len()),
            FontId::proportional(12.0),
            colors.text_muted,
        );

        let close_rect = Rect::from_min_size(
            pos2(rect.right() - 44.0, rect.top() + 11.0),
            vec2(32.0, 32.0),
        );

        if icon_button(
            &header_ui,
            close_rect,
            colors,
            PluginIcon::Close,
            Id::new("plugins_panel_close"),
        ) {
            self.menu_state.write().show_plugins_selection = false;
        }
    }

    fn show_toolbar(&mut self, ui: &mut Ui, rect: Rect, colors: PluginColors) {
        let toolbar_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Center)),
        );

        toolbar_ui.painter().rect_filled(rect, 0.0, colors.bg);
        toolbar_ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, colors.border_soft),
        );

        let refresh_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 10.0),
            vec2(94.0, 30.0),
        );

        if refresh_button(
            &toolbar_ui,
            refresh_rect,
            colors,
            Id::new("plugins_panel_refresh"),
        ) {
            self.plugins = ExtensionManager::discover();
        }
    }

    fn show_body(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        storage: &mut AppStorage,
        colors: PluginColors,
    ) {
        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );

        body_ui.painter().rect_filled(rect, 0.0, colors.bg);

        Frame::new()
            .fill(colors.bg)
            .inner_margin(Margin {
                left: 12,
                right: 12,
                top: 10,
                bottom: 14,
            })
            .show(&mut body_ui, |ui| {
                let body_width = (rect.width() - 24.0).max(0.0);

                ui.set_min_width(body_width);
                ui.set_max_width(body_width);

                ScrollArea::vertical()
                    .id_salt("plugins_panel_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        if self.plugins.is_empty() {
                            empty_state(ui, colors);
                            return;
                        }

                        for plugin in &self.plugins {
                            let enabled = storage.is_plugin_enabled(&plugin.id);

                            if plugin_row(ui, plugin, enabled, colors) {
                                if enabled {
                                    ExtensionManager::stop(plugin);
                                    storage.disable_plugin(&plugin.id);
                                } else {
                                    ExtensionManager::start(plugin);
                                    storage.enable_plugin(plugin.id.clone());
                                }
                            }

                            ui.add_space(8.0);
                        }
                    });
            });
    }
}

fn plugin_row(ui: &mut Ui, plugin: &Extension, enabled: bool, colors: PluginColors) -> bool {
    let row_h = 64.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());

    let fill = if enabled {
        colors.card_active
    } else if response.hovered() {
        colors.card_hover
    } else {
        colors.card
    };

    let stroke = if enabled {
        Stroke::new(1.0, colors.border_active)
    } else {
        Stroke::new(1.0, colors.border)
    };

    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter()
        .rect_stroke(rect, 8.0, stroke, egui::StrokeKind::Inside);

    let power_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.top() + 19.0),
        vec2(20.0, 20.0),
    );

    let power_fill = if enabled {
        colors.primary
    } else {
        colors.input
    };

    ui.painter().rect_filled(power_rect, 4.0, power_fill);
    ui.painter().rect_stroke(
        power_rect,
        4.0,
        Stroke::new(
            1.0,
            if enabled {
                colors.primary
            } else {
                colors.border
            },
        ),
        egui::StrokeKind::Inside,
    );

    if enabled {
        paint_icon(
            ui,
            power_rect.center(),
            PluginIcon::Power,
            colors.primary_text,
            12.0,
        );
    }

    let text_left = power_rect.right() + 12.0;
    let status_rect = Rect::from_min_size(
        pos2(rect.right() - 48.0, rect.top() + 21.0),
        vec2(34.0, 20.0),
    );

    let title_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 8.0),
        pos2(status_rect.left() - 10.0, rect.top() + 30.0),
    );

    ui.painter().with_clip_rect(title_clip).text(
        pos2(text_left, rect.top() + 20.0),
        Align2::LEFT_CENTER,
        plugin.name.to_string(),
        FontId::proportional(14.0),
        colors.text,
    );

    let version = format!("v{}", plugin.version);
    let version_rect =
        Rect::from_min_size(pos2(text_left + 138.0, rect.top() + 12.0), vec2(58.0, 17.0));

    ui.painter()
        .rect_filled(version_rect, 4.0, Color32::from_rgb(33, 33, 33));

    ui.painter().text(
        version_rect.center(),
        Align2::CENTER_CENTER,
        version,
        FontId::monospace(10.0),
        colors.text_muted,
    );

    let desc_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 32.0),
        pos2(status_rect.left() - 10.0, rect.bottom() - 8.0),
    );

    ui.painter().with_clip_rect(desc_clip).text(
        pos2(text_left, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        //plugin.description.to_string(),
        "FIXME",
        FontId::proportional(12.0),
        colors.text_muted,
    );

    let status_fill = if enabled {
        Color32::from_rgb(42, 42, 47)
    } else {
        Color32::from_rgb(28, 28, 28)
    };

    ui.painter().rect_filled(status_rect, 10.0, status_fill);

    ui.painter().text(
        status_rect.center(),
        Align2::CENTER_CENTER,
        if enabled { "ON" } else { "OFF" },
        FontId::proportional(10.0),
        if enabled {
            colors.primary
        } else {
            colors.text_muted
        },
    );

    response.clicked()
}

fn refresh_button(ui: &Ui, rect: Rect, colors: PluginColors, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        colors.secondary_hover
    } else {
        colors.secondary
    };

    ui.painter().rect_filled(rect, 7.0, fill);
    ui.painter().rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, colors.border),
        egui::StrokeKind::Inside,
    );

    paint_icon(
        ui,
        pos2(rect.left() + 20.0, rect.center().y),
        PluginIcon::Refresh,
        colors.text,
        13.0,
    );

    ui.painter().text(
        pos2(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Refresh",
        FontId::proportional(12.5),
        colors.text,
    );

    response.clicked()
}

fn icon_button(ui: &Ui, rect: Rect, colors: PluginColors, icon: PluginIcon, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if response.hovered() {
        colors.secondary_hover
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().rect_filled(rect, 7.0, fill);

    paint_icon(ui, rect.center(), icon, colors.text_muted, 15.0);

    response.clicked()
}

fn empty_state(ui: &mut Ui, colors: PluginColors) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 160.0), Sense::hover());

    paint_icon(
        ui,
        pos2(rect.center().x, rect.top() + 56.0),
        PluginIcon::Puzzle,
        Color32::from_rgba_premultiplied(161, 161, 170, 120),
        28.0,
    );

    ui.painter().text(
        pos2(rect.center().x, rect.top() + 96.0),
        Align2::CENTER_CENTER,
        "No plugins installed.",
        FontId::proportional(13.0),
        colors.text_muted,
    );
}

fn paint_icon(ui: &Ui, center: egui::Pos2, icon: PluginIcon, color: Color32, size: f32) {
    let painter = ui.painter();
    let stroke = Stroke::new(1.6, color);
    let s = size * 0.5;

    match icon {
        PluginIcon::Puzzle => {
            let r = Rect::from_center_size(center, vec2(size * 0.72, size * 0.72));

            painter.rect_stroke(r, 3.0, stroke, egui::StrokeKind::Inside);
            painter.circle_stroke(pos2(r.center().x, r.top()), s * 0.18, stroke);
            painter.circle_stroke(pos2(r.right(), r.center().y), s * 0.18, stroke);
            painter.circle_stroke(pos2(r.center().x, r.bottom()), s * 0.18, stroke);
        }

        PluginIcon::Refresh => {
            painter.circle_stroke(center, s * 0.65, stroke);

            painter.line_segment(
                [
                    pos2(center.x + s * 0.55, center.y - s * 0.65),
                    pos2(center.x + s * 0.9, center.y - s * 0.65),
                ],
                stroke,
            );

            painter.line_segment(
                [
                    pos2(center.x + s * 0.9, center.y - s * 0.65),
                    pos2(center.x + s * 0.9, center.y - s * 0.3),
                ],
                stroke,
            );
        }

        PluginIcon::Power => {
            painter.line_segment(
                [
                    pos2(center.x, center.y - s * 0.65),
                    pos2(center.x, center.y - s * 0.1),
                ],
                stroke,
            );

            painter.circle_stroke(pos2(center.x, center.y + s * 0.1), s * 0.62, stroke);
        }

        PluginIcon::Close => {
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
