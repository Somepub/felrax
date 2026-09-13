use eframe::egui::{Frame, Rect, pos2};

pub fn get_main_frame() -> Frame {
    if felrax_core::platform::ui_profile::embedded_host() {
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

    #[cfg(all(not(target_os = "android"), feature = "android-preview"))]
    {
        use eframe::egui::Margin;

        Frame::NONE.inner_margin(Margin {
            top: 32,
            bottom: 58,
            left: 0,
            right: 0,
        })
    }

    #[cfg(all(not(target_os = "android"), not(feature = "android-preview")))]
    {
        Frame::NONE
    }
}

pub fn safe_insets() -> (f32, f32, f32, f32) {
    if felrax_core::platform::ui_profile::embedded_host() {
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
    #[cfg(all(not(target_os = "android"), feature = "android-preview"))]
    {
        (32.0, 58.0, 0.0, 0.0)
    }
    #[cfg(all(not(target_os = "android"), not(feature = "android-preview")))]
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
    let safe = safe_rect(rect);

    #[cfg(target_os = "android")]
    {
        let mut safe = safe;
        let (_, navigation_bottom, _, _) = safe_insets();
        let keyboard_bottom =
            crate::ui::platform::keyboard::keyboard_inset_bottom_px() as f32 / pixels_per_point;
        let keyboard_overlap = (keyboard_bottom - navigation_bottom).max(0.0);
        safe.max.y = (safe.max.y - keyboard_overlap).max(safe.min.y + 1.0);
        return safe;
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = pixels_per_point;
        safe
    }
}
