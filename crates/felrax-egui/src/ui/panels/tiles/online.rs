use super::*;

pub(super) fn online_tile_card(
    ui: &mut Ui,
    theme: UiTheme,
    tile: OnlineTile,
    active: bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 82.0), Sense::click());

    let fill = if active {
        theme.card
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

    ui.painter().rect_filled(rect, 12.0, fill);
    ui.painter()
        .rect_stroke(rect, 12.0, stroke, StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.center().y - 18.0),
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
        if active {
            UiIcon::Check
        } else {
            UiIcon::NetworkWeb
        },
        if active {
            Color32::from_rgb(20, 23, 26)
        } else {
            theme.text_muted
        },
        17.0,
    );

    let text_left = icon_rect.right() + 12.0;
    let text_top = rect.top() + 12.0;
    let text_clip = Rect::from_min_max(
        pos2(text_left, text_top),
        pos2(rect.right() - 12.0, rect.bottom() - 8.0),
    );

    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, text_top),
        Align2::LEFT_TOP,
        tile.label,
        FontId::proportional(FM),
        theme.text,
    );

    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, text_top + 20.0),
        Align2::LEFT_TOP,
        tile.description,
        FontId::proportional(FS),
        theme.text_muted,
    );

    let tag_font = FontId::proportional(9.0);
    let tag_galley = ui.painter().layout_no_wrap(
        tile.attribution.to_uppercase(),
        tag_font.clone(),
        theme.text_muted,
    );
    let tag_rect = Rect::from_min_size(
        pos2(text_left, text_top + 42.0),
        vec2(tag_galley.size().x + 10.0, 16.0),
    );
    ui.painter().rect_filled(tag_rect, R4, theme.input);
    ui.painter().galley(
        tag_rect.min + vec2(5.0, (tag_rect.height() - tag_galley.size().y) * 0.5),
        tag_galley,
        theme.text_muted,
    );

    response.clicked()
}

pub(super) fn sticky_tile_controls(
    ui: &mut Ui,
    theme: UiTheme,
    source: &mut TileSource,
    online: BaseTile,
    local_id: Option<&str>,
) {
    let local = local_id.and_then(|id| {
        ui.ctx().data_mut(|data| {
            data.get_persisted::<Vec<LocalTileSource>>(Id::new("tiles_panel_local_tiles"))
                .unwrap_or_else(default_local_tiles)
                .into_iter()
                .find(|tile| tile.id == id)
        })
    });
    let (name, icon) = if let Some(local) = local {
        (local.name, UiIcon::Local)
    } else {
        let tile = ONLINE_TILES
            .iter()
            .find(|tile| tile.tile == online)
            .copied()
            .unwrap_or(ONLINE_TILES[0]);
        (tile.label.to_owned(), UiIcon::NetworkWeb)
    };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = S6;
        let width = ui.available_width();
        let source_width = (width * 0.58).max(150.0).min(width);
        let active_width = (width - source_width - S6).max(0.0);

        ui.allocate_ui_with_layout(
            vec2(source_width, 42.0),
            eframe::egui::Layout::left_to_right(eframe::egui::Align::Center),
            |ui| {
                ui.set_min_width(source_width);
                ui.set_max_width(source_width);
                ComponentSelection::segmented_control(
                    ui,
                    theme,
                    "tiles_panel_source_segmented",
                    source,
                    &TileSource::SEGMENTS,
                );
            },
        );

        if active_width > 0.0 {
            let (rect, _) = ui.allocate_exact_size(vec2(active_width, 42.0), Sense::hover());
            ui.painter().rect_filled(rect, R8, theme.card);
            ui.painter().rect_stroke(
                rect,
                R8,
                Stroke::new(SW, theme.border_active),
                StrokeKind::Inside,
            );
            ComponentIcons::paint(
                ui,
                pos2(rect.left() + 16.0, rect.center().y),
                icon,
                theme.primary,
                13.0,
            );
            let text_rect = Rect::from_min_max(
                pos2(rect.left() + 30.0, rect.top()),
                pos2(rect.right() - 7.0, rect.bottom()),
            );
            ui.painter().with_clip_rect(text_rect).text(
                text_rect.left_center(),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(10.0),
                theme.text,
            );
        }
    });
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
                        "Add an MBTiles, PMTiles, or XYZ tile directory to view maps offline.",
                    )
                    .size(FS)
                    .color(theme.text_muted),
                );
            });
        });
}
