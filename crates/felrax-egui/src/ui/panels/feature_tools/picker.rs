use crate::ui::components::ComponentSelect;
use felrax_core::tasks::TaskSymbol;

use super::{
    FeatureToolsMode, FeatureToolsPanel, FeatureToolsPickerResult,
    preview::{
        action_display_label, action_icon_fallback, paint_feature_preview, paint_task_symbol,
    },
};
use crate::ui::{
    components::{
        ButtonContent, ButtonSpec, ButtonVariant, ComponentButtons, ComponentLayout,
        ComponentMedia, UiTheme, tokens::SW,
    },
    platform::images::{FeatureImagePreview, feature_image_preview},
    widgets::AddMapAction,
};
use eframe::egui::{
    Align2, FontId, Frame, Id, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};

pub(crate) fn task_symbol_picker(
    ui: &mut Ui,
    theme: UiTheme,
    id: &str,
    selected: TaskSymbol,
) -> Option<TaskSymbol> {
    let mut result = None;
    ComponentSelect::searchable_combo(ui, theme, id, selected.label(), 320., |ui| {
        let search_id = ui.make_persistent_id((id, "point_search"));
        let mut search = ui
            .ctx()
            .data(|data| data.get_temp::<String>(search_id))
            .unwrap_or_default();
        ui.add(eframe::egui::TextEdit::singleline(&mut search).hint_text("Search symbols"));
        ui.ctx()
            .data_mut(|data| data.insert_temp(search_id, search.clone()));
        eframe::egui::ScrollArea::vertical()
            .max_height(280.)
            .show(ui, |ui| {
                let symbols: Vec<_> = TaskSymbol::all()
                    .iter()
                    .copied()
                    .filter(|symbol| symbol.matches_search(&search))
                    .collect();
                if symbols.is_empty() {
                    ui.colored_label(theme.text_muted, "No matching symbols");
                }
                for group in symbols.chunk_by(|a, b| a.topic() == b.topic()) {
                    ui.add_space(6.);
                    ui.label(
                        RichText::new(group[0].topic().label())
                            .size(12.)
                            .color(theme.text_muted),
                    );
                    for &symbol in group {
                        let clicked = ComponentSelect::option_row(
                            ui,
                            ("task_symbol", symbol.code()),
                            selected == symbol,
                            symbol.label(),
                            |ui, rect| paint_task_symbol(ui, rect, symbol, theme.text),
                        );
                        if clicked {
                            result = Some(symbol);
                            ui.ctx().data_mut(|data| data.remove::<String>(search_id));
                            ui.close();
                        }
                    }
                }
            });
    });
    result
}

impl FeatureToolsPanel {
    pub(super) fn show_picker_footer(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme) {
        ui.painter().rect_filled(rect, 0.0, theme.header);
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(SW, theme.border));

        let button_width = ((rect.width() - 44.0) * 0.5).max(72.0);
        let cancel_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 12.0),
            vec2(button_width, 34.0),
        );
        let save_rect = Rect::from_min_size(
            pos2(cancel_rect.right() + 12.0, cancel_rect.top()),
            vec2(button_width, 34.0),
        );

        if ComponentButtons::button(
            ui,
            ButtonSpec {
                rect: cancel_rect,
                theme,
                label: "Cancel",
                id: Id::unique("feature_tools_picker_cancel"),
                variant: ButtonVariant::Secondary,
                content: ButtonContent::Text,
                enabled: true,
            },
        ) {
            self.finish_picker(FeatureToolsPickerResult::Cancelled);
            return;
        }

        let selected = self.current_add_map_action();
        let commit_label = if self.mode == FeatureToolsMode::EditFeature {
            "Apply changes"
        } else {
            "Add to map"
        };
        if ComponentButtons::button(
            ui,
            ButtonSpec {
                rect: save_rect,
                theme,
                label: commit_label,
                id: Id::unique("feature_tools_picker_save"),
                variant: ButtonVariant::Primary,
                content: ButtonContent::Text,
                enabled: selected.is_some(),
            },
        ) && let Some(action) = selected
        {
            self.finish_picker(FeatureToolsPickerResult::Saved(action));
        }
    }

    pub(super) fn finish_picker(&mut self, result: FeatureToolsPickerResult) {
        self.picker_result = Some(result);
        self.mode = FeatureToolsMode::Placement;
        self.dismiss();
    }

    pub(super) fn show_action_preview(&self, ui: &mut Ui, theme: UiTheme, action: AddMapAction) {
        ComponentLayout::section_title(ui, theme, "PREVIEW");
        ui.add_space(10.0);

        Frame::new()
            .fill(theme.secondary)
            .stroke(Stroke::new(SW, theme.border))
            .corner_radius(10.0)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (preview_rect, _) =
                        ui.allocate_exact_size(vec2(112.0, 96.0), Sense::hover());
                    ui.painter()
                        .rect_filled(preview_rect, 8.0, theme.primary_soft);
                    let is_image = matches!(&action, AddMapAction::ImagePreset);
                    let image = is_image
                        .then(|| self.marker_meta.read().image.clone())
                        .flatten();
                    if is_image && self.image_picker_pending {
                        paint_image_loading(
                            ui,
                            preview_rect,
                            if self.image_picker_from_camera {
                                "Preparing photo…"
                            } else {
                                "Loading image…"
                            },
                            theme,
                        );
                    } else if let Some(image) = image {
                        match feature_image_preview(ui, &image) {
                            FeatureImagePreview::Ready(texture) => {
                                ComponentMedia::paint_texture_contained(
                                    ui,
                                    texture.id(),
                                    texture.size_vec2(),
                                    preview_rect.shrink(6.0),
                                    preview_rect.size() - vec2(12.0, 12.0),
                                );
                            }
                            FeatureImagePreview::Loading => {
                                paint_image_loading(ui, preview_rect, "Loading photo…", theme);
                            }
                            FeatureImagePreview::Failed => {
                                ui.painter().text(
                                    preview_rect.center(),
                                    Align2::CENTER_CENTER,
                                    "Preview unavailable",
                                    FontId::proportional(12.0),
                                    theme.text_muted,
                                );
                            }
                        }
                    } else {
                        paint_feature_preview(
                            ui,
                            preview_rect.shrink(8.0),
                            &action,
                            action_icon_fallback(&action),
                            theme.text,
                        );
                    }

                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new(action_display_label(&action))
                                .size(13.0)
                                .strong()
                                .color(theme.text),
                        );
                    });
                });
            });
    }
}

pub(super) fn paint_image_loading(ui: &mut Ui, rect: Rect, label: &str, theme: UiTheme) {
    ui.put(
        Rect::from_center_size(
            pos2(rect.center().x, rect.center().y - 12.0),
            vec2(22.0, 22.0),
        ),
        eframe::egui::Spinner::new(),
    );
    ui.painter().text(
        pos2(rect.center().x, rect.center().y + 20.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        theme.text_muted,
    );
}
