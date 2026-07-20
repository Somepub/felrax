use super::tokens::*;
use eframe::egui::{Color32, Frame, Id, Margin, Pos2, RichText, Stroke, Ui, Vec2, Window};

#[derive(Clone, Debug)]
pub struct FloatingWindowSpec {
    pub id: Id,
    pub title: String,
    pub pos: Pos2,
    pub default_size: Vec2,
    pub min_size: Vec2,
    pub fill: Color32,
    pub border_color: Color32,
    pub inner_margin: Margin,
    pub collapsible: bool,
    pub resizable: bool,
}

impl FloatingWindowSpec {
    pub fn new(id: Id, title: impl Into<String>, pos: Pos2) -> Self {
        Self {
            id,
            title: title.into(),
            pos,
            default_size: Vec2::new(420.0, 300.0),
            min_size: Vec2::new(200.0, 150.0),
            fill: Color32::from_rgb(20, 20, 20),
            border_color: Color32::TRANSPARENT,
            inner_margin: Margin::same(10),
            collapsible: true,
            resizable: true,
        }
    }

    pub fn default_size(mut self, size: Vec2) -> Self {
        self.default_size = size;
        self
    }

    pub fn min_size(mut self, size: Vec2) -> Self {
        self.min_size = size;
        self
    }

    pub fn border_color(mut self, color: Color32) -> Self {
        self.border_color = color;
        self
    }

    pub fn fill(mut self, color: Color32) -> Self {
        self.fill = color;
        self
    }

    pub fn inner_margin(mut self, margin: Margin) -> Self {
        self.inner_margin = margin;
        self
    }

    pub fn collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FloatingWindowResult {
    pub shown: bool,
    pub expanded: bool,
    pub close_clicked: bool,
}

pub struct ComponentWindows;

impl ComponentWindows {
    pub fn floating_window(
        ui: &mut Ui,
        spec: FloatingWindowSpec,
        add_contents: impl FnOnce(&mut Ui),
    ) -> FloatingWindowResult {
        let mut open = true;
        let response = Window::new(RichText::new(spec.title).size(FM).strong())
            .id(spec.id)
            .open(&mut open)
            .collapsible(spec.collapsible)
            .resizable(spec.resizable)
            .default_pos(spec.pos)
            .default_size(spec.default_size)
            .min_size(spec.min_size)
            .frame(
                Frame::NONE
                    .fill(spec.fill)
                    .stroke(Stroke::new(2.0, spec.border_color))
                    .inner_margin(spec.inner_margin),
            )
            .show(ui.ctx(), add_contents);

        let Some(response) = response else {
            return FloatingWindowResult {
                shown: false,
                expanded: false,
                close_clicked: !open,
            };
        };

        FloatingWindowResult {
            shown: true,
            expanded: response.inner.is_some(),
            close_clicked: !open,
        }
    }
}
