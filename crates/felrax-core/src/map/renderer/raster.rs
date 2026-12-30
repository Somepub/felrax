//! Raster handling for map renderer.

use crate::map::renderer::vehicle_model_svg;
use crate::milsymbol::MilSymbol;
use crate::{map::renderer::VehicleModelIdentity, text::usvg_fontdb};
use egui_phosphor_icons::Icon;
use galileo::decoded_image::DecodedImage;
use galileo_types::cartesian::{Size, Vector2};
use resvg::usvg::Tree;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
use tiny_skia::{Pixmap, Transform};

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;

pub struct RasterizedSymbol {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone)]
pub struct RasterizedMilSymbol {
    pub image: Arc<DecodedImage>,
    pub size: Size<u32>,
    pub anchor: Vector2<f32>,
}

const MAX_MILSYMBOL_RASTERS: usize = 64;

#[derive(Clone, Hash, PartialEq, Eq)]
struct MilSymbolRasterKey {
    sidc: String,
    svg: String,
    width: u32,
    height: u32,
    halo: u32,
}

impl MilSymbolRasterKey {
    fn new(symbol: &MilSymbol, width: u32, height: u32, halo: u32) -> Self {
        Self {
            sidc: symbol.sidc().to_owned(),
            svg: symbol.as_svg().to_owned(),
            width,
            height,
            halo,
        }
    }
}

#[derive(Default)]
struct MilSymbolRasterCache {
    rasters: HashMap<MilSymbolRasterKey, RasterizedMilSymbol>,
    order: VecDeque<MilSymbolRasterKey>,
}

#[cfg(not(target_arch = "wasm32"))]
static MILSYMBOL_RASTERS: OnceLock<parking_lot::Mutex<MilSymbolRasterCache>> = OnceLock::new();

#[cfg(target_arch = "wasm32")]
thread_local! {
    static MILSYMBOL_RASTERS: RefCell<MilSymbolRasterCache> = RefCell::default();
}

// Marker dimensions already include display DPI.
const POINT_SAMPLING: f32 = 2.0;

fn point_halo(dpi: f32) -> u32 {
    (2.0 * dpi).round().max(1.0) as u32
}

#[cfg(feature = "milgraphics")]
pub(crate) fn rasterize_point_graphic(
    svg: &str,
    side: u32,
    dpi: f32,
) -> Option<RasterizedMilSymbol> {
    let pad = point_halo(dpi);
    let key = MilSymbolRasterKey {
        sidc: String::new(),
        svg: svg.to_owned(),
        width: side,
        height: side,
        halo: pad,
    };
    if let Some(raster) = cached_milsymbol_raster(&key) {
        return Some(raster);
    }
    let source = rasterize_symbol_rgba_contained(svg, side, side, POINT_SAMPLING)?;
    let rendered = outline_raster(source, (pad as f32 * POINT_SAMPLING) as u32, [255; 4])?;
    let image =
        DecodedImage::from_raw(rendered.rgba, Size::new(rendered.width, rendered.height)).ok()?;
    let side = side + pad * 2;
    let raster = RasterizedMilSymbol {
        image: Arc::new(image),
        size: Size::new(side, side),
        anchor: Vector2::new(0.5, 0.5),
    };
    cache_milsymbol_raster(key, raster.clone());
    Some(raster)
}

pub fn rasterize_milsymbol(
    symbol: &MilSymbol,
    dpi_scale: f32,
    outline: Option<bool>,
) -> Option<RasterizedMilSymbol> {
    let width = symbol.width().ceil();
    let height = symbol.height().ceil();
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return None;
    }
    let width = width as u32;
    let height = height as u32;
    let halo = if crate::milsymbol::symbol_outline(&symbol.metadata().symbol_set, outline) {
        point_halo(dpi_scale)
    } else {
        0
    };
    let key = MilSymbolRasterKey::new(symbol, width, height, halo);
    if let Some(raster) = cached_milsymbol_raster(&key) {
        return Some(raster);
    }

    let raster = rasterize_milsymbol_with_outline(symbol, POINT_SAMPLING, halo as f32, [255; 4])?;
    cache_milsymbol_raster(key, raster.clone());
    Some(raster)
}

fn cached_milsymbol_raster(key: &MilSymbolRasterKey) -> Option<RasterizedMilSymbol> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        MILSYMBOL_RASTERS
            .get_or_init(|| parking_lot::Mutex::new(MilSymbolRasterCache::default()))
            .lock()
            .rasters
            .get(key)
            .cloned()
    }
    #[cfg(target_arch = "wasm32")]
    {
        MILSYMBOL_RASTERS.with(|cache| cache.borrow().rasters.get(key).cloned())
    }
}

fn cache_milsymbol_raster(key: MilSymbolRasterKey, raster: RasterizedMilSymbol) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let cache = MILSYMBOL_RASTERS
            .get_or_init(|| parking_lot::Mutex::new(MilSymbolRasterCache::default()));
        insert_milsymbol_raster(&mut cache.lock(), key, raster);
    }
    #[cfg(target_arch = "wasm32")]
    MILSYMBOL_RASTERS.with(|cache| insert_milsymbol_raster(&mut cache.borrow_mut(), key, raster));
}

fn insert_milsymbol_raster(
    cache: &mut MilSymbolRasterCache,
    key: MilSymbolRasterKey,
    raster: RasterizedMilSymbol,
) {
    if cache.rasters.insert(key.clone(), raster).is_none() {
        cache.order.push_back(key);
    }
    while cache.order.len() > MAX_MILSYMBOL_RASTERS {
        if let Some(expired) = cache.order.pop_front() {
            cache.rasters.remove(&expired);
        }
    }
}

pub fn rasterize_symbol_rgba(
    svg: &str,
    width: u32,
    height: u32,
    dpi_scale: f32,
) -> Option<RasterizedSymbol> {
    rasterize_symbol_rgba_with_fit(svg, width, height, dpi_scale, false)
}

pub fn rasterize_symbol_rgba_with_outline(
    svg: &str,
    width: u32,
    height: u32,
    dpi_scale: f32,
    outline_width: f32,
    outline_color: [u8; 4],
) -> Option<RasterizedSymbol> {
    let mut rendered = rasterize_symbol_rgba(svg, width, height, dpi_scale)?;
    let scale = dpi_scale.max(1.0);
    let radius = (outline_width * scale).ceil().max(1.0) as u32;
    rendered = outline_raster(rendered, radius, outline_color)?;
    Some(rendered)
}

pub fn rasterize_milsymbol_with_outline(
    symbol: &MilSymbol,
    dpi_scale: f32,
    outline_width_px: f32,
    outline_color: [u8; 4],
) -> Option<RasterizedMilSymbol> {
    rasterize_milsymbol_with_outline_stale(
        symbol,
        dpi_scale,
        outline_width_px,
        outline_color,
        false,
    )
}

pub fn rasterize_milsymbol_with_outline_stale(
    symbol: &MilSymbol,
    dpi_scale: f32,
    outline_width_px: f32,
    outline_color: [u8; 4],
    stale: bool,
) -> Option<RasterizedMilSymbol> {
    let width = symbol.width().ceil().max(1.0) as u32;
    let height = symbol.height().ceil().max(1.0) as u32;
    let scale = dpi_scale.max(1.0);
    let original_width = (width as f32 * scale) as u32;
    let original_height = (height as f32 * scale) as u32;
    let mut rendered = rasterize_symbol_rgba(symbol.as_svg(), width, height, scale)?;
    if stale {
        grayscale_rgba(&mut rendered.rgba);
    }
    if outline_width_px > 0.0 {
        rendered = outline_raster(
            rendered,
            (outline_width_px * scale).ceil() as u32,
            outline_color,
        )?;
    }
    let pad_x = rendered.width.saturating_sub(original_width) / 2;
    let pad_y = rendered.height.saturating_sub(original_height) / 2;
    let logical_pad_x = (pad_x as f32 / scale).ceil() as u32;
    let logical_pad_y = (pad_y as f32 / scale).ceil() as u32;
    let size = Size::new(
        width.saturating_add(logical_pad_x.saturating_mul(2)),
        height.saturating_add(logical_pad_y.saturating_mul(2)),
    );
    let (anchor_x, anchor_y) = symbol.anchor();
    let image =
        DecodedImage::from_raw(rendered.rgba, Size::new(rendered.width, rendered.height)).ok()?;

    Some(RasterizedMilSymbol {
        image: Arc::new(image),
        size,
        anchor: Vector2::new(
            (anchor_x as f32 + logical_pad_x as f32) / size.width() as f32,
            (anchor_y as f32 + logical_pad_y as f32) / size.height() as f32,
        ),
    })
}

fn grayscale_rgba(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let gray = ((u32::from(pixel[0]) * 299
            + u32::from(pixel[1]) * 587
            + u32::from(pixel[2]) * 114
            + 500)
            / 1000) as u8;
        pixel[..3].fill(gray);
    }
}

pub fn rasterize_phosphor_icon_with_outline(
    name: &str,
    color: galileo::Color,
    size_px: u32,
    outline_width_px: f32,
    outline_color: [u8; 4],
) -> Option<RasterizedMilSymbol> {
    let size = size_px.max(1);
    let svg = phosphor_icon_svg(name, color, size)?;
    let rendered =
        rasterize_symbol_rgba_with_outline(&svg, size, size, 1.0, outline_width_px, outline_color)?;
    let pad_x = rendered.width.saturating_sub(size) / 2;
    let pad_y = rendered.height.saturating_sub(size) / 2;
    let output_size = Size::new(
        size.saturating_add(pad_x * 2),
        size.saturating_add(pad_y * 2),
    );
    let image =
        DecodedImage::from_raw(rendered.rgba, Size::new(rendered.width, rendered.height)).ok()?;

    Some(RasterizedMilSymbol {
        image: Arc::new(image),
        size: output_size,
        anchor: Vector2::new(0.5, 0.5),
    })
}

pub fn rasterize_vehicle_model_with_outline(
    model: &VehicleModelIdentity,
    color: galileo::Color,
    size_px: u32,
    outline_width_px: f32,
    outline_color: [u8; 4],
    stale: bool,
) -> Option<RasterizedMilSymbol> {
    let size = size_px.max(1);
    let svg = vehicle_model_svg(model, color);
    let mut rendered = rasterize_symbol_rgba(&svg, size, size, 1.0)?;
    if stale {
        grayscale_rgba(&mut rendered.rgba);
    }
    let rendered = outline_raster(
        rendered,
        outline_width_px.ceil().max(1.0) as u32,
        outline_color,
    )?;
    let pad_x = rendered.width.saturating_sub(size) / 2;
    let pad_y = rendered.height.saturating_sub(size) / 2;
    let output_size = Size::new(
        size.saturating_add(pad_x * 2),
        size.saturating_add(pad_y * 2),
    );
    let image =
        DecodedImage::from_raw(rendered.rgba, Size::new(rendered.width, rendered.height)).ok()?;

    Some(RasterizedMilSymbol {
        image: Arc::new(image),
        size: output_size,
        anchor: Vector2::new(0.5, 0.5),
    })
}

fn outline_raster(
    source: RasterizedSymbol,
    radius: u32,
    color: [u8; 4],
) -> Option<RasterizedSymbol> {
    let width = source.width;
    let height = source.height;
    let output_width = width.checked_add(radius.checked_mul(2)?)?;
    let output_height = height.checked_add(radius.checked_mul(2)?)?;
    let output_len = (output_width as usize)
        .checked_mul(output_height as usize)?
        .checked_mul(4)?;
    let mut rgba = vec![0; output_len];
    let radius_squared = i64::from(radius) * i64::from(radius);

    for output_y in 0..output_height {
        for output_x in 0..output_width {
            let source_x = i64::from(output_x) - i64::from(radius);
            let source_y = i64::from(output_y) - i64::from(radius);
            let output_offset = ((output_y * output_width + output_x) * 4) as usize;

            if source_x >= 0
                && source_y >= 0
                && source_x < i64::from(width)
                && source_y < i64::from(height)
            {
                let source_offset = ((source_y as u32 * width + source_x as u32) * 4) as usize;
                let alpha = source.rgba[source_offset + 3];
                if alpha > 0 {
                    rgba[output_offset..output_offset + 4]
                        .copy_from_slice(&source.rgba[source_offset..source_offset + 4]);
                    continue;
                }
            }

            let mut max_alpha = 0_u8;
            for dy in -i64::from(radius)..=i64::from(radius) {
                for dx in -i64::from(radius)..=i64::from(radius) {
                    if dx * dx + dy * dy > radius_squared {
                        continue;
                    }
                    let x = source_x + dx;
                    let y = source_y + dy;
                    if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
                        continue;
                    }
                    let source_offset = ((y as u32 * width + x as u32) * 4) as usize;
                    max_alpha = max_alpha.max(source.rgba[source_offset + 3]);
                }
            }

            if max_alpha > 0 {
                rgba[output_offset] = color[0];
                rgba[output_offset + 1] = color[1];
                rgba[output_offset + 2] = color[2];
                rgba[output_offset + 3] =
                    ((u16::from(color[3]) * u16::from(max_alpha)) / 255) as u8;
            }
        }
    }

    Some(RasterizedSymbol {
        rgba,
        width: output_width,
        height: output_height,
    })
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
    let opts = resvg::usvg::Options {
        fontdb: usvg_fontdb(),
        ..Default::default()
    };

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

fn phosphor_icon_svg(name: &str, color: galileo::Color, size: u32) -> Option<String> {
    let glyph = Icon::from_name(name)?.as_str();
    let color = format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        color.r(),
        color.g(),
        color.b(),
        color.a()
    );

    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}"><text x="{}" y="{}" text-anchor="middle" font-family="Phosphor" font-size="{size}" fill="{color}">{glyph}</text></svg>"#,
        size as f32 * 0.5,
        size as f32 * 0.9
    ))
}

pub fn rasterize_phosphor_unread_icon(name: &str, size_px: u32) -> Option<Arc<DecodedImage>> {
    let size = size_px.max(1);
    rasterize_phosphor_icon_with_outline(name, galileo::Color::WHITE, size, 1.0, [24, 24, 32, 255])
        .map(|icon| icon.image)
}

#[cfg(test)]
mod tests {
    use super::{grayscale_rgba, phosphor_icon_svg, rasterize_symbol_rgba};

    #[cfg(feature = "milgraphics")]
    #[test]
    fn an_outlined_point_is_drawn_once_per_size_and_scale() {
        use crate::map::renderer::raster::rasterize_point_graphic;
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="3"/></svg>"#;
        let first = rasterize_point_graphic(svg, 41, 1.0).unwrap();
        let again = rasterize_point_graphic(svg, 41, 1.0).unwrap();
        assert!(std::sync::Arc::ptr_eq(&first.image, &again.image));
        for (side, dpi) in [(42, 1.0), (41, 2.0)] {
            let other = rasterize_point_graphic(svg, side, dpi).unwrap();
            assert!(!std::sync::Arc::ptr_eq(&first.image, &other.image));
        }
        let moved = svg.replace("cx=\"5\"", "cx=\"4\"");
        let moved = rasterize_point_graphic(&moved, 41, 1.0).unwrap();
        assert!(!std::sync::Arc::ptr_eq(&first.image, &moved.image));
    }

    #[test]
    fn tactical_points_keep_their_anchor_and_contrast() {
        use crate::felrax_message::MilSymbol;
        use crate::map::{MapSymbolSize, feature_milsymbol};
        for code in ["240601", "250100", "250200"] {
            let ms = MilSymbol {
                sidc: format!("1403250000{code}00000000000000"),
                ..Default::default()
            };
            for dpi in [1.0, 2.0] {
                let symbol = feature_milsymbol(
                    &ms,
                    f64::from(MapSymbolSize::FeatureMilSymbol.display_points() * dpi),
                );
                assert!(symbol.as_svg().contains(r#"stroke-width="7""#));
                let raster = super::rasterize_milsymbol(&symbol, dpi, None).unwrap();
                let plain = super::rasterize_milsymbol(&symbol, dpi, Some(false)).unwrap();
                assert_eq!(plain.size.width(), symbol.width().ceil() as u32);
                assert_eq!(plain.size.height(), symbol.height().ceil() as u32);
                let (x, y) = symbol.anchor();
                assert!(
                    (raster.anchor.dx() * raster.size.width() as f32 - x as f32 - 2.0 * dpi).abs()
                        < 0.001
                );
                assert!(
                    (raster.anchor.dy() * raster.size.height() as f32 - y as f32 - 2.0 * dpi).abs()
                        < 0.001
                );
                let bytes = raster.image.as_raw().unwrap();
                assert!(bytes.as_chunks::<4>().0.contains(&[255; 4]));
                assert!(bytes.as_chunks::<4>().0.contains(&[0, 0, 0, 255]));
            }
        }
    }

    #[test]
    fn raster_cache_separates_sidcs_and_sizes() {
        use super::{MilSymbol, MilSymbolRasterKey};

        let base = MilSymbol::new("140301000012030000000000000000");
        let modified = MilSymbol::new("140301000012030099990000000000");
        let key = MilSymbolRasterKey::new(&base, 40, 40, 1);
        assert!(key != MilSymbolRasterKey::new(&modified, 40, 40, 1));
        assert!(key != MilSymbolRasterKey::new(&base, 80, 80, 1));
        assert!(key != MilSymbolRasterKey::new(&base, 40, 40, 2));
    }

    #[test]
    fn infantry_outlines_are_optional_and_cached_separately() {
        use super::{MilSymbol, rasterize_milsymbol};

        let symbol = MilSymbol::new("140310000012110000000000000000");
        let plain = rasterize_milsymbol(&symbol, 1.0, None).unwrap();
        assert_eq!(plain.size.width(), symbol.width().ceil() as u32);
        assert_eq!(plain.size.height(), symbol.height().ceil() as u32);
        let raster = rasterize_milsymbol(&symbol, 1.0, Some(true)).unwrap();
        assert_eq!(raster.size.width(), symbol.width().ceil() as u32 + 4);
        assert_eq!(raster.size.height(), symbol.height().ceil() as u32 + 4);
    }

    #[test]
    fn stale_milsymbol_grayscale_preserves_alpha() {
        let mut rgba = [0, 128, 255, 200, 20, 40, 60, 0];

        grayscale_rgba(&mut rgba);

        assert_eq!(&rgba[..4], &[104, 104, 104, 200]);
        assert_eq!(&rgba[4..], &[36, 36, 36, 0]);
    }

    #[test]
    fn phosphor_icon_keeps_vertical_padding() {
        assert!(phosphor_icon_svg("image", galileo::Color::WHITE, 64).is_some());
        let svg = phosphor_icon_svg("map-pin", galileo::Color::WHITE, 64).unwrap();
        let rendered = rasterize_symbol_rgba(&svg, 64, 64, 1.0).unwrap();
        let top_row = &rendered.rgba[..(rendered.width * 4) as usize];
        let bottom_row = &rendered.rgba[((rendered.height - 1) * rendered.width * 4) as usize..];

        assert!(top_row.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0));
        assert!(
            bottom_row
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 0)
        );
    }
}
