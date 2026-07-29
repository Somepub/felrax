use crate::ui::app::FelraxUi;
use eframe::egui::{Color32, Stroke, Ui, vec2};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};

const TARGET_CELL_SIZE_PX: f64 = 110.0;
const MAX_GRID_LINES_PER_AXIS: usize = 64;

impl FelraxUi {
    pub(crate) fn paint_map_grid(&self, ui: &mut Ui) {
        let map = self.map_state.map();
        let view = map.view();
        let size = view.size();
        let corners = [
            Point2::new(0.0, 0.0),
            Point2::new(size.width(), 0.0),
            Point2::new(size.width(), size.height()),
            Point2::new(0.0, size.height()),
        ];

        let projected = corners
            .into_iter()
            .filter_map(|screen| view.screen_to_map(screen))
            .collect::<Vec<_>>();
        if projected.len() < 2 {
            return;
        }

        let min_x = projected
            .iter()
            .map(|point| point.x())
            .fold(f64::INFINITY, f64::min);
        let max_x = projected
            .iter()
            .map(|point| point.x())
            .fold(f64::NEG_INFINITY, f64::max);
        let min_y = projected
            .iter()
            .map(|point| point.y())
            .fold(f64::INFINITY, f64::min);
        let max_y = projected
            .iter()
            .map(|point| point.y())
            .fold(f64::NEG_INFINITY, f64::max);

        if min_x >= max_x || min_y >= max_y {
            return;
        }

        // Web Mercator uses the same projected unit on both axes. One shared
        // interval therefore produces square cells instead of degree-based
        // latitude/longitude rectangles.
        let units_per_pixel =
            ((max_x - min_x) / size.width().max(1.0)).max((max_y - min_y) / size.height().max(1.0));
        let step = nice_grid_step(units_per_pixel * TARGET_CELL_SIZE_PX);
        let painter = ui.painter().with_clip_rect(self.map_rect);
        let shadow_stroke = Stroke::new(2.4, Color32::from_black_alpha(95));
        let grid_stroke = Stroke::new(1.2, Color32::from_white_alpha(200));
        let to_screen = |x: f64, y: f64| {
            view.map_to_screen(Point2::new(x, y))
                .map(|point| self.map_rect.min + vec2(point.x() as f32, point.y() as f32))
        };

        for_each_grid_value(min_x, max_x, step, |x| {
            if let (Some(from), Some(to)) = (to_screen(x, min_y), to_screen(x, max_y)) {
                painter.line_segment([from, to], shadow_stroke);
                painter.line_segment([from, to], grid_stroke);
            }
        });
        for_each_grid_value(min_y, max_y, step, |y| {
            if let (Some(from), Some(to)) = (to_screen(min_x, y), to_screen(max_x, y)) {
                painter.line_segment([from, to], shadow_stroke);
                painter.line_segment([from, to], grid_stroke);
            }
        });
    }
}

fn nice_grid_step(raw: f64) -> f64 {
    if !raw.is_finite() || raw <= 0.0 {
        return 1.0;
    }

    let magnitude = 10.0_f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let factor = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    factor * magnitude
}

fn for_each_grid_value(min: f64, max: f64, step: f64, mut paint: impl FnMut(f64)) {
    let mut value = (min / step).floor() * step;
    for _ in 0..MAX_GRID_LINES_PER_AXIS {
        if value > max + step * 0.001 {
            break;
        }
        if value >= min - step * 0.001 {
            paint(value);
        }
        value += step;
    }
}

#[cfg(test)]
mod tests {
    use super::nice_grid_step;

    #[test]
    fn grid_step_uses_readable_intervals() {
        assert_eq!(nice_grid_step(0.07), 0.1);
        assert_eq!(nice_grid_step(0.3), 0.5);
        assert_eq!(nice_grid_step(3.0), 5.0);
    }
}
