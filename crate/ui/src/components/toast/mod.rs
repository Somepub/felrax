use eframe::egui::WidgetText;
use egui_toast::ToastKind;

pub struct Toast {}

#[allow(warnings)]
impl Toast {
    pub fn error(e: &str) -> egui_toast::Toast {
        egui_toast::Toast {
            text: WidgetText::from(e),
            kind: ToastKind::Error,
            ..Default::default()
        }
    }

    pub fn warning(w: &str) -> egui_toast::Toast {
        egui_toast::Toast {
            text: WidgetText::from(w),
            kind: ToastKind::Warning,
            ..Default::default()
        }
    }

    pub fn info(i: &str) -> egui_toast::Toast {
        egui_toast::Toast {
            text: WidgetText::from(i),
            kind: ToastKind::Info,
            ..Default::default()
        }
    }

    pub fn success(s: &str) -> egui_toast::Toast {
        egui_toast::Toast {
            text: WidgetText::from(s),
            kind: ToastKind::Success,
            ..Default::default()
        }
    }
}
