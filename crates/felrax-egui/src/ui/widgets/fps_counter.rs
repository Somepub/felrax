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
    pub fn show(&mut self, ui: &mut Ui, panel_open: bool) {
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
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.set_min_width(72.0);
                        ui.label(
                            RichText::new(text)
                                .color(theme.fps_text)
                                .size(FS)
                                .monospace(),
                        );
                    });
            });
    }
}
