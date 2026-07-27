use crate::ui::{
    components::{UiTheme, tokens::*},
    platform::margin::safe_insets,
    widget_margin::MapWidget,
};
use eframe::egui::{
    Align2, Area, CornerRadius, Frame, Id, Margin, Order, RichText, Spinner, Stroke, Ui,
};
use web_time::{Duration, Instant};

const SHOW_DELAY: Duration = Duration::from_millis(250);
const MAX_VISIBLE: Duration = Duration::from_secs(90);

#[derive(Default)]
pub struct LoadingIndicator {
    active_since: Option<Instant>,
    suppressed_until_idle: bool,
}

impl LoadingIndicator {
    pub fn show(&mut self, ui: &mut Ui, text: Option<&str>) {
        let Some(text) = text else {
            self.active_since = None;
            self.suppressed_until_idle = false;
            return;
        };

        if self.suppressed_until_idle {
            return;
        }

        let active_since = self.active_since.get_or_insert_with(Instant::now);
        let elapsed = active_since.elapsed();
        if elapsed >= MAX_VISIBLE {
            log::warn!("Suppressing stale map-history loading indicator after 90 seconds");
            self.active_since = None;
            self.suppressed_until_idle = true;
            return;
        }
        if elapsed < SHOW_DELAY {
            ui.ctx().request_repaint_after(SHOW_DELAY - elapsed);
            return;
        }

        let theme = UiTheme::tactical_dark();
        let margins = MapWidget::Loading.margins(ui.ctx());
        let (safe_top, _, safe_left, _) = safe_insets();
        ui.ctx().request_repaint();

        Area::new(Id::new("map_loading_indicator"))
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
                            ui.label(RichText::new(text).size(S11).color(theme.text));
                        });
                    });
            });
    }
}
