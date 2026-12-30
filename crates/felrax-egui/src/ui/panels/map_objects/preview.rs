//! Preview rendering for map objects in the layer panel.

use super::{
    Align2, Color32, ComponentIcons, ComponentMedia, FeatureMilSymbol, FontId, Geom, Id,
    MapObjectInfo, MapObjectPayload, MilSymbol, MilSymbolOptions, Pos2, Rect, Shape, Stroke,
    TextFields, TextureHandle, TextureOptions, Ui, UiIcon, UiTheme, paint_named_phosphor_icon,
    pos2, rasterize_symbol_rgba, rasterize_symbol_rgba_with_outline, vec2,
};
use felrax_core::felrax_message::Feature;
use felrax_core::felrax_message::drawing::Kind;
use felrax_core::map::vehicle_model_svg;
use felrax_core::map::{PliSymbolAppearance, VehicleModelCategory, VehicleModelIdentity};
use felrax_core::profile::PliSymbolStyle;

#[cfg(feature = "milgraphics")]
use felrax_core::felrax_message::MilGraphic;
#[cfg(feature = "milgraphics")]
use felrax_core::map::lat_lon_to_web_mercator;
#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::{Cp, MilGraphic as RenderMilGraphic, MilGraphicOptions};
#[cfg(feature = "milgraphics")]
use galileo_types::cartesian::CartesianPoint2d as _;

pub(crate) fn paint_pli_symbol_preview(
    ui: &mut Ui,
    theme: UiTheme,
    rect: Rect,
    style: PliSymbolStyle,
    sidc: &str,
    phosphor_icon: &str,
) {
    let center = rect.center();
    let radius = rect.width().min(rect.height()) * 0.24;
    match style {
        PliSymbolStyle::Hexagon => {
            let points = (0..6)
                .map(|index| {
                    let angle = index as f32 * std::f32::consts::TAU / 6.0;
                    center + vec2(angle.cos(), angle.sin()) * radius
                })
                .collect();
            ui.painter().add(Shape::convex_polygon(
                points,
                Color32::from_rgb(37, 204, 247),
                Stroke::new(1.5, Color32::from_rgb(205, 244, 255)),
            ));
        }
        PliSymbolStyle::Dot => {
            ui.painter()
                .circle_filled(center, radius * 0.65, theme.primary);
            ui.painter().circle_stroke(
                center,
                radius * 0.65,
                Stroke::new(1.5, Color32::from_rgb(205, 244, 255)),
            );
        }
        PliSymbolStyle::Milsymbol => {
            let symbol = MilSymbol::with_options(
                sidc,
                MilSymbolOptions {
                    size: 52.0,
                    ..MilSymbolOptions::default()
                },
            );
            let svg = symbol.as_svg();
            let cache_id = Id::unique(("pli_symbol_preview", &svg));
            let texture = ui
                .ctx()
                .data(|data| data.get_temp::<TextureHandle>(cache_id));
            let texture = texture.or_else(|| {
                let width = symbol.width().ceil().max(1.0) as u32;
                let height = symbol.height().ceil().max(1.0) as u32;
                let image = rasterize_symbol_rgba_with_outline(
                    svg,
                    width,
                    height,
                    ui.ctx().pixels_per_point(),
                    1.25,
                    [205, 244, 255, 235],
                )?;
                let color_image =
                    ComponentMedia::color_image_from_rgba(image.width, image.height, &image.rgba);
                let texture = ui.ctx().load_texture(
                    "pli_symbol_preview",
                    color_image,
                    TextureOptions::LINEAR,
                );
                ui.ctx()
                    .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
                Some(texture)
            });
            if let Some(texture) = texture {
                let texture_size = texture.size_vec2();
                let scale = (rect.width() * 0.62 / texture_size.x)
                    .min(rect.height() * 0.62 / texture_size.y)
                    .max(0.0);
                let size = texture_size * scale;
                ui.painter().image(
                    texture.id(),
                    Rect::from_center_size(center, size),
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        }
        PliSymbolStyle::PhosphorIcon | PliSymbolStyle::VehicleModel => {
            let model = VehicleModelIdentity::from_icon_identifier(phosphor_icon).or_else(|| {
                (style == PliSymbolStyle::VehicleModel).then(|| {
                    VehicleModelIdentity::catalogued(VehicleModelCategory::Aircraft, "A-10")
                })
            });
            if let Some(model) = model {
                let cache_id = Id::unique(("vehicle_model_preview", phosphor_icon));
                let texture = ui
                    .ctx()
                    .data(|data| data.get_temp::<TextureHandle>(cache_id));
                let texture = texture.or_else(|| {
                    let svg = vehicle_model_svg(
                        &model,
                        galileo::Color::rgba(
                            theme.primary.r(),
                            theme.primary.g(),
                            theme.primary.b(),
                            theme.primary.a(),
                        ),
                    );
                    let image = rasterize_symbol_rgba_with_outline(
                        &svg,
                        96,
                        96,
                        1.0,
                        2.5,
                        [205, 244, 255, 255],
                    )?;
                    let color_image = ComponentMedia::color_image_from_rgba(
                        image.width,
                        image.height,
                        &image.rgba,
                    );
                    let texture = ui.ctx().load_texture(
                        "vehicle_model_preview",
                        color_image,
                        TextureOptions::LINEAR,
                    );
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
                    Some(texture)
                });
                if let Some(texture) = texture {
                    let size = texture.size_vec2();
                    let scale = (rect.width() * 0.72 / size.x)
                        .min(rect.height() * 0.72 / size.y)
                        .max(0.0);
                    let size = size * scale;
                    ui.painter().image(
                        texture.id(),
                        Rect::from_center_size(center, size),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            } else {
                paint_named_phosphor_icon(
                    ui,
                    center,
                    phosphor_icon,
                    Color32::from_rgb(205, 244, 255),
                    radius * 2.0 + 2.5,
                );
                paint_named_phosphor_icon(ui, center, phosphor_icon, theme.primary, radius * 2.0);
            }
        }
    }
}

pub(crate) fn paint_object_preview(
    ui: &mut Ui,
    theme: UiTheme,
    rect: Rect,
    info: &MapObjectInfo,
    visible: bool,
) {
    let foreground = if visible {
        theme.primary
    } else {
        theme.text_muted
    };
    ui.painter().rect_filled(rect, 7.0, theme.primary_soft);
    ui.painter().rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, theme.border),
        eframe::egui::StrokeKind::Inside,
    );
    let canvas = rect.shrink(5.0);

    match &info.payload {
        MapObjectPayload::SelfMarker(pli) => {
            let radius = (canvas.width().min(canvas.height()) * 0.20).clamp(6.0, 28.0);
            let center = rect.center();
            let points = vec![
                center + vec2(0.0, -radius * 1.55),
                center + vec2(radius * 1.05, radius * 1.35),
                center + vec2(0.0, radius * 1.05),
                center + vec2(-radius * 1.05, radius * 1.35),
            ];
            ui.painter().add(Shape::convex_polygon(
                points,
                Color32::from_rgb(0, 170, 255),
                Stroke::new(1.5, Color32::WHITE),
            ));
            if canvas.height() >= 72.0 && !pli.callsign.is_empty() {
                ui.painter().text(
                    pos2(rect.center().x, rect.center().y + radius * 1.55 + 14.0),
                    Align2::CENTER_CENTER,
                    &pli.callsign,
                    FontId::proportional(11.0),
                    theme.text,
                );
            }
        }
        MapObjectPayload::Pli(pli) => {
            let appearance = PliSymbolAppearance::from_wire(
                pli.symbol_style,
                pli.symbol_sidc.clone(),
                pli.symbol_icon.clone(),
            );
            paint_pli_symbol_preview(
                ui,
                theme,
                canvas.shrink(4.0),
                appearance.style,
                &appearance.milsymbol_sidc,
                &appearance.phosphor_icon,
            );
            if canvas.height() >= 72.0 && !pli.callsign.is_empty() {
                ui.painter().text(
                    pos2(
                        rect.center().x,
                        rect.center().y + canvas.height() * 0.25 + 14.0,
                    ),
                    Align2::CENTER_CENTER,
                    &pli.callsign,
                    FontId::proportional(11.0),
                    theme.text,
                );
            }
        }
        MapObjectPayload::Feature(feature) => {
            let outline = feature_color(feature, foreground, false);
            let fill = feature_color(feature, foreground, true);
            match feature.geom.as_ref() {
                Some(Geom::Dot(_)) => {
                    let radius = (canvas.width().min(canvas.height()) * 0.16).clamp(5.0, 22.0);
                    ui.painter().circle_filled(rect.center(), radius, outline);
                    ui.painter().circle_stroke(
                        rect.center(),
                        radius + 1.5,
                        Stroke::new(1.2, outline.gamma_multiply(0.65)),
                    );
                }
                Some(Geom::Circle(_)) => {
                    let radius = (canvas.width().min(canvas.height()) * 0.32).clamp(7.0, 48.0);
                    ui.painter().circle_filled(rect.center(), radius, fill);
                    ui.painter()
                        .circle_stroke(rect.center(), radius, Stroke::new(1.8, outline));
                }
                Some(Geom::Drawing(drawing)) => {
                    let icon = match Kind::try_from(drawing.kind).ok() {
                        Some(Kind::Ellipse) => UiIcon::Circle,
                        Some(Kind::Shape) => UiIcon::Hexagon,
                        Some(Kind::Freehand) => UiIcon::Pencil,
                        Some(Kind::Line) => UiIcon::Line,
                        _ => UiIcon::Line,
                    };
                    ComponentIcons::paint(ui, rect.center(), icon, outline, 36.0);
                }
                Some(Geom::Rectangle(rectangle)) => {
                    let ratio = if rectangle.height_m > 0.0 {
                        (rectangle.width_m / rectangle.height_m).clamp(0.45, 2.2) as f32
                    } else {
                        1.3
                    };
                    let size = if ratio >= 1.0 {
                        vec2(canvas.width(), canvas.height() / ratio)
                    } else {
                        vec2(canvas.width() * ratio, canvas.height())
                    };
                    let shape = Rect::from_center_size(rect.center(), size);
                    ui.painter().rect_filled(shape, 1.5, fill);
                    ui.painter().rect_stroke(
                        shape,
                        1.5,
                        Stroke::new(1.5, outline),
                        eframe::egui::StrokeKind::Inside,
                    );
                }
                Some(Geom::Text(text)) => {
                    let preview = text.value.chars().next().unwrap_or('T').to_string();
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        preview,
                        FontId::proportional(
                            (canvas.width().min(canvas.height()) * 0.42).clamp(15.0, 52.0),
                        ),
                        outline,
                    );
                }
                Some(Geom::PhosphorIcon(icon)) => {
                    if VehicleModelIdentity::is_icon_identifier(&icon.name) {
                        paint_pli_symbol_preview(
                            ui,
                            theme,
                            rect,
                            PliSymbolStyle::PhosphorIcon,
                            "",
                            &icon.name,
                        );
                    } else {
                        paint_named_phosphor_icon(
                            ui,
                            rect.center(),
                            &icon.name,
                            outline,
                            (canvas.width().min(canvas.height()) * 0.48).clamp(16.0, 48.0),
                        );
                    }
                }
                Some(Geom::Image(_)) => {
                    ComponentIcons::paint(ui, rect.center(), UiIcon::Image, outline, 34.0);
                }
                Some(Geom::Milsymbol(symbol)) => {
                    if let Some(texture) = milsymbol_texture(ui, symbol) {
                        let texture_size = texture.size_vec2();
                        let scale =
                            (canvas.width() / texture_size.x).min(canvas.height() / texture_size.y);
                        let preview_rect =
                            Rect::from_center_size(canvas.center(), texture_size * scale);
                        ui.painter().image(
                            texture.id(),
                            preview_rect,
                            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                            if visible {
                                Color32::WHITE
                            } else {
                                theme.text_muted
                            },
                        );
                    } else {
                        ComponentIcons::paint(ui, rect.center(), UiIcon::Shield, foreground, 14.0);
                    }
                }
                #[cfg(feature = "milgraphics")]
                Some(Geom::Milgraphic(graphic)) => {
                    if let Some(texture) = milgraphic_texture(ui, graphic, outline) {
                        let texture_size = texture.size_vec2();
                        let scale =
                            (canvas.width() / texture_size.x).min(canvas.height() / texture_size.y);
                        let preview_rect =
                            Rect::from_center_size(canvas.center(), texture_size * scale);
                        ui.painter().image(
                            texture.id(),
                            preview_rect,
                            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        paint_milgraphic_preview(ui, canvas, graphic, outline);
                    }
                }
                #[cfg(not(feature = "milgraphics"))]
                Some(Geom::Milgraphic(_)) => {
                    ComponentIcons::paint(ui, rect.center(), UiIcon::Line, foreground, 14.0);
                }
                None => {
                    ComponentIcons::paint(ui, rect.center(), UiIcon::Cube, foreground, 14.0);
                }
            }
        }
    }
}

pub(super) fn feature_color(feature: &Feature, fallback: Color32, fill: bool) -> Color32 {
    let rgba = feature.style.as_ref().and_then(|style| {
        if fill && style.fill {
            style.fill_rgba.as_ref().or(style.rgba.as_ref())
        } else {
            style.rgba.as_ref()
        }
    });
    rgba.map_or(fallback, |rgba| {
        let alpha = if fill { rgba.a.min(110) } else { rgba.a };
        Color32::from_rgba_unmultiplied(
            rgba.r.min(255) as u8,
            rgba.g.min(255) as u8,
            rgba.b.min(255) as u8,
            alpha.min(255) as u8,
        )
    })
}

pub(crate) fn milsymbol_texture(ui: &Ui, symbol: &FeatureMilSymbol) -> Option<TextureHandle> {
    let options = MilSymbolOptions {
        size: 72.0,
        text_fields: TextFields::from_map(&symbol.text_fields),
        ..Default::default()
    };
    let preview_symbol = MilSymbol::with_options(&symbol.sidc, options);
    let svg = preview_symbol.as_svg();
    let cache_id = Id::unique(("overlay_milsymbol_preview", &svg));
    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
    {
        return Some(texture);
    }
    let width = preview_symbol.width().ceil().max(1.0) as u32;
    let height = preview_symbol.height().ceil().max(1.0) as u32;
    let rendered = rasterize_symbol_rgba(svg, width, height, ui.ctx().pixels_per_point())?;
    let image =
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);
    let texture = ui.ctx().load_texture(
        format!("overlay_milsymbol_preview:{}", symbol.sidc),
        image,
        TextureOptions::LINEAR,
    );
    ui.ctx()
        .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
    Some(texture)
}

#[cfg(feature = "milgraphics")]
pub(super) fn paint_milgraphic_preview(ui: &Ui, rect: Rect, graphic: &MilGraphic, color: Color32) {
    let points = &graphic.control_points;
    let preview = if points.len() >= 2 {
        let min_lat = points
            .iter()
            .map(|point| point.lat)
            .fold(f64::INFINITY, f64::min);
        let max_lat = points
            .iter()
            .map(|point| point.lat)
            .fold(f64::NEG_INFINITY, f64::max);
        let min_lon = points
            .iter()
            .map(|point| point.lon)
            .fold(f64::INFINITY, f64::min);
        let max_lon = points
            .iter()
            .map(|point| point.lon)
            .fold(f64::NEG_INFINITY, f64::max);
        let lat_span = (max_lat - min_lat).max(f64::EPSILON);
        let lon_span = (max_lon - min_lon).max(f64::EPSILON);
        points
            .iter()
            .map(|point| {
                pos2(
                    rect.left() + ((point.lon - min_lon) / lon_span) as f32 * rect.width(),
                    rect.bottom() - ((point.lat - min_lat) / lat_span) as f32 * rect.height(),
                )
            })
            .collect::<Vec<_>>()
    } else {
        vec![rect.left_bottom(), rect.center_top(), rect.right_bottom()]
    };
    ui.painter()
        .add(Shape::line(preview, Stroke::new(1.8, color)));
}

#[cfg(feature = "milgraphics")]
pub(super) fn milgraphic_texture(
    ui: &Ui,
    graphic: &MilGraphic,
    color: Color32,
) -> Option<TextureHandle> {
    let control_points = graphic
        .control_points
        .iter()
        .map(|point| {
            let projected = lat_lon_to_web_mercator(point.lat, point.lon);
            Cp::new(projected.x(), -projected.y())
        })
        .collect::<Vec<_>>();
    if control_points.is_empty() {
        return None;
    }

    let options = MilGraphicOptions {
        stroke: format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b()),
        fill: format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b()),
        drawing_resolution: Some(graphic.drawing_resolution),
        width: Some(graphic.width),
        ..Default::default()
    };
    let rendered_graphic = RenderMilGraphic::with_options(&graphic.sidc, control_points, options);
    let bounds = rendered_graphic.bbox();
    let width = bounds.width().abs();
    let height = bounds.height().abs();
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }

    let max_side = 192.0;
    let scale = (max_side / width).min(max_side / height);
    let raster_width = (width * scale).round().clamp(8.0, max_side) as u32;
    let raster_height = (height * scale).round().clamp(8.0, max_side) as u32;
    let svg = rendered_graphic.as_svg();
    let cache_id = Id::unique(("overlay_milgraphic_preview", svg));
    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
    {
        return Some(texture);
    }

    let rendered = rasterize_symbol_rgba(
        svg,
        raster_width,
        raster_height,
        ui.ctx().pixels_per_point(),
    )?;
    let image =
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);
    let texture = ui.ctx().load_texture(
        format!("overlay_milgraphic_preview:{}", graphic.sidc),
        image,
        TextureOptions::LINEAR,
    );
    ui.ctx()
        .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
    Some(texture)
}

pub(super) fn paint_layer_text(
    ui: &Ui,
    theme: UiTheme,
    rect: Rect,
    label: &str,
    count: usize,
    visible: bool,
    left: f32,
) {
    ui.painter().text(
        pos2(rect.left() + left, rect.center().y - 8.0),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        if visible {
            theme.text
        } else {
            theme.text_muted
        },
    );
    ui.painter().text(
        pos2(rect.left() + left, rect.center().y + 11.0),
        Align2::LEFT_CENTER,
        format!("{count} {}", if count == 1 { "item" } else { "items" }),
        FontId::proportional(10.0),
        theme.text_muted,
    );
}
