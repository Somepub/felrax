//! Map navigation controls for reusable UI widgets.

use crate::ui::{
    components::{ComponentIcons, UiIcon, UiTheme},
    platform::margin::safe_insets,
    widget_margin::MapWidget,
};
use eframe::egui::{
    Align2, Area, CornerRadius, FontId, Frame, Id, Margin, Sense, Stroke, Ui, vec2,
};
use felrax_core::ui_profile;
use felrax_core::{
    map::{
        MAX_MAP_ZOOM, MIN_MAP_ZOOM, MapFocusViewport, focus_map_position,
        web_mercator_resolution_for_zoom, web_mercator_zoom_for_resolution,
    },
    platform::location::GpsLocation,
};
use galileo::{Map, MapDimension};
use web_time::Duration;

pub struct MapControls;

#[derive(Clone)]
pub(crate) enum MapControlAction {
    ZoomIn,
    ZoomOut,
    CenterSelf {
        gps: GpsLocation,
        viewport: MapFocusViewport,
    },
    ResetRotation,
    SetDimension(MapDimension),
    #[cfg(not(target_arch = "wasm32"))]
    ToggleTerrain,
    #[cfg(not(target_arch = "wasm32"))]
    ToggleDrone,
    #[cfg(not(target_arch = "wasm32"))]
    ToggleDetail(felrax_core::map::SceneDetail),
}

#[derive(Clone, Copy, Default)]
pub(crate) struct MapControlSnapshot {
    zoom: f64,
    rotation_degrees: f64,
    dimension: MapDimension,
    #[cfg(not(target_arch = "wasm32"))]
    terrain_enabled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    details: Option<[bool; 3]>,
}

#[derive(Clone, Copy)]
struct ControlMetrics {
    button: f32,
    zoom_label: f32,
    compass: f32,
    icon: f32,
    compass_icon: f32,
    radius: u8,
}

impl ControlMetrics {
    fn current() -> Self {
        if ui_profile::compact_ui() {
            Self {
                button: 30.0,
                zoom_label: 20.0,
                compass: 34.0,
                icon: 12.0,
                compass_icon: 13.0,
                radius: 9,
            }
        } else {
            Self {
                button: 40.0,
                zoom_label: 27.0,
                compass: 44.0,
                icon: 15.0,
                compass_icon: 17.0,
                radius: 12,
            }
        }
    }
}

impl MapControls {
    pub(crate) fn snapshot(map: &Map) -> MapControlSnapshot {
        let target_view = map.target_view();
        let dpi = target_view.dpi_scale_factor().max(1.0) as f64;
        MapControlSnapshot {
            dimension: target_view.dimension(),
            #[cfg(not(target_arch = "wasm32"))]
            terrain_enabled: felrax_core::map::terrain_scene_enabled(map),
            #[cfg(not(target_arch = "wasm32"))]
            details: felrax_core::map::scene_details(map),
            zoom: web_mercator_zoom_for_resolution(target_view.resolution(), dpi),
            rotation_degrees: map.view().rotation_z().to_degrees().rem_euclid(360.0),
        }
    }

    pub(crate) fn show_snapshot(
        ui: &mut Ui,
        snapshot: MapControlSnapshot,
        gps: Option<&GpsLocation>,
        panel_open: bool,
    ) -> Option<MapControlAction> {
        let theme = UiTheme::tactical_dark();
        let metrics = ControlMetrics::current();
        let compact = ui_profile::compact_ui();
        let margins = MapWidget::MapControls.margins(ui.ctx());
        let (safe_top, _, safe_left, _) = safe_insets(ui.ctx().pixels_per_point());
        let can_zoom_in = snapshot.zoom < MAX_MAP_ZOOM - 0.01;
        let can_zoom_out = snapshot.zoom > MIN_MAP_ZOOM + 0.01;
        let mut action = None;

        Area::new(Id::unique("map_controls"))
            .fade_in(false)
            .anchor(
                Align2::LEFT_TOP,
                [safe_left + margins.left, safe_top + margins.top],
            )
            .show(ui.ctx(), |ui| {
                ui.spacing_mut().item_spacing.y = if compact { 3.0 } else { 4.0 };
                ui.vertical(|ui| {
                    control_pill(theme, metrics.radius).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.vertical(|ui| {
                            if control_button(
                                ui,
                                theme,
                                UiIcon::Plus,
                                "Zoom in",
                                can_zoom_in,
                                metrics,
                            ) {
                                action = Some(MapControlAction::ZoomIn);
                            }

                            let (zoom_rect, _) = ui.allocate_exact_size(
                                vec2(metrics.button, metrics.zoom_label),
                                Sense::hover(),
                            );
                            ui.painter().line_segment(
                                [zoom_rect.left_top(), zoom_rect.right_top()],
                                Stroke::new(1.0, theme.toolbar_border),
                            );
                            ui.painter().line_segment(
                                [zoom_rect.left_bottom(), zoom_rect.right_bottom()],
                                Stroke::new(1.0, theme.toolbar_border),
                            );
                            ui.painter().text(
                                zoom_rect.center(),
                                Align2::CENTER_CENTER,
                                format!("{:.0}", snapshot.zoom),
                                FontId::monospace(if compact { 8.0 } else { 10.0 }),
                                theme.text_muted,
                            );

                            if control_button(
                                ui,
                                theme,
                                UiIcon::Minus,
                                "Zoom out",
                                can_zoom_out,
                                metrics,
                            ) {
                                action = Some(MapControlAction::ZoomOut);
                            }
                        });
                    });

                    control_pill(theme, metrics.radius).show(ui, |ui| {
                        let label = match snapshot.dimension {
                            MapDimension::Auto => "Auto",
                            MapDimension::TwoD => "2D",
                            MapDimension::ThreeD => "3D",
                        };
                        ui.menu_button(
                            eframe::egui::RichText::new(label)
                                .color(theme.text_muted)
                                .size(metrics.icon),
                            |ui| {
                                for (dimension, name) in [
                                    (MapDimension::Auto, "Auto"),
                                    (MapDimension::TwoD, "2D"),
                                    (MapDimension::ThreeD, "3D"),
                                ] {
                                    if ui
                                        .selectable_label(snapshot.dimension == dimension, name)
                                        .clicked()
                                    {
                                        action = Some(MapControlAction::SetDimension(dimension));
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                #[cfg(not(target_arch = "wasm32"))]
                                if ui
                                    .selectable_label(
                                        snapshot.terrain_enabled,
                                        "Terrain and buildings",
                                    )
                                    .clicked()
                                {
                                    action = Some(MapControlAction::ToggleTerrain);
                                    ui.close();
                                }
                                #[cfg(not(target_arch = "wasm32"))]
                                if let Some(details) = snapshot.details {
                                    use felrax_core::map::SceneDetail;
                                    for (i, (detail, label)) in [
                                        (SceneDetail::Terrain, "Terrain"),
                                        (SceneDetail::Buildings, "Buildings"),
                                        (SceneDetail::Vegetation, "Vegetation"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    {
                                        if ui.selectable_label(details[i], label).clicked() {
                                            action = Some(MapControlAction::ToggleDetail(detail));
                                            ui.close();
                                        }
                                    }
                                }
                                #[cfg(not(target_arch = "wasm32"))]
                                if snapshot.terrain_enabled
                                    && ui.button("Toggle civilian drone preview").clicked()
                                {
                                    action = Some(MapControlAction::ToggleDrone);
                                    ui.close();
                                }
                            },
                        );
                    });

                    control_pill(theme, metrics.radius).show(ui, |ui| {
                        if control_button(
                            ui,
                            theme,
                            UiIcon::Crosshair,
                            "Center on me",
                            gps.is_some(),
                            metrics,
                        ) {
                            action = gps.map(|gps| MapControlAction::CenterSelf {
                                gps: gps.clone(),
                                viewport: if panel_open {
                                    MapFocusViewport::Panel
                                } else {
                                    MapFocusViewport::Full
                                },
                            });
                        }
                    });

                    control_pill(theme, metrics.radius).show(ui, |ui| {
                        let (rect, response) = ui.allocate_exact_size(
                            vec2(metrics.button, metrics.compass),
                            Sense::click(),
                        );
                        if response.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(metrics.radius),
                                theme.toolbar_hover_bg,
                            );
                        }
                        ComponentIcons::paint(
                            ui,
                            rect.center() - vec2(0.0, if compact { 3.0 } else { 4.0 }),
                            UiIcon::Compass,
                            if snapshot.rotation_degrees.abs() > 0.5 {
                                theme.primary
                            } else {
                                theme.text_muted
                            },
                            metrics.compass_icon,
                        );
                        ui.painter().text(
                            rect.center_bottom() - vec2(0.0, if compact { 3.0 } else { 4.0 }),
                            Align2::CENTER_BOTTOM,
                            format!("{:.0}°", snapshot.rotation_degrees),
                            FontId::monospace(if compact { 6.5 } else { 8.0 }),
                            theme.text_muted,
                        );
                        response.clone().on_hover_text("Reset map rotation");
                        if response.clicked() {
                            action = Some(MapControlAction::ResetRotation);
                        }
                    });
                });
            });

        action
    }

    pub(crate) fn apply(map: &mut Map, action: MapControlAction) {
        match action {
            MapControlAction::ZoomIn => change_zoom(map, 1.0),
            MapControlAction::ZoomOut => change_zoom(map, -1.0),
            MapControlAction::CenterSelf { gps, viewport } => {
                focus_map_position(map, gps.latitude, gps.longitude, None, viewport);
            }
            #[cfg(not(target_arch = "wasm32"))]
            MapControlAction::ToggleTerrain => {
                if felrax_core::map::toggle_terrain_scene(map) {
                    let view = map
                        .target_view()
                        .with_dimension(MapDimension::ThreeD)
                        .with_rotation_x(45_f64.to_radians());
                    map.animate_to(view, Duration::from_millis(250));
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            MapControlAction::ToggleDetail(detail) => {
                felrax_core::map::toggle_scene_detail(map, detail)
            }
            #[cfg(not(target_arch = "wasm32"))]
            MapControlAction::ToggleDrone => {
                if let Err(error) = felrax_core::map::toggle_drone_preview(map) {
                    log::warn!("Failed to start drone preview: {error}");
                }
            }
            MapControlAction::SetDimension(dimension) => {
                #[cfg(not(target_arch = "wasm32"))]
                if dimension == MapDimension::ThreeD
                    && !felrax_core::map::terrain_scene_enabled(map)
                {
                    felrax_core::map::toggle_terrain_scene(map);
                }
                let view = map.target_view().clone();
                let tilt = match dimension {
                    MapDimension::ThreeD => 45_f64.to_radians(),
                    MapDimension::TwoD | MapDimension::Auto => 0.0,
                };
                let target = view.with_dimension(dimension).with_rotation_x(tilt);
                map.animate_to(target, Duration::from_millis(250));
            }
            MapControlAction::ResetRotation => {
                let target = map.target_view().clone().with_rotation(0.0, 0.0);
                map.animate_to(target, Duration::from_millis(250));
            }
        }
    }
}

fn control_pill(theme: UiTheme, radius: u8) -> Frame {
    Frame::new()
        .fill(theme.toolbar_bg)
        .stroke(Stroke::new(1.0, theme.toolbar_border))
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(Margin::ZERO)
}

fn change_zoom(map: &mut Map, delta: f64) {
    let view = map.target_view().clone();
    let dpi = view.dpi_scale_factor().max(1.0) as f64;
    let zoom = (web_mercator_zoom_for_resolution(view.resolution(), dpi) + delta)
        .clamp(MIN_MAP_ZOOM, MAX_MAP_ZOOM);
    let target = view.with_resolution(web_mercator_resolution_for_zoom(zoom, dpi));
    map.animate_to(target, Duration::from_millis(200));
}

fn control_button(
    ui: &mut Ui,
    theme: UiTheme,
    icon: UiIcon,
    tooltip: &str,
    enabled: bool,
    metrics: ControlMetrics,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(metrics.button, metrics.button), Sense::click());
    let response = response.on_hover_text(tooltip);
    if response.hovered() && enabled {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(metrics.radius),
            theme.toolbar_hover_bg,
        );
    }
    ComponentIcons::paint(
        ui,
        rect.center(),
        icon,
        if enabled {
            theme.text
        } else {
            theme.text_muted.gamma_multiply(0.45)
        },
        metrics.icon,
    );
    enabled && response.clicked()
}
