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
                bottom: 0,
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

pub fn panel_screen_geometry(rect: Rect) -> (Rect, bool) {
    #[cfg(target_os = "android")]
    {
        let landscape = felrax_core::platform::orientation::is_landscape();
        let (top, left, right) = if ui_profile::embedded_host() {
            (0.0, 0.0, 0.0)
        } else if landscape {
            (32.0, 0.0, 48.0)
        } else {
            (32.0, 0.0, 0.0)
        };

        (
            Rect::from_min_max(
                pos2(rect.left() + left, rect.top() + top),
                pos2(rect.right() - right, rect.bottom()),
            ),
            !landscape,
        )
    }

    #[cfg(not(target_os = "android"))]
    (safe_rect(rect), rect.height() > rect.width())
}
