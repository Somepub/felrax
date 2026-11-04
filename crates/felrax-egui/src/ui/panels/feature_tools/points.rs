use super::{FeatureToolsPanel, style_row};
use crate::ui::components::{
    ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentInputs, InputWidth,
    MilSymbolBuilder, TextInputSpec, UiIcon, UiTheme, paint_named_phosphor_icon,
};
use crate::ui::widgets::AddMapAction;
use eframe::egui::{ScrollArea, Sense, Stroke, Ui, color_picker, vec2};
use egui_phosphor_icons::Icon;
use felrax_core::map::{MarkerLabelSize, MarkerMode, PHOSPHOR_ICON_SIZE_POINTS};
#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::GraphicSidc;
use std::sync::OnceLock;

impl FeatureToolsPanel {
    pub(super) fn points_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let marker_mode = self.marker_meta.read().mode;

        self.section(ui, theme, "POINT TYPE", |this, ui| {
            let chip_width = this.three_col_width(ui);

            ui.horizontal(|ui| {
                if this.choice_chip(
                    ui,
                    chip_width,
                    "Dot",
                    UiIcon::Circle,
                    marker_mode == MarkerMode::Dot,
                    theme,
                    AddMapAction::QuickMarker {
                        rgba: this.marker_meta.read().style.color.to_array(),
                    },
                ) {
                    this.select_dot();
                }

                if this.choice_chip(
                    ui,
                    chip_width,
                    "Text",
                    UiIcon::Text,
                    marker_mode == MarkerMode::Text,
                    theme,
                    AddMapAction::QuickText {
                        rgba: this.marker_meta.read().style.color.to_array(),
                        value: this.marker_meta.read().text_value.clone(),
                        size: this.marker_meta.read().text_size.wire_value(),
                    },
                ) {
                    this.select_text();
                }
                if this.choice_chip(
                    ui,
                    chip_width,
                    "Image",
                    UiIcon::Image,
                    marker_mode == MarkerMode::Image,
                    theme,
                    AddMapAction::ImagePreset,
                ) {
                    this.select_image_mode();
                }
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if this.choice_chip(
                    ui,
                    chip_width,
                    "MilSymbol",
                    UiIcon::MilSymbolInfantry,
                    marker_mode == MarkerMode::MilSymbol,
                    theme,
                    AddMapAction::QuickMilSymbol,
                ) {
                    this.select_mil_symbol();
                }
                if this.choice_chip(
                    ui,
                    chip_width,
                    "Icons",
                    UiIcon::Star,
                    marker_mode == MarkerMode::PhosphorIcon,
                    theme,
                    AddMapAction::PhosphorIconPreset {
                        name: this
                            .marker_meta
                            .read()
                            .phosphor_icon
                            .clone()
                            .unwrap_or_else(|| "map-pin".to_owned()),
                        label: this.marker_meta.read().phosphor_label.clone(),
                        label_rgba: Some(this.marker_meta.read().phosphor_label_color.to_array()),
                        label_size: this.marker_meta.read().phosphor_label_size.wire_value(),
                        size_points: this.marker_meta.read().phosphor_icon_size_points,
                        rgba: this.marker_meta.read().style.color.to_array(),
                    },
                ) {
                    this.select_phosphor_icon();
                }
            });
        });

        #[cfg(feature = "milgraphics")]
        {
            ui.add_space(22.0);
            self.section(ui, theme, "TACTICAL POINTS", |this, ui| {
                this.graphic_grid(ui, GraphicSidc::all_points(), this.active_graphic(), theme);
            });
        }

        let active_mode = self.marker_meta.read().mode;
        if active_mode != MarkerMode::None {
            ui.add_space(22.0);
            let options_start = ui.cursor().min;
            match active_mode {
                MarkerMode::Dot | MarkerMode::Text => self.marker_style_body(ui, theme),
                MarkerMode::MilSymbol => {
                    self.section(ui, theme, "MILSYMBOL OPTIONS", |this, ui| {
                        MilSymbolBuilder::new(this.marker_meta.clone()).show(ui);
                    });
                }
                MarkerMode::PhosphorIcon => self.phosphor_icon_options(ui, theme),
                MarkerMode::Image => self.image_options(ui, theme),
                MarkerMode::None => {}
            }
            if active_mode == MarkerMode::MilSymbol {
                self.scroll_to_milsymbol_options_if_requested(ui, options_start);
            } else {
                self.scroll_to_options_if_requested(ui, options_start);
            }
        }
    }

    fn image_options(&mut self, ui: &mut Ui, theme: UiTheme) {
        self.section(ui, theme, "IMAGE", |this, ui| {
            ui.horizontal(|ui| {
                let button_width = (ui.available_width() - 8.0) * 0.5;
                let capture = ui.allocate_ui_with_layout(
                    vec2(button_width, 42.0),
                    eframe::egui::Layout::left_to_right(eframe::egui::Align::Center),
                    |ui| {
                        ComponentButtons::action_button(
                            ui,
                            theme,
                            "Take photo",
                            eframe::egui::Id::new("feature_tools_capture_image"),
                            ButtonVariant::Secondary,
                            ButtonContent::IconLeading(UiIcon::CameraPhoto),
                            ButtonSize::Regular,
                            !this.image_picker_pending,
                        )
                    },
                );
                if capture.inner {
                    this.capture_image();
                }

                let choose = ui.allocate_ui_with_layout(
                    vec2(button_width, 42.0),
                    eframe::egui::Layout::left_to_right(eframe::egui::Align::Center),
                    |ui| {
                        ComponentButtons::action_button(
                            ui,
                            theme,
                            "Choose image",
                            eframe::egui::Id::new("feature_tools_choose_image"),
                            ButtonVariant::Secondary,
                            ButtonContent::IconLeading(UiIcon::Image),
                            ButtonSize::Regular,
                            !this.image_picker_pending,
                        )
                    },
                );
                if choose.inner {
                    this.choose_image();
                }
            });

            let selected_image = { this.marker_meta.read().image.clone() };
            if this.image_picker_pending {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add(eframe::egui::Spinner::new());
                    ui.label(
                        eframe::egui::RichText::new(if this.image_picker_from_camera {
                            "Preparing captured photo…"
                        } else {
                            "Loading selected image…"
                        })
                        .color(theme.text_muted),
                    );
                });
            } else if let Some(error) = &this.image_picker_error {
                ui.add_space(8.0);
                ui.label(eframe::egui::RichText::new(error).color(theme.danger));
            } else if let Some(image) = selected_image {
                ui.add_space(8.0);
                ui.label(eframe::egui::RichText::new(&image.title).color(theme.text));
                ui.label(
                    eframe::egui::RichText::new(format!(
                        "{} × {} · {} KB",
                        image.width,
                        image.height,
                        image.image_data.len().div_ceil(1024)
                    ))
                    .size(12.0)
                    .color(theme.text_muted),
                );
                let mut show_on_map = image.show_on_map;
                let preview_state = crate::ui::platform::images::feature_image_preview(ui, &image);
                let preview_ready = matches!(
                    &preview_state,
                    crate::ui::platform::images::FeatureImagePreview::Ready(_)
                );
                match preview_state {
                    crate::ui::platform::images::FeatureImagePreview::Loading => {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add(eframe::egui::Spinner::new());
                            ui.label(
                                eframe::egui::RichText::new("Loading image preview…")
                                    .color(theme.text_muted),
                            );
                        });
                    }
                    crate::ui::platform::images::FeatureImagePreview::Failed => {
                        ui.add_space(6.0);
                        ui.label(
                            eframe::egui::RichText::new("Could not load image preview.")
                                .color(theme.danger),
                        );
                    }
                    crate::ui::platform::images::FeatureImagePreview::Ready(_) => {}
                }
                let toggle = ui.add_enabled_ui(preview_ready, |ui| {
                    ui.checkbox(&mut show_on_map, "Show image on map")
                });
                if toggle.inner.changed()
                    && let Some(image) = this.marker_meta.write().image.as_mut()
                {
                    image.show_on_map = show_on_map;
                }
                if show_on_map {
                    ui.add_space(6.0);
                    let mut display_width =
                        felrax_core::map::MapSymbolSize::resolve_image_display_width_m(
                            image.display_width_m,
                        );
                    style_row(ui, theme, "Size", |ui| {
                        image_display_size_combo(ui, theme, &mut display_width);
                    });
                    ui.label(
                        eframe::egui::RichText::new(
                            "Ground size; image height keeps its proportions.",
                        )
                        .size(12.0)
                        .color(theme.text_muted),
                    );
                    if (display_width - image.display_width_m).abs() > f64::EPSILON
                        && let Some(image) = this.marker_meta.write().image.as_mut()
                    {
                        image.display_width_m = display_width;
                    }

                    let mut z_order = image.z_order.min(1);
                    style_row(ui, theme, "Z order", |ui| {
                        image_z_order_combo(ui, theme, &mut z_order);
                    });
                    if z_order != image.z_order
                        && let Some(image) = this.marker_meta.write().image.as_mut()
                    {
                        image.z_order = z_order;
                    }
                }
            } else {
                ui.add_space(8.0);
                ui.label(
                    eframe::egui::RichText::new(
                        "Choose a picture before placing the image marker.",
                    )
                    .color(theme.text_muted),
                );
            }
        });
    }

    fn marker_style_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mode = self.marker_meta.read().mode;

        if !matches!(
            mode,
            MarkerMode::Dot | MarkerMode::Text | MarkerMode::PhosphorIcon
        ) {
            return;
        }

        self.section(ui, theme, "MARKER STYLE", |this, ui| {
            let style = this.marker_meta.read().style.clone();

            if mode == MarkerMode::Text {
                let mut value = this.marker_meta.read().text_value.clone();
                if ComponentInputs::text_input(
                    ui,
                    theme,
                    TextInputSpec::text("feature_tools.text_value", "Text on map…")
                        .max_chars(felrax_core::text::FEATURE_TEXT_MAX_CHARS),
                    &mut value,
                ) {
                    this.marker_meta.write().text_value = value;
                }
                ui.add_space(8.0);
            }

            style_row(ui, theme, "Color", |ui| {
                let mut color = style.color;

                if color_picker::color_edit_button_srgba(
                    ui,
                    &mut color,
                    color_picker::Alpha::Opaque,
                )
                .changed()
                {
                    this.marker_meta.write().style.color = color;
                }
            });

            if mode == MarkerMode::PhosphorIcon {
                ui.add_space(8.0);
                let mut icon_size = this.marker_meta.read().phosphor_icon_size_points;
                style_row(ui, theme, "Icon size", |ui| {
                    phosphor_icon_size_combo(ui, theme, &mut icon_size);
                });
                if icon_size != this.marker_meta.read().phosphor_icon_size_points {
                    this.marker_meta.write().phosphor_icon_size_points = icon_size;
                }

                ui.add_space(8.0);
                let mut label = this.marker_meta.read().phosphor_label.clone();
                if ComponentInputs::text_input(
                    ui,
                    theme,
                    TextInputSpec::text("feature_tools.phosphor_label", "Label above icon…")
                        .max_chars(felrax_core::text::FEATURE_TEXT_MAX_CHARS),
                    &mut label,
                ) {
                    this.marker_meta.write().phosphor_label = label;
                }

                ui.add_space(8.0);
                style_row(ui, theme, "Text color", |ui| {
                    let mut color = this.marker_meta.read().phosphor_label_color;
                    if color_picker::color_edit_button_srgba(
                        ui,
                        &mut color,
                        color_picker::Alpha::Opaque,
                    )
                    .changed()
                    {
                        this.marker_meta.write().phosphor_label_color = color;
                    }
                });
            }

            if matches!(mode, MarkerMode::Text | MarkerMode::PhosphorIcon) {
                ui.add_space(8.0);
                let mut size = if mode == MarkerMode::Text {
                    this.marker_meta.read().text_size
                } else {
                    this.marker_meta.read().phosphor_label_size
                };
                style_row(ui, theme, "Text size", |ui| {
                    marker_label_size_combo(
                        ui,
                        theme,
                        if mode == MarkerMode::Text {
                            "feature_tools.text_size"
                        } else {
                            "feature_tools.phosphor_label_size"
                        },
                        &mut size,
                    );
                });
                if mode == MarkerMode::Text {
                    this.marker_meta.write().text_size = size;
                } else {
                    this.marker_meta.write().phosphor_label_size = size;
                }
            }
        });
    }

    fn phosphor_icon_options(&mut self, ui: &mut Ui, theme: UiTheme) {
        self.section(ui, theme, "ICONS", |this, ui| {
            let selected = this
                .marker_meta
                .read()
                .phosphor_icon
                .clone()
                .unwrap_or_else(|| "map-pin".to_owned());

            ui.horizontal(|ui| {
                let (preview_rect, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
                ui.painter().rect_filled(preview_rect, 8.0, theme.secondary);
                ui.painter().rect_stroke(
                    preview_rect,
                    8.0,
                    Stroke::new(1.0, theme.border),
                    eframe::egui::StrokeKind::Inside,
                );
                paint_named_phosphor_icon(ui, preview_rect.center(), &selected, theme.text, 24.0);
            });
            ui.add_space(8.0);

            ComponentInputs::text_input(
                ui,
                theme,
                TextInputSpec::text("feature_tools.phosphor_search", "Search all icons…"),
                &mut this.phosphor_search,
            );
            ui.add_space(8.0);

            let query = this.phosphor_search.trim().to_ascii_lowercase();
            let names = matching_phosphor_icons(&query);
            if names.is_empty() {
                ui.label(
                    eframe::egui::RichText::new("No matching icons")
                        .size(13.0)
                        .color(theme.text_muted),
                );
                return;
            }

            let cell_width = 56.0;
            let columns = (ui.available_width() / cell_width).floor().max(1.0) as usize;
            let row_count = names.len().div_ceil(columns);

            ScrollArea::vertical()
                .id_salt("feature_tools_phosphor_results")
                .min_scrolled_height(150.0)
                .max_height(150.0)
                .auto_shrink([false, false])
                .show_rows(ui, 56.0, row_count, |ui, range| {
                    for row in range {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for column in 0..columns {
                                let index = row * columns + column;
                                let Some(name) = names.get(index).copied() else {
                                    break;
                                };
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
                                let response = ui
                                    .interact(
                                        rect,
                                        ui.id().with(("feature_tools_phosphor_option", name)),
                                        Sense::click(),
                                    )
                                    .on_hover_text(phosphor_label(name));
                                let is_selected = selected == name;
                                ui.painter().rect_filled(
                                    rect,
                                    7.0,
                                    if is_selected {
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
                                        if is_selected {
                                            theme.primary
                                        } else {
                                            theme.border
                                        },
                                    ),
                                    eframe::egui::StrokeKind::Inside,
                                );
                                paint_named_phosphor_icon(
                                    ui,
                                    rect.center(),
                                    name,
                                    if is_selected {
                                        theme.primary
                                    } else {
                                        theme.text
                                    },
                                    25.0,
                                );

                                if response.clicked() {
                                    this.marker_meta.write().select_phosphor_icon(name);
                                }
                            }
                        });
                        if row + 1 < row_count {
                            ui.add_space(4.0);
                        }
                    }
                });
        });

        ui.add_space(16.0);
        self.marker_style_body(ui, theme);
    }
}

fn all_phosphor_icons() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            let mut names = Icon::names().collect::<Vec<_>>();
            names.retain(|name| !name.contains("camera") && !name.contains("image"));
            names.sort_unstable();
            names
        })
        .as_slice()
}

fn matching_phosphor_icons(query: &str) -> Vec<&'static str> {
    if query.is_empty() {
        return all_phosphor_icons().to_vec();
    }

    all_phosphor_icons()
        .iter()
        .copied()
        .filter(|name| name.contains(query))
        .collect()
}

fn phosphor_label(name: &str) -> String {
    name.split('-')
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn marker_label_size_combo(
    ui: &mut Ui,
    theme: UiTheme,
    id: &'static str,
    value: &mut MarkerLabelSize,
) {
    ComponentInputs::combo(
        ui,
        id,
        value.label(),
        InputWidth::Fill,
        theme,
        |ui: &mut Ui| {
            for size in MarkerLabelSize::ALL {
                ui.selectable_value(value, size, size.label());
            }
        },
    );
}

fn phosphor_icon_size_combo(ui: &mut Ui, theme: UiTheme, value: &mut u32) {
    let selected = phosphor_icon_size_label(*value);
    ComponentInputs::combo(
        ui,
        "feature_tools.phosphor_icon_size",
        &selected,
        InputWidth::Fill,
        theme,
        |ui: &mut Ui| {
            for (size, label) in PHOSPHOR_ICON_SIZE_POINTS
                .into_iter()
                .zip(["Small", "Medium", "Large", "Huge"])
            {
                ui.selectable_value(value, size, format!("{label} · {size} pt"));
            }
        },
    );
}

fn image_display_size_combo(ui: &mut Ui, theme: UiTheme, value: &mut f64) {
    let selected = image_display_size_label(*value);
    ComponentInputs::combo(
        ui,
        "feature_tools.image_display_size",
        &selected,
        InputWidth::Fill,
        theme,
        |ui: &mut Ui| {
            for (size, label) in felrax_core::map::MapSymbolSize::IMAGE_DISPLAY_SIZE_METERS
                .into_iter()
                .zip(["Small", "Medium", "Large", "Huge"])
            {
                ui.selectable_value(
                    value,
                    size as f64,
                    format!("{label} · {}", format_image_size(size as f64)),
                );
            }
        },
    );
}

fn image_display_size_label(value: f64) -> String {
    let value = felrax_core::map::MapSymbolSize::resolve_image_display_width_m(value);
    let label = match value {
        250.0 => "Small",
        500.0 => "Medium",
        1_000.0 => "Large",
        5_000.0 => "Huge",
        _ => "Custom",
    };
    format!("{label} · {}", format_image_size(value))
}

fn format_image_size(size_m: f64) -> String {
    if size_m >= 1_000.0 {
        format!("{:.0} km", size_m / 1_000.0)
    } else {
        format!("{size_m:.0} m")
    }
}

fn image_z_order_combo(ui: &mut Ui, theme: UiTheme, value: &mut u32) {
    let selected = if *value == 0 {
        "Back · lowest"
    } else {
        "Normal"
    };
    ComponentInputs::combo(
        ui,
        "feature_tools.image_z_order",
        selected,
        InputWidth::Fill,
        theme,
        |ui: &mut Ui| {
            ui.selectable_value(value, 0, "Back · lowest");
            ui.selectable_value(value, 1, "Normal");
        },
    );
}

fn phosphor_icon_size_label(value: u32) -> String {
    let label = match value {
        24 => "Small",
        36 => "Medium",
        48 => "Large",
        64 => "Huge",
        _ => return format!("Custom · {value} pt"),
    };
    format!("{label} · {value} pt")
}
