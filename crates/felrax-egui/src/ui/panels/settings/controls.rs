//! Shared controls used by application settings panels.
use super::{
    Align2, ComponentIcons, ComponentLayout, FS, FontId, S12, Sense, Ui, UiIcon, UiTheme, pos2,
    vec2,
};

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
        let (_, header) = ui.allocate_space(vec2(ui.available_width(), 32.0));
        let response = ui.interact(
            header,
            ui.scope_id().with(("settings_section", section)),
            Sense::click(),
        );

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

pub(super) fn collapsible_subsection(
    ui: &mut Ui,
    theme: UiTheme,
    open: &mut bool,
    icon: UiIcon,
    title: &str,
    summary: &str,
    body: impl FnOnce(&mut Ui),
) {
    ComponentLayout::card(ui, theme, |ui| {
        let (_, header) = ui.allocate_space(vec2(ui.available_width(), 32.0));
        let response = ui.interact(
            header,
            ui.scope_id().with(("settings_subsection", title)),
            Sense::click(),
        );
        if response.clicked() {
            *open = !*open;
        }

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
        ui.painter().text(
            pos2(header.right() - 30.0, header.center().y),
            Align2::RIGHT_CENTER,
            summary,
            FontId::proportional(11.0),
            theme.text_muted,
        );
        ComponentIcons::paint(
            ui,
            pos2(header.right() - 10.0, header.center().y),
            if *open {
                UiIcon::CaretDown
            } else {
                UiIcon::CaretRight
            },
            theme.text_muted,
            13.0,
        );

        if *open {
            ui.add_space(S12);
            body(ui);
        }
    });
}
