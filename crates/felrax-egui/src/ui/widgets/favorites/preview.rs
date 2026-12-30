//! Favorite object preview.

use super::{
    AddMapAction, AddMapDrawing, Color32, ComponentIcons, ComponentMedia, Id, MilSymbol,
    MilSymbolOptions, Rect, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiIcon, UiTheme,
    paint_named_phosphor_icon, rasterize_symbol_rgba_contained,
};
use crate::ui::components::thicken_point_symbol_lines;
use felrax_core::map::VehicleModelIdentity;
use felrax_core::milsymbol::ControlPoint;

pub(super) fn action_label(action: &AddMapAction) -> &str {
    match action {
        AddMapAction::AddObject => "Add object",
        AddMapAction::QuickMarker { .. } => "Dot",
        AddMapAction::QuickText { .. } => "Text",
        AddMapAction::ImagePreset => "Image",
        AddMapAction::QuickMilSymbol => "MilSymbol",
        AddMapAction::MilSymbolPreset { label, .. } => label,
        AddMapAction::PhosphorIconPreset { name, .. }
            if VehicleModelIdentity::is_icon_identifier(name) =>
        {
            "Vehicles"
        }
        AddMapAction::PhosphorIconPreset { name, .. } => name,
        AddMapAction::DrawingPreset { drawing, .. } => match drawing {
            AddMapDrawing::Rectangle => "Rectangle",
            AddMapDrawing::Circle => "Circle",
            AddMapDrawing::Ellipse => "Ellipse",
            AddMapDrawing::Shape => "Shape",
            AddMapDrawing::Freehand => "Freehand",
            AddMapDrawing::Line => "Line",
        },
        #[cfg(feature = "milgraphics")]
        AddMapAction::MilGraphicPreset { label, .. } => label,
    }
}

pub(super) fn paint_sidebar_action_preview(
    ui: &mut Ui,
    theme: UiTheme,
    rect: Rect,
    action: &AddMapAction,
) {
    let color = match action {
        AddMapAction::QuickMarker { rgba }
        | AddMapAction::QuickText { rgba, .. }
        | AddMapAction::PhosphorIconPreset { rgba, .. }
        | AddMapAction::DrawingPreset { rgba, .. } => {
            Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
        }
        #[cfg(feature = "milgraphics")]
        AddMapAction::MilGraphicPreset { .. } => theme.map.drawing,
        _ => theme.text,
    };
    match action {
        AddMapAction::QuickMarker { .. } => {
            ui.painter().circle_filled(rect.center(), 5.0, color);
        }
        AddMapAction::QuickText { .. } => {
            ComponentIcons::paint(ui, rect.center(), UiIcon::Text, color, 20.0);
        }
        AddMapAction::ImagePreset => {
            ComponentIcons::paint(ui, rect.center(), UiIcon::Image, color, 20.0);
        }
        AddMapAction::PhosphorIconPreset { name, .. }
            if VehicleModelIdentity::is_icon_identifier(name) =>
        {
            ComponentIcons::paint(ui, rect.center(), UiIcon::Cube, color, 20.0);
        }
        AddMapAction::PhosphorIconPreset { name, .. } => {
            paint_named_phosphor_icon(ui, rect.center(), name, color, 20.0);
        }
        AddMapAction::DrawingPreset { drawing, fill, .. } => match drawing {
            AddMapDrawing::Rectangle => {
                if *fill {
                    ui.painter()
                        .rect_filled(rect.shrink(2.0), 1.0, color.gamma_multiply(0.25));
                }
                ui.painter().rect_stroke(
                    rect.shrink(2.0),
                    1.0,
                    Stroke::new(1.5, color),
                    StrokeKind::Inside,
                );
            }
            AddMapDrawing::Circle => {
                let radius = rect.height().min(rect.width()) * 0.38;
                if *fill {
                    ui.painter()
                        .circle_filled(rect.center(), radius, color.gamma_multiply(0.25));
                }
                ui.painter()
                    .circle_stroke(rect.center(), radius, Stroke::new(1.5, color));
            }
            AddMapDrawing::Ellipse => {
                ComponentIcons::paint(ui, rect.center(), UiIcon::Circle, color, 20.0);
            }
            AddMapDrawing::Shape => {
                ComponentIcons::paint(ui, rect.center(), UiIcon::Hexagon, color, 20.0);
            }
            AddMapDrawing::Freehand => {
                ComponentIcons::paint(ui, rect.center(), UiIcon::Pencil, color, 20.0);
            }
            AddMapDrawing::Line => {
                ComponentIcons::paint(ui, rect.center(), UiIcon::Line, color, 20.0);
            }
        },
        #[cfg(feature = "milgraphics")]
        AddMapAction::MilGraphicPreset { min_points, .. } => {
            if *min_points <= 1 {
                ComponentIcons::paint(ui, rect.center(), UiIcon::Target, color, 20.0);
            } else if *min_points >= 3 {
                ui.painter().rect_stroke(
                    rect.shrink(3.0),
                    1.0,
                    Stroke::new(1.5, color),
                    StrokeKind::Inside,
                );
            } else {
                ui.painter().line_segment(
                    [rect.left_center(), rect.right_center()],
                    Stroke::new(2.0, color),
                );
            }
        }
        AddMapAction::QuickMilSymbol | AddMapAction::MilSymbolPreset { .. } => {
            ComponentIcons::paint(ui, rect.center(), UiIcon::MilSymbolInfantry, color, 21.0);
        }
        AddMapAction::AddObject => {
            ComponentIcons::paint(ui, rect.center(), UiIcon::Plus, color, 20.0);
        }
    }
}

pub(super) fn sidebar_thumb(ui: &mut Ui, sidc: &str) -> Option<TextureHandle> {
    let cache_id = Id::unique(("smart_sidebar_thumb", sidc));
    let budget_id = Id::unique("smart_sidebar_thumb_budget");

    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
    {
        return Some(texture);
    }

    let used = ui
        .ctx()
        .data(|data| data.get_temp::<usize>(budget_id).unwrap_or(0));

    if used >= 4 {
        ui.ctx().request_repaint();
        return None;
    }

    let render_size = 128;

    let options = MilSymbolOptions {
        size: render_size as f64,
        ..Default::default()
    };

    let mut svg = MilSymbol::with_options(sidc, options).into_svg();
    if ControlPoint::from_sidc(sidc).is_some() {
        svg = thicken_point_symbol_lines(&svg);
    }

    let image = rasterize_symbol_rgba_contained(
        &svg,
        render_size,
        render_size,
        ui.ctx().pixels_per_point(),
    )
    .map(|rendered| {
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba)
    })
    .unwrap_or_else(|| ComponentMedia::transparent_color_image(render_size, render_size));

    let texture = ui.ctx().load_texture(
        format!("smart_sidebar_thumb:{sidc}"),
        image,
        TextureOptions::LINEAR,
    );

    ui.ctx().data_mut(|data| {
        data.insert_temp(cache_id, texture.clone());

        let used = data.get_temp::<usize>(budget_id).unwrap_or(0);
        data.insert_temp(budget_id, used + 1);
    });

    ui.ctx().request_repaint();

    Some(texture)
}
