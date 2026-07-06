use eframe::egui::{
    self, Align2, Color32, ColorImage, ComboBox, FontId, Frame, Id, Layout, Margin, Rect, RichText,
    Sense, Stroke, TextEdit, TextureOptions, Ui, pos2, vec2,
};

use felrax_core::{
    map::handler::marker::MarkerStateHandle,
    milsymbol::{
        CONTEXT_VALUES, DStandard, ECHELON_VALUES, HQ_TF_DUMMY_VALUES, LEADERSHIP_VALUES,
        MOBILITY_VALUES, MilSymbol, MilSymbolBuilderState, MilSymbolOptions, MilSymbolTextState,
        SID_VALUES, STATUS_VALUES, TOWED_ARRAY_VALUES, TextFields, ValueText, main_icons,
    },
    util::usvg_fontdb,
};

use crate::ui::widgets::smart_sidebar::MilSymbolDragPayload;

const FIELD_LABEL_W: f32 = 156.0;
const FIELD_W: f32 = 174.0;
const FIELD_H: f32 = 38.0;
const PREVIEW_BOX: f32 = 108.0;
const PREVIEW_SYMBOL_MAX: f32 = 82.0;

#[derive(Clone, Copy)]
struct BuilderColors {
    card: Color32,
    field: Color32,
    field_hover: Color32,
    border: Color32,
    text: Color32,
    muted: Color32,
    section: Color32,
    preview_blue: Color32,
}

impl BuilderColors {
    fn v0() -> Self {
        Self {
            card: Color32::from_rgb(23, 23, 23),
            field: Color32::from_rgb(64, 64, 64),
            field_hover: Color32::from_rgb(75, 75, 75),
            border: Color32::from_rgb(54, 54, 54),
            text: Color32::from_rgb(245, 245, 245),
            muted: Color32::from_rgb(190, 198, 208),
            section: Color32::from_rgb(176, 190, 204),
            preview_blue: Color32::from_rgb(82, 194, 236),
        }
    }
}

pub struct MilSymbolBuilder {
    marker_meta: MarkerStateHandle,
}

impl MilSymbolBuilder {
    pub fn new(marker_meta: MarkerStateHandle) -> Self {
        Self { marker_meta }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        ui.ctx().data_mut(|data| {
            data.insert_temp(Id::new("ms_thumb_budget"), 0usize);
        });

        let colors = BuilderColors::v0();

        let mut state = self
            .marker_meta
            .read()
            .milsymbol_builder
            .clone()
            .unwrap_or_default();

        let mut changed = false;

        changed |= self.show_symbol_definition_card(ui, &mut state, colors);

        ui.add_space(14.0);

        changed |= self.show_text_amplifiers_card(ui, &mut state, colors);

        ui.add_space(14.0);

        let sidc = state.to_sidc();

        if changed {
            let mut meta = self.marker_meta.write();

            meta.milsymbol_builder = Some(state.clone());
            meta.sidc = Some(sidc.clone());
        }

        let label = selected_main_icon_label(&state);

        self.show_preview_card(ui, &sidc, &state.text, state.standard, &label, colors);
    }

    fn show_symbol_definition_card(
        &mut self,
        ui: &mut Ui,
        state: &mut MilSymbolBuilderState,
        colors: BuilderColors,
    ) -> bool {
        let mut changed = false;

        card(ui, colors, |ui| {
            section_title(ui, "SYMBOL DEFINITION", colors);
            ui.add_space(14.0);

            changed |= self.show_standard(ui, state, colors);
            changed |= self.show_symbol_fields(ui, state, colors);
            changed |= self.show_main_icon_picker(ui, state, colors);
        });

        changed
    }

    fn show_standard(
        &self,
        ui: &mut Ui,
        state: &mut MilSymbolBuilderState,
        colors: BuilderColors,
    ) -> bool {
        let mut changed = false;

        field_row(ui, "Standard", colors, |ui| {
            styled_combo(
                ui,
                "ms_standard",
                selected_standard_text(state.standard),
                colors,
                |ui| {
                    changed |= ui
                        .selectable_value(&mut state.standard, DStandard::App6D, "APP-6D")
                        .changed();

                    changed |= ui
                        .selectable_value(&mut state.standard, DStandard::MilStd2525D, "2525D")
                        .changed();
                },
            );
        });

        changed
    }

    fn show_symbol_fields(
        &self,
        ui: &mut Ui,
        state: &mut MilSymbolBuilderState,
        colors: BuilderColors,
    ) -> bool {
        let mut changed = false;
        let standard = state.standard;

        changed |= value_combo_char(
            ui,
            "ms_context",
            "Context",
            &mut state.context,
            CONTEXT_VALUES,
            colors,
        );

        changed |= value_combo_char(
            ui,
            "ms_sid",
            "Standard identity",
            &mut state.sid,
            SID_VALUES,
            colors,
        );

        changed |= symbol_set_combo(ui, &mut state.symbol_set, standard, colors);

        changed |= value_combo_char(
            ui,
            "ms_status",
            "Status",
            &mut state.status,
            STATUS_VALUES,
            colors,
        );

        changed |= value_combo_char(
            ui,
            "ms_hqtf",
            "HQ / TF / Dummy",
            &mut state.hq_tf_dummy,
            HQ_TF_DUMMY_VALUES,
            colors,
        );

        let current_symbol_set = state.symbol_set.clone();

        changed |=
            echelon_mobility_combo(ui, &mut state.echelon_mobility, &current_symbol_set, colors);

        changed
    }

    fn show_main_icon_picker(
        &mut self,
        ui: &mut Ui,
        state: &mut MilSymbolBuilderState,
        colors: BuilderColors,
    ) -> bool {
        let mut changed = false;
        let selected_text = selected_main_icon_label(state);

        field_row(ui, "Main icon", colors, |ui| {
            styled_combo(ui, "ms_main_icon", &selected_text, colors, |ui| {
                let search = state.main_icon_search.to_ascii_lowercase();
                let mut shown = 0usize;

                for row in main_icons(state.standard) {
                    if row.symbol_set != state.symbol_set {
                        continue;
                    }

                    if !search.is_empty() && !row.path.to_ascii_lowercase().contains(&search) {
                        continue;
                    }

                    if shown > 300 {
                        ui.label("Too many results");
                        break;
                    }

                    let selected = state.main_icon_code6 == row.code6;

                    if ui.selectable_label(selected, row.path).clicked() {
                        state.main_icon_code6 = row.code6.to_string();
                        changed = true;
                        ui.close();
                        break;
                    }

                    shown += 1;
                }

                if shown == 0 {
                    ui.label("No matches");
                }
            });
        });

        changed
    }

    fn show_text_amplifiers_card(
        &self,
        ui: &mut Ui,
        state: &mut MilSymbolBuilderState,
        colors: BuilderColors,
    ) -> bool {
        let mut changed = false;
        let open_id = Id::new("ms_text_amplifiers_open");
        let mut open = ui.ctx().data(|data| data.get_temp(open_id).unwrap_or(true));

        card(ui, colors, |ui| {
            let header_height = 24.0;
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), header_height), Sense::click());

            ui.painter().text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                "TEXT AMPLIFIERS",
                FontId::proportional(12.0),
                colors.section,
            );

            paint_chevron(
                ui,
                rect.right_center() - vec2(10.0, 0.0),
                open,
                colors.muted,
            );

            if response.clicked() {
                open = !open;
                ui.ctx().data_mut(|data| data.insert_temp(open_id, open));
            }

            if open {
                ui.add_space(14.0);

                let text_state = &mut state.text;

                ui.columns(2, |columns| {
                    changed |= text_field(
                        &mut columns[0],
                        "ms_text_quantity",
                        "Quantity",
                        &mut text_state.quantity,
                        colors,
                    );

                    changed |= text_field(
                        &mut columns[1],
                        "ms_text_reinforced_reduced",
                        "Reinforced / Reduced",
                        &mut text_state.reinforced_reduced,
                        colors,
                    );
                });

                ui.add_space(10.0);

                ui.columns(2, |columns| {
                    changed |= text_field(
                        &mut columns[0],
                        "ms_text_staff_comments",
                        "Staff comments",
                        &mut text_state.staff_comments,
                        colors,
                    );

                    changed |= text_field(
                        &mut columns[1],
                        "ms_text_additional_information",
                        "Additional information",
                        &mut text_state.additional_information,
                        colors,
                    );
                });

                ui.add_space(10.0);

                ui.columns(2, |columns| {
                    changed |= text_field(
                        &mut columns[0],
                        "ms_text_evaluation_rating",
                        "Evaluation rating",
                        &mut text_state.evaluation_rating,
                        colors,
                    );

                    changed |= text_field(
                        &mut columns[1],
                        "ms_text_combat_effectiveness",
                        "Combat effectiveness",
                        &mut text_state.combat_effectiveness,
                        colors,
                    );
                });

                ui.add_space(10.0);

                ui.columns(2, |columns| {
                    changed |= text_field(
                        &mut columns[0],
                        "ms_text_signature_equipment",
                        "Signature equipment",
                        &mut text_state.signature_equipment,
                        colors,
                    );

                    changed |= text_field(
                        &mut columns[1],
                        "ms_text_higher_formation",
                        "Higher formation",
                        &mut text_state.higher_formation,
                        colors,
                    );
                });
            }
        });

        changed
    }

    fn show_preview_card(
        &self,
        ui: &mut Ui,
        sidc: &str,
        text_state: &MilSymbolTextState,
        standard: DStandard,
        label: &str,
        colors: BuilderColors,
    ) {
        section_title(ui, "PREVIEW", colors);
        ui.add_space(10.0);

        let outer_width = ui.available_width();

        Frame::new()
            .fill(colors.card)
            .stroke(Stroke::new(1.0, colors.border))
            .corner_radius(10.0)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_min_width((outer_width - 32.0).max(0.0));
                ui.set_max_width((outer_width - 32.0).max(0.0));

                let payload = MilSymbolDragPayload {
                    sidc: sidc.to_string(),
                    label: label.to_string(),
                };

                ui.dnd_drag_source(Id::new("milsym_preview_drag"), payload, |ui| {
                    ui.horizontal(|ui| {
                        let (box_rect, _) =
                            ui.allocate_exact_size(vec2(PREVIEW_BOX, PREVIEW_BOX), Sense::hover());

                        ui.painter().rect_filled(box_rect, 8.0, colors.preview_blue);

                        self.paint_preview_symbol(ui, box_rect, sidc, text_state, standard);

                        ui.add_space(18.0);

                        ui.vertical(|ui| {
                            ui.add_space(15.0);

                            ui.label(
                                RichText::new("Friend · Land unit")
                                    .size(14.0)
                                    .strong()
                                    .color(colors.text),
                            );

                            ui.add_space(4.0);

                            ui.label(
                                RichText::new(shorten(label, 30))
                                    .size(12.0)
                                    .color(colors.muted),
                            );

                            ui.add_space(6.0);

                            ui.label(
                                RichText::new("⌖ Drag to sidebar")
                                    .size(12.0)
                                    .color(colors.muted),
                            );
                        });
                    });
                });
            });
    }

    fn paint_preview_symbol(
        &self,
        ui: &mut Ui,
        box_rect: Rect,
        sidc: &str,
        text_state: &MilSymbolTextState,
        standard: DStandard,
    ) {
        let opts = MilSymbolOptions {
            size: 64.0,
            standard,
            font_color: "black".to_string(),
            text_fields: TextFields::from(text_state),
            ..Default::default()
        };

        let symbol = MilSymbol::with_options(sidc, opts);
        let svg_markup = symbol.as_svg();

        let pixel_width = symbol.width().ceil().max(1.0) as u32;
        let pixel_height = symbol.height().ceil().max(1.0) as u32;

        let Some(color_image) = rasterize_svg(&svg_markup, pixel_width, pixel_height) else {
            return;
        };

        let texture = ui
            .ctx()
            .load_texture("milsym_preview", color_image, TextureOptions::LINEAR);

        let natural = vec2(pixel_width as f32, pixel_height as f32);

        let scale = (PREVIEW_SYMBOL_MAX / natural.x)
            .min(PREVIEW_SYMBOL_MAX / natural.y)
            .min(1.0);

        let display_size = natural * scale;
        let image_rect = Rect::from_center_size(box_rect.center(), display_size);

        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

        ui.painter()
            .with_clip_rect(box_rect)
            .image(texture.id(), image_rect, uv, Color32::WHITE);
    }
}

fn card(ui: &mut Ui, colors: BuilderColors, add_contents: impl FnOnce(&mut Ui)) {
    let outer_width = ui.available_width();

    Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(10.0)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width((outer_width - 32.0).max(0.0));
            ui.set_max_width((outer_width - 32.0).max(0.0));

            add_contents(ui);
        });
}

fn section_title(ui: &mut Ui, title: &str, colors: BuilderColors) {
    ui.label(
        RichText::new(title)
            .size(12.0)
            .strong()
            .color(colors.section),
    );
}

fn field_row(ui: &mut Ui, label: &str, colors: BuilderColors, add_field: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(50.0);

        ui.add_sized(
            [FIELD_LABEL_W, 22.0],
            egui::Label::new(RichText::new(label).size(14.0).color(colors.muted)),
        );

        ui.allocate_ui_with_layout(
            vec2(FIELD_W, FIELD_H),
            Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(FIELD_W);
                ui.set_max_width(FIELD_W);
                add_field(ui);
            },
        );
    });
}

fn styled_combo(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    selected_text: &str,
    colors: BuilderColors,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.scope(|ui| {
        let style = ui.style_mut();

        style.spacing.interact_size.y = FIELD_H;
        style.visuals.widgets.inactive.bg_fill = colors.field;
        style.visuals.widgets.hovered.bg_fill = colors.field_hover;
        style.visuals.widgets.active.bg_fill = colors.field_hover;

        style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, colors.text);
        style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, colors.text);
        style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, colors.text);

        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(82, 82, 85));
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(96, 96, 99));

        ui.set_min_width(FIELD_W);
        ui.set_max_width(FIELD_W);

        let shown = shorten(selected_text, 18);

        ComboBox::from_id_salt(id)
            .selected_text(RichText::new(shown).color(colors.text).size(14.0))
            .width(FIELD_W)
            .show_ui(ui, add_contents);
    });
}

fn text_field(
    ui: &mut Ui,
    id: &str,
    label: &str,
    value: &mut String,
    colors: BuilderColors,
) -> bool {
    let mut changed = false;

    ui.vertical(|ui| {
        ui.label(RichText::new(label).size(12.0).color(colors.muted));
        ui.add_space(4.0);

        ui.scope(|ui| {
            let style = ui.style_mut();

            style.visuals.extreme_bg_color = colors.field;
            style.visuals.widgets.inactive.bg_fill = colors.field;
            style.visuals.widgets.hovered.bg_fill = colors.field_hover;
            style.visuals.widgets.active.bg_fill = colors.field_hover;
            style.visuals.widgets.inactive.bg_stroke =
                Stroke::new(1.0, Color32::from_rgb(82, 82, 85));
            style.visuals.widgets.hovered.bg_stroke =
                Stroke::new(1.0, Color32::from_rgb(96, 96, 99));

            let response = ui.add_sized(
                [ui.available_width(), 36.0],
                TextEdit::singleline(value)
                    .id_source(id)
                    .text_color(colors.text)
                    .frame(
                        Frame::new()
                            .fill(colors.field)
                            .stroke(Stroke::new(1.0, Color32::from_rgb(82, 82, 85)))
                            .corner_radius(7.0)
                            .inner_margin(Margin::symmetric(8, 6)),
                    ),
            );

            changed |= response.changed();
        });
    });

    changed
}

fn paint_chevron(ui: &mut Ui, center: egui::Pos2, open: bool, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    let s = 5.0;

    if open {
        ui.painter().line_segment(
            [
                pos2(center.x - s, center.y + 2.0),
                pos2(center.x, center.y - 3.0),
            ],
            stroke,
        );

        ui.painter().line_segment(
            [
                pos2(center.x, center.y - 3.0),
                pos2(center.x + s, center.y + 2.0),
            ],
            stroke,
        );
    } else {
        ui.painter().line_segment(
            [
                pos2(center.x - s, center.y - 2.0),
                pos2(center.x, center.y + 3.0),
            ],
            stroke,
        );

        ui.painter().line_segment(
            [
                pos2(center.x, center.y + 3.0),
                pos2(center.x + s, center.y - 2.0),
            ],
            stroke,
        );
    }
}

fn selected_standard_text(standard: DStandard) -> &'static str {
    match standard {
        DStandard::App6D => "APP-6D",
        DStandard::MilStd2525D => "2525D",
    }
}

fn value_combo_char(
    ui: &mut Ui,
    id_salt: &str,
    label: &str,
    current: &mut char,
    variants: &[ValueText],
    colors: BuilderColors,
) -> bool {
    let mut changed = false;

    let selected_text = variants
        .iter()
        .find(|value| value.value.chars().next() == Some(*current))
        .map(|value| value.text)
        .unwrap_or("Unknown");

    field_row(ui, label, colors, |ui| {
        styled_combo(ui, id_salt, selected_text, colors, |ui| {
            for value in variants {
                let Some(ch) = value.value.chars().next() else {
                    continue;
                };

                changed |= ui.selectable_value(current, ch, value.text).changed();
            }
        });
    });

    changed
}

fn symbol_set_combo(
    ui: &mut Ui,
    symbol_set: &mut String,
    standard: DStandard,
    colors: BuilderColors,
) -> bool {
    let mut changed = false;

    let app6d: &[(&str, &str)] = &[
        ("01", "Air"),
        ("02", "Air missile"),
        ("05", "Space"),
        ("10", "Land unit"),
        ("11", "Land civilian unit"),
        ("15", "Land equipment"),
        ("20", "Land installations"),
        ("25", "Control measure"),
        ("27", "Dismounted individual"),
        ("30", "Sea surface"),
        ("35", "Sea subsurface"),
        ("36", "Mine warfare"),
        ("40", "Activity/Event"),
    ];

    let m2525d: &[(&str, &str)] = &[
        ("01", "Air"),
        ("02", "Air missile"),
        ("05", "Space"),
        ("06", "Space missile"),
        ("10", "Land unit"),
        ("11", "Land civilian unit"),
        ("15", "Land equipment"),
        ("20", "Land installations"),
        ("25", "Control measure"),
        ("30", "Sea surface"),
        ("35", "Sea subsurface"),
        ("36", "Mine warfare"),
        ("40", "Activity/Event"),
        ("50", "SIGINT Space"),
        ("51", "SIGINT Air"),
        ("52", "SIGINT Land"),
        ("53", "SIGINT Surface"),
        ("54", "SIGINT Subsurface"),
        ("60", "Cyberspace"),
    ];

    let values = match standard {
        DStandard::App6D => app6d,
        DStandard::MilStd2525D => m2525d,
    };

    let selected_text = values
        .iter()
        .find(|(code, _)| *code == symbol_set.as_str())
        .map(|(_, name)| (*name).to_string())
        .unwrap_or_else(|| symbol_set.clone());

    field_row(ui, "Symbol set", colors, |ui| {
        styled_combo(ui, "ms_symbolset", &selected_text, colors, |ui| {
            for (code, name) in values {
                if ui.selectable_label(symbol_set == code, *name).clicked() {
                    *symbol_set = (*code).to_string();
                    changed = true;
                    ui.close();
                }
            }
        });
    });

    changed
}

fn echelon_mobility_combo(
    ui: &mut Ui,
    echelon_mobility: &mut String,
    symbol_set: &str,
    colors: BuilderColors,
) -> bool {
    let (label, variants): (&str, &[ValueText]) = match symbol_set {
        "10" | "11" => ("Echelon", ECHELON_VALUES),
        "15" => ("Mobility", MOBILITY_VALUES),
        "27" => ("Leadership", LEADERSHIP_VALUES),
        "30" | "35" => ("Towed array", TOWED_ARRAY_VALUES),
        _ => {
            if echelon_mobility != "00" {
                *echelon_mobility = "00".to_string();
            }

            return false;
        }
    };

    let mut changed = false;

    let selected_text = variants
        .iter()
        .find(|value| value.value == echelon_mobility.as_str())
        .map(|value| value.text)
        .unwrap_or("Unspecified");

    field_row(ui, label, colors, |ui| {
        styled_combo(ui, "ms_echelon_mobility", selected_text, colors, |ui| {
            for value in variants {
                if ui
                    .selectable_label(echelon_mobility == value.value, value.text)
                    .clicked()
                {
                    *echelon_mobility = value.value.to_string();
                    changed = true;
                    ui.close();
                }
            }
        });
    });

    changed
}

fn selected_main_icon_label(state: &MilSymbolBuilderState) -> String {
    for row in main_icons(state.standard) {
        if row.symbol_set == state.symbol_set && row.code6 == state.main_icon_code6 {
            return row.path.to_string();
        }
    }

    state.main_icon_code6.clone()
}

fn shorten(text: &str, max: usize) -> String {
    let compact = text.split('/').last().unwrap_or(text).trim().to_string();

    if compact.chars().count() <= max {
        return compact;
    }

    let mut out = compact
        .chars()
        .take(max.saturating_sub(1))
        .collect::<String>();

    out.push('…');
    out
}

pub fn rasterize_svg(svg_markup: &str, pixel_width: u32, pixel_height: u32) -> Option<ColorImage> {
    let mut resvg_options = resvg::usvg::Options::default();
    resvg_options.fontdb = usvg_fontdb();

    let tree = resvg::usvg::Tree::from_str(svg_markup, &resvg_options).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pixel_width, pixel_height)?;

    let svg_size = tree.size();
    let scale_x = pixel_width as f32 / svg_size.width();
    let scale_y = pixel_height as f32 / svg_size.height();
    let transform = resvg::tiny_skia::Transform::from_scale(scale_x, scale_y);

    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let rgba_bytes: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let alpha = pixel.alpha();

            if alpha == 0 {
                [0u8, 0u8, 0u8, 0u8]
            } else {
                let red = ((pixel.red() as u16 * 255) / alpha as u16) as u8;
                let green = ((pixel.green() as u16 * 255) / alpha as u16) as u8;
                let blue = ((pixel.blue() as u16 * 255) / alpha as u16) as u8;

                [red, green, blue, alpha]
            }
        })
        .collect();

    Some(ColorImage::from_rgba_unmultiplied(
        [pixel_width as usize, pixel_height as usize],
        &rgba_bytes,
    ))
}
