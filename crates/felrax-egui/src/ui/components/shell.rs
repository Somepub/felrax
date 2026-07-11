use super::{ComponentButtons, UiIcon, UiTheme, phosphor_icon};
use eframe::egui::{
    Align, Align2, Area, Color32, FontId, Frame, Id, Layout, Margin, Order, Rect, ScrollArea,
    Stroke, Ui, UiBuilder, pos2, vec2,
};

pub const DEFAULT_PANEL_W: f32 = 572.0;
pub const DEFAULT_HEADER_H: f32 = 76.0;
pub const DEFAULT_PORTRAIT_HEIGHT_FRACTION: f32 = 0.45;
pub const DEFAULT_FOOTER_H: f32 = 64.0;
pub const DEFAULT_RIGHT_MARGIN: i8 = 12;

#[derive(Debug, Clone, Copy, Default)]
pub struct PanelResponse {
    pub close_clicked: bool,
}

pub struct PanelShell {
    id: Id,
    title: String,
    subtitle: String,
    icon: UiIcon,
    width: f32,
    header_h: f32,
    portrait_height_fraction: f32,
    close_button: bool,
    right_margin: i8,
}

impl PanelShell {
    pub fn new(id: impl std::hash::Hash) -> Self {
        Self {
            id: Id::new(id),
            title: String::new(),
            subtitle: String::new(),
            icon: UiIcon::Settings,
            width: DEFAULT_PANEL_W,
            header_h: DEFAULT_HEADER_H,
            portrait_height_fraction: DEFAULT_PORTRAIT_HEIGHT_FRACTION,
            close_button: true,
            right_margin: DEFAULT_RIGHT_MARGIN,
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

    pub fn right_margin(mut self, value: i8) -> Self {
        self.right_margin = value;
        self
    }

    pub fn show(self, ui: &mut Ui, add_body: impl FnOnce(&mut Ui, UiTheme)) -> PanelResponse {
        self.show_inner(ui, add_body, None::<fn(&mut Ui, UiTheme)>)
    }

    pub fn show_with_footer(
        self,
        ui: &mut Ui,
        add_body: impl FnOnce(&mut Ui, UiTheme),
        add_footer: impl FnOnce(&mut Ui, UiTheme),
    ) -> PanelResponse {
        self.show_inner(ui, add_body, Some(add_footer))
    }

    fn show_inner<F, G>(self, ui: &mut Ui, add_body: F, add_footer: Option<G>) -> PanelResponse
    where
        F: FnOnce(&mut Ui, UiTheme),
        G: FnOnce(&mut Ui, UiTheme),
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
                    paint_portrait_handle(ui, full);
                }

                let footer_h = if has_footer { DEFAULT_FOOTER_H } else { 0.0 };

                let header_rect =
                    Rect::from_min_max(full.min, pos2(full.right(), full.top() + self.header_h));

                let footer_rect =
                    Rect::from_min_max(pos2(full.left(), full.bottom() - footer_h), full.max);

                let body_rect = Rect::from_min_max(
                    pos2(full.left(), header_rect.bottom()),
                    pos2(full.right(), footer_rect.top()),
                );

                response.close_clicked = self.paint_header(ui, header_rect, theme);

                self.show_body(ui, body_rect, theme, add_body);

                if let Some(add_footer) = add_footer {
                    self.show_footer(ui, footer_rect, theme, add_footer);
                }
            });

        response
    }

    fn paint_header(&self, ui: &mut Ui, rect: Rect, theme: UiTheme) -> bool {
        let mut header_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Min)),
        );

        header_ui.painter().rect_filled(rect, 0.0, theme.header);

        header_ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme.border_soft),
        );

        let icon_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 21.0),
            vec2(34.0, 34.0),
        );

        header_ui
            .painter()
            .rect_filled(icon_rect, 8.0, theme.primary_soft);

        header_ui.painter().rect_stroke(
            icon_rect,
            8.0,
            Stroke::new(1.0, theme.border),
            eframe::egui::StrokeKind::Inside,
        );

        phosphor_icon(
            &mut header_ui,
            icon_rect.center(),
            self.icon,
            theme.text,
            15.0,
        );

        header_ui.painter().text(
            pos2(icon_rect.right() + 10.0, rect.top() + 30.0),
            Align2::LEFT_CENTER,
            &self.title,
            FontId::proportional(15.0),
            theme.text,
        );

        if !self.subtitle.is_empty() {
            header_ui.painter().text(
                pos2(icon_rect.right() + 10.0, rect.top() + 49.0),
                Align2::LEFT_CENTER,
                &self.subtitle,
                FontId::proportional(12.0),
                theme.text_muted,
            );
        }

        if !self.close_button {
            return false;
        }

        let close_rect = Rect::from_min_size(
            pos2(rect.right() - 52.0, rect.top() + 22.0),
            vec2(36.0, 36.0),
        );

        ComponentButtons::icon_button(
            &mut header_ui,
            close_rect,
            theme,
            UiIcon::Close,
            self.id.with("close"),
        )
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

                ScrollArea::vertical()
                    .id_salt(self.id.with("scroll"))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        add_body(ui, theme);
                    });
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
            Stroke::new(1.0, theme.border_soft),
        );

        Frame::new()
            .fill(theme.header)
            .inner_margin(Margin {
                left: 16,
                right: self.right_margin,
                top: 14,
                bottom: 14,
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
        let screen = ctx.content_rect();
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
            let height = (screen.height() * self.portrait_height_fraction)
                .clamp(MIN_PORTRAIT_HEIGHT, screen.height());

            Rect::from_min_max(
                pos2(screen.left(), screen.bottom() - height),
                pos2(screen.right(), screen.bottom()),
            )
        } else {
            let width = self.width.min(screen.width());

            Rect::from_min_max(
                pos2(screen.right() - width, screen.top()),
                pos2(screen.right(), screen.bottom()),
            )
        }
    }
}

pub fn paint_portrait_handle(ui: &Ui, rect: Rect) {
    let handle = Rect::from_center_size(pos2(rect.center().x, rect.top() + 10.0), vec2(42.0, 4.0));

    ui.painter().rect_filled(
        handle,
        2.0,
        Color32::from_rgba_premultiplied(255, 255, 255, 44),
    );
}
