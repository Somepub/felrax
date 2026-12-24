//! Map scale display for reusable UI widgets.

use crate::ui::components::tokens::{FS, R6, S2, SW};
use crate::ui::components::{UiTheme, default_portrait_height_fraction};
use crate::ui::platform::margin::safe_insets;
use crate::ui::widget_margin::MapWidget;
use eframe::egui::{
    Align2, Area, FontId, Id, Order, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use felrax_core::map::web_mercator_zoom_for_resolution;
use felrax_core::ui_profile;
use galileo::Map;

pub struct ScaleBar;

#[derive(Clone, Copy, Default)]
pub(crate) struct ScaleBarSnapshot {
    meters: f64,
    zoom: i32,
}

#[derive(Clone, Copy)]
struct ZoomCache {
    resolution_bits: u64,
    schema_resolution_bits: u64,
    zoom: i32,
}

impl ScaleBar {
    pub(crate) fn snapshot(ui: &mut Ui, map: &Map) -> ScaleBarSnapshot {
        let compact = ui_profile::compact_ui();
        let width = if compact { 96.0 } else { 140.0 };
        let horizontal_padding = if compact { 8.0 } else { 12.0 };

        let dpi_scale = map.view().dpi_scale_factor().max(1.0) as f64;
        let res_m_per_point = map.view().resolution() / dpi_scale;
        let bar_width_points = (width - horizontal_padding * 2.0) as f64;
        let meters = res_m_per_point * bar_width_points;

        let schema = map.layers().iter().find_map(|layer| layer.tile_schema());
        let schema_resolution_bits = schema
            .as_ref()
            .and_then(|schema| schema.lod_resolution(0))
            .map(f64::to_bits)
            .unwrap_or_default();
        let cache_id = Id::unique("scale_bar_zoom_cache");
        let cached = ui.ctx().data(|data| data.get_temp::<ZoomCache>(cache_id));
        let resolution_bits = res_m_per_point.to_bits();

        let z = cached
            .filter(|cache| {
                cache.resolution_bits == resolution_bits
                    && cache.schema_resolution_bits == schema_resolution_bits
            })
            .map(|cache| cache.zoom)
            .unwrap_or_else(|| {
                let zoom = schema
                    .as_ref()
                    .and_then(|schema| {
                        (0u32..64)
                            .map_while(|z| {
                                schema.lod_resolution(z).map(|resolution| (z, resolution))
                            })
                            .min_by(|(_, a), (_, b)| {
                                (a - res_m_per_point)
                                    .abs()
                                    .total_cmp(&(b - res_m_per_point).abs())
                            })
                            .map(|(z, _)| z as i32)
                    })
                    .unwrap_or_else(|| {
                        web_mercator_zoom_for_resolution(res_m_per_point, 1.0).round() as i32
                    });

                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        cache_id,
                        ZoomCache {
                            resolution_bits,
                            schema_resolution_bits,
                            zoom,
                        },
                    );
                });
                zoom
            });

        ScaleBarSnapshot { meters, zoom: z }
    }

    pub(crate) fn show_snapshot(ui: &mut Ui, snapshot: ScaleBarSnapshot, panel_open: bool) {
        let (_, bottom, left, _) = safe_insets(ui.ctx().pixels_per_point());
        let margins = MapWidget::Scale.margins(ui.ctx());
        let theme = UiTheme::tactical_dark();
        let content = ui.ctx().content_rect();
        let compact = ui_profile::compact_ui();
        let portrait_panel = panel_open && content.height() > content.width();
        let panel_bottom = if portrait_panel {
            content.height() * default_portrait_height_fraction()
        } else {
            0.0
        };
        let width = if compact { 96.0 } else { 140.0 };
        let horizontal_padding = if compact { 8.0 } else { 12.0 };

        let text = if snapshot.meters >= 1000.0 {
            format!("{:.2} km · z{}", snapshot.meters / 1000.0, snapshot.zoom)
        } else {
            format!("{:.0} m · z{}", snapshot.meters, snapshot.zoom)
        };

        Area::new(Id::unique("scale_bar"))
            .order(Order::Foreground)
            .fade_in(false)
            .anchor(
                Align2::LEFT_BOTTOM,
                [
                    margins.left + left,
                    -(if portrait_panel {
                        panel_bottom + margins.portrait_panel_gap
                    } else {
                        margins.bottom + bottom
                    }),
                ],
            )
            .interactable(false)
            .show(ui.ctx(), |ui| {
                let height = if compact { 20.0 } else { 28.0 };

                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());

                ui.painter().rect_filled(rect, R6, theme.scale_bar_bg);

                let line_y = rect.bottom() - if compact { 5.0 } else { 8.0 };
                let line_left = rect.left() + horizontal_padding;
                let line_right = rect.right() - horizontal_padding;

                ui.painter().line_segment(
                    [pos2(line_left, line_y), pos2(line_right, line_y)],
                    Stroke::new(S2, theme.scale_bar_text),
                );

                ui.painter().line_segment(
                    [
                        pos2(line_left, line_y - if compact { 3.0 } else { 5.0 }),
                        pos2(line_left, line_y + 1.0),
                    ],
                    Stroke::new(S2, theme.scale_bar_text),
                );

                ui.painter().line_segment(
                    [
                        pos2(line_right, line_y - if compact { 3.0 } else { 5.0 }),
                        pos2(line_right, line_y + 1.0),
                    ],
                    Stroke::new(S2, theme.scale_bar_text),
                );

                ui.painter().rect_stroke(
                    Rect::from_min_size(rect.min, rect.size()),
                    R6,
                    Stroke::new(SW, theme.scale_bar_stroke),
                    StrokeKind::Inside,
                );

                ui.painter().text(
                    pos2(
                        rect.center().x,
                        rect.top() + if compact { 7.0 } else { 10.0 },
                    ),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::proportional(if compact { 8.0 } else { FS }),
                    theme.scale_bar_text,
                );
            });
    }
}
