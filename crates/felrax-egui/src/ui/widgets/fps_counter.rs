//! Frame rate display.

use crate::ui::components::{
    UiTheme, landscape_panel_width,
    tokens::{
        FPS_FONT_COMPACT, FPS_PADDING, FPS_PADDING_COMPACT, FPS_RADIUS, FPS_RADIUS_COMPACT,
        FPS_WIDTH, FPS_WIDTH_COMPACT, FS,
    },
};
use crate::ui::widget_margin::MapWidget;
use eframe::egui::{
    Align, Align2, Area, Color32, CornerRadius, Frame, Id, Label, Margin, Order, RichText, Ui,
};
use felrax_core::ui_profile;
use std::collections::VecDeque;

const MAX_ACTIVE_FRAME_GAP_MS: f64 = 250.0;
const ACTIVE_GRACE_MS: f64 = 750.0;
const FRAME_BUDGET_MS: f64 = 1000.0 / 60.0;
const MAX_SAMPLES: usize = 120;
const SUMMARY_INTERVAL_MS: f64 = 250.0;
const MIN_UI_SAMPLES: usize = 20;
const MIN_MAP_SAMPLES: usize = 20;
const MIN_GPU_SAMPLES: usize = 8;

#[derive(Clone, Copy, Default)]
struct FrameSample {
    ui_ms: f64,
    map_ms: Option<f64>,
    map_gpu_ms: Option<f64>,
}

pub(crate) struct FrameMeasurements {
    pub(crate) now: f64,
    pub(crate) has_input: bool,
    pub(crate) map_redraw_count: u64,
    pub(crate) map_gpu_sample_count: u64,
    pub(crate) map_gpu_ms: Option<f64>,
    pub(crate) ui_ms: f64,
    pub(crate) map_ms: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PerformanceSummary {
    ui_ms: Option<f64>,
    map_ms: Option<f64>,
    map_gpu_ms: Option<f64>,
}

#[derive(Default)]
pub struct FpsCounter {
    samples: VecDeque<FrameSample>,
    last_frame_time: Option<f64>,
    last_map_redraw_count: u64,
    last_map_gpu_sample_count: u64,
    active_until: Option<f64>,
    ui_active_until: Option<f64>,
    map_active_until: Option<f64>,
    last_frame_active: bool,
    last_summary_time: Option<f64>,
    summary: PerformanceSummary,
    enabled: bool,
}

impl FpsCounter {
    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        panel_open: bool,
        visible: bool,
        map_interaction: bool,
        map_redraw_count: u64,
    ) {
        if !visible {
            *self = Self::default();
            self.last_map_redraw_count = map_redraw_count;
            return;
        }
        self.enabled = true;

        let now = ui.ctx().input(|input| input.time);
        let has_input = ui.ctx().input(|input| !input.raw.events.is_empty());
        if has_input {
            self.ui_active_until = Some(now + ACTIVE_GRACE_MS / 1000.0);
        }
        if map_interaction {
            self.map_active_until = Some(now + ACTIVE_GRACE_MS / 1000.0);
        }
        let ui_idle = self
            .ui_active_until
            .is_none_or(|active_until| now > active_until);
        let map_idle = self
            .map_active_until
            .is_none_or(|active_until| now > active_until);
        let active = self.is_active(now, has_input, map_redraw_count);
        let summary = if active && !self.last_frame_active {
            PerformanceSummary::default()
        } else {
            self.summary
        };

        let theme = UiTheme::tactical_dark();
        let margins = MapWidget::FpsCounter.margins(ui.ctx());
        let content = ui.ctx().content_rect();
        let portrait = content.height() > content.width();

        let panel_right = if panel_open && !portrait {
            landscape_panel_width(ui.ctx()) + margins.landscape_panel_gap
        } else {
            0.0
        };

        let (widget_width, font_size, horizontal_padding, radius) = if ui_profile::compact_ui() {
            (
                FPS_WIDTH_COMPACT,
                FPS_FONT_COMPACT,
                FPS_PADDING_COMPACT,
                FPS_RADIUS_COMPACT,
            )
        } else {
            (FPS_WIDTH, FS, FPS_PADDING, FPS_RADIUS)
        };

        let status_refresh = [self.ui_active_until, self.map_active_until]
            .into_iter()
            .flatten()
            .filter(|active_until| *active_until > now)
            .map(|active_until| std::time::Duration::from_secs_f64(active_until - now))
            .min()
            .unwrap_or(std::time::Duration::from_secs(1));
        ui.ctx().request_repaint_after(status_refresh);

        Area::new(Id::unique("fps_counter"))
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
                        ui.set_width(widget_width - 2.0 * f32::from(horizontal_padding));
                        ui.vertical(|ui| {
                            performance_line(ui, "UI", ui_idle, summary.ui_ms, None, font_size);
                            performance_line(
                                ui,
                                "MAP",
                                map_idle,
                                summary.map_ms,
                                summary.map_gpu_ms,
                                font_size,
                            );
                        });
                    });
            });
    }

    pub(crate) fn record_frame(&mut self, frame: FrameMeasurements) {
        let FrameMeasurements {
            now,
            has_input,
            map_redraw_count,
            map_gpu_sample_count,
            map_gpu_ms,
            ui_ms,
            map_ms,
        } = frame;
        if !self.enabled {
            return;
        }

        let map_redrawn = map_redraw_count > self.last_map_redraw_count;
        let new_gpu_sample = map_gpu_sample_count > self.last_map_gpu_sample_count;
        let slow_work = ui_ms + map_ms > FRAME_BUDGET_MS;
        let active =
            self.is_active(now, has_input, map_redraw_count) || slow_work || new_gpu_sample;

        if active {
            let new_session = !self.last_frame_active;
            if new_session {
                self.last_summary_time = Some(now);
            }

            self.samples.push_back(FrameSample {
                ui_ms,
                map_ms: map_redrawn.then_some(map_ms),
                map_gpu_ms: new_gpu_sample.then_some(map_gpu_ms).flatten(),
            });
            while self.samples.len() > MAX_SAMPLES {
                self.samples.pop_front();
            }

            self.active_until = Some(now + ACTIVE_GRACE_MS / 1000.0);
            let update_summary = new_session
                || self
                    .last_summary_time
                    .is_none_or(|last| (now - last) * 1000.0 >= SUMMARY_INTERVAL_MS);
            if update_summary {
                self.summary = summarize(&self.samples);
                self.last_summary_time = Some(now);
            }
        }

        self.last_frame_time = Some(now);
        self.last_map_redraw_count = map_redraw_count;
        self.last_map_gpu_sample_count = map_gpu_sample_count;
        self.last_frame_active = active;
    }

    fn is_active(&self, now: f64, has_input: bool, map_redraw_count: u64) -> bool {
        let map_redrawn = map_redraw_count > self.last_map_redraw_count;
        let recent_activity = self
            .active_until
            .is_some_and(|active_until| now <= active_until);
        let continuous_frames = self
            .last_frame_time
            .is_some_and(|last| (now - last) * 1000.0 <= MAX_ACTIVE_FRAME_GAP_MS);
        has_input || map_redrawn || recent_activity || continuous_frames
    }
}

fn performance_line(
    ui: &mut Ui,
    label: &str,
    idle: bool,
    value_ms: Option<f64>,
    gpu_ms: Option<f64>,
    font_size: f32,
) {
    let displayed_ms = match (value_ms, gpu_ms) {
        (Some(cpu), Some(gpu)) => Some(cpu.max(gpu)),
        (Some(cpu), None) => Some(cpu),
        (None, Some(gpu)) => Some(gpu),
        (None, None) => None,
    };
    let response = ui.horizontal(|ui| {
        let scale = font_size / FS;
        let line_height = font_size + 2.0;
        ui.add_sized(
            [25.0 * scale, line_height],
            Label::new(
                RichText::new(format!("{label:<3}"))
                    .color(Color32::from_rgb(210, 210, 210))
                    .size(font_size)
                    .monospace(),
            ),
        );
        ui.add_sized(
            [34.0 * scale, line_height],
            Label::new(
                RichText::new(if idle { "IDLE" } else { "LIVE" })
                    .color(Color32::from_rgb(161, 161, 170))
                    .size(font_size)
                    .monospace(),
            )
            .halign(Align::Center),
        );
        if let Some(ms) = displayed_ms {
            let (rating, color) = rate_performance(ms);
            ui.add_sized(
                [66.0 * scale, line_height],
                Label::new(
                    RichText::new(rating)
                        .color(color)
                        .size(font_size)
                        .monospace(),
                ),
            );
            ui.add_sized(
                [78.0 * scale, line_height],
                Label::new(
                    RichText::new(format!("· {ms:>5.1} ms"))
                        .color(Color32::from_rgb(230, 230, 230))
                        .size(font_size)
                        .monospace(),
                )
                .halign(Align::RIGHT),
            );
        } else {
            let text = if label == "MAP" {
                "Waiting"
            } else {
                "Measuring"
            };
            ui.add_sized(
                [66.0 * scale, line_height],
                Label::new(
                    RichText::new(text)
                        .color(Color32::from_rgb(161, 161, 170))
                        .size(font_size)
                        .monospace(),
                ),
            );
            ui.add_sized([78.0 * scale, line_height], Label::new(""));
        }
    });
    let hover_text = if label == "MAP" {
        match (value_ms, gpu_ms) {
            (Some(cpu), Some(gpu)) => format!(
                "Map p95: {cpu:.1} ms CPU to build and submit, {gpu:.1} ms on GPU. Status reflects the slower part; display presentation is not measured. IDLE means no recent map interaction."
            ),
            (Some(cpu), None) => format!(
                "Map p95: {cpu:.1} ms CPU to build and submit. GPU timing is unavailable on this device. IDLE means no recent map interaction."
            ),
            (None, Some(gpu)) => format!(
                "Map GPU p95: {gpu:.1} ms; CPU sample is not ready. IDLE means no recent map interaction."
            ),
            (None, None) => {
                "Map CPU and GPU timings are still being measured. IDLE means no recent map interaction.".to_owned()
            }
        }
    } else {
        "UI p95 CPU time inside the application UI callback. Host-side tessellation and presentation are measured separately in the desktop renderer logs. IDLE means no recent UI input.".to_owned()
    };
    response.response.on_hover_text(hover_text);
}

fn rate_performance(ms: f64) -> (&'static str, Color32) {
    if ms <= FRAME_BUDGET_MS * 0.75 {
        ("Excellent", Color32::from_rgb(74, 222, 128))
    } else if ms <= FRAME_BUDGET_MS {
        ("Good", Color32::from_rgb(134, 239, 172))
    } else if ms <= FRAME_BUDGET_MS * 1.5 {
        ("Fair", Color32::from_rgb(250, 204, 21))
    } else if ms <= FRAME_BUDGET_MS * 2.0 {
        ("Poor", Color32::from_rgb(251, 146, 60))
    } else {
        ("Critical", Color32::from_rgb(248, 113, 113))
    }
}

fn summarize(samples: &VecDeque<FrameSample>) -> PerformanceSummary {
    PerformanceSummary {
        ui_ms: percentile_95(samples.iter().map(|sample| sample.ui_ms), MIN_UI_SAMPLES),
        map_ms: percentile_95(
            samples.iter().filter_map(|sample| sample.map_ms),
            MIN_MAP_SAMPLES,
        ),
        map_gpu_ms: percentile_95(
            samples.iter().filter_map(|sample| sample.map_gpu_ms),
            MIN_GPU_SAMPLES,
        ),
    }
}

fn percentile_95(values: impl Iterator<Item = f64>, min_samples: usize) -> Option<f64> {
    let mut values: Vec<_> = values.filter(|value| value.is_finite()).collect();
    if values.len() < min_samples {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let index = (values.len() * 95).div_ceil(100).saturating_sub(1);
    values.get(index).copied()
}

#[cfg(test)]
mod tests {
    use super::{FrameSample, PerformanceSummary, rate_performance, summarize};
    use eframe::egui::Color32;
    use std::collections::VecDeque;

    #[test]
    fn summarizes_ui_and_map_work_separately() {
        let samples = (0..20)
            .map(|index| FrameSample {
                ui_ms: if index >= 18 { 3.0 } else { 1.0 },
                map_ms: Some(if index >= 18 { 5.0 } else { 3.0 }),
                map_gpu_ms: (index % 2 == 0).then_some(if index == 18 { 4.0 } else { 2.0 }),
            })
            .collect::<VecDeque<_>>();

        assert_eq!(
            summarize(&samples),
            PerformanceSummary {
                ui_ms: Some(3.0),
                map_ms: Some(5.0),
                map_gpu_ms: Some(4.0),
            }
        );
    }

    #[test]
    fn waits_for_enough_samples_before_reporting_performance() {
        let samples = VecDeque::from([FrameSample {
            ui_ms: 40.0,
            map_ms: Some(40.0),
            map_gpu_ms: Some(40.0),
        }]);

        assert_eq!(summarize(&samples), PerformanceSummary::default());
    }

    #[test]
    fn rates_performance_with_headroom_against_a_sixty_fps_budget() {
        assert_eq!(rate_performance(12.0).0, "Excellent");
        assert_eq!(rate_performance(15.0).0, "Good");
        assert_eq!(rate_performance(20.0).0, "Fair");
        assert_eq!(rate_performance(30.0).0, "Poor");
        assert_eq!(rate_performance(40.0).0, "Critical");
        assert_eq!(rate_performance(40.0).1, Color32::from_rgb(248, 113, 113));
    }
}
