use eframe::egui::{Align2, Area, Button, Id, Image, Ui, include_image, vec2};

pub struct MenuIcons<'a> {
    show_overlay: &'a mut bool,
}

impl<'a> MenuIcons<'a> {
    pub fn new(show_overlay: &'a mut bool) -> Self {
        Self { show_overlay }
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

        let pointer_img =
            Image::from(include_image!("../../assets/pointer.svg")).fit_to_exact_size(icon_size);
        if ui.add(Button::image(pointer_img).frame(false)).clicked() {
            *self.show_overlay = true;
        }

        let star_img =
            Image::from(include_image!("../../assets/star.svg")).fit_to_exact_size(icon_size);
        if ui.add(Button::image(star_img).frame(false)).clicked() {}

        let flag_img =
            Image::from(include_image!("../../assets/flag.svg")).fit_to_exact_size(icon_size);
        if ui.add(Button::image(flag_img).frame(false)).clicked() {}
    }
}
