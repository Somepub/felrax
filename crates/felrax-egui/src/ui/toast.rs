//! Transient UI notifications with optional actions.

#![allow(dead_code)]

use crate::ui::components::{ActionButtonSpec, tokens};
use crate::ui::components::{
    ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, UiIcon, UiTheme,
};
use eframe::egui::{Align2, Area, Color32, Frame, Order, Pos2, RichText, Stroke, Ui};
use std::collections::{HashSet, VecDeque};
use tokens::{FM, FS};

const DEFAULT_TOAST_SECONDS: f32 = 1.2;
const MAX_VISIBLE_TOASTS: usize = 3;
const MAX_QUEUED_TOASTS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ToastKind {
    Error,
    Warning,
    Info,
    Success,
}

#[derive(Debug, Clone)]
pub struct Toast {
    text: String,
    kind: ToastKind,
    seconds: f32,
    action: Option<ToastActionSpec>,
}

#[derive(Debug, Clone)]
pub struct ToastActionSpec {
    pub label: String,
    pub action: ToastAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToastAction {
    OpenGroups,
}

impl Toast {
    pub fn error(message: impl Into<String>) -> Self {
        Self::new(message, ToastKind::Error)
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self::new(message, ToastKind::Warning)
    }

    pub fn info(message: impl Into<String>) -> Self {
        Self::new(message, ToastKind::Info)
    }

    pub fn success(message: impl Into<String>) -> Self {
        Self::new(message, ToastKind::Success)
    }

    pub fn with_action(mut self, label: impl Into<String>, action: ToastAction) -> Self {
        self.action = Some(ToastActionSpec {
            label: label.into(),
            action,
        });
        self
    }

    pub fn with_duration_seconds(mut self, seconds: f32) -> Self {
        self.seconds = seconds.max(0.1);
        self
    }

    fn new(message: impl Into<String>, kind: ToastKind) -> Self {
        Self {
            text: message.into(),
            kind,
            seconds: DEFAULT_TOAST_SECONDS,
            action: None,
        }
    }

    fn key(&self) -> (ToastKind, String) {
        (self.kind, self.text.clone())
    }
}

#[derive(Debug, Clone)]
struct ActiveToast {
    toast: Toast,
    remaining: f32,
}

pub struct Toasts {
    anchor: Align2,
    offset: Pos2,
    active: Vec<ActiveToast>,
    queued: VecDeque<Toast>,
    known: HashSet<(ToastKind, String)>,
}

impl Toasts {
    pub fn new() -> Self {
        Self {
            anchor: Align2::RIGHT_TOP,
            offset: Pos2::new(-12.0, 12.0),
            active: Vec::new(),
            queued: VecDeque::new(),
            known: HashSet::new(),
        }
    }

    pub fn anchor(mut self, anchor: Align2, offset: impl Into<Pos2>) -> Self {
        self.anchor = anchor;
        self.offset = offset.into();
        self
    }

    pub fn add(&mut self, toast: Toast) -> &mut Self {
        let key = toast.key();
        if self.known.contains(&key) {
            return self;
        }
        if self.queued.len() >= MAX_QUEUED_TOASTS
            && let Some(dropped) = self.queued.pop_front()
        {
            self.known.remove(&dropped.key());
        }
        self.known.insert(key);
        self.queued.push_back(toast);
        self
    }

    pub fn show(&mut self, ui: &mut Ui) -> Vec<ToastAction> {
        let dt = ui.input(|input| input.unstable_dt).min(0.1);
        for active in &mut self.active {
            active.remaining -= dt;
        }
        self.remove_expired();
        self.fill_visible();

        let max_width = (ui.ctx().content_rect().width() - 24.0).clamp(180.0, 360.0);
        let mut offset = self.offset;
        let mut close = Vec::new();
        let mut actions = Vec::new();
        for (index, active) in self.active.iter().enumerate() {
            let palette = toast_palette(active.toast.kind);
            let action = active.toast.action.clone();
            let mut action_clicked = None;
            let slot_id = ui.scope_id().with(("felrax_toast", index));
            let response = Area::new(slot_id)
                .anchor(self.anchor, offset.to_vec2())
                .order(Order::Tooltip)
                .interactable(true)
                .show(ui.ctx(), |ui| {
                    ui.set_max_width(max_width);
                    Frame::new()
                        .fill(palette.background)
                        .stroke(Stroke::new(1.0, palette.border))
                        .corner_radius(9.0)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    palette
                                        .icon
                                        .rich_text()
                                        .size(FM)
                                        .strong()
                                        .color(palette.accent),
                                );
                                ui.label(
                                    RichText::new(&active.toast.text)
                                        .size(FS)
                                        .color(Color32::from_rgb(232, 232, 232)),
                                );
                                if let Some(action) = action.as_ref()
                                    && ComponentButtons::action_button(
                                        ui,
                                        ActionButtonSpec {
                                            theme: UiTheme::tactical_dark(),
                                            label: &action.label,
                                            id: ui.scope_id().with(("felrax_toast_action", index)),
                                            variant: ButtonVariant::Secondary,
                                            content: ButtonContent::IconLeading(UiIcon::CaretRight),
                                            size: ButtonSize::Tiny,
                                            enabled: true,
                                        },
                                    )
                                {
                                    action_clicked = Some(action.action);
                                }
                            });
                        });
                })
                .response;
            if response.clicked() {
                close.push(index);
            }
            if let Some(action) = action_clicked {
                actions.push(action);
                if !close.contains(&index) {
                    close.push(index);
                }
            }
            offset.y += response.rect.height() + 8.0;
        }

        for index in close.into_iter().rev() {
            let removed = self.active.remove(index);
            self.known.remove(&removed.toast.key());
        }
        if !self.active.is_empty() || !self.queued.is_empty() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        actions
    }

    fn remove_expired(&mut self) {
        let mut index = 0;
        while index < self.active.len() {
            if self.active[index].remaining <= 0.0 {
                let removed = self.active.remove(index);
                self.known.remove(&removed.toast.key());
            } else {
                index += 1;
            }
        }
    }

    fn fill_visible(&mut self) {
        while self.active.len() < MAX_VISIBLE_TOASTS {
            let Some(toast) = self.queued.pop_front() else {
                break;
            };
            self.active.push(ActiveToast {
                remaining: toast.seconds,
                toast,
            });
        }
    }
}

struct ToastPalette {
    icon: UiIcon,
    accent: Color32,
    background: Color32,
    border: Color32,
}

fn toast_palette(kind: ToastKind) -> ToastPalette {
    let (icon, accent) = match kind {
        ToastKind::Error => (UiIcon::Alert, Color32::from_rgb(255, 132, 140)),
        ToastKind::Warning => (UiIcon::Alert, Color32::from_rgb(235, 184, 100)),
        ToastKind::Info => (UiIcon::Info, Color32::from_rgb(103, 190, 232)),
        ToastKind::Success => (UiIcon::Check, Color32::from_rgb(103, 232, 199)),
    };
    ToastPalette {
        icon,
        accent,
        background: Color32::from_rgba_unmultiplied(22, 22, 22, 246),
        border: accent.gamma_multiply(0.55),
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_VISIBLE_TOASTS, Toast, Toasts};

    #[test]
    fn duplicate_toasts_are_coalesced_and_overflow_waits() {
        let mut toasts = Toasts::new();
        toasts.add(Toast::error("same error"));
        toasts.add(Toast::error("same error"));
        for index in 0..5 {
            toasts.add(Toast::info(format!("message {index}")));
        }

        assert_eq!(toasts.queued.len(), 6);
        toasts.fill_visible();
        assert_eq!(toasts.active.len(), MAX_VISIBLE_TOASTS);
        assert_eq!(toasts.queued.len(), 3);
    }
}
