//! Margin handling for platform-specific UI adapters.

use eframe::egui::{Frame, Rect, pos2};
use felrax_core::ui_profile;

#[cfg(target_os = "android")]
use crate::ui as ui_module;

#[cfg(target_os = "android")]
use crate::ui::platform::keyboard::platform_safe_insets_px;

pub fn get_main_frame(pixels_per_point: f32, edge_to_edge_map: bool) -> Frame {
    if ui_profile::embedded_host() {
        return Frame::NONE;
    }

    #[cfg(target_os = "android")]
    {
        use eframe::egui::Margin;

        if edge_to_edge_map {
            return Frame::NONE;
        }

        let (top, bottom, left, right) = safe_insets(pixels_per_point);
        let margin = |points: f32| points.round().clamp(0.0, i8::MAX as f32) as i8;
        Frame::NONE.inner_margin(Margin {
            top: margin(top),
            bottom: margin(bottom),
            left: margin(left),
            right: margin(right),
        })
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = pixels_per_point;
        let _ = edge_to_edge_map;
        Frame::NONE
    }
}

/// Safe system-area insets in egui points, returned as top, bottom, left, right.
pub fn safe_insets(pixels_per_point: f32) -> (f32, f32, f32, f32) {
    if ui_profile::embedded_host() {
        return (0.0, 0.0, 0.0, 0.0);
    }

    #[cfg(target_os = "android")]
    {
        let [left, top, right, bottom] = platform_safe_insets_px();
        let scale = pixels_per_point.max(f32::EPSILON);
        (
            top as f32 / scale,
            bottom as f32 / scale,
            left as f32 / scale,
            right as f32 / scale,
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = pixels_per_point;
        (0.0, 0.0, 0.0, 0.0)
    }
}

pub fn safe_rect(rect: Rect, pixels_per_point: f32) -> Rect {
    let (top, bottom, left, right) = safe_insets(pixels_per_point);

    Rect::from_min_max(
        pos2(rect.left() + left, rect.top() + top),
        pos2(rect.right() - right, rect.bottom() - bottom),
    )
}

pub fn keyboard_safe_rect(rect: Rect, pixels_per_point: f32) -> Rect {
    #[cfg(target_os = "android")]
    {
        let mut safe = safe_rect(rect, pixels_per_point);
        let (_, navigation_bottom, _, _) = safe_insets(pixels_per_point);
        let keyboard_bottom = ui_module::platform::keyboard::keyboard_inset_bottom_px() as f32
            / pixels_per_point.max(f32::EPSILON);
        let keyboard_overlap = (keyboard_bottom - navigation_bottom).max(0.0);
        safe.max.y = (safe.max.y - keyboard_overlap).max(safe.min.y + 1.0);
        safe
    }

    #[cfg(not(target_os = "android"))]
    {
        safe_rect(rect, pixels_per_point)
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
