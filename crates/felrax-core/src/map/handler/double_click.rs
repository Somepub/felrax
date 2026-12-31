use crate::map::handler::drawing::accept_drawing_button;
use galileo::control::UserEvent;
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use parking_lot::Mutex;

const MOUSE_REACH_PX: f64 = 24.0;
const TOUCH_REACH_PX: f64 = 48.0;

#[derive(Default)]
struct Clicks {
    positions: [Option<Point2>; 2],
    button_released: bool,
    by_touch: bool,
    added_point: bool,
}

impl Clicks {
    fn reach_px(&self) -> f64 {
        if self.by_touch {
            TOUCH_REACH_PX
        } else {
            MOUSE_REACH_PX
        }
    }
}

#[derive(Default)]
pub(crate) struct DoubleClickTracker {
    clicks: Mutex<Clicks>,
}

impl DoubleClickTracker {
    pub(crate) fn finishes_placement(&self, event: &UserEvent) -> bool {
        let mut clicks = self.clicks.lock();
        let button_released = std::mem::take(&mut clicks.button_released);
        match event {
            UserEvent::ButtonReleased(..) => {
                clicks.button_released = true;
                false
            }
            UserEvent::Click(button, click) if accept_drawing_button(*button) => {
                clicks.positions = [clicks.positions[1], Some(click.screen_pointer_position)];
                clicks.by_touch = !button_released;
                clicks.added_point = false;
                false
            }
            UserEvent::DoubleClick(button, _) if accept_drawing_button(*button) => {
                match clicks.positions {
                    [Some(first), Some(second)] => {
                        (first.x() - second.x()).hypot(first.y() - second.y()) <= clicks.reach_px()
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    pub(crate) fn point_added(&self) {
        self.clicks.lock().added_point = true;
    }

    pub(crate) fn added_point(&self) -> bool {
        self.clicks.lock().added_point
    }

    pub(crate) fn by_touch(&self) -> bool {
        self.clicks.lock().by_touch
    }

    pub(crate) fn reach_px(&self) -> f64 {
        self.clicks.lock().reach_px()
    }
}
