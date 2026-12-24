//! Media components for reusable UI components.

use eframe::egui::{
    Color32, ColorImage, Rect, Sense, TextureHandle, TextureId, Ui, Vec2, pos2, vec2,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitMode {
    Contain,
    Cover,
    Width,
    Height,
}

#[derive(Clone, Copy, Debug)]
pub struct TextureFit {
    pub available: Vec2,
    pub mode: FitMode,
}

impl TextureFit {
    pub fn contain(available: Vec2) -> Self {
        Self {
            available,
            mode: FitMode::Contain,
        }
    }

    pub fn cover(available: Vec2) -> Self {
        Self {
            available,
            mode: FitMode::Cover,
        }
    }

    pub fn width(width: f32, natural: Vec2) -> Self {
        let aspect = safe_aspect(natural);

        Self {
            available: vec2(width, width / aspect),
            mode: FitMode::Width,
        }
    }
}

pub struct ComponentMedia;

impl ComponentMedia {
    pub fn texture(ui: &mut Ui, texture: &TextureHandle, fit: TextureFit) -> Rect {
        Self::texture_id(ui, texture.id(), texture.size_vec2(), fit)
    }

    pub fn texture_id(ui: &mut Ui, texture_id: TextureId, natural: Vec2, fit: TextureFit) -> Rect {
        let display_size = fit_size(natural, fit.available, fit.mode);
        let (outer_rect, _) = ui.allocate_exact_size(fit.available, Sense::hover());

        let image_rect = Rect::from_center_size(outer_rect.center(), display_size);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

        ui.painter()
            .with_clip_rect(outer_rect)
            .image(texture_id, image_rect, uv, Color32::WHITE);

        image_rect
    }

    pub fn texture_width(ui: &mut Ui, texture: &TextureHandle, width: f32) -> Rect {
        let natural = texture.size_vec2();
        let aspect = safe_aspect(natural);
        let available = vec2(width, width / aspect);

        Self::texture(
            ui,
            texture,
            TextureFit {
                available,
                mode: FitMode::Width,
            },
        )
    }

    pub fn color_image_from_rgba(width: u32, height: u32, rgba: &[u8]) -> ColorImage {
        ColorImage::from_rgba_unmultiplied([width as usize, height as usize], rgba)
    }

    pub fn transparent_color_image(width: u32, height: u32) -> ColorImage {
        let rgba = vec![0; width as usize * height as usize * 4];

        ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba)
    }

    pub fn paint_texture_contained(
        ui: &Ui,
        texture_id: TextureId,
        natural: Vec2,
        target_rect: Rect,
        max_size: Vec2,
    ) -> Rect {
        let natural = vec2(natural.x.max(1.0), natural.y.max(1.0));

        let scale = (max_size.x / natural.x)
            .min(max_size.y / natural.y)
            .min(1.0);

        let display_size = natural * scale;
        let image_rect = Rect::from_center_size(target_rect.center(), display_size);

        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

        ui.painter()
            .with_clip_rect(target_rect)
            .image(texture_id, image_rect, uv, Color32::WHITE);

        image_rect
    }
}

fn fit_size(natural: Vec2, available: Vec2, mode: FitMode) -> Vec2 {
    let natural = vec2(natural.x.max(1.0), natural.y.max(1.0));
    let available = vec2(available.x.max(1.0), available.y.max(1.0));

    let sx = available.x / natural.x;
    let sy = available.y / natural.y;

    let scale = match mode {
        FitMode::Contain => sx.min(sy),
        FitMode::Cover => sx.max(sy),
        FitMode::Width => sx,
        FitMode::Height => sy,
    };

    natural * scale
}

fn safe_aspect(size: Vec2) -> f32 {
    if size.y > 0.0 { size.x / size.y } else { 1.6 }
}
