use eframe::egui::emath::OrderedFloat;
use eframe::egui::{
    Align, Align2, Area, Color32, Id, ImageSource, Layout, Rect, Response, Sense, SizeHint,
    TextureOptions, Ui, Vec2, include_image, load::TexturePoll, pos2, vec2,
};

use crate::components::{Panel, UiStateHandle};

pub struct MenuIcons {
    ui_state: UiStateHandle,
    active_streams: usize,
}

impl MenuIcons {
    pub fn new(ui_state: UiStateHandle, active_streams: usize) -> Self {
        Self {
            ui_state,
            active_streams,
        }
    }

    pub fn show(mut self, ui: &mut Ui) {
        Area::new(Id::new("menu_icons"))
            .anchor(Align2::LEFT_TOP, [16.0, super::get_top_margin()])
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    self.render_icons(ui);
                });
            });
    }

    fn render_icons(&mut self, ui: &mut Ui) {
        #[cfg(not(target_os = "android"))]
        let icon_size = vec2(48.0, 48.0);
        #[cfg(target_os = "android")]
        let icon_size = vec2(32.0, 32.0);

        let icons: &[(Panel, ImageSource<'static>)] = &[
            (Panel::Camera, include_image!("../../../assets/camera.svg")),
            (Panel::Marker, include_image!("../../../assets/pointer.svg")),
            (Panel::Drawer, include_image!("../../../assets/pencil.svg")),
            (Panel::Tiles, include_image!("../../../assets/tiles.svg")),
            (
                Panel::Plugins,
                include_image!("../../../assets/plugins.svg"),
            ),
            (
                Panel::Settings,
                include_image!("../../../assets/settings.svg"),
            ),
            (Panel::Groups, include_image!("../../../assets/groups.svg")),
        ];

        for (label, image) in icons {
            // Wrap camera icon in a relative-layout container so we can
            // paint a badge dot over it when streams are active.
            if *label == Panel::Camera && self.active_streams > 0 {
                let (outer_rect, outer_resp) =
                    ui.allocate_exact_size(icon_size + vec2(0.0, 0.0), Sense::hover());
                // Draw the icon normally inside that rect.
                let mut icon_ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(outer_rect));
                let resp = self.shadow_icon(&mut icon_ui, icon_size, image.clone());
                // Red badge in the top-right corner.
                let badge_center = outer_rect.right_top() + vec2(-4.0, 4.0);
                ui.painter()
                    .circle_filled(badge_center, 5.0, Color32::from_rgb(220, 50, 50));
                ui.painter().circle_stroke(
                    badge_center,
                    5.0,
                    eframe::egui::Stroke::new(1.5, Color32::WHITE),
                );
                if resp.clicked() || outer_resp.clicked() {
                    let mut state = self.ui_state.write();
                    state.toggle_panel(Panel::Camera);
                }
            } else {
                if self.shadow_icon(ui, icon_size, image.clone()).clicked() {
                    let mut state = self.ui_state.write();
                    match label {
                        Panel::Camera => state.toggle_panel(Panel::Camera),
                        Panel::Marker => state.toggle_panel(Panel::Marker),
                        Panel::Tiles => state.toggle_panel(Panel::Tiles),
                        Panel::Drawer => state.toggle_panel(Panel::Drawer),
                        Panel::Plugins => state.toggle_panel(Panel::Plugins),
                        Panel::Settings => state.toggle_panel(Panel::Settings),
                        Panel::Groups => state.toggle_panel(Panel::Groups),
                    }
                }
            }
            ui.add_space(6.0);
        }
    }

    fn shadow_icon(&mut self, ui: &mut Ui, size: Vec2, image: ImageSource<'static>) -> Response {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let child = ui.child_ui(rect, Layout::top_down(Align::Min), None);

        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let painter = child.painter();

        let outline_color = Color32::from_black_alpha(255);
        let shadow_rect = rect.expand(1.2);
        let fg_rect = rect;

        if let Ok(TexturePoll::Ready { texture }) = image.clone().load(
            child.ctx(),
            TextureOptions::LINEAR,
            SizeHint::Scale(OrderedFloat(1.0)),
        ) {
            let tex_id = texture.id;

            let offsets = [
                vec2(-1.0, 0.0),
                vec2(1.0, 0.0),
                vec2(0.0, -1.0),
                vec2(0.0, 1.0),
                vec2(-1.0, -1.0),
                vec2(-1.0, 1.0),
                vec2(1.0, -1.0),
                vec2(1.0, 1.0),
            ];

            for off in offsets {
                painter.image(tex_id, shadow_rect.translate(off), uv, outline_color);
            }
        }

        let ppp = ui.ctx().pixels_per_point();
        let scale = OrderedFloat(ppp * 2.0);
        if let Ok(TexturePoll::Ready { texture }) =
            image.load(child.ctx(), TextureOptions::LINEAR, SizeHint::Scale(scale))
        {
            let tex_id = texture.id;
            painter.image(tex_id, fg_rect, uv, Color32::WHITE);
        }

        response
    }
}
