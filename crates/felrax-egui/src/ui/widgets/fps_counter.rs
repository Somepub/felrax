use crate::ui::components::{UiTheme, landscape_panel_width, tokens::*};
use crate::ui::widget_margin::MapWidget;
use eframe::egui::{Align2, Area, CornerRadius, Frame, Id, Margin, Order, RichText, Ui};

pub struct FpsCounter {
    last_time: f64,
    last_second: f64,
    frames: u32,
    current_fps: u32,
}

impl Default for FpsCounter {
    fn default() -> Self {
        Self {
            last_time: 0.0,
            last_second: 0.0,
            frames: 0,
            current_fps: 0,
        }
    }
}

impl FpsCounter {
    pub fn show(&mut self, ui: &mut Ui, panel_open: bool, visible: bool) {
        if !visible {
            return;
        }
        let now = ui.ctx().input(|i| i.time);

        if self.last_time > 0.0 {
            self.frames += 1;

            let elapsed = now - self.last_second;
            if elapsed >= 1.0 {
                self.current_fps = self.frames;
                self.frames = 0;
                self.last_second = now;
            }
        } else {
            self.last_second = now;
        }
        self.last_time = now;

        let theme = UiTheme::tactical_dark();
        let margins = MapWidget::FpsCounter.margins(ui.ctx());
        let content = ui.ctx().content_rect();
        let portrait = content.height() > content.width();

        let panel_right = if panel_open && !portrait {
            landscape_panel_width(ui.ctx()) + margins.landscape_panel_gap
        } else {
            0.0
        };

        let text = format!("{} fps", self.current_fps);

        let (min_width, font_size, horizontal_padding, radius) =
            if felrax_core::platform::ui_profile::compact_ui() {
                (
                    FPS_MIN_W_COMPACT,
                    FPS_FONT_COMPACT,
                    FPS_PADDING_COMPACT,
                    FPS_RADIUS_COMPACT,
                )
            } else {
                (FPS_MIN_W, FS, FPS_PADDING, FPS_RADIUS)
            };

        ui.ctx().request_repaint();

        Area::new(Id::new("fps_counter"))
            .order(Order::Foreground)
            .anchor(
                Align2::RIGHT_TOP,
                [-(margins.right + panel_right), margins.top],
            )
            .interactable(false)
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(theme.fps_bg)
                    .corner_radius(CornerRadius::same(radius))
                    .inner_margin(Margin::symmetric(horizontal_padding, 2))
                    .show(ui, |ui| {
                        ui.set_min_width(min_width);
                        ui.label(
                            RichText::new(text)
                                .color(theme.fps_text)
                                .size(font_size)
                                .monospace(),
                        );
                    });
            });
    }
}
