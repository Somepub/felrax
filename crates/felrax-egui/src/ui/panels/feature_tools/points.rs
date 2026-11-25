//! Point placement tools for feature tool application panels.

use crate::ui::components::ActionButtonSpec;
use felrax_core::map::{rasterize_symbol_rgba_with_outline, vehicle_model_svg};

use felrax_core::map::MapSymbolSize;
use felrax_core::text::FEATURE_TEXT_MAX_CHARS;

use super::{FeatureToolsPanel, actions::FeatureChoiceChip, style_row};
use crate::ui::components::{
    ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentInputs, ComponentMedia,
    ComponentSelect, InputWidth, MilSymbolBuilder, TextInputSpec, UiIcon, UiTheme,
    paint_named_phosphor_icon,
};
use crate::ui::widgets::AddMapAction;
use eframe::egui::{
    Color32, ScrollArea, Sense, Slider, Stroke, TextureHandle, TextureOptions, Ui, color_picker,
    pos2, vec2,
};
use egui_phosphor_icons::Icon;
use felrax_core::map::{MarkerLabelSize, MarkerMode, VehicleModelCategory, VehicleModelIdentity};
#[cfg(feature = "milgraphics")]
use felrax_core::milgraphics::GraphicSidc;
use std::sync::OnceLock;

impl FeatureToolsPanel {
    pub(super) fn points_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let marker_mode = self.marker_meta.read().mode;

        self.section(ui, theme, "POINT TYPE", |this, ui| {
            let chip_width = this.tool_chip_width(ui);

            ui.horizontal_wrapped(|ui| {
                if this.choice_chip(
                    ui,
                    FeatureChoiceChip {
                        width: chip_width,
                        label: "Dot",
                        icon: UiIcon::Circle,
                        active: marker_mode == MarkerMode::Dot,
                        theme,
                        drag_action: AddMapAction::QuickMarker {
                            rgba: this.marker_meta.read().style.color.to_array(),
                        },
                    },
                ) {
                    this.select_dot();
                }

                if this.choice_chip(
                    ui,
                    FeatureChoiceChip {
                        width: chip_width,
                        label: "Text",
                        icon: UiIcon::Text,
                        active: marker_mode == MarkerMode::Text,
                        theme,
                        drag_action: AddMapAction::QuickText {
                            rgba: this.marker_meta.read().style.color.to_array(),
                            value: this.marker_meta.read().text_value.clone(),
                            size: this.marker_meta.read().text_size.wire_value(),
                        },
                    },
                ) {
                    this.select_text();
                }
                if this.choice_chip(
                    ui,
                    FeatureChoiceChip {
                        width: chip_width,
                        label: "Image",
                        icon: UiIcon::Image,
                        active: marker_mode == MarkerMode::Image,
                        theme,
                        drag_action: AddMapAction::ImagePreset,
                    },
                ) {
                    this.select_image_mode();
                }
            });

            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                if this.choice_chip(
                    ui,
                    FeatureChoiceChip {
                        width: chip_width,
                        label: "MilSymbol",
                        icon: UiIcon::MilSymbolInfantry,
                        active: marker_mode == MarkerMode::MilSymbol,
                        theme,
                        drag_action: AddMapAction::QuickMilSymbol,
                    },
                ) {
                    this.select_mil_symbol();
                }
                if this.choice_chip(
                    ui,
                    FeatureChoiceChip {
                        width: chip_width,
                        label: "Icons",
                        icon: UiIcon::Star,
                        active: marker_mode == MarkerMode::PhosphorIcon,
                        theme,
                        drag_action: phosphor_icon_action(this),
                    },
                ) {
                    this.select_phosphor_icon();
                }
                if this.choice_chip(
                    ui,
                    FeatureChoiceChip {
                        width: chip_width,
                        label: "Vehicles",
                        icon: UiIcon::Cube,
                        active: marker_mode == MarkerMode::VehicleModel,
                        theme,
                        drag_action: vehicle_action(this),
                    },
                ) {
                    this.select_vehicle_model();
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
                MarkerMode::VehicleModel => self.vehicle_model_options(ui, theme),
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

    fn vehicle_model_options(&mut self, ui: &mut Ui, theme: UiTheme) {
        self.section(ui, theme, "VEHICLES", |this, ui| {
            ui.push_id("feature_tools_vehicles", |ui| {
                let selected = this
                    .marker_meta
                    .read()
                    .phosphor_icon
                    .as_deref()
                    .and_then(VehicleModelIdentity::from_icon_identifier)
                    .unwrap_or_else(|| {
                        VehicleModelIdentity::catalogued(VehicleModelCategory::Aircraft, "A-10")
                    });
                let mut category = selected.category;
                let mut category_changed = false;
                ComponentSelect::field_row(ui, "Class", theme, 76.0, 38.0, |ui| {
                    let combo_id = ui.scope_id().with("vehicle_class_selector");
                    ComponentSelect::combo(
                        ui,
                        theme,
                        combo_id,
                        category.display_name(),
                        260.0,
                        |ui| {
                            for option in VehicleModelCategory::ALL {
                                let model_name = option.models().first().copied().unwrap_or("A-10");
                                let model = VehicleModelIdentity::catalogued(option, model_name);
                                if ComponentSelect::option_row(
                                    ui,
                                    ("vehicle_class_option", option),
                                    category == option,
                                    option.display_name(),
                                    |ui, rect| {
                                        paint_vehicle_model_preview(ui, rect, &model, theme.text)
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
                        TextInputSpec::text(
                            "feature_tools.vehicle_search",
                            "Find a vehicle model…",
                        ),
                        &mut this.vehicle_search,
                    );
                });

                let query = this.vehicle_search.trim().to_ascii_lowercase();
                let visible_models = category
                    .models()
                    .iter()
                    .copied()
                    .filter(|name| name.to_ascii_lowercase().contains(&query))
                    .collect::<Vec<_>>();
                ComponentSelect::field_row(ui, "Model", theme, 76.0, 42.0, |ui| {
                    let (preview_rect, _) =
                        ui.allocate_exact_size(vec2(46.0, 38.0), Sense::hover());
                    let selected_model = VehicleModelIdentity {
                        category,
                        name: model_name.clone(),
                        course_degrees: selected.course_degrees,
                    };
                    paint_vehicle_model_preview(ui, preview_rect, &selected_model, theme.text);
                    ui.add_space(6.0);
                    let combo_id = ui.scope_id().with(("vehicle_model_selector", category));
                    let selected_model_label = model_name.clone();
                    ComponentSelect::combo(
                        ui,
                        theme,
                        combo_id,
                        &selected_model_label,
                        320.0,
                        |ui| {
                            let options_id =
                                ui.scope_id().with(("vehicle_model_options", category));
                            ScrollArea::vertical()
                                .id_salt(options_id)
                                .max_height(320.0)
                                .show_rows(ui, 40.0, visible_models.len(), |ui, rows| {
                                    for index in rows {
                                        let Some(option) = visible_models.get(index).copied()
                                        else {
                                            continue;
                                        };
                                        let model =
                                            VehicleModelIdentity::catalogued(category, option);
                                        if ComponentSelect::option_row(
                                            ui,
                                            ("vehicle_model_option", category, option),
                                            model_name == option,
                                            option,
                                            |ui, rect| {
                                                paint_vehicle_model_preview(
                                                    ui, rect, &model, theme.text,
                                                )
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

                let mut course = selected.course_degrees.unwrap_or(0);
                ComponentSelect::field_row(ui, "Heading", theme, 76.0, 30.0, |ui| {
                    ui.add(Slider::new(&mut course, 0..=359).suffix("°"));
                });

                let next = VehicleModelIdentity {
                    category,
                    name: model_name,
                    course_degrees: Some(course),
                };
                if category_changed
                    || next.name != selected.name
                    || next.category != selected.category
                    || next.course_degrees != selected.course_degrees
                {
                    let mut marker = this.marker_meta.write();
                    marker.phosphor_icon = Some(next.icon_identifier());
                    marker.phosphor_label = next.map_label().to_owned();
                }
            });
        });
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
                            ActionButtonSpec {
                                theme,
                                label: "Take photo",
                                id: eframe::egui::Id::unique("feature_tools_capture_image"),
                                variant: ButtonVariant::Secondary,
                                content: ButtonContent::IconLeading(UiIcon::CameraPhoto),
                                size: ButtonSize::Regular,
                                enabled: !this.image_picker_pending,
                            },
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
                            ActionButtonSpec {
                                theme,
                                label: "Choose image",
                                id: eframe::egui::Id::unique("feature_tools_choose_image"),
                                variant: ButtonVariant::Secondary,
                                content: ButtonContent::IconLeading(UiIcon::Image),
                                size: ButtonSize::Regular,
                                enabled: !this.image_picker_pending,
                            },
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
                        MapSymbolSize::resolve_image_display_width_m(image.display_width_m);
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
                        .max_chars(FEATURE_TEXT_MAX_CHARS),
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
                let mut label = this.marker_meta.read().phosphor_label.clone();
                if ComponentInputs::text_input(
                    ui,
                    theme,
                    TextInputSpec::text("feature_tools.phosphor_label", "Label above icon…")
                        .max_chars(FEATURE_TEXT_MAX_CHARS),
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
                                let is_selected = selected == name;
                                let label = phosphor_label(name);
                                let response = ComponentSelect::choice_tile(
                                    ui,
                                    theme,
                                    ("feature_tools_phosphor_option", name),
                                    &label,
                                    is_selected,
                                    52.0,
                                    |ui, rect| {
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
                                    },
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

fn vehicle_action(panel: &FeatureToolsPanel) -> AddMapAction {
    let marker = panel.marker_meta.read();
    let model = marker
        .phosphor_icon
        .as_deref()
        .and_then(VehicleModelIdentity::from_icon_identifier)
        .unwrap_or_else(|| {
            VehicleModelIdentity::catalogued(VehicleModelCategory::Aircraft, "A-10")
        });
    AddMapAction::PhosphorIconPreset {
        name: model.icon_identifier(),
        label: model.map_label().to_owned(),
        label_rgba: Some(marker.phosphor_label_color.to_array()),
        label_size: marker.phosphor_label_size.wire_value(),
        size_points: MapSymbolSize::FeatureVehicleModel.points() as u32,
        rgba: marker.style.color.to_array(),
    }
}

fn phosphor_icon_action(panel: &FeatureToolsPanel) -> AddMapAction {
    let marker = panel.marker_meta.read();
    AddMapAction::PhosphorIconPreset {
        name: marker
            .phosphor_icon
            .as_deref()
            .filter(|name| !VehicleModelIdentity::is_icon_identifier(name))
            .unwrap_or("map-pin")
            .to_owned(),
        label: if marker.mode == MarkerMode::PhosphorIcon {
            marker.phosphor_label.clone()
        } else {
            String::new()
        },
        label_rgba: Some(marker.phosphor_label_color.to_array()),
        label_size: marker.phosphor_label_size.wire_value(),
        size_points: MapSymbolSize::FeaturePhosphorIcon.points() as u32,
        rgba: marker.style.color.to_array(),
    }
}

fn paint_vehicle_model_preview(
    ui: &mut Ui,
    rect: eframe::egui::Rect,
    model: &VehicleModelIdentity,
    color: Color32,
) {
    let theme = UiTheme::tactical_dark();
    let preview_model = VehicleModelIdentity {
        category: model.category,
        name: model.name.clone(),
        course_degrees: None,
    };
    ui.painter().rect_filled(rect, 6.0, theme.secondary);
    ui.painter().rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, theme.border),
        eframe::egui::StrokeKind::Inside,
    );
    let cache_id = eframe::egui::Id::unique((
        "vehicle_selector_preview",
        preview_model.category,
        &preview_model.name,
    ));
    let texture = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
        .or_else(|| {
            let svg = vehicle_model_svg(&preview_model, galileo::Color::WHITE);
            let image =
                rasterize_symbol_rgba_with_outline(&svg, 72, 72, 1.0, 1.0, [255, 255, 255, 230])?;
            let color_image =
                ComponentMedia::color_image_from_rgba(image.width, image.height, &image.rgba);
            let texture = ui.ctx().load_texture(
                "vehicle_selector_preview",
                color_image,
                TextureOptions::LINEAR,
            );
            ui.ctx()
                .data_mut(|data| data.insert_temp(cache_id, texture.clone()));
            Some(texture)
        });
    if let Some(texture) = texture {
        let available = rect.shrink(3.0);
        let image_size = texture.size_vec2();
        let scale = (available.width() / image_size.x).min(available.height() / image_size.y);
        let image_rect =
            eframe::egui::Rect::from_center_size(available.center(), image_size * scale);
        ui.painter().image(
            texture.id(),
            image_rect,
            eframe::egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            color,
        );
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

fn image_display_size_combo(ui: &mut Ui, theme: UiTheme, value: &mut f64) {
    let selected = image_display_size_label(*value);
    ComponentInputs::combo(
        ui,
        "feature_tools.image_display_size",
        &selected,
        InputWidth::Fill,
        theme,
        |ui: &mut Ui| {
            for (size, label) in MapSymbolSize::IMAGE_DISPLAY_SIZE_METERS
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
    let value = MapSymbolSize::resolve_image_display_width_m(value);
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
