use super::*;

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
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width().max(1.0), row_h), Sense::click());

    let fill = if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };

    let stroke = if active {
        Stroke::new(SW, theme.border_active)
    } else {
        Stroke::new(SW, theme.border)
    };

    ui.painter().rect_filled(rect, 12.0, fill);
    ui.painter()
        .rect_stroke(rect, 12.0, stroke, StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.top() + 20.0),
        vec2(36.0, 36.0),
    );

    ui.painter().rect_filled(
        icon_rect,
        R8,
        if active {
            Color32::from_rgb(232, 234, 236)
        } else {
            theme.input
        },
    );

    phosphor_icon(
        ui,
        icon_rect.center(),
        if active { UiIcon::Check } else { UiIcon::Rect },
        if active {
            Color32::from_rgb(20, 23, 26)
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

    ui.painter().with_clip_rect(clip).text(
        pos2(text_left, rect.top() + 18.0),
        Align2::LEFT_CENTER,
        &tile.name,
        FontId::proportional(FM + 0.5),
        theme.text,
    );

    ui.painter().with_clip_rect(clip).text(
        pos2(text_left, rect.top() + 38.0),
        Align2::LEFT_CENTER,
        short_path(&tile.path, 44),
        FontId::monospace(11.0),
        theme.text_muted,
    );

    let tag_width = match tile.format {
        LocalTileFormat::Mbtiles | LocalTileFormat::Pmtiles => 56.0,
        LocalTileFormat::Directory => 86.0,
    };
    let tag_rect = Rect::from_min_size(pos2(text_left, rect.top() + 56.0), vec2(tag_width, 17.0));

    ui.painter().rect_filled(tag_rect, 4.0, theme.input);

    ui.painter().text(
        tag_rect.center(),
        Align2::CENTER_CENTER,
        tile.format.label().to_uppercase(),
        FontId::proportional(FMONO),
        theme.text_muted,
    );

    if tile.size_mb > 0 {
        ui.painter().text(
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
        Id::new(("tiles_remove_local", &tile.id)),
        Sense::click(),
    );

    let fill = if remove_response.hovered() {
        theme.danger_bg
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().rect_filled(rect, R7, fill);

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
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());

    let fill = if response.hovered() {
        Color32::from_rgba_unmultiplied(235, 236, 238, 12)
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().rect_filled(rect, 12.0, fill);

    paint_dashed_rect(ui, rect.shrink(0.5), 12.0, Stroke::new(SW, theme.border));

    let label = "Add local tile source";
    let font = FontId::proportional(FM);
    let label_galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), font.clone(), theme.text_muted);
    let group_width = 13.0 + 10.0 + label_galley.size().x;
    let plus_center = pos2(rect.center().x - group_width * 0.5 + 6.5, rect.center().y);
    ui.painter().text(
        plus_center,
        Align2::CENTER_CENTER,
        "+",
        FontId::proportional(19.0),
        theme.text_muted,
    );
    ui.painter().galley(
        pos2(
            plus_center.x + 13.0,
            rect.center().y - label_galley.size().y * 0.5,
        ),
        label_galley,
        theme.text_muted,
    );

    response.clicked()
}

pub(super) fn paint_dashed_rect(ui: &Ui, rect: Rect, radius: f32, stroke: Stroke) {
    let dash = 4.0;
    let gap = 4.0;
    let horizontal_start = rect.left() + radius;
    let horizontal_end = rect.right() - radius;
    let vertical_start = rect.top() + radius;
    let vertical_end = rect.bottom() - radius;

    let mut x = horizontal_start;
    while x < horizontal_end {
        let end = (x + dash).min(horizontal_end);
        ui.painter()
            .line_segment([pos2(x, rect.top()), pos2(end, rect.top())], stroke);
        ui.painter()
            .line_segment([pos2(x, rect.bottom()), pos2(end, rect.bottom())], stroke);
        x += dash + gap;
    }

    let mut y = vertical_start;
    while y < vertical_end {
        let end = (y + dash).min(vertical_end);
        ui.painter()
            .line_segment([pos2(rect.left(), y), pos2(rect.left(), end)], stroke);
        ui.painter()
            .line_segment([pos2(rect.right(), y), pos2(rect.right(), end)], stroke);
        y += dash + gap;
    }

    let corners = [
        (
            pos2(rect.left() + radius, rect.top() + radius),
            std::f32::consts::PI,
        ),
        (
            pos2(rect.right() - radius, rect.top() + radius),
            std::f32::consts::FRAC_PI_2 * 3.0,
        ),
        (pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (
            pos2(rect.left() + radius, rect.bottom() - radius),
            std::f32::consts::FRAC_PI_2,
        ),
    ];
    for (center, start) in corners {
        let mut previous = center + vec2(start.cos(), start.sin()) * radius;
        for step in 1..=5 {
            let angle = start + std::f32::consts::FRAC_PI_2 * step as f32 / 5.0;
            let next = center + vec2(angle.cos(), angle.sin()) * radius;
            ui.painter().line_segment([previous, next], stroke);
            previous = next;
        }
    }
}
