use eframe::{
    egui::{
        Align, Align2, Area, Color32, Id, ImageSource, Layout, Rect, Response, Sense, SizeHint,
        TextureOptions, Ui, Vec2, include_image, load::TexturePoll, pos2, vec2,
    },
    emath::OrderedFloat,
};

use crate::components::{Panel, UiStateHandle};

pub struct MenuIcons {
    ui_state: UiStateHandle,
}

impl MenuIcons {
    pub fn new(ui_state: UiStateHandle) -> Self {
        Self { ui_state }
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
            (Panel::Camera, include_image!("../../assets/camera.svg")),
            (Panel::Marker, include_image!("../../assets/pointer.svg")),
            (Panel::Drawer, include_image!("../../assets/pencil.svg")),
            (Panel::Tiles, include_image!("../../assets/tiles.svg")),
            (Panel::Plugins, include_image!("../../assets/plugins.svg")),
            (Panel::Settings, include_image!("../../assets/settings.svg")),
            (Panel::Groups, include_image!("../../assets/groups.svg")),
        ];

        for (label, image) in icons {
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
            ui.add_space(6.0);
        }
    }

    fn shadow_icon(&mut self, ui: &mut Ui, size: Vec2, image: ImageSource<'static>) -> Response {
        // AI code - I couldn't figure out myself, the AI code is shit and doesn't work like I want it XD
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
