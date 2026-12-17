//! Images handling for platform-specific UI adapters.

use eframe::egui::Id;
use eframe::egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use felrax_core::{
    felrax_message::ImageFeature,
    map::{MAX_IMAGE_IMPORT_BYTES, decode_image_feature, prepare_image_feature},
};
use std::hash::{Hash, Hasher};

#[cfg(target_os = "android")]
use felrax_core::platform::invite_io::{open_image_file, poll_image_file_selection};

#[cfg(not(target_arch = "wasm32"))]
use felrax_core::map::prepare_rgba_image_feature;

#[cfg(target_arch = "wasm32")]
use std::future::Future;

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[cfg(target_os = "android")]
use std::path::PathBuf;

#[derive(Clone)]
pub enum FeatureImagePreview {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    Loading,
    Ready(TextureHandle),
    Failed,
}

#[derive(Clone)]
#[cfg(not(target_arch = "wasm32"))]
struct FeatureImageTextureCache {
    receiver: Option<crossbeam_channel::Receiver<Result<ColorImage, String>>>,
    texture: Option<TextureHandle>,
    failed: bool,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn choose_image() -> Result<Option<ImageFeature>, String> {
    #[cfg(target_os = "android")]
    {
        open_image_file()?;
        Ok(None)
    }

    #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
    {
        let path = rfd::FileDialog::new()
            .add_filter("Images", &["avif", "jpg", "jpeg", "png", "webp"])
            .pick_file();
        path.map_or(Ok(None), |path| import_path(&path).map(Some))
    }
}

#[cfg(target_arch = "wasm32")]
pub fn begin_browser_image_selection()
-> Result<impl Future<Output = Result<Option<ImageFeature>, String>> + 'static, String> {
    let selected = super::browser_file::pick_file(
        "image/avif,image/jpeg,image/png,image/webp,.avif,.jpg,.jpeg,.png,.webp",
        MAX_IMAGE_IMPORT_BYTES,
    )?;
    Ok(async move {
        selected.await?.map_or(Ok(None), |file| {
            prepare_image_feature(file.name, file.bytes).map(Some)
        })
    })
}

#[cfg(target_os = "android")]
pub fn poll_image_selection() -> Option<Result<Option<PathBuf>, String>> {
    poll_image_file_selection().map(|result| {
        result.map(|path| {
            if path == "cancelled" {
                return None;
            }
            Some(PathBuf::from(path))
        })
    })
}

#[cfg(target_os = "android")]
pub fn import_selected_image(path: PathBuf) -> Result<ImageFeature, String> {
    import_path(&path)
}

pub fn decode_feature_image(image: &ImageFeature) -> Result<ColorImage, String> {
    let decoded = decode_image_feature(image)
        .map_err(|_| "Could not prepare image for map display.".to_owned())?;
    let rgba = decoded
        .as_raw()
        .ok_or_else(|| "Decoded image pixels are unavailable.".to_owned())?;
    Ok(ColorImage::from_rgba_unmultiplied(
        [image.width as usize, image.height as usize],
        rgba,
    ))
}

pub fn feature_image_preview(ui: &Ui, image: &ImageFeature) -> FeatureImagePreview {
    #[cfg(target_arch = "wasm32")]
    {
        let cache_id = feature_image_cache_id(image);
        if let Some(cached) = ui
            .ctx()
            .data(|data| data.get_temp::<Result<TextureHandle, ()>>(cache_id))
        {
            cached.map_or(FeatureImagePreview::Failed, FeatureImagePreview::Ready)
        } else {
            let cached = decode_feature_image(image)
                .map(|decoded| {
                    ui.ctx()
                        .load_texture("feature_image_preview", decoded, TextureOptions::LINEAR)
                })
                .map_err(|_| ());
            ui.ctx()
                .data_mut(|data| data.insert_temp(cache_id, cached.clone()));
            match cached {
                Ok(texture) => FeatureImagePreview::Ready(texture),
                Err(_) => FeatureImagePreview::Failed,
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let cache_id = feature_image_cache_id(image);
        let mut cache = ui
            .ctx()
            .data(|data| data.get_temp::<FeatureImageTextureCache>(cache_id));

        if cache.is_none() {
            let (sender, receiver) = crossbeam_channel::bounded(1);
            let image = image.clone();
            let spawn_result = std::thread::Builder::new()
                .name("felrax-image-preview-decode".to_owned())
                .spawn(move || {
                    let _ = sender.send(decode_feature_image(&image));
                });
            cache = Some(FeatureImageTextureCache {
                receiver: spawn_result.is_ok().then_some(receiver),
                texture: None,
                failed: spawn_result.is_err(),
            });
        }

        let mut cache = cache.expect("image preview cache initialized");
        if let Some(receiver) = cache.receiver.as_ref() {
            match receiver.try_recv() {
                Ok(Ok(decoded)) => {
                    cache.texture = Some(ui.ctx().load_texture(
                        "feature_image_preview",
                        decoded,
                        TextureOptions::LINEAR,
                    ));
                    cache.receiver = None;
                }
                Ok(Err(_)) | Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    cache.failed = true;
                    cache.receiver = None;
                }
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(33));
                }
            }
        }
        ui.ctx()
            .data_mut(|data| data.insert_temp(cache_id, cache.clone()));

        if let Some(texture) = cache.texture {
            FeatureImagePreview::Ready(texture)
        } else if cache.failed {
            FeatureImagePreview::Failed
        } else {
            FeatureImagePreview::Loading
        }
    }
}

fn feature_image_cache_id(image: &ImageFeature) -> Id {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    image.image_data.hash(&mut hasher);
    image.width.hash(&mut hasher);
    image.height.hash(&mut hasher);
    Id::unique(("feature_image_preview", hasher.finish()))
}

#[cfg(not(target_arch = "wasm32"))]
fn import_path(path: &Path) -> Result<ImageFeature, String> {
    let result = (|| {
        let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
        if metadata.len() == 0 || metadata.len() > MAX_IMAGE_IMPORT_BYTES {
            return Err("Choose an image smaller than 32 MiB.".to_owned());
        }
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        prepare_image_feature(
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

#[cfg(not(target_arch = "wasm32"))]
pub fn prepare_rgba_image(
    title: String,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
) -> Result<ImageFeature, String> {
    prepare_rgba_image_feature(title, width, height, rgba)
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_arch = "wasm32"))]
    use super::prepare_rgba_image;
    use super::{decode_feature_image, prepare_image_feature};
    use felrax_core::map::MAX_IMAGE_FEATURE_BYTES;
    use image::ImageEncoder;
    use std::io::Cursor;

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

        let feature =
            prepare_image_feature("sample.png".to_owned(), source_bytes.into_inner()).unwrap();
        let preview = decode_feature_image(&feature).unwrap();

        assert_eq!(feature.title, "sample.png");
        assert!(feature.image_data.len() <= MAX_IMAGE_FEATURE_BYTES);
        assert!(feature.image_data.get(4..8) == Some(b"ftyp"));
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

        let feature =
            prepare_image_feature("large.png".to_owned(), source_bytes.into_inner()).unwrap();

        assert_eq!([feature.width, feature.height], [1024, 512]);
        assert!(feature.image_data.len() <= MAX_IMAGE_FEATURE_BYTES);
        assert!(feature.image_data.get(4..8) == Some(b"ftyp"));
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn captured_camera_frame_is_stored_as_avif() {
        let feature =
            prepare_rgba_image("Camera photo".to_owned(), 32, 18, vec![80; 32 * 18 * 4]).unwrap();

        assert_eq!(feature.title, "Camera photo");
        assert_eq!([feature.width, feature.height], [32, 18]);
        assert!(feature.image_data.len() <= MAX_IMAGE_FEATURE_BYTES);
        assert!(feature.image_data.get(4..8) == Some(b"ftyp"));
        assert_eq!(decode_feature_image(&feature).unwrap().size, [32, 18]);
    }

    #[test]
    fn imported_avif_is_decoded_and_reencoded_as_avif() {
        let source = image::RgbImage::from_pixel(32, 18, image::Rgb([40, 120, 220]));
        let mut source_bytes = Vec::new();
        image::codecs::avif::AvifEncoder::new_with_speed_quality(&mut source_bytes, 8, 55)
            .write_image(
                source.as_raw(),
                source.width(),
                source.height(),
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();

        let feature = prepare_image_feature("source.avif".to_owned(), source_bytes).unwrap();
        let preview = decode_feature_image(&feature).unwrap();

        assert_eq!([feature.width, feature.height], [32, 18]);
        assert!(feature.image_data.get(4..8) == Some(b"ftyp"));
        assert_eq!(preview.size, [32, 18]);
    }
}
