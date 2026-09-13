use crate::text::usvg_fontdb;
use egui_phosphor_icons::Icon;
use galileo::decoded_image::DecodedImage;
use galileo_types::cartesian::Size;
use resvg::usvg::Tree;
use std::sync::Arc;
use tiny_skia::{Pixmap, Transform};

pub struct RasterizedSymbol {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub fn rasterize_symbol_rgba(
    svg: &str,
    width: u32,
    height: u32,
    dpi_scale: f32,
) -> Option<RasterizedSymbol> {
    rasterize_symbol_rgba_with_fit(svg, width, height, dpi_scale, false)
}

pub fn rasterize_symbol_rgba_contained(
    svg: &str,
    width: u32,
    height: u32,
    dpi_scale: f32,
) -> Option<RasterizedSymbol> {
    rasterize_symbol_rgba_with_fit(svg, width, height, dpi_scale, true)
}

fn rasterize_symbol_rgba_with_fit(
    svg: &str,
    width: u32,
    height: u32,
    dpi_scale: f32,
    contain: bool,
) -> Option<RasterizedSymbol> {
    let mut opts = resvg::usvg::Options::default();
    opts.fontdb = usvg_fontdb();

    let tree = Tree::from_str(svg, &opts).ok()?;

    let scale = dpi_scale.max(1.0);
    let physical_width = (width as f32 * scale) as u32;
    let physical_height = (height as f32 * scale) as u32;

    let mut pixmap = Pixmap::new(physical_width, physical_height)?;

    let svg_size = tree.size();
    let sx = physical_width as f32 / svg_size.width();
    let sy = physical_height as f32 / svg_size.height();
    let transform = if contain {
        let scale = sx.min(sy);
        let tx = (physical_width as f32 - svg_size.width() * scale) * 0.5;
        let ty = (physical_height as f32 - svg_size.height() * scale) * 0.5;
        Transform::from_row(scale, 0.0, 0.0, scale, tx, ty)
    } else {
        Transform::from_scale(sx, sy)
    };

    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|px| {
            let a = px.alpha();

            if a == 0 {
                [0, 0, 0, 0]
            } else {
                let r = ((px.red() as u16 * 255) / a as u16) as u8;
                let g = ((px.green() as u16 * 255) / a as u16) as u8;
                let b = ((px.blue() as u16 * 255) / a as u16) as u8;

                [r, g, b, a]
            }
        })
        .collect();

    Some(RasterizedSymbol {
        rgba,
        width: physical_width,
        height: physical_height,
    })
}

pub fn rasterize_symbol_svg(
    svg: &str,
    width: u32,
    height: u32,
    dpi_scale: f32,
) -> Option<Arc<DecodedImage>> {
    let rendered = rasterize_symbol_rgba(svg, width, height, dpi_scale)?;

    let image =
        DecodedImage::from_raw(rendered.rgba, Size::new(rendered.width, rendered.height)).ok()?;

    Some(Arc::new(image))
}

pub fn rasterize_phosphor_icon(
    name: &str,
    color: galileo::Color,
    size_px: u32,
) -> Option<Arc<DecodedImage>> {
    let glyph = Icon::from_name(name)?.as_str();
    let color = format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        color.r(),
        color.g(),
        color.b(),
        color.a()
    );
    let size = size_px.max(1);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}"><text x="{}" y="{}" text-anchor="middle" font-family="Phosphor" font-size="{size}" fill="{color}">{glyph}</text></svg>"#,
        size as f32 * 0.5,
        size as f32 * 0.82
    );
    rasterize_symbol_svg(&svg, size, size, 1.0)
}

pub fn rasterize_phosphor_badge(name: &str, size_px: u32) -> Option<Arc<DecodedImage>> {
    let glyph = Icon::from_name(name)?.as_str();
    let size = size_px.max(1);
    let stroke = (size as f32 * 0.055).clamp(1.5, 4.0);
    let icon_size = (size as f32 * 0.72).max(8.0);
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}"><text x="{}" y="{}" text-anchor="middle" font-family="Phosphor" font-size="{icon_size}" fill="#ffffff" stroke="#2ae674" stroke-width="{stroke}" stroke-linejoin="round" paint-order="stroke fill">{glyph}</text></svg>"##,
        size as f32 * 0.5,
        size as f32 * 0.78,
    );
    rasterize_symbol_svg(&svg, size, size, 1.0)
}
