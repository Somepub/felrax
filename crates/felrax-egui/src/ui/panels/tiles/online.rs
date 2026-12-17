//! Online map source handling for map tile application panels.

use super::{
    Align2, BaseTile, ButtonContent, ButtonVariant, Color32, ComponentButtons, FM, FS, FontId,
    Frame, Id, LocalTileSource, Margin, ONLINE_TILES, OnlineTile, R4, R8, R12, Rect, RichText, S4,
    S8, SW, Sense, Stroke, StrokeKind, Ui, UiIcon, UiTheme, default_local_tiles, phosphor_icon,
    pos2, tile_card_width, vec2,
};
use crate::ui::components::ButtonSpec;

pub(super) fn online_tile_card(
    ui: &mut Ui,
    theme: UiTheme,
    tile: OnlineTile<'_>,
    active: bool,
    cache_label: Option<&str>,
    editable: bool,
) -> (bool, bool) {
    let width = tile_card_width(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 82.0), Sense::click());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));

    let fill = if active {
        theme.primary_soft
    } else if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };

    let stroke = if active {
        Stroke::new(SW, theme.border_active)
    } else {
        Stroke::new(SW, theme.border)
    };

    painter.rect_filled(rect, 12.0, fill);
    painter.rect_stroke(rect, 12.0, stroke, StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.center().y - 18.0),
        vec2(36.0, 36.0),
    );
    painter.rect_filled(
        icon_rect,
        R8,
        if active { theme.primary } else { theme.input },
    );
    phosphor_icon(
        ui,
        icon_rect.center(),
        if active {
            UiIcon::Check
        } else {
            UiIcon::NetworkWeb
        },
        if active {
            theme.primary_text
        } else {
            theme.text_muted
        },
        17.0,
    );

    let text_left = icon_rect.right() + 12.0;
    let text_top = rect.top() + 12.0;
    let text_clip = Rect::from_min_max(
        pos2(text_left, text_top),
        pos2(
            rect.right() - if editable { 48.0 } else { 12.0 },
            rect.bottom() - 8.0,
        ),
    );

    painter.with_clip_rect(text_clip).text(
        pos2(text_left, text_top),
        Align2::LEFT_TOP,
        tile.label,
        FontId::proportional(FM),
        theme.text,
    );

    painter.with_clip_rect(text_clip).text(
        pos2(text_left, text_top + 20.0),
        Align2::LEFT_TOP,
        tile.description,
        FontId::proportional(FS),
        theme.text_muted,
    );

    let badge_y = text_top + 50.0;
    let attribution = tile.attribution.trim();
    if !attribution.is_empty() {
        let tag_galley = painter.layout_no_wrap(
            attribution.to_uppercase(),
            FontId::proportional(9.0),
            theme.text_muted,
        );
        let tag_rect = Rect::from_min_size(
            pos2(text_left, text_top + 42.0),
            vec2(tag_galley.size().x + 10.0, 16.0),
        );
        let tag_painter = painter.with_clip_rect(text_clip);
        tag_painter.rect_filled(tag_rect, R4, theme.input);
        tag_painter.galley(
            tag_rect.min + vec2(5.0, (tag_rect.height() - tag_galley.size().y) * 0.5),
            tag_galley,
            theme.text_muted,
        );
    }

    if active && let Some(cache_label) = cache_label {
        painter.text(
            pos2(rect.right() - 12.0, badge_y),
            Align2::RIGHT_CENTER,
            cache_label,
            FontId::monospace(9.0),
            theme.text_muted,
        );
    }

    let edit_clicked = editable
        && ComponentButtons::button(
            ui,
            ButtonSpec {
                rect: Rect::from_min_size(
                    pos2(rect.right() - 40.0, rect.top() + 8.0),
                    vec2(32.0, 32.0),
                ),
                theme,
                label: "Edit map",
                id: ui.scope_id().with("edit_online_map"),
                variant: ButtonVariant::Ghost,
                content: ButtonContent::IconOnly(UiIcon::Settings),
                enabled: true,
            },
        );
    (response.clicked() && !edit_clicked, edit_clicked)
}

pub(super) fn active_tile_info(
    ui: &mut Ui,
    online: BaseTile,
    local_id: Option<&str>,
) -> (String, UiIcon) {
    let local = local_id.and_then(|id| {
        ui.ctx().data_mut(|data| {
            data.get_temp::<Vec<LocalTileSource>>(Id::unique("tiles_panel_local_tiles"))
                .unwrap_or_else(default_local_tiles)
                .into_iter()
                .find(|tile| tile.id == id)
        })
    });
    if let Some(local) = local {
        (local.name, UiIcon::Local)
    } else {
        if matches!(online, BaseTile::Custom(_) | BaseTile::CustomOverlay(_))
            && let Some(name) = ui
                .ctx()
                .data(|data| data.get_temp::<String>(Id::unique("active_server_map_name")))
        {
            return (name, UiIcon::NetworkWeb);
        }
        let tile = ONLINE_TILES
            .iter()
            .find(|tile| tile.tile == online)
            .copied()
            .unwrap_or(ONLINE_TILES[0]);
        (tile.label.to_owned(), UiIcon::NetworkWeb)
    }
}

pub(super) fn short_path(path: &str, max_chars: usize) -> String {
    if path.chars().count() <= max_chars {
        return path.to_owned();
    }

    let normalized = path.replace('\\', "/");
    let segments = normalized
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    let tail = if segments.len() >= 2 {
        format!(
            "{}/{}",
            segments[segments.len() - 2],
            segments[segments.len() - 1]
        )
    } else {
        segments.last().copied().unwrap_or(path).to_owned()
    };
    format!("…/{tail}")
}

pub(super) fn local_empty_state(ui: &mut Ui, theme: UiTheme) {
    Frame::new()
        .fill(Color32::from_rgba_premultiplied(34, 34, 34, 90))
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R12)
        .inner_margin(Margin::same(20))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());

                ui.painter()
                    .circle_filled(icon_rect.center(), 20.0, theme.primary_soft);

                phosphor_icon(ui, icon_rect.center(), UiIcon::Stack, theme.text, 20.0);

                ui.add_space(S8);

                ui.label(
                    RichText::new("No offline tiles yet")
                        .size(FM)
                        .strong()
                        .color(theme.text),
                );

                ui.add_space(S4);

                ui.label(
                    RichText::new(
                        "Add an MBTiles or PMTiles file to view maps offline. XYZ folder import is temporarily unavailable.",
                    )
                    .size(FS)
                    .color(theme.text_muted),
                );
            });
        });
}
