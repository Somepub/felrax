use super::super::FeatureToolsPanel;
use crate::ui::components::{ComponentInputs, ComponentMedia, InputWidth, UiTheme};
use crate::ui::widgets::AddMapAction;
use eframe::egui::{Color32, Stroke, TextureHandle, TextureOptions, Ui, pos2};
use egui_phosphor_icons::Icon;
use felrax_core::map::{
    MapSymbolSize, MarkerLabelSize, MarkerMode, VehicleModelCategory, VehicleModelIdentity,
    rasterize_symbol_rgba_with_outline, vehicle_model_svg,
};
use std::sync::OnceLock;

pub(in crate::ui::panels::feature_tools) fn vehicle_action(
    panel: &FeatureToolsPanel,
) -> AddMapAction {
    let marker = panel.marker_meta.read();
    let model = marker
        .phosphor_icon
        .as_deref()
        .and_then(VehicleModelIdentity::from_icon_identifier)
        .unwrap_or_else(|| {
            VehicleModelIdentity::catalogued(VehicleModelCategory::Aircraft, "A-10")
        });
    AddMapAction::PhosphorIconPreset {
        name: model.icon_identifier(),
        label: model.map_label().to_owned(),
        label_rgba: Some(marker.phosphor_label_color.to_array()),
        label_size: marker.phosphor_label_size.wire_value(),
        size_points: MapSymbolSize::FeatureVehicleModel.points() as u32,
        rgba: marker.style.color.to_array(),
    }
}

pub(in crate::ui::panels::feature_tools) fn phosphor_icon_action(
    panel: &FeatureToolsPanel,
) -> AddMapAction {
    let marker = panel.marker_meta.read();
    AddMapAction::PhosphorIconPreset {
        name: marker
            .phosphor_icon
            .as_deref()
            .filter(|name| !VehicleModelIdentity::is_icon_identifier(name))
            .unwrap_or("map-pin")
            .to_owned(),
        label: if marker.mode == MarkerMode::PhosphorIcon {
            marker.phosphor_label.clone()
        } else {
            String::new()
        },
        label_rgba: Some(marker.phosphor_label_color.to_array()),
        label_size: marker.phosphor_label_size.wire_value(),
        size_points: MapSymbolSize::FeaturePhosphorIcon.points() as u32,
        rgba: marker.style.color.to_array(),
    }
}

pub(super) fn paint_vehicle_model_preview(
    ui: &mut Ui,
    rect: eframe::egui::Rect,
    model: &VehicleModelIdentity,
    color: Color32,
) {
    let theme = UiTheme::tactical_dark();
    let preview_model = VehicleModelIdentity {
        category: model.category,
        name: model.name.clone(),
        course_degrees: None,
    };
    ui.painter().rect_filled(rect, 6.0, theme.secondary);
    ui.painter().rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, theme.border),
        eframe::egui::StrokeKind::Inside,
    );
    let cache_id = eframe::egui::Id::unique((
        "vehicle_selector_preview",
        preview_model.category,
        &preview_model.name,
    ));
    let texture = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
        .or_else(|| {
            let svg = vehicle_model_svg(&preview_model, galileo::Color::WHITE);
            let image =
                rasterize_symbol_rgba_with_outline(&svg, 72, 72, 1.0, 1.0, [255, 255, 255, 230])?;
            let color_image =
                ComponentMedia::color_image_from_rgba(image.width, image.height, &image.rgba);
            let texture = ui.ctx().load_texture(
                "vehicle_selector_preview",
                color_image,
                TextureOptions::LINEAR,
            );
            ui.ctx()
                .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
            Some(texture)
        });
    if let Some(texture) = texture {
        let available = rect.shrink(3.0);
        let image_size = texture.size_vec2();
        let scale = (available.width() / image_size.x).min(available.height() / image_size.y);
        let image_rect =
            eframe::egui::Rect::from_center_size(available.center(), image_size * scale);
        ui.painter().image(
            texture.id(),
            image_rect,
            eframe::egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            color,
        );
    }
}

pub(super) fn all_phosphor_icons() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            let mut names = Icon::names().collect::<Vec<_>>();
            names.retain(|name| !name.contains("camera") && !name.contains("image"));
            names.sort_unstable();
            names
        })
        .as_slice()
}

pub(super) fn matching_phosphor_icons(query: &str) -> Vec<&'static str> {
    if query.is_empty() {
        return all_phosphor_icons().to_vec();
    }

    all_phosphor_icons()
        .iter()
        .copied()
        .filter(|name| name.contains(query))
        .collect()
}

pub(super) fn phosphor_label(name: &str) -> String {
    name.split('-')
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn marker_label_size_combo(
    ui: &mut Ui,
    theme: UiTheme,
    id: &'static str,
    value: &mut MarkerLabelSize,
) {
    ComponentInputs::combo(
        ui,
        id,
        value.label(),
        InputWidth::Fill,
        theme,
        |ui: &mut Ui| {
            for size in MarkerLabelSize::ALL {
                ui.selectable_value(value, size, size.label());
            }
        },
    );
}

pub(super) fn image_display_size_combo(ui: &mut Ui, theme: UiTheme, value: &mut f64) {
    let selected = image_display_size_label(*value);
    ComponentInputs::combo(
        ui,
        "feature_tools.image_display_size",
        &selected,
        InputWidth::Fill,
        theme,
        |ui: &mut Ui| {
            for (size, label) in MapSymbolSize::IMAGE_DISPLAY_SIZE_METERS
                .into_iter()
                .zip(["Small", "Medium", "Large", "Huge"])
            {
                ui.selectable_value(
                    value,
                    size as f64,
                    format!("{label} · {}", format_image_size(size as f64)),
                );
            }
        },
    );
}

pub(super) fn image_display_size_label(value: f64) -> String {
    let value = MapSymbolSize::resolve_image_display_width_m(value);
    let label = match value {
        250.0 => "Small",
        500.0 => "Medium",
        1_000.0 => "Large",
        5_000.0 => "Huge",
        _ => "Custom",
    };
    format!("{label} · {}", format_image_size(value))
}

pub(super) fn format_image_size(size_m: f64) -> String {
    if size_m >= 1_000.0 {
        format!("{:.0} km", size_m / 1_000.0)
    } else {
        format!("{size_m:.0} m")
    }
}

pub(super) fn image_z_order_combo(ui: &mut Ui, theme: UiTheme, value: &mut u32) {
    let selected = if *value == 0 {
        "Back · lowest"
    } else {
        "Normal"
    };
    ComponentInputs::combo(
        ui,
        "feature_tools.image_z_order",
        selected,
        InputWidth::Fill,
        theme,
        |ui: &mut Ui| {
            ui.selectable_value(value, 0, "Back · lowest");
            ui.selectable_value(value, 1, "Normal");
        },
    );
}
