use eframe::egui::ColorImage;
use felrax_core::{
    felrax_message::ImageFeature,
    map::{MAX_IMAGE_FEATURE_BYTES, MAX_IMAGE_FEATURE_DIMENSION},
};
use image::{ImageEncoder, ImageReader, Limits};
use std::{io::Cursor, path::Path};

const MAX_IMAGE_IMPORT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMAGE_FEATURE_DECODE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMAGE_IMPORT_DECODE_BYTES: u64 = 96 * 1024 * 1024;
const MAX_IMAGE_IMPORT_DIMENSION: u32 = 8192;
const MAX_IMAGE_IMPORT_PIXELS: u64 = 12_000_000;
const IMAGE_MAX_EDGE: u32 = 1024;

pub fn choose_image() -> Result<Option<ImageFeature>, String> {
    #[cfg(target_os = "android")]
    {
        felrax_core::platform::invite_io::open_image_file()?;
        return Ok(None);
    }

    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    {
        let path = rfd::FileDialog::new()
            .add_filter("Images", &["avif", "jpg", "jpeg", "png", "webp"])
            .pick_file();
        return path.map_or(Ok(None), |path| import_path(&path).map(Some));
    }

    #[cfg(target_arch = "wasm32")]
    {
        Err("Image selection is unavailable in the web build.".to_owned())
    }
}

pub fn poll_image_selection() -> Option<Result<Option<ImageFeature>, String>> {
    #[cfg(target_os = "android")]
    {
        return felrax_core::platform::invite_io::poll_image_file_selection().map(|result| {
            result.and_then(|path| {
                if path == "cancelled" {
                    return Ok(None);
                }
                import_path(Path::new(&path)).map(Some)
            })
        });
    }

    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

pub fn decode_feature_image(image: &ImageFeature) -> Result<ColorImage, String> {
    if image.image_data.is_empty()
        || image.image_data.len() > MAX_IMAGE_FEATURE_BYTES
        || image.width == 0
        || image.height == 0
        || image.width > MAX_IMAGE_FEATURE_DIMENSION
        || image.height > MAX_IMAGE_FEATURE_DIMENSION
        || u64::from(image.width) * u64::from(image.height) > 1_048_576
    {
        return Err("Image dimensions or payload size are invalid.".to_owned());
    }
    if !looks_like_avif(&image.image_data) {
        return Err("Image feature is not an AVIF image.".to_owned());
    }
    let decoded = decode_avif(
        &image.image_data,
        MAX_IMAGE_FEATURE_BYTES as u64,
        MAX_IMAGE_FEATURE_DIMENSION,
        MAX_IMAGE_FEATURE_DIMENSION,
        1_048_576,
        MAX_IMAGE_FEATURE_DECODE_BYTES,
    )?;
    if decoded.width() != image.width || decoded.height() != image.height {
        return Err("Image dimensions do not match the encoded image.".to_owned());
    }
    Ok(ColorImage::from_rgba_unmultiplied(
        [image.width as usize, image.height as usize],
        decoded.as_raw(),
    ))
}

fn import_path(path: &Path) -> Result<ImageFeature, String> {
    let result = (|| {
        let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
        if metadata.len() == 0 || metadata.len() > MAX_IMAGE_IMPORT_BYTES {
            return Err("Choose an image smaller than 32 MiB.".to_owned());
        }
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        prepare_image(
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Image")
                .to_owned(),
            bytes,
        )
    })();
    #[cfg(target_os = "android")]
    let _ = std::fs::remove_file(path);
    result
}

fn prepare_image(title: String, bytes: Vec<u8>) -> Result<ImageFeature, String> {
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

pub fn prepare_rgba_image(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_image_is_stored_as_avif_and_decodes_for_preview() {
        let source = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            32,
            18,
            image::Rgb([40, 120, 220]),
        ));
        let mut source_bytes = Cursor::new(Vec::new());
        source
            .write_to(&mut source_bytes, image::ImageFormat::Png)
            .unwrap();

        let feature = prepare_image("sample.png".to_owned(), source_bytes.into_inner()).unwrap();
        let preview = decode_feature_image(&feature).unwrap();

        assert_eq!(feature.title, "sample.png");
        assert!(feature.image_data.len() <= MAX_IMAGE_FEATURE_BYTES);
        assert!(looks_like_avif(&feature.image_data));
        assert_eq!([feature.width, feature.height], [32, 18]);
        assert_eq!(preview.size, [32, 18]);
    }

    #[test]
    fn large_import_is_resized_before_feature_storage() {
        let source = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            2048,
            1024,
            image::Rgb([40, 120, 220]),
        ));
        let mut source_bytes = Cursor::new(Vec::new());
        source
            .write_to(&mut source_bytes, image::ImageFormat::Png)
            .unwrap();

        let feature = prepare_image("large.png".to_owned(), source_bytes.into_inner()).unwrap();

        assert_eq!([feature.width, feature.height], [1024, 512]);
        assert!(feature.image_data.len() <= MAX_IMAGE_FEATURE_BYTES);
        assert!(looks_like_avif(&feature.image_data));
    }

    #[test]
    fn captured_camera_frame_is_stored_as_avif() {
        let feature =
            prepare_rgba_image("Camera photo".to_owned(), 32, 18, vec![80; 32 * 18 * 4]).unwrap();

        assert_eq!(feature.title, "Camera photo");
        assert_eq!([feature.width, feature.height], [32, 18]);
        assert!(feature.image_data.len() <= MAX_IMAGE_FEATURE_BYTES);
        assert!(looks_like_avif(&feature.image_data));
        assert_eq!(decode_feature_image(&feature).unwrap().size, [32, 18]);
    }

    #[test]
    fn imported_avif_is_decoded_and_reencoded_as_avif() {
        let source = image::RgbImage::from_pixel(32, 18, image::Rgb([40, 120, 220]));
        let source_bytes = encode_avif(&source, 55).unwrap();

        let feature = prepare_image("source.avif".to_owned(), source_bytes).unwrap();
        let preview = decode_feature_image(&feature).unwrap();

        assert_eq!([feature.width, feature.height], [32, 18]);
        assert!(looks_like_avif(&feature.image_data));
        assert_eq!(preview.size, [32, 18]);
    }
}
