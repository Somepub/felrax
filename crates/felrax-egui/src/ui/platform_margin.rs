use eframe::egui::{Frame, Rect, pos2};

pub fn get_main_frame() -> Frame {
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

pub fn get_top_margin() -> f32 {
    #[cfg(any(target_os = "android", feature = "android-preview"))]
    {
        48.0
    }
    #[cfg(not(any(target_os = "android", feature = "android-preview")))]
    {
        16.0
    }
}

pub fn safe_insets() -> (f32, f32, f32, f32) {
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

/// Shrinks a screen rectangle to the platform's usable area.
///
/// Insets are ordered as top, bottom, left, right.
pub fn safe_rect(rect: Rect) -> Rect {
    let (top, bottom, left, right) = safe_insets();

    Rect::from_min_max(
        pos2(rect.left() + left, rect.top() + top),
        pos2(rect.right() - right, rect.bottom() - bottom),
    )
}
