//! Loading handling for reusable UI widgets.

use crate::ui::{
    components::{
        UiTheme,
        tokens::{R10, S4, S6, S10, S11, S14, SW},
    },
    platform::margin::safe_insets,
    widget_margin::MapWidget,
};
use eframe::egui::{
    Align2, Area, CornerRadius, Frame, Id, Margin, Order, ProgressBar, RichText, Spinner, Stroke,
    Ui,
};
use web_time::{Duration, Instant};

const SHOW_DELAY: Duration = Duration::from_millis(250);
const MIN_VISIBLE: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct LoadingIndicator {
    active_since: Option<Instant>,
    visible_since: Option<Instant>,
    last_text: String,
    last_progress: Option<(u64, u64)>,
}

impl LoadingIndicator {
    pub fn show(&mut self, ui: &mut Ui, text: Option<&str>, progress: Option<(u64, u64)>) {
        let now = Instant::now();
        if let Some(text) = text {
            self.active_since.get_or_insert(now);
            self.last_text.clear();
            self.last_text.push_str(text);
            self.last_progress = progress;
        } else if let Some(visible_since) = self.visible_since {
            if visible_since.elapsed() < MIN_VISIBLE {
                ui.ctx()
                    .request_repaint_after(MIN_VISIBLE - visible_since.elapsed());
            } else {
                self.active_since = None;
                self.visible_since = None;
                self.last_text.clear();
                self.last_progress = None;
                return;
            }
        } else {
            self.active_since = None;
            self.last_text.clear();
            self.last_progress = None;
            return;
        }

        let Some(active_since) = self.active_since else {
            return;
        };
        if self.visible_since.is_none() && active_since.elapsed() < SHOW_DELAY {
            ui.ctx()
                .request_repaint_after(SHOW_DELAY - active_since.elapsed());
            return;
        }
        self.visible_since.get_or_insert(now);
        let display_text = self.last_text.clone();
        let display_progress = self.last_progress;

        let theme = UiTheme::tactical_dark();
        let margins = MapWidget::Loading.margins(ui.ctx());
        let (safe_top, _, safe_left, _) = safe_insets(ui.ctx().pixels_per_point());
        ui.ctx().request_repaint();

        Area::new(Id::unique("map_loading_indicator"))
            .order(Order::Foreground)
            .anchor(
                Align2::LEFT_TOP,
                [safe_left + margins.left, safe_top + margins.top],
            )
            .interactable(false)
            .show(ui.ctx(), |ui| {
                Frame::NONE
                    .fill(theme.toolbar_bg)
                    .stroke(Stroke::new(SW, theme.toolbar_border))
                    .corner_radius(CornerRadius::same(R10 as u8))
                    .inner_margin(Margin::symmetric(S10 as i8, S6 as i8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(Spinner::new().size(S14).color(theme.text));
                            ui.add_space(S6);
                            ui.label(RichText::new(display_text).size(S11).color(theme.text));
                        });
                        if let Some((completed, total)) =
                            display_progress.filter(|(_, total)| *total > 0)
                        {
                            let fraction = (completed as f32 / total as f32).clamp(0.0, 1.0);
                            ui.add_space(S4);
                            ui.add(
                                ProgressBar::new(fraction)
                                    .desired_width(180.0)
                                    .text(format!("{completed}/{total}")),
                            );
                        }
                    });
            });
    }
}
