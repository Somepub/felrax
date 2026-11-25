//! Preview rendering for map markers.

use felrax_core::map::{vehicle_model_svg, web_mercator_to_lat_lon};
use felrax_core::text::ellipsize;

use felrax_core::map::VehicleModelIdentity;
use felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS;

use crate::ui::app::FelraxUi;
use crate::ui::components::paint_named_phosphor_icon;
use crate::ui::components::{ComponentMedia, paint_contrast_outlined_galley};
use eframe::egui::{
    Color32, Id, Mesh, Shape, TextureHandle, TextureOptions, Ui, Vec2, epaint::Vertex, pos2, vec2,
};
use felrax_core::map::MarkerStateHandle;
use felrax_core::ui_profile;
use felrax_core::{
    felrax_message::MilSymbol as FeatureMilSymbol,
    map::{
        MapSymbolSize, image_world_corners, rasterize_symbol_rgba,
        rasterize_symbol_rgba_with_outline,
    },
    milsymbol::{MilSymbol, MilSymbolOptions, TextFields},
};

use crate::ui::components::DEFAULT_PANEL_W;

use crate::ui::components::{ComponentIcons, UiIcon, UiTheme, tokens::*};

use eframe::egui::{Align2, FontId, Rect};
use galileo_types::cartesian::CartesianPoint2d as _;

use felrax_core::map::MarkerMode;

const MARKER_PREVIEW_PANEL_CACHE: &str = "marker_preview_panel_cache";

impl FelraxUi {
    pub(crate) fn paint_marker_cursor_preview(&self, ui: &mut Ui, marker_meta: &MarkerStateHandle) {
        if ui_profile::compact_ui() {
            return;
        }

        let theme = UiTheme::tactical_dark();
        if ui.ctx().dragged_id().is_some() {
            return;
        }

        let Some(pointer) = ui.ctx().pointer_hover_pos() else {
            return;
        };
        let mut visible_map = self.map_rect;
        let panel_cache_id = Id::unique(MARKER_PREVIEW_PANEL_CACHE);
        let cached_panel_open = ui
            .ctx()
            .data(|data| data.get_temp::<bool>(panel_cache_id))
            .unwrap_or(false);
        let panel_open = if let Some(menu) = self.menu_state.try_read() {
            let panel_open = menu.active_panel().is_some();
            ui.ctx()
                .data_mut(|data| data.insert_temp(panel_cache_id, panel_open));
            panel_open
        } else {
            ui.ctx().request_repaint();
            cached_panel_open
        };
        if panel_open {
            visible_map.max.x = (visible_map.max.x - DEFAULT_PANEL_W).max(visible_map.min.x);
        }
        if !visible_map.contains(pointer) {
            return;
        }

        if self.manual_location_placement {
            ComponentIcons::paint(ui, pointer, UiIcon::Crosshair, theme.primary, 24.0);
            ui.painter()
                .circle_filled(pointer, 2.0, theme.map.preview_text);
            return;
        }

        let Some(meta) = marker_meta.try_read() else {
            ui.ctx().request_repaint();
            return;
        };
        if meta.mode == MarkerMode::None {
            return;
        }

        match meta.mode {
            MarkerMode::Dot => {
                let color = meta.style.color;
                let preview = Color32::from_rgba_unmultiplied(
                    color.r(),
                    color.g(),
                    color.b(),
                    MAP_PREVIEW_ALPHA,
                );
                ui.painter().circle_filled(
                    pointer,
                    MapSymbolSize::FeatureDot.points() * 0.5,
                    preview,
                );
            }
            MarkerMode::Text => {
                let display = ellipsize(&meta.text_value, MAP_TEXT_DISPLAY_MAX_CHARS);
                if display.trim().is_empty() {
                    ComponentIcons::paint(
                        ui,
                        pointer,
                        UiIcon::Text,
                        theme.map.preview_text,
                        MapSymbolSize::FeatureMilSymbol.points()
                            * MapSymbolSize::FeatureTextPreviewScale.points(),
                    );
                } else {
                    let color = meta.style.color.gamma_multiply(0.7);
                    let galley = ui.painter().layout_no_wrap(
                        display,
                        FontId::proportional(meta.text_size.points()),
                        color,
                    );
                    paint_contrast_outlined_galley(
                        ui,
                        pos2(
                            pointer.x - galley.size().x * 0.5,
                            pointer.y - galley.size().y,
                        ),
                        galley,
                        color,
                    );
                }
            }
            MarkerMode::MilSymbol => {
                let builder = meta.milsymbol_builder.clone().unwrap_or_default();
                let symbol = FeatureMilSymbol {
                    sidc: meta.sidc.clone().unwrap_or_else(|| builder.to_sidc()),
                    text_fields: builder.text.to_map(),
                };
                let Some(view) = self.map_state.last_rendered_view() else {
                    ui.ctx().request_repaint();
                    return;
                };
                if let Some(preview) = marker_cursor_texture(ui, view.dpi_scale_factor(), &symbol) {
                    let rect = Rect::from_min_size(
                        pointer
                            - vec2(
                                preview.anchor.x * preview.size.x,
                                preview.anchor.y * preview.size.y,
                            ),
                        preview.size,
                    );
                    ui.painter().image(
                        preview.texture.id(),
                        rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        theme.map.preview_image,
                    );
                }
            }
            MarkerMode::PhosphorIcon | MarkerMode::VehicleModel => {
                let color = meta.style.color.gamma_multiply(0.65);
                let icon_size = MapSymbolSize::render_points_at_points(match meta.mode {
                    MarkerMode::VehicleModel => MapSymbolSize::FeatureVehicleModel.points(),
                    _ => MapSymbolSize::FeaturePhosphorIcon.points(),
                });
                let name = meta.phosphor_icon.as_deref().unwrap_or("map-pin");
                let vehicle_texture =
                    VehicleModelIdentity::from_icon_identifier(name).and_then(|model| {
                        let cache_id =
                            Id::unique(("vehicle_marker_cursor", name, color.to_array()));
                        if let Some(texture) = ui
                            .ctx()
                            .data(|data| data.get_temp::<TextureHandle>(cache_id))
                        {
                            return Some(texture);
                        }
                        let svg = vehicle_model_svg(
                            &model,
                            galileo::Color::rgba(color.r(), color.g(), color.b(), color.a()),
                        );
                        let image = rasterize_symbol_rgba_with_outline(
                            &svg,
                            96,
                            96,
                            1.0,
                            2.0,
                            [255, 255, 255, 220],
                        )?;
                        let color_image = ComponentMedia::color_image_from_rgba(
                            image.width,
                            image.height,
                            &image.rgba,
                        );
                        let texture = ui.ctx().load_texture(
                            "vehicle_marker_cursor",
                            color_image,
                            TextureOptions::LINEAR,
                        );
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
                        Some(texture)
                    });
                if let Some(texture) = vehicle_texture {
                    let extent = texture.size_vec2();
                    let scale = (icon_size / extent.x).min(icon_size / extent.y);
                    let size = extent * scale;
                    ui.painter().image(
                        texture.id(),
                        Rect::from_center_size(pointer, size),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    paint_named_phosphor_icon(ui, pointer, name, color, icon_size);
                }
                if !meta.phosphor_label.trim().is_empty() {
                    let display = ellipsize(&meta.phosphor_label, MAP_TEXT_DISPLAY_MAX_CHARS);
                    ui.painter().text(
                        pos2(pointer.x, pointer.y - icon_size * 0.52),
                        Align2::CENTER_BOTTOM,
                        display,
                        FontId::proportional(meta.phosphor_label_size.points()),
                        meta.phosphor_label_color.gamma_multiply(0.65),
                    );
                }
            }
            MarkerMode::Image => {
                let image_preview = meta
                    .image
                    .as_ref()
                    .filter(|image| image.show_on_map)
                    .and_then(|image| {
                        match crate::ui::platform::images::feature_image_preview(ui, image) {
                            crate::ui::platform::images::FeatureImagePreview::Ready(texture) => {
                                let view = self.map_state.last_rendered_view()?;
                                let local_pointer = galileo_types::cartesian::Point2::new(
                                    (pointer.x - self.map_rect.min.x) as f64,
                                    (pointer.y - self.map_rect.min.y) as f64,
                                );
                                let center = view.screen_to_map(local_pointer)?;
                                let (lat, lon) = web_mercator_to_lat_lon(center);
                                let corners = image_world_corners(
                                    lat,
                                    lon,
                                    image.display_width_m,
                                    image.width,
                                    image.height,
                                );
                                let screen_corners = corners
                                    .iter()
                                    .map(|corner| {
                                        view.map_to_screen(*corner).map(|screen| {
                                            pos2(
                                                self.map_rect.min.x + screen.x() as f32,
                                                self.map_rect.min.y + screen.y() as f32,
                                            )
                                        })
                                    })
                                    .collect::<Option<Vec<_>>>()?;
                                Some((texture, screen_corners))
                            }
                            crate::ui::platform::images::FeatureImagePreview::Loading
                            | crate::ui::platform::images::FeatureImagePreview::Failed => None,
                        }
                    });
                if let Some((texture, corners)) = image_preview {
                    let tint = Color32::from_rgba_unmultiplied(255, 255, 255, 175);
                    let mut mesh = Mesh::with_texture(texture.id());
                    for (pos, uv) in corners.into_iter().zip([
                        pos2(0.0, 1.0),
                        pos2(0.0, 0.0),
                        pos2(1.0, 0.0),
                        pos2(1.0, 1.0),
                    ]) {
                        mesh.vertices.push(Vertex {
                            pos,
                            uv,
                            color: tint,
                        });
                    }
                    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
                    ui.painter().add(Shape::mesh(mesh));
                } else {
                    ComponentIcons::paint(
                        ui,
                        pointer,
                        if meta.image_capture_active
                            || meta
                                .image
                                .as_ref()
                                .is_some_and(|image| image.captured_with_camera)
                        {
                            UiIcon::CameraPhoto
                        } else {
                            UiIcon::Image
                        },
                        theme.map.preview_image,
                        MapSymbolSize::FeatureImageIcon.points(),
                    );
                }
            }
            MarkerMode::None => {}
        }
    }
}

pub(crate) struct MarkerCursorTexture {
    pub(crate) texture: TextureHandle,
    pub(crate) size: Vec2,
    pub(crate) anchor: eframe::egui::Pos2,
}

pub(crate) fn marker_cursor_texture(
    ui: &Ui,
    dpi_scale: f32,
    symbol: &FeatureMilSymbol,
) -> Option<MarkerCursorTexture> {
    let symbol_size =
        MapSymbolSize::FeatureMilSymbol.display_points() as f64 * f64::from(dpi_scale);
    let options = MilSymbolOptions {
        size: symbol_size,
        text_fields: TextFields::from_map(&symbol.text_fields),
        ..Default::default()
    };
    let preview_symbol = MilSymbol::with_options(&symbol.sidc, options);
    let width = preview_symbol.width().ceil().max(1.0) as u32;
    let height = preview_symbol.height().ceil().max(1.0) as u32;
    let (anchor_x, anchor_y) = preview_symbol.anchor();
    let dpi = dpi_scale.max(1.0);
    let size = vec2(width as f32 / dpi, height as f32 / dpi);
    let anchor = pos2(
        anchor_x as f32 / width as f32,
        anchor_y as f32 / height as f32,
    );
    let svg = preview_symbol.as_svg();
    let cache_id = Id::unique(("marker_cursor_preview", &svg));
    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
    {
        return Some(MarkerCursorTexture {
            texture,
            size,
            anchor,
        });
    }

    let rendered = rasterize_symbol_rgba(svg, width, height, dpi_scale.max(2.0))?;
    let image =
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);
    let texture = ui
        .ctx()
        .load_texture("marker_cursor_preview", image, TextureOptions::LINEAR);
    ui.ctx()
        .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
    Some(MarkerCursorTexture {
        texture,
        size,
        anchor,
    })
}
