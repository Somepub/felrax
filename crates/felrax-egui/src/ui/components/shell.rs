use super::tokens::*;
use super::{ComponentButtons, UiIcon, UiTheme, phosphor_icon};
use crate::ui::platform::margin::keyboard_safe_rect;
use eframe::egui::{
    Align, Align2, Area, Color32, FontId, Frame, Id, Layout, Margin, Order, Rect, ScrollArea,
    Stroke, Ui, UiBuilder, pos2, vec2,
};

pub const DEFAULT_PANEL_W: f32 = 572.0;
#[cfg(any(target_os = "android", feature = "android-preview"))]
pub const DEFAULT_LANDSCAPE_WIDTH_FRACTION: f32 = 0.55;

pub fn landscape_panel_width(ctx: &eframe::egui::Context) -> f32 {
    let screen = keyboard_safe_rect(ctx.content_rect(), ctx.pixels_per_point());
    #[cfg(any(target_os = "android", feature = "android-preview"))]
    {
        screen.width() * DEFAULT_LANDSCAPE_WIDTH_FRACTION
    }
    #[cfg(not(any(target_os = "android", feature = "android-preview")))]
    {
        DEFAULT_PANEL_W.min(screen.width())
    }
}
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
pub const DEFAULT_HEADER_H: f32 = 76.0;
#[cfg(any(target_os = "android", feature = "android-preview"))]
pub const DEFAULT_HEADER_H: f32 = 62.0;
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
pub const DEFAULT_PORTRAIT_HEIGHT_FRACTION: f32 = 0.55;
#[cfg(any(target_os = "android", feature = "android-preview"))]
pub const DEFAULT_PORTRAIT_HEIGHT_FRACTION: f32 = 0.50;
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
pub const DEFAULT_FOOTER_H: f32 = 64.0;
#[cfg(any(target_os = "android", feature = "android-preview"))]
pub const DEFAULT_FOOTER_H: f32 = 56.0;
pub const DEFAULT_RIGHT_MARGIN: i8 = 12;

#[derive(Debug, Clone, Copy, Default)]
pub struct PanelResponse {
    pub close_clicked: bool,
}

pub struct PanelShell {
    id: Id,
    title: String,
    title_badge: String,
    subtitle: String,
    icon: UiIcon,
    width: f32,
    header_h: f32,
    portrait_height_fraction: f32,
    close_button: bool,
    labeled_close_button: bool,
    right_margin: i8,
    header_actions_width: f32,
    body_scroll: bool,
    footer_h: f32,
}

impl PanelShell {
    pub fn new(id: impl std::hash::Hash) -> Self {
        Self {
            id: Id::new(id),
            title: String::new(),
            title_badge: String::new(),
            subtitle: String::new(),
            icon: UiIcon::Settings,
            width: DEFAULT_PANEL_W,
            header_h: DEFAULT_HEADER_H,
            portrait_height_fraction: DEFAULT_PORTRAIT_HEIGHT_FRACTION,
            close_button: true,
            labeled_close_button: false,
            right_margin: DEFAULT_RIGHT_MARGIN,
            header_actions_width: 156.0,
            body_scroll: true,
            footer_h: DEFAULT_FOOTER_H,
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = subtitle.into();
        self
    }

    pub fn title_badge(mut self, badge: impl Into<String>) -> Self {
        self.title_badge = badge.into();
        self
    }

    pub fn icon(mut self, icon: UiIcon) -> Self {
        self.icon = icon;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn header_height(mut self, header_h: f32) -> Self {
        self.header_h = header_h;
        self
    }

    pub fn portrait_height_fraction(mut self, value: f32) -> Self {
        self.portrait_height_fraction = value;
        self
    }

    pub fn close_button(mut self, value: bool) -> Self {
        self.close_button = value;
        self
    }

    pub fn labeled_close_button(mut self, value: bool) -> Self {
        self.labeled_close_button = value;
        self
    }

    pub fn right_margin(mut self, value: i8) -> Self {
        self.right_margin = value;
        self
    }

    pub fn header_actions_width(mut self, value: f32) -> Self {
        self.header_actions_width = value.max(0.0);
        self
    }

    pub fn body_scroll(mut self, value: bool) -> Self {
        self.body_scroll = value;
        self
    }

    pub fn footer_height(mut self, value: f32) -> Self {
        self.footer_h = value.max(0.0);
        self
    }

    pub fn show(self, ui: &mut Ui, add_body: impl FnOnce(&mut Ui, UiTheme)) -> PanelResponse {
        self.show_inner(
            ui,
            add_body,
            None::<fn(&mut Ui, UiTheme)>,
            None::<fn(&mut Ui, UiTheme)>,
        )
    }

    pub fn show_with_header_actions(
        self,
        ui: &mut Ui,
        add_header_actions: impl FnOnce(&mut Ui, UiTheme),
        add_body: impl FnOnce(&mut Ui, UiTheme),
    ) -> PanelResponse {
        self.show_inner(
            ui,
            add_body,
            None::<fn(&mut Ui, UiTheme)>,
            Some(add_header_actions),
        )
    }

    pub fn show_with_footer(
        self,
        ui: &mut Ui,
        add_body: impl FnOnce(&mut Ui, UiTheme),
        add_footer: impl FnOnce(&mut Ui, UiTheme),
    ) -> PanelResponse {
        self.show_inner(ui, add_body, Some(add_footer), None::<fn(&mut Ui, UiTheme)>)
    }

    pub fn show_with_header_actions_and_footer(
        self,
        ui: &mut Ui,
        add_header_actions: impl FnOnce(&mut Ui, UiTheme),
        add_body: impl FnOnce(&mut Ui, UiTheme),
        add_footer: impl FnOnce(&mut Ui, UiTheme),
    ) -> PanelResponse {
        self.show_inner(ui, add_body, Some(add_footer), Some(add_header_actions))
    }

    pub fn show_with_header_actions_and_optional_footer(
        self,
        ui: &mut Ui,
        footer_visible: bool,
        add_header_actions: impl FnOnce(&mut Ui, UiTheme),
        add_body: impl FnOnce(&mut Ui, UiTheme),
        add_footer: impl FnOnce(&mut Ui, UiTheme),
    ) -> PanelResponse {
        if footer_visible {
            self.show_inner(ui, add_body, Some(add_footer), Some(add_header_actions))
        } else {
            self.show_inner(
                ui,
                add_body,
                None::<fn(&mut Ui, UiTheme)>,
                Some(add_header_actions),
            )
        }
    }

    fn show_inner<F, G, H>(
        self,
        ui: &mut Ui,
        add_body: F,
        add_footer: Option<G>,
        add_header_actions: Option<H>,
    ) -> PanelResponse
    where
        F: FnOnce(&mut Ui, UiTheme),
        G: FnOnce(&mut Ui, UiTheme),
        H: FnOnce(&mut Ui, UiTheme),
    {
        let mut response = PanelResponse::default();
        let has_footer = add_footer.is_some();

        ResponsivePanel::new(self.id)
            .width(self.width)
            .portrait_height_fraction(self.portrait_height_fraction)
            .show(ui, |ui, panel| {
                let full = panel.rect;
                let theme = panel.theme;

                if panel.portrait {
                    paint_portrait_handle(ui, full, theme);
                }

                let footer_h = if has_footer { self.footer_h } else { 0.0 };

                let header_rect =
                    Rect::from_min_max(full.min, pos2(full.right(), full.top() + self.header_h));

                let footer_rect =
                    Rect::from_min_max(pos2(full.left(), full.bottom() - footer_h), full.max);

                let content_rect = Rect::from_min_max(
                    pos2(full.left(), header_rect.bottom()),
                    pos2(full.right(), footer_rect.top()),
                );

                let has_header_actions = add_header_actions.is_some();
                response.close_clicked =
                    self.paint_header(ui, header_rect, theme, has_header_actions);

                if let Some(add_header_actions) = add_header_actions {
                    let right = if self.close_button {
                        header_rect.right() - 58.0
                    } else {
                        header_rect.right() - 12.0
                    };
                    let available_width = (header_rect.width() - 150.0).max(0.0);
                    let actions_width = self.header_actions_width.min(available_width);
                    let actions_rect = Rect::from_min_max(
                        pos2(right - actions_width, header_rect.top()),
                        pos2(right, header_rect.bottom()),
                    );
                    let mut actions_ui = ui.new_child(
                        UiBuilder::new()
                            .max_rect(actions_rect)
                            .layout(Layout::right_to_left(Align::Center)),
                    );
                    add_header_actions(&mut actions_ui, theme);
                }

                self.show_body(ui, content_rect, theme, add_body);

                if let Some(add_footer) = add_footer {
                    self.show_footer(ui, footer_rect, theme, add_footer);
                }
            });

        response
    }

    fn paint_header(
        &self,
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        has_header_actions: bool,
    ) -> bool {
        #[cfg(any(target_os = "android", feature = "android-preview"))]
        let (icon_box, icon_size, close_size) = (28.0, 13.0, 32.0);
        #[cfg(not(any(target_os = "android", feature = "android-preview")))]
        let (icon_box, icon_size, close_size) = (ICON_BOX, HEADER_ICON, 36.0);

        let mut header_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Min)),
        );

        header_ui.painter().rect_filled(rect, 0.0, theme.header);

        header_ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(SW, theme.border_soft),
        );

        let icon_rect = Rect::from_min_size(
            pos2(rect.left() + S16, rect.center().y - icon_box / 2.0),
            vec2(icon_box, icon_box),
        );

        header_ui
            .painter()
            .rect_filled(icon_rect, R8, theme.primary_soft);

        header_ui.painter().rect_stroke(
            icon_rect,
            R8,
            Stroke::new(SW, theme.border),
            eframe::egui::StrokeKind::Inside,
        );

        phosphor_icon(
            &mut header_ui,
            icon_rect.center(),
            self.icon,
            theme.text,
            icon_size,
        );

        let title_y = if self.subtitle.is_empty() {
            rect.center().y
        } else {
            rect.center().y - 8.0
        };

        let actions_right = if self.close_button {
            rect.right() - 58.0
        } else {
            rect.right() - 12.0
        };
        let title_right = if has_header_actions {
            let available_width = (rect.width() - 150.0).max(0.0);
            actions_right - self.header_actions_width.min(available_width) - 8.0
        } else if self.close_button {
            rect.right() - close_size - S16 - S8
        } else {
            rect.right() - S16
        };
        let title_clip = Rect::from_min_max(
            pos2(icon_rect.right() + S10, rect.top()),
            pos2(title_right.max(icon_rect.right() + S10), rect.bottom()),
        );
        let title_painter = header_ui.painter().with_clip_rect(title_clip);

        title_painter.text(
            pos2(icon_rect.right() + S10, title_y),
            Align2::LEFT_CENTER,
            &self.title,
            FontId::proportional(FHEADER),
            theme.text,
        );

        if !self.title_badge.is_empty() {
            let title_width = header_ui
                .painter()
                .layout_no_wrap(
                    self.title.clone(),
                    FontId::proportional(FHEADER),
                    theme.text,
                )
                .size()
                .x;
            let badge_text_width = header_ui
                .painter()
                .layout_no_wrap(
                    self.title_badge.clone(),
                    FontId::proportional(F9),
                    theme.primary,
                )
                .size()
                .x;
            let badge_rect = Rect::from_center_size(
                pos2(
                    icon_rect.right() + S10 + title_width + S8 + badge_text_width * 0.5 + S6,
                    title_y,
                ),
                vec2(badge_text_width + S12, 18.0),
            );
            if badge_rect.right() <= title_clip.right() {
                title_painter.rect_filled(badge_rect, R8, theme.primary_soft);
                title_painter.text(
                    badge_rect.center(),
                    Align2::CENTER_CENTER,
                    &self.title_badge,
                    FontId::proportional(F9),
                    theme.primary,
                );
            }
        }

        if !self.subtitle.is_empty() {
            title_painter.text(
                pos2(icon_rect.right() + S10, rect.center().y + 10.0),
                Align2::LEFT_CENTER,
                &self.subtitle,
                FontId::proportional(FS),
                theme.text_muted,
            );
        }

        if !self.close_button {
            return false;
        }

        let close_width = if self.labeled_close_button {
            74.0
        } else {
            close_size
        };
        let close_rect = Rect::from_min_size(
            pos2(
                rect.right() - close_width - S16,
                rect.center().y - close_size / 2.0,
            ),
            vec2(close_width, close_size),
        );

        if self.labeled_close_button {
            ComponentButtons::toolbar_button(
                &mut header_ui,
                close_rect,
                theme,
                UiIcon::Close,
                "Close",
                self.id.with("close"),
            )
        } else {
            ComponentButtons::button(
                &mut header_ui,
                close_rect,
                theme,
                "",
                self.id.with("close"),
                super::ButtonVariant::Secondary,
                super::ButtonContent::IconOnly(UiIcon::Close),
                true,
            )
        }
    }

    fn show_body(
        &self,
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        add_body: impl FnOnce(&mut Ui, UiTheme),
    ) {
        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );

        body_ui.painter().rect_filled(rect, 0.0, theme.bg);

        Frame::new()
            .fill(theme.bg)
            .inner_margin(Margin {
                left: 16,
                right: self.right_margin,
                top: 14,
                bottom: 18,
            })
            .show(&mut body_ui, |ui| {
                let horizontal_margin = 16.0 + self.right_margin as f32;

                let body_width = (rect.width() - horizontal_margin).max(0.0);

                ui.set_min_width(body_width);
                ui.set_max_width(body_width);

                if self.body_scroll {
                    ScrollArea::vertical()
                        .id_salt(self.id.with("scroll"))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            add_body(ui, theme);
                            #[cfg(target_os = "android")]
                            {
                                if felrax_core::platform::ime::keyboard_inset_bottom_px() > 0
                                    && let Some(focused_id) = ui.memory(|memory| memory.focused())
                                    && let Some(focused) = ui.ctx().read_response(focused_id)
                                    && ui.min_rect().intersects(focused.rect)
                                {
                                    ui.scroll_to_rect(
                                        focused.rect.expand2(vec2(0.0, 16.0)),
                                        Some(Align::Center),
                                    );
                                }
                            }
                        });
                } else {
                    ui.set_width(ui.available_width());
                    ui.set_height(ui.available_height());
                    add_body(ui, theme);
                }
            });
    }

    fn show_footer(
        &self,
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        add_footer: impl FnOnce(&mut Ui, UiTheme),
    ) {
        let mut footer_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );

        footer_ui.painter().rect_filled(rect, 0.0, theme.header);

        footer_ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(SW, theme.border_soft),
        );

        let vertical_margin = ((rect.height() - 34.0) * 0.5).clamp(4.0, 14.0) as i8;
        Frame::new()
            .fill(theme.header)
            .inner_margin(Margin {
                left: 16,
                right: self.right_margin,
                top: vertical_margin,
                bottom: vertical_margin,
            })
            .show(&mut footer_ui, |ui| {
                let horizontal_margin = 16.0 + self.right_margin as f32;

                let width = (rect.width() - horizontal_margin).max(0.0);

                ui.set_min_width(width);
                ui.set_max_width(width);

                add_footer(ui, theme);
            });
    }
}

const MIN_PORTRAIT_HEIGHT: f32 = 300.0;

#[derive(Debug, Clone, Copy)]
pub struct ResponsivePanelContext {
    pub rect: Rect,
    pub theme: UiTheme,
    pub portrait: bool,
}

pub struct ResponsivePanel {
    id: Id,
    width: f32,
    portrait_height_fraction: f32,
}

impl ResponsivePanel {
    pub fn new(id: impl std::hash::Hash) -> Self {
        Self {
            id: Id::new(id),
            width: DEFAULT_PANEL_W,
            portrait_height_fraction: DEFAULT_PORTRAIT_HEIGHT_FRACTION,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn portrait_height_fraction(mut self, value: f32) -> Self {
        self.portrait_height_fraction = value.clamp(0.0, 1.0);
        self
    }

    pub fn show(self, ui: &mut Ui, add_contents: impl FnOnce(&mut Ui, ResponsivePanelContext)) {
        let ctx = ui.ctx().clone();
        // Areas are positioned against the context and do not inherit the
        // CentralPanel frame margin. Apply platform safe-area insets here so
        // every PanelShell stays clear of Android system bars.
        let screen = keyboard_safe_rect(ctx.content_rect(), ctx.pixels_per_point());
        let portrait = screen.height() > screen.width();
        let theme = UiTheme::tactical_dark();

        let panel_rect = self.panel_rect(screen, portrait);

        Area::new(self.id)
            .order(Order::Foreground)
            .fixed_pos(panel_rect.min)
            .show(&ctx, |ui| {
                ui.set_min_size(panel_rect.size());
                ui.set_max_size(panel_rect.size());

                Frame::new()
                    .fill(theme.bg)
                    .inner_margin(Margin::same(0))
                    .show(ui, |ui| {
                        ui.set_min_size(panel_rect.size());
                        ui.set_max_size(panel_rect.size());

                        add_contents(
                            ui,
                            ResponsivePanelContext {
                                rect: ui.max_rect(),
                                theme,
                                portrait,
                            },
                        );
                    });
            });
    }

    fn panel_rect(&self, screen: Rect, portrait: bool) -> Rect {
        if portrait {
            let height = if screen.height() <= MIN_PORTRAIT_HEIGHT {
                screen.height()
            } else {
                (screen.height() * self.portrait_height_fraction)
                    .clamp(MIN_PORTRAIT_HEIGHT, screen.height())
            };

            Rect::from_min_max(
                pos2(screen.left(), screen.bottom() - height),
                pos2(screen.right(), screen.bottom()),
            )
        } else {
            #[cfg(any(target_os = "android", feature = "android-preview"))]
            let width = screen.width() * DEFAULT_LANDSCAPE_WIDTH_FRACTION;
            #[cfg(not(any(target_os = "android", feature = "android-preview")))]
            let width = self.width.min(screen.width());

            Rect::from_min_max(
                pos2(screen.right() - width, screen.top()),
                pos2(screen.right(), screen.bottom()),
            )
        }
    }
}

pub fn paint_portrait_handle(ui: &Ui, rect: Rect, theme: UiTheme) {
    let handle = Rect::from_center_size(pos2(rect.center().x, rect.top() + 10.0), vec2(42.0, 4.0));

    ui.painter().rect_filled(handle, 2.0, theme.portrait_handle);
}
