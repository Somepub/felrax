use eframe::{
    egui::{
        Align, Align2, Area, Color32, Frame, Id, Image, ImageSource, Layout, Margin, Rect,
        Response, Sense, SizeHint, TextureOptions, Ui, Vec2, include_image, load::TexturePoll,
        pos2, vec2,
    },
    emath::OrderedFloat,
};

enum IconType {
    Pointer,
    Tiles,
}

pub struct MenuIcons<'a> {
    show_drawing_features: &'a mut bool,
    show_tiles_switch: &'a mut bool,
}

impl<'a> MenuIcons<'a> {
    pub fn new(show_drawing_features: &'a mut bool, show_tiles_switch: &'a mut bool) -> Self {
        Self {
            show_drawing_features,
            show_tiles_switch,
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
        let icon_size = vec2(48.0, 48.0);

        let icons: &[(IconType, ImageSource<'static>)] = &[
            (
                IconType::Pointer,
                include_image!("../../assets/pointer.svg"),
            ),
            (IconType::Tiles, include_image!("../../assets/tiles.svg")),
        ];

        for (label, image) in icons {
            if self.shadow_icon(ui, icon_size, image.clone()).clicked() {
                match label {
                    IconType::Pointer => *self.show_drawing_features = true,
                    IconType::Tiles => *self.show_tiles_switch = true,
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
