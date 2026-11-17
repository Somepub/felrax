//! Margin handling for platform-specific UI adapters.

#[cfg(target_os = "android")]
use crate::ui as ui_module;
use eframe::egui::{Frame, Rect, pos2};
use felrax_core::ui_profile;

pub fn get_main_frame() -> Frame {
    if ui_profile::embedded_host() {
        return Frame::NONE;
    }

    #[cfg(target_os = "android")]
    {
        use eframe::egui::Margin;
        use felrax_core::platform::orientation::is_landscape;

        Frame::NONE.inner_margin(if is_landscape() {
            Margin {
                top: 32,
                bottom: 0,
                left: 0,
                right: 48,
            }
        } else {
            Margin {
                top: 32,
                bottom: 58,
                left: 0,
                right: 0,
            }
        })
    }

    #[cfg(not(target_os = "android"))]
    {
        Frame::NONE
    }
}

pub fn safe_insets() -> (f32, f32, f32, f32) {
    if ui_profile::embedded_host() {
        return (0.0, 0.0, 0.0, 0.0);
    }

    #[cfg(target_os = "android")]
    {
        use felrax_core::platform::orientation::is_landscape;
        if is_landscape() {
            (32.0, 0.0, 0.0, 48.0)
        } else {
            (32.0, 58.0, 0.0, 0.0)
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        (0.0, 0.0, 0.0, 0.0)
    }
}

pub fn safe_rect(rect: Rect) -> Rect {
    let (top, bottom, left, right) = safe_insets();

    Rect::from_min_max(
        pos2(rect.left() + left, rect.top() + top),
        pos2(rect.right() - right, rect.bottom() - bottom),
    )
}

pub fn keyboard_safe_rect(rect: Rect, pixels_per_point: f32) -> Rect {
    #[cfg(target_os = "android")]
    {
        let mut safe = safe_rect(rect);
        let (_, navigation_bottom, _, _) = safe_insets();
        let keyboard_bottom = ui_module::platform::keyboard::keyboard_inset_bottom_px() as f32
            / pixels_per_point.max(f32::EPSILON);
        let keyboard_overlap = (keyboard_bottom - navigation_bottom).max(0.0);
        safe.max.y = (safe.max.y - keyboard_overlap).max(safe.min.y + 1.0);
        safe
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = pixels_per_point;
        safe_rect(rect)
    }
}

pub fn panel_screen_geometry(rect: Rect, pixels_per_point: f32) -> (Rect, bool) {
    #[cfg(target_os = "android")]
    {
        use felrax_core::platform::orientation::is_landscape;

        let landscape = is_landscape();
        (keyboard_safe_rect(rect, pixels_per_point), !landscape)
    }

    #[cfg(not(target_os = "android"))]
    (
        keyboard_safe_rect(rect, pixels_per_point),
        rect.height() > rect.width(),
    )
}
