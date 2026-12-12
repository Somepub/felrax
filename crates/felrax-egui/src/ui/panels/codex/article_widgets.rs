use crate::ui::{
    components::{
        ButtonContent, ButtonSpec, ButtonVariant, ComponentButtons, ComponentIcons, UiIcon,
        UiTheme,
        tokens::{BUTTON_H_REGULAR, F9, FHEADER, FM, FS, R8, R10, S4, S6, S8, S10, SW},
    },
    state::{Panel, UiStateHandle},
};
use eframe::egui::{Align2, FontId, Frame, Id, Label, Margin, RichText, Sense, Stroke, Ui, vec2};

pub(super) fn heading(ui: &mut Ui, theme: UiTheme, text: &str) {
    ui.add_space(S10);
    ui.add(
        Label::new(
            RichText::new(text)
                .size(FHEADER)
                .strong()
                .color(theme.section),
        )
        .wrap(),
    );
    ui.add_space(S6);
}

pub(super) fn bullet(ui: &mut Ui, theme: UiTheme, text: &str) {
    ui.horizontal_top(|ui| {
        ui.label(RichText::new("-").size(FM).color(theme.primary));
        ui.add(Label::new(RichText::new(text).size(FM).color(theme.text)).wrap());
    });
    ui.add_space(S4);
}

pub(super) fn step(ui: &mut Ui, theme: UiTheme, number: u8, title: &str, body: &str) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 14.0, theme.primary_soft);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            number.to_string(),
            FontId::proportional(FM),
            theme.primary,
        );
        ui.add_space(S8);
        ui.vertical(|ui| {
            let width = ui.available_width();
            ui.set_width(width);
            ui.add(Label::new(RichText::new(title).size(FM).strong().color(theme.text)).wrap());
            ui.add(Label::new(RichText::new(body).size(FM).color(theme.text_muted)).wrap());
        });
    });
    ui.add_space(S10);
}

pub(super) fn callout(ui: &mut Ui, theme: UiTheme, title: &str, body: &str) {
    Frame::new()
        .fill(theme.primary_soft)
        .stroke(Stroke::new(SW, theme.border_active))
        .corner_radius(R10)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.add(Label::new(RichText::new(title).size(F9).strong().color(theme.primary)).wrap());
            ui.add_space(S4);
            ui.add(Label::new(RichText::new(body).size(FM).color(theme.text)).wrap());
        });
    ui.add_space(S8);
}

pub(super) fn flow_diagram(ui: &mut Ui, theme: UiTheme, title: &str, nodes: &[&str]) {
    Frame::new()
        .fill(theme.rail)
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R10)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .size(FS)
                    .strong()
                    .color(theme.text_muted),
            );
            ui.add_space(S8);
            let width = ui.available_width();
            let horizontal = nodes.len() >= 2
                && width >= nodes.len() as f32 * 92.0 + (nodes.len() - 1) as f32 * 22.0;
            if horizontal {
                let node_width =
                    ((width - (nodes.len() - 1) as f32 * 22.0) / nodes.len() as f32).min(190.0);
                ui.horizontal(|ui| {
                    for (index, node) in nodes.iter().enumerate() {
                        if index > 0 {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(18.0, 22.0), Sense::hover());
                            ComponentIcons::paint(
                                ui,
                                rect.center(),
                                UiIcon::CaretRight,
                                theme.primary,
                                15.0,
                            );
                        }
                        Frame::new()
                            .fill(theme.card)
                            .stroke(Stroke::new(SW, theme.border_active))
                            .corner_radius(R8)
                            .inner_margin(Margin::symmetric(8, 7))
                            .show(ui, |ui| {
                                ui.set_min_width((node_width - 16.0).max(60.0));
                                ui.set_max_width((node_width - 16.0).max(60.0));
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new(*node).size(FS).strong().color(theme.text),
                                    );
                                });
                            });
                    }
                });
            } else {
                ui.vertical_centered(|ui| {
                    for (index, node) in nodes.iter().enumerate() {
                        Frame::new()
                            .fill(theme.card)
                            .stroke(Stroke::new(SW, theme.border_active))
                            .corner_radius(R8)
                            .inner_margin(Margin::symmetric(8, 7))
                            .show(ui, |ui| {
                                ui.set_min_width((width - 16.0).max(60.0));
                                ui.set_max_width((width - 16.0).max(60.0));
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new(*node).size(FS).strong().color(theme.text),
                                    );
                                });
                            });
                        if index + 1 < nodes.len() {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(22.0, 18.0), Sense::hover());
                            ComponentIcons::paint(
                                ui,
                                rect.center(),
                                UiIcon::CaretDown,
                                theme.primary,
                                15.0,
                            );
                        }
                    }
                });
            }
        });
    ui.add_space(S8);
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn external_codex_link(ui: &mut Ui, theme: UiTheme, label: &str, url: &str) {
    ui.hyperlink_to(RichText::new(label).size(FS).color(theme.primary), url);
}

pub(super) fn codex_link(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    icon: UiIcon,
    panel: Panel,
    menu_state: &UiStateHandle,
) {
    let width = ui.available_width().clamp(1.0, 260.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, BUTTON_H_REGULAR), Sense::hover());
    if ComponentButtons::button(
        ui,
        ButtonSpec {
            rect,
            theme,
            label,
            id: Id::unique(("codex_link", panel, label)),
            variant: ButtonVariant::Secondary,
            content: ButtonContent::IconLeading(icon),
            enabled: true,
        },
    ) {
        let mut menu = menu_state.write();
        menu.open_panel(panel);
        menu.return_to_codex_when_closed = true;
    }
    ui.add_space(S6);
}
