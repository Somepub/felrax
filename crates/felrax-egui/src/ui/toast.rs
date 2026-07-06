#![allow(dead_code)]

use eframe::egui::WidgetText;
use egui_toast::ToastKind;

pub struct Toast;

impl Toast {
    pub fn error(message: impl Into<WidgetText>) -> egui_toast::Toast {
        Self::new(message, ToastKind::Error)
    }

    pub fn warning(message: impl Into<WidgetText>) -> egui_toast::Toast {
        Self::new(message, ToastKind::Warning)
    }

    pub fn info(message: impl Into<WidgetText>) -> egui_toast::Toast {
        Self::new(message, ToastKind::Info)
    }

    pub fn success(message: impl Into<WidgetText>) -> egui_toast::Toast {
        Self::new(message, ToastKind::Success)
    }

    fn new(message: impl Into<WidgetText>, kind: ToastKind) -> egui_toast::Toast {
        egui_toast::Toast {
            text: message.into(),
            kind,
            ..Default::default()
        }
    }
}
