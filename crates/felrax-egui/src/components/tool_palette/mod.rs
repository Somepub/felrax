mod actions;
mod body;
mod icons;
mod layout;
mod widgets;

use crate::components::UiStateHandle;
use eframe::egui::{Area, Color32, Frame, Id, Margin, Order, Rect, Ui, pos2, vec2};
use felrax_core::map::handler::{
    drawing::{DrawMode, DrawingStateHandle},
    marker::{MarkerMode, MarkerStateHandle},
    milgraphic::{GraphicMetaHandle, GraphicMode},
};

pub const TOOL_PALETTE_W: f32 = 468.0;

pub(crate) const NAV_W: f32 = 54.0;
pub(crate) const HEADER_H: f32 = 76.0;
pub(crate) const PORTRAIT_HEIGHT_FRACTION: f32 = 0.45;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PaletteTab {
    Points,
    Lines,
    Areas,
}

#[derive(Clone, Copy)]
pub(crate) enum PaletteIcon {
    Circle,
    Line,
    Rect,
    Text,
    Shield,
    Target,
    Pin,
    Cbrn,
}

#[derive(Clone, Copy)]
pub(crate) struct PaletteColors {
    pub bg: Color32,
    pub rail: Color32,
    pub header: Color32,
    pub chip: Color32,
    pub chip_hover: Color32,
    pub border: Color32,
    pub border_soft: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub section: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub danger_border: Color32,
    pub active_chip: Color32,
    pub active_chip_text: Color32,
    pub hint: Color32,
}

impl PaletteColors {
    pub fn v0() -> Self {
        Self {
            bg: Color32::from_rgb(18, 18, 18),
            rail: Color32::from_rgb(8, 9, 12),
            header: Color32::from_rgb(18, 18, 18),
            chip: Color32::from_rgb(34, 34, 34),
            chip_hover: Color32::from_rgb(43, 43, 43),
            border: Color32::from_rgb(54, 54, 54),
            border_soft: Color32::from_rgba_premultiplied(255, 255, 255, 18),
            text: Color32::from_rgb(245, 245, 245),
            text_muted: Color32::from_rgb(161, 161, 170),
            section: Color32::from_rgb(176, 190, 204),
            danger: Color32::from_rgb(255, 132, 140),
            danger_bg: Color32::from_rgb(58, 21, 27),
            danger_border: Color32::from_rgb(140, 56, 64),
            active_chip: Color32::from_rgb(235, 236, 238),
            active_chip_text: Color32::from_rgb(18, 18, 18),
            hint: Color32::from_rgb(190, 198, 208),
        }
    }
}

pub struct ToolPalette {
    menu_state: UiStateHandle,
    drawing: DrawingStateHandle,
    graphic_meta: GraphicMetaHandle,
    marker_meta: MarkerStateHandle,
}

impl ToolPalette {
    pub fn new(
        menu_state: UiStateHandle,
        drawing: DrawingStateHandle,
        graphic_meta: GraphicMetaHandle,
        marker_meta: MarkerStateHandle,
    ) -> Self {
        Self {
            menu_state,
            drawing,
            graphic_meta,
            marker_meta,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.wants_show() {
            return;
        }

        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let colors = PaletteColors::v0();
        let portrait = screen.height() > screen.width();

        let panel_rect = if portrait {
            let height = (screen.height() * PORTRAIT_HEIGHT_FRACTION).clamp(300.0, screen.height());

            Rect::from_min_max(
                pos2(screen.left(), screen.bottom() - height),
                pos2(screen.right(), screen.bottom()),
            )
        } else {
            let width = TOOL_PALETTE_W.min(screen.width());

            Rect::from_min_max(
                pos2(screen.right() - width, screen.top()),
                pos2(screen.right(), screen.bottom()),
            )
        };

        let tab_id = Id::new("tool_palette_selected_tab");
        let default_tab = self.default_tab();
        let mut tab = ctx.data(|data| data.get_temp(tab_id).unwrap_or(default_tab));

        Area::new(Id::new("tool_palette_overlay"))
            .order(Order::Foreground)
            .fixed_pos(panel_rect.min)
            .show(&ctx, |ui| {
                ui.set_min_size(panel_rect.size());
                ui.set_max_size(panel_rect.size());

                Frame::new()
                    .fill(colors.bg)
                    .inner_margin(Margin::same(0))
                    .show(ui, |ui| {
                        ui.set_min_size(panel_rect.size());
                        ui.set_max_size(panel_rect.size());

                        let full = ui.max_rect();

                        if portrait {
                            let handle = Rect::from_center_size(
                                pos2(full.center().x, full.top() + 10.0),
                                vec2(42.0, 4.0),
                            );

                            ui.painter().rect_filled(
                                handle,
                                2.0,
                                Color32::from_rgba_premultiplied(255, 255, 255, 44),
                            );
                        }

                        let rail_rect =
                            Rect::from_min_max(full.min, pos2(full.left() + NAV_W, full.bottom()));

                        let main_rect =
                            Rect::from_min_max(pos2(rail_rect.right(), full.top()), full.max);

                        self.show_nav_rail(ui, rail_rect, colors, &mut tab);
                        self.show_main(ui, main_rect, colors, tab);
                    });
            });

        ctx.data_mut(|data| data.insert_temp(tab_id, tab));
    }

    fn wants_show(&self) -> bool {
        let menu = self.menu_state.read();

        menu.show_marker_selection
            || menu.show_draw_selection
            || self.marker_meta.read().mode != MarkerMode::None
            || self.drawing.read().mode != DrawMode::None
            || self.graphic_meta.read().mode != GraphicMode::None
    }

    fn default_tab(&self) -> PaletteTab {
        let menu = self.menu_state.read();

        if menu.show_marker_selection {
            PaletteTab::Points
        } else if menu.show_draw_selection {
            PaletteTab::Lines
        } else if self.graphic_meta.read().mode != GraphicMode::None {
            PaletteTab::Areas
        } else {
            PaletteTab::Points
        }
    }

    fn set_tab_flags(&self, tab: PaletteTab) {
        let mut menu = self.menu_state.write();

        match tab {
            PaletteTab::Points => {
                menu.show_marker_selection = true;
                menu.show_draw_selection = false;
            }
            PaletteTab::Lines | PaletteTab::Areas => {
                menu.show_marker_selection = false;
                menu.show_draw_selection = true;
            }
        }
    }
}
