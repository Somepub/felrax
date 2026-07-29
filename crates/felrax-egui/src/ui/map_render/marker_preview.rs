use crate::ui::app::FelraxUi;
use crate::ui::components::ComponentMedia;
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use crate::ui::components::paint_named_phosphor_icon;
use eframe::egui::{Id, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use felrax_core::map::MarkerStateHandle;
use felrax_core::{
    felrax_message::MilSymbol as FeatureMilSymbol,
    map::{MapSymbolSize, rasterize_symbol_rgba},
    milsymbol::{DStandard, MilSymbol, MilSymbolOptions, TextFields},
};
use galileo::Map;

#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use crate::ui::components::DEFAULT_PANEL_W;

#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use crate::ui::components::{ComponentIcons, UiIcon, UiTheme, tokens::*};

#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use eframe::egui::{Align2, Color32, FontId, Rect};

#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use felrax_core::map::MarkerMode;

impl FelraxUi {
    #[cfg(not(any(target_os = "android", feature = "android-preview")))]
    pub(crate) fn paint_marker_cursor_preview(&self, ui: &mut Ui, marker_meta: &MarkerStateHandle) {
        let theme = UiTheme::tactical_dark();
        if ui.ctx().dragged_id().is_some() {
            return;
        }

        let Some(pointer) = ui.ctx().pointer_hover_pos() else {
            return;
        };
        let mut visible_map = self.map_rect;
        if self.menu_state.read().active_panel().is_some() {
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

        let meta = marker_meta.read().clone();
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
                let display = if meta.text_value.is_empty() {
                    "T".to_owned()
                } else {
                    felrax_core::text::ellipsize(
                        &meta.text_value,
                        felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS,
                    )
                };
                ui.painter().text(
                    pointer,
                    Align2::CENTER_CENTER,
                    display,
                    FontId::proportional(meta.text_size.points()),
                    theme.map.preview_text,
                );
            }
            MarkerMode::MilSymbol => {
                let builder = meta.milsymbol_builder.unwrap_or_default();
                let symbol = FeatureMilSymbol {
                    sidc: meta.sidc.unwrap_or_else(|| builder.to_sidc()),
                    text_fields: builder.text.to_map(),
                    standard: builder.standard.wire_value(),
                };
                let map = self.map_state.map();
                if let Some(preview) = marker_cursor_texture(ui, &map, &symbol) {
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
            MarkerMode::PhosphorIcon => {
                let color = meta.style.color.gamma_multiply(0.65);
                let icon_size = MapSymbolSize::FeatureMilSymbol.points() * 1.25;
                paint_named_phosphor_icon(
                    ui,
                    pointer,
                    meta.phosphor_icon.as_deref().unwrap_or("map-pin"),
                    color,
                    icon_size,
                );
                if !meta.phosphor_label.trim().is_empty() {
                    let display = felrax_core::text::ellipsize(
                        &meta.phosphor_label,
                        felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS,
                    );
                    ui.painter().text(
                        pos2(pointer.x, pointer.y - icon_size * 0.72),
                        Align2::CENTER_BOTTOM,
                        display,
                        FontId::proportional(meta.phosphor_label_size.points()),
                        meta.phosphor_label_color.gamma_multiply(0.65),
                    );
                }
            }
            MarkerMode::None => {}
        }
    }

    #[cfg(any(target_os = "android", feature = "android-preview"))]
    pub(crate) fn paint_marker_cursor_preview(
        &self,
        _ui: &mut Ui,
        _marker_meta: &MarkerStateHandle,
    ) {
    }
}

pub(crate) struct MarkerCursorTexture {
    pub(crate) texture: TextureHandle,
    pub(crate) size: Vec2,
    pub(crate) anchor: eframe::egui::Pos2,
}

pub(crate) fn marker_cursor_texture(
    ui: &Ui,
    map: &Map,
    symbol: &FeatureMilSymbol,
) -> Option<MarkerCursorTexture> {
    let symbol_size = MapSymbolSize::FeatureMilSymbol.physical_pixels(map) as f64;
    let options = MilSymbolOptions {
        size: symbol_size,
        standard: DStandard::from_wire_value(symbol.standard),
        text_fields: TextFields::from_map(&symbol.text_fields),
        ..Default::default()
    };
    let preview_symbol = MilSymbol::with_options(&symbol.sidc, options);
    let width = preview_symbol.width().ceil().max(1.0) as u32;
    let height = preview_symbol.height().ceil().max(1.0) as u32;
    let (anchor_x, anchor_y) = preview_symbol.anchor();
    let dpi = map.view().dpi_scale_factor().max(1.0);
    let size = vec2(width as f32 / dpi, height as f32 / dpi);
    let anchor = pos2(
        anchor_x as f32 / width as f32,
        anchor_y as f32 / height as f32,
    );
    let svg = preview_symbol.as_svg();
    let cache_id = Id::new(("marker_cursor_preview", &svg));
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

    let rendered = rasterize_symbol_rgba(
        &svg,
        width,
        height,
        MapSymbolSize::FeatureMilSymbol.raster_scale(map),
    )?;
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
