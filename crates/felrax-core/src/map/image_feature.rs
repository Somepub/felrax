use crate::felrax_message::ImageFeature;
use crate::map::MAX_IMAGE_FEATURE_BYTES;
use image::{ImageEncoder, ImageReader, Limits};
use std::io::Cursor;

pub const MAX_IMAGE_IMPORT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMAGE_IMPORT_DECODE_BYTES: u64 = 96 * 1024 * 1024;
const MAX_IMAGE_IMPORT_DIMENSION: u32 = 8192;
const MAX_IMAGE_IMPORT_PIXELS: u64 = 12_000_000;
const IMAGE_MAX_EDGE: u32 = 1024;

pub fn prepare_image_feature(title: String, bytes: Vec<u8>) -> Result<ImageFeature, String> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_IMAGE_IMPORT_BYTES {
        return Err("Choose a non-empty image smaller than 32 MiB.".to_owned());
    }

    let decoded = if looks_like_avif(&bytes) {
        image::DynamicImage::ImageRgba8(decode_avif(
            &bytes,
            MAX_IMAGE_IMPORT_BYTES,
            MAX_IMAGE_IMPORT_DIMENSION,
            MAX_IMAGE_IMPORT_DIMENSION,
            MAX_IMAGE_IMPORT_PIXELS,
            MAX_IMAGE_IMPORT_DECODE_BYTES,
        )?)
    } else {
        let mut reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|error| format!("Unsupported image: {error}"))?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_IMAGE_IMPORT_DIMENSION);
        limits.max_image_height = Some(MAX_IMAGE_IMPORT_DIMENSION);
        limits.max_alloc = Some(MAX_IMAGE_IMPORT_DECODE_BYTES);
        reader.limits(limits);
        reader
            .decode()
            .map_err(|error| format!("Could not decode image: {error}"))?
    };
    prepare_decoded_image(title, decoded)
}

pub fn prepare_rgba_image_feature(
    title: String,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
) -> Result<ImageFeature, String> {
    if width == 0
        || height == 0
        || width > MAX_IMAGE_IMPORT_DIMENSION
        || height > MAX_IMAGE_IMPORT_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_IMAGE_IMPORT_PIXELS
        || rgba.len() != width as usize * height as usize * 4
    {
        return Err("Captured image dimensions are invalid or too large.".to_owned());
    }
    let image = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "Captured image data is invalid.".to_owned())?;
    prepare_decoded_image(title, image::DynamicImage::ImageRgba8(image))
}

fn prepare_decoded_image(
    title: String,
    decoded: image::DynamicImage,
) -> Result<ImageFeature, String> {
    let (source_width, source_height) = (decoded.width(), decoded.height());
    if source_width == 0
        || source_height == 0
        || u64::from(source_width) * u64::from(source_height) > MAX_IMAGE_IMPORT_PIXELS
    {
        return Err("Image dimensions are too large.".to_owned());
    }

    let mut edge = IMAGE_MAX_EDGE;
    loop {
        let resized = if source_width <= edge && source_height <= edge {
            decoded.to_rgb8()
        } else {
            decoded.thumbnail(edge, edge).to_rgb8()
        };
        let (width, height) = resized.dimensions();
        for quality in [55, 40, 25, 10] {
            let image_data = encode_avif(&resized, quality)?;
            if image_data.len() <= MAX_IMAGE_FEATURE_BYTES {
                return Ok(ImageFeature {
                    title: title.chars().take(64).collect(),
                    image_data,
                    width,
                    height,
                    captured_with_camera: false,
                    show_on_map: false,
                    display_size_points: 0,
                    z_order: 0,
                    display_width_m: 0.0,
                });
            }
        }
        if edge <= 256 {
            return Err("Image could not be compressed enough to send as AVIF.".to_owned());
        }
        edge = (edge * 3 / 4).max(256);
    }
}

fn encode_avif(image: &image::RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut image_data = Vec::new();
    image::codecs::avif::AvifEncoder::new_with_speed_quality(&mut image_data, 8, quality)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|error| format!("Could not encode AVIF image: {error}"))?;
    Ok(image_data)
}

fn decode_avif(
    bytes: &[u8],
    max_input_bytes: u64,
    max_width: u32,
    max_height: u32,
    max_pixels: u64,
    max_decode_bytes: u64,
) -> Result<image::RgbaImage, String> {
    if bytes.is_empty() || bytes.len() as u64 > max_input_bytes {
        return Err("AVIF image payload is too large.".to_owned());
    }
    let limits = avif_rust::NativeDecodeLimits::new(
        max_input_bytes as usize,
        max_width as usize,
        max_height as usize,
        max_pixels as usize,
        max_decode_bytes as usize,
        4 * 1024 * 1024,
        1024 * 1024,
        32,
        256,
        256,
        8,
        1,
    )
    .with_max_live_allocation_bytes(max_decode_bytes as usize)
    .map_err(|error| format!("Invalid AVIF decode limits: {error}"))?;
    let decoded = avif_rust::decode_frame_bytes_strict_with_limits(bytes, &limits)
        .map_err(|error| format!("Could not decode AVIF image: {error}"))?;
    let frame = decoded.into_frame();
    if frame.width == 0
        || frame.height == 0
        || frame.width > max_width as usize
        || frame.height > max_height as usize
        || frame.width.saturating_mul(frame.height) > max_pixels as usize
    {
        return Err("AVIF image dimensions are too large.".to_owned());
    }
    let rgba = frame
        .to_rgba8()
        .map_err(|error| format!("Could not convert AVIF image pixels: {error}"))?;
    image::RgbaImage::from_raw(rgba.width as u32, rgba.height as u32, rgba.rgba)
        .ok_or_else(|| "Decoded AVIF pixel data is invalid.".to_owned())
}

fn looks_like_avif(bytes: &[u8]) -> bool {
    bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && bytes[..bytes.len().min(64)]
            .windows(4)
            .any(|brand| brand == b"avif" || brand == b"avis")
}
