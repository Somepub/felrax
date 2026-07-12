use eframe::egui::Frame;

pub fn get_main_frame() -> Frame {
    #[cfg(target_os = "android")]
    {
        use eframe::egui::Margin;
        use felrax_core::util::orientation::is_landscape;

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

pub fn get_top_margin() -> f32 {
    #[cfg(target_os = "android")]
    {
        48.0
    }
    #[cfg(not(target_os = "android"))]
    {
        16.0
    }
}

pub fn safe_insets() -> (f32, f32, f32, f32) {
    #[cfg(target_os = "android")]
    {
        use felrax_core::util::orientation::is_landscape;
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
