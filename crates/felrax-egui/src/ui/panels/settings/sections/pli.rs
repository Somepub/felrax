use super::super::{
    ComponentInputs, ComponentLayout, ComponentSelect, ComponentSelection, FS, S8, S10, Ui, UiIcon,
    UiTheme, VehicleModelCategory, VehicleModelIdentity, paint_named_phosphor_icon, vec2,
};
use crate::ui::components::{ChoiceChip, MilSymbolBuilder, TextInputSpec};
use crate::ui::panels::paint_pli_symbol_preview;
use eframe::egui::{RichText, ScrollArea, Sense, Stroke, StrokeKind};
use egui_phosphor_icons::Icon;
use felrax_core::profile::{PliSymbolSettings, PliSymbolStyle};
use std::sync::OnceLock;

pub(super) fn pli_symbol_settings(
    ui: &mut Ui,
    theme: UiTheme,
    settings: &mut PliSymbolSettings,
    icon_search: &mut String,
    vehicle_search: &mut String,
) -> bool {
    ComponentLayout::section_title(ui, theme, "PLI SYMBOL");
    ui.add_space(S10);

    let mut changed = false;
    let width = ((ui.available_width() - S8) / 2.0).max(1.0);
    for row in PliSymbolStyle::ALL.chunks(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = S8;
            for style in row {
                let icon = match style {
                    PliSymbolStyle::Hexagon => UiIcon::Hexagon,
                    PliSymbolStyle::Milsymbol => UiIcon::MilSymbolInfantry,
                    PliSymbolStyle::Dot => UiIcon::Circle,
                    PliSymbolStyle::PhosphorIcon => UiIcon::Star,
                    PliSymbolStyle::VehicleModel => UiIcon::Cube,
                };
                if ComponentSelection::choice_chip(
                    ui,
                    theme,
                    ("settings_pli_symbol", *style),
                    ChoiceChip {
                        width,
                        height: 48.0,
                    },
                    style.label(),
                    icon,
                    settings.style == *style,
                ) && settings.style != *style
                {
                    settings.style = *style;
                    changed = true;
                }
            }
        });
        ui.add_space(S8);
    }

    ComponentLayout::card(ui, theme, |ui| {
        ui.horizontal(|ui| {
            let (preview, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            ui.painter().rect_filled(preview, 8.0, theme.secondary);
            ui.painter().rect_stroke(
                preview,
                8.0,
                Stroke::new(1.0, theme.border),
                StrokeKind::Inside,
            );
            let preview_icon = if settings.style == PliSymbolStyle::VehicleModel {
                &settings.vehicle_model
            } else {
                &settings.phosphor_icon
            };
            paint_pli_symbol_preview(
                ui,
                theme,
                preview.shrink(3.0),
                settings.style,
                &settings.milsymbol_builder.to_sidc(),
                preview_icon,
            );
            ui.add_space(S8);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("PLI preview")
                        .size(FS)
                        .strong()
                        .color(theme.text),
                );
                ui.label(
                    RichText::new(format!(
                        "{} · shown to other devices",
                        settings.style.label()
                    ))
                    .size(11.0)
                    .color(theme.text_muted),
                );
            });
        });
    });
    ui.add_space(S8);

    match settings.style {
        PliSymbolStyle::Milsymbol => {
            changed |= MilSymbolBuilder::show_symbol_state(ui, &mut settings.milsymbol_builder);
        }
        PliSymbolStyle::PhosphorIcon => {
            ComponentLayout::card(ui, theme, |ui| {
                let selected = settings.phosphor_icon.clone();
                ui.horizontal(|ui| {
                    let (preview, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
                    ui.painter().rect_filled(preview, 8.0, theme.secondary);
                    ui.painter().rect_stroke(
                        preview,
                        8.0,
                        Stroke::new(1.0, theme.border),
                        StrokeKind::Inside,
                    );
                    paint_named_phosphor_icon(ui, preview.center(), &selected, theme.text, 24.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&selected).size(FS).strong().color(theme.text));
                        ui.label(
                            RichText::new("Choose an icon for map PLI")
                                .size(11.0)
                                .color(theme.text_muted),
                        );
                    });
                });
                ui.add_space(S8);
                ComponentInputs::text_input(
                    ui,
                    theme,
                    TextInputSpec::text("settings.pli_icon_search", "Search all icons…"),
                    icon_search,
                );
                ui.add_space(S8);

                let query = icon_search.trim().to_ascii_lowercase();
                let names = matching_phosphor_icons(&query);
                if names.is_empty() {
                    ui.label(
                        RichText::new("No matching icons")
                            .size(13.0)
                            .color(theme.text_muted),
                    );
                    return;
                }

                let cell_width = 52.0;
                let columns = (ui.available_width() / cell_width).floor().max(1.0) as usize;
                let row_count = names.len().div_ceil(columns);
                ScrollArea::vertical()
                    .id_salt("settings_pli_phosphor_results")
                    .max_height(150.0)
                    .auto_shrink([false, false])
                    .show_rows(ui, 52.0, row_count, |ui, range| {
                        for row in range {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for column in 0..columns {
                                    let index = row * columns + column;
                                    let Some(name) = names.get(index).copied() else {
                                        break;
                                    };
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
                                    let response = ui.interact(
                                        rect,
                                        ui.scope_id().with(("settings_pli_phosphor_option", name)),
                                        Sense::click(),
                                    );
                                    let selected = settings.phosphor_icon == name;
                                    ui.painter().rect_filled(
                                        rect,
                                        7.0,
                                        if selected {
                                            theme.primary_soft
                                        } else if response.hovered() {
                                            theme.secondary_hover
                                        } else {
                                            theme.secondary
                                        },
                                    );
                                    ui.painter().rect_stroke(
                                        rect,
                                        7.0,
                                        Stroke::new(
                                            1.0,
                                            if selected {
                                                theme.primary
                                            } else {
                                                theme.border
                                            },
                                        ),
                                        StrokeKind::Inside,
                                    );
                                    paint_named_phosphor_icon(
                                        ui,
                                        rect.center(),
                                        name,
                                        if selected { theme.primary } else { theme.text },
                                        24.0,
                                    );
                                    if response.clicked() && !selected {
                                        settings.phosphor_icon = name.to_owned();
                                        changed = true;
                                    }
                                }
                            });
                            if row + 1 < row_count {
                                ui.add_space(4.0);
                            }
                        }
                    });
            });
        }
        PliSymbolStyle::VehicleModel => {
            changed |= pli_vehicle_model_settings(ui, theme, settings, vehicle_search);
        }
        PliSymbolStyle::Hexagon | PliSymbolStyle::Dot => {}
    }

    changed
}

fn pli_vehicle_model_settings(
    ui: &mut Ui,
    theme: UiTheme,
    settings: &mut PliSymbolSettings,
    search: &mut String,
) -> bool {
    let selected = VehicleModelIdentity::from_icon_identifier(&settings.vehicle_model)
        .unwrap_or_else(|| {
            VehicleModelIdentity::catalogued(VehicleModelCategory::Aircraft, "A-10")
        });
    let mut category = selected.category;
    let mut category_changed = false;
    ComponentSelect::field_row(ui, "Class", theme, 76.0, 38.0, |ui| {
        ComponentSelect::combo(
            ui,
            theme,
            ui.scope_id().with("settings_pli_vehicle_class"),
            category.display_name(),
            260.0,
            |ui| {
                for option in VehicleModelCategory::ALL {
                    if ComponentSelect::option_row(
                        ui,
                        ("settings_pli_vehicle_class_option", option),
                        category == option,
                        option.display_name(),
                        |ui, rect| {
                            let name = option.models().first().copied().unwrap_or("A-10");
                            let model = VehicleModelIdentity::catalogued(option, name);
                            paint_pli_symbol_preview(
                                ui,
                                theme,
                                rect,
                                PliSymbolStyle::VehicleModel,
                                "",
                                &model.icon_identifier(),
                            );
                        },
                    ) {
                        category = option;
                        category_changed = true;
                        ui.close();
                    }
                }
            },
        );
    });

    let current_name = if category_changed {
        category.models().first().copied().unwrap_or("A-10")
    } else {
        selected.name.as_str()
    };
    let mut model_name = if category.models().contains(&current_name) {
        current_name
    } else {
        category.models().first().copied().unwrap_or("A-10")
    }
    .to_owned();
    ComponentSelect::field_row(ui, "Search", theme, 76.0, 38.0, |ui| {
        ComponentInputs::text_input(
            ui,
            theme,
            TextInputSpec::text("settings.pli_vehicle_search", "Find a vehicle model…"),
            search,
        );
    });

    let query = search.trim().to_ascii_lowercase();
    let visible_models = category
        .models()
        .iter()
        .copied()
        .filter(|name| name.to_ascii_lowercase().contains(&query))
        .collect::<Vec<_>>();
    let selected_model_label = model_name.clone();
    ComponentSelect::field_row(ui, "Model", theme, 76.0, 42.0, |ui| {
        ComponentSelect::combo(
            ui,
            theme,
            ui.scope_id().with(("settings_pli_vehicle_model", category)),
            &selected_model_label,
            320.0,
            |ui| {
                let options_id = ui
                    .scope_id()
                    .with(("settings_pli_vehicle_options", category));
                ScrollArea::vertical()
                    .id_salt(options_id)
                    .max_height(320.0)
                    .show_rows(ui, 40.0, visible_models.len(), |ui, rows| {
                        for index in rows {
                            let Some(option) = visible_models.get(index).copied() else {
                                continue;
                            };
                            let model = VehicleModelIdentity::catalogued(category, option);
                            if ComponentSelect::option_row(
                                ui,
                                ("settings_pli_vehicle_option", category, option),
                                model_name == option,
                                option,
                                |ui, rect| {
                                    paint_pli_symbol_preview(
                                        ui,
                                        theme,
                                        rect,
                                        PliSymbolStyle::VehicleModel,
                                        "",
                                        &model.icon_identifier(),
                                    );
                                },
                            ) {
                                model_name = option.to_owned();
                                ui.close();
                            }
                        }
                    });
                if visible_models.is_empty() {
                    ui.label("No matching vehicle models");
                }
            },
        );
    });

    let next = VehicleModelIdentity {
        category,
        name: model_name,
        course_degrees: None,
    };
    let icon_identifier = next.icon_identifier();
    let changed = icon_identifier != settings.vehicle_model;
    if changed {
        settings.vehicle_model = icon_identifier;
    }
    changed
}

fn all_phosphor_icons() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            let mut names = Icon::names().collect::<Vec<_>>();
            names.sort_unstable();
            names
        })
        .as_slice()
}

fn matching_phosphor_icons(query: &str) -> Vec<&'static str> {
    all_phosphor_icons()
        .iter()
        .copied()
        .filter(|name| query.is_empty() || name.contains(query))
        .collect()
}
