//! Local map source handling for map tile application panels.

use super::{
    Align2, ButtonContent, ButtonVariant, Color32, ComponentButtons, FM, FMONO, FontId, Id,
    LocalTileFormat, LocalTileSource, R7, R8, Rect, SW, Sense, Stroke, StrokeKind, Ui, UiIcon,
    UiTheme, phosphor_icon, pos2, short_path, size_label, tile_card_width, vec2,
};
use crate::ui::components::ButtonSpec;

pub(super) enum LocalTileAction {
    None,
    Select,
    Remove,
}

pub(super) fn local_tile_row(
    ui: &mut Ui,
    theme: UiTheme,
    tile: &LocalTileSource,
    active: bool,
) -> LocalTileAction {
    let row_h = 82.0;
    let width = tile_card_width(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(width, row_h), Sense::click());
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
        pos2(rect.left() + 12.0, rect.top() + 20.0),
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
        if active { UiIcon::Check } else { UiIcon::Rect },
        if active {
            theme.primary_text
        } else {
            theme.text_muted
        },
        17.0,
    );

    let text_left = icon_rect.right() + 12.0;
    let text_right = rect.right() - 48.0;

    let clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 10.0),
        pos2(text_right, rect.bottom() - 8.0),
    );

    painter.with_clip_rect(clip).text(
        pos2(text_left, rect.top() + 18.0),
        Align2::LEFT_CENTER,
        &tile.name,
        FontId::proportional(FM + 0.5),
        theme.text,
    );

    let source_description = if tile.format == LocalTileFormat::Directory {
        "XYZ folder import is temporarily unavailable"
    } else {
        &short_path(&tile.path, 44)
    };
    painter.with_clip_rect(clip).text(
        pos2(text_left, rect.top() + 38.0),
        Align2::LEFT_CENTER,
        source_description,
        FontId::monospace(11.0),
        if tile.format == LocalTileFormat::Directory {
            theme.danger
        } else {
            theme.text_muted
        },
    );

    let tag_width = match tile.format {
        LocalTileFormat::Mbtiles | LocalTileFormat::Pmtiles => 56.0,
        LocalTileFormat::Directory => 86.0,
    };
    let tag_rect = Rect::from_min_size(pos2(text_left, rect.top() + 56.0), vec2(tag_width, 17.0));

    painter.rect_filled(tag_rect, 4.0, theme.input);

    painter.text(
        tag_rect.center(),
        Align2::CENTER_CENTER,
        tile.format.label().to_uppercase(),
        FontId::proportional(FMONO),
        theme.text_muted,
    );

    if tile.size_mb > 0 {
        painter.with_clip_rect(clip).text(
            pos2(tag_rect.right() + 8.0, tag_rect.center().y),
            Align2::LEFT_CENTER,
            size_label(tile.size_mb),
            FontId::proportional(FMONO),
            theme.text_muted,
        );
    }

    let rect = Rect::from_min_size(
        pos2(rect.right() - 42.0, rect.center().y - 15.0),
        vec2(30.0, 30.0),
    );

    let remove_response = ui.interact(
        rect,
        ui.scope_id().with(("tiles_remove_local", &tile.id)),
        Sense::click(),
    );

    let fill = if remove_response.hovered() {
        theme.danger_bg
    } else {
        Color32::TRANSPARENT
    };

    painter.rect_filled(rect, R7, fill);

    phosphor_icon(
        ui,
        rect.center(),
        UiIcon::Trash,
        if remove_response.hovered() {
            theme.danger
        } else {
            theme.text_muted
        },
        15.0,
    );

    if remove_response.clicked() {
        LocalTileAction::Remove
    } else if response.clicked() {
        LocalTileAction::Select
    } else {
        LocalTileAction::None
    }
}

pub(super) fn add_local_button(ui: &mut Ui, theme: UiTheme) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 40.0));
    ComponentButtons::button(
        ui,
        ButtonSpec {
            rect,
            theme,
            label: "Add local tile source",
            id: Id::unique("add_local_tile_source"),
            variant: ButtonVariant::Secondary,
            content: ButtonContent::IconLeading(UiIcon::Plus),
            enabled: true,
        },
    )
}
