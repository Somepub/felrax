use super::*;

pub(super) fn enabled_toggle(ui: &mut Ui, theme: UiTheme, label: &str, value: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());

    let box_rect = Rect::from_min_size(
        pos2(rect.left(), rect.center().y - 10.0),
        vec2(ICON_CHIP, ICON_CHIP),
    );

    let fill = if *value { theme.primary } else { theme.input };

    let stroke = if *value {
        Stroke::new(SW, theme.primary)
    } else {
        Stroke::new(SW, theme.border)
    };

    ui.painter().rect_filled(box_rect, R5, fill);

    ui.painter()
        .rect_stroke(box_rect, R5, stroke, StrokeKind::Inside);

    if *value {
        ComponentIcons::paint(ui, box_rect.center(), UiIcon::Check, theme.primary_text, FS);
    }

    ui.painter().text(
        pos2(box_rect.right() + S10, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(FM),
        theme.text,
    );

    if response.clicked() {
        *value = !*value;
        return true;
    }

    false
}

pub(super) fn collapsible_card(
    ui: &mut Ui,
    theme: UiTheme,
    open_sections: &mut u8,
    section: u8,
    icon: UiIcon,
    title: &str,
    body: impl FnOnce(&mut Ui),
) {
    ComponentLayout::card(ui, theme, |ui| {
        let open = *open_sections & section != 0;
        let (header, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());

        ComponentIcons::paint(
            ui,
            pos2(header.left() + 10.0, header.center().y),
            icon,
            theme.text_muted,
            15.0,
        );
        ui.painter().text(
            pos2(header.left() + 26.0, header.center().y),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(FS),
            theme.text,
        );
        ComponentIcons::paint(
            ui,
            pos2(header.right() - 10.0, header.center().y),
            if open {
                UiIcon::CaretDown
            } else {
                UiIcon::CaretRight
            },
            theme.text_muted,
            13.0,
        );

        if response.clicked() {
            *open_sections ^= section;
        }

        if *open_sections & section != 0 {
            ui.add_space(S12);
            body(ui);
        }
    });
}
