use eframe::egui::{Color32, Frame, Margin};

#[derive(Clone, Copy, Debug, Default)]
pub struct SafeInsets {
    pub left: f32,
    pub bottom: f32,
    pub top: f32,
    pub right: f32,
}

impl SafeInsets {
    pub fn as_tuple(self) -> (f32, f32, f32, f32) {
        (self.left, self.bottom, self.top, self.right)
    }
}

pub fn safe_insets() -> (f32, f32, f32, f32) {
    platform_safe_insets().as_tuple()
}

pub fn get_top_margin() -> f32 {
    let (_, _, top, _) = safe_insets();
    12.0 + top
}

pub fn get_main_frame() -> Frame {
    Frame::new()
        .fill(Color32::BLACK)
        .inner_margin(Margin::same(0))
}

fn platform_safe_insets() -> SafeInsets {
    #[cfg(target_os = "android")]
    {
        android_safe_insets()
    }

    #[cfg(not(target_os = "android"))]
    {
        SafeInsets::default()
    }
}

#[cfg(target_os = "android")]
fn android_safe_insets() -> SafeInsets {
    SafeInsets::default()
}
