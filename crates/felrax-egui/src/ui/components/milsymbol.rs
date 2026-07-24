use super::tokens::*;
use crate::ui::components::{ComponentInputs, ComponentMedia, TextInputSpec, UiTheme};
use eframe::egui::{
    self, Align2, Color32, ComboBox, FontId, Frame, Id, Image, ImageSource, Layout, Margin, Rect,
    RichText, Sense, Spinner, Stroke, TextureHandle, TextureOptions, Ui, UiBuilder, load, pos2,
    vec2,
};
use felrax_core::{
    map::{MarkerStateHandle, rasterize_symbol_rgba},
    milsymbol::{
        CONTEXT_VALUES, DStandard, ECHELON_VALUES, HQ_TF_DUMMY_VALUES, LEADERSHIP_VALUES,
        MOBILITY_VALUES, MainIconRow, MainIconThumbKey, MilSymbol, MilSymbolBuilderState,
        MilSymbolOptions, MilSymbolTextState, SID_VALUES, STATUS_VALUES, TOWED_ARRAY_VALUES,
        TextFields, ValueText, main_icons,
    },
};

const FIELD_LABEL_W: f32 = 156.0;
const FIELD_H: f32 = 38.0;
const PREVIEW_BOX: f32 = 108.0;
const PREVIEW_SYMBOL_MAX: f32 = 82.0;
const MAIN_ICON_ROW_H: f32 = 40.0;
const MAIN_ICON_THUMB: f32 = 32.0;

#[derive(Debug, Clone)]
pub struct MilSymbolDragPayload {
    pub sidc: String,
    pub label: String,
    pub text_fields: std::collections::HashMap<String, String>,
    pub standard: u32,
}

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

    fn theme(self) -> UiTheme {
        let mut theme = UiTheme::tactical_dark();

        theme.card = self.card;
        theme.input = self.field;
        theme.input_hover = self.field_hover;
        theme.border = self.border;
        theme.border_active = Color32::from_rgb(100, 100, 100);
        theme.text = self.text;
        theme.text_muted = self.muted;
        theme.section = self.section;

        theme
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
                    let sidc = state.to_sidc();

                    for (standard, label) in [
                        (DStandard::App6D, "APP-6D"),
                        (DStandard::MilStd2525D, "2525D"),
                    ] {
                        if symbol_option_row(ui, state.standard == standard, label, &sidc, standard)
                        {
                            state.standard = standard;
                            changed = true;
                            ui.close();
                        }
                    }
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
        let base = state.clone();

        changed |= value_combo_char(
            ui,
            "ms_context",
            "Context",
            &mut state.context,
            CONTEXT_VALUES,
            colors,
            base.clone(),
            |state, value| state.context = value,
        );

        changed |= value_combo_char(
            ui,
            "ms_sid",
            "Standard identity",
            &mut state.sid,
            SID_VALUES,
            colors,
            base.clone(),
            |state, value| state.sid = value,
        );

        changed |= symbol_set_combo(
            ui,
            &mut state.symbol_set,
            state.standard,
            colors,
            base.clone(),
        );

        changed |= value_combo_char(
            ui,
            "ms_status",
            "Status",
            &mut state.status,
            STATUS_VALUES,
            colors,
            base.clone(),
            |state, value| state.status = value,
        );

        changed |= value_combo_char(
            ui,
            "ms_hqtf",
            "HQ / TF / Dummy",
            &mut state.hq_tf_dummy,
            HQ_TF_DUMMY_VALUES,
            colors,
            base.clone(),
            |state, value| state.hq_tf_dummy = value,
        );

        let current_symbol_set = state.symbol_set.clone();

        changed |= echelon_mobility_combo(
            ui,
            &mut state.echelon_mobility,
            &current_symbol_set,
            colors,
            base,
        );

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
                let rows = main_icons(state.standard)
                    .iter()
                    .filter(|row| row.symbol_set == state.symbol_set)
                    .collect::<Vec<_>>();

                if rows.is_empty() {
                    ui.label("No matches");
                    return;
                }

                let width = ui.available_width();
                let height = MAIN_ICON_ROW_H * rows.len() as f32;
                let (list_rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                let visible_rect = list_rect.intersect(ui.clip_rect());

                if visible_rect.is_negative() {
                    return;
                }

                let first = ((visible_rect.top() - list_rect.top()) / MAIN_ICON_ROW_H)
                    .floor()
                    .max(0.0) as usize;
                let end = (((visible_rect.bottom() - list_rect.top()) / MAIN_ICON_ROW_H).ceil()
                    as usize)
                    .min(rows.len());

                for (index, row) in rows.iter().enumerate().take(end).skip(first) {
                    let row_rect = Rect::from_min_size(
                        pos2(
                            list_rect.left(),
                            list_rect.top() + index as f32 * MAIN_ICON_ROW_H,
                        ),
                        vec2(width, MAIN_ICON_ROW_H),
                    );
                    let mut row_ui = ui.new_child(
                        UiBuilder::new()
                            .id_salt(("ms_main_icon_row", index))
                            .max_rect(row_rect)
                            .layout(Layout::left_to_right(egui::Align::Center)),
                    );

                    if self.main_icon_row_ui(&mut row_ui, state, row) {
                        state.main_icon_code6 = row.code6.to_string();
                        changed = true;
                        ui.close();
                        break;
                    }
                }
            });
        });

        changed
    }

    fn main_icon_row_ui(
        &self,
        ui: &mut Ui,
        state: &MilSymbolBuilderState,
        row: &MainIconRow,
    ) -> bool {
        let texture = main_icon_texture(ui, state, row);
        let (image_rect, _) =
            ui.allocate_exact_size(vec2(MAIN_ICON_THUMB, MAIN_ICON_THUMB), Sense::hover());

        if let Some(texture) = texture {
            ui.put(
                image_rect,
                Image::new(ImageSource::Texture(load::SizedTexture::new(
                    texture.id(),
                    image_rect.size(),
                ))),
            );
        } else {
            ui.put(image_rect, Spinner::new());
        }

        let selected = state.main_icon_code6 == row.code6;
        let label_width = ui.available_width().max(1.0);

        ui.add_sized(
            [label_width, MAIN_ICON_THUMB],
            egui::Button::selectable(selected, row.path).truncate(),
        )
        .on_hover_text(row.path)
        .clicked()
    }

    fn show_text_amplifiers_card(
        &self,
        ui: &mut Ui,
        state: &mut MilSymbolBuilderState,
        colors: BuilderColors,
    ) -> bool {
        let mut changed = false;
        let open_id = Id::new("ms_text_amplifiers_open");
        let mut open = ui
            .ctx()
            .data(|data| data.get_temp(open_id).unwrap_or(false));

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

                changed |= text_field_pair(
                    ui,
                    "ms_text_quantity",
                    "Quantity",
                    &mut text_state.quantity,
                    "ms_text_reinforced_reduced",
                    "Reinforced / Reduced",
                    &mut text_state.reinforced_reduced,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_staff_comments",
                    "Staff comments",
                    &mut text_state.staff_comments,
                    "ms_text_additional_information",
                    "Additional information",
                    &mut text_state.additional_information,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_evaluation_rating",
                    "Evaluation rating",
                    &mut text_state.evaluation_rating,
                    "ms_text_combat_effectiveness",
                    "Combat effectiveness",
                    &mut text_state.combat_effectiveness,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_signature_equipment",
                    "Signature equipment",
                    &mut text_state.signature_equipment,
                    "ms_text_higher_formation",
                    "Higher formation",
                    &mut text_state.higher_formation,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_hostile",
                    "Hostile",
                    &mut text_state.hostile,
                    "ms_text_iff_sif",
                    "IFF / SIF",
                    &mut text_state.iff_sif,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_sigint",
                    "SIGINT",
                    &mut text_state.sigint,
                    "ms_text_unique_designation",
                    "Unique designation",
                    &mut text_state.unique_designation,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_type",
                    "Type",
                    &mut text_state.type_,
                    "ms_text_dtg",
                    "Date-time group",
                    &mut text_state.dtg,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_altitude_depth",
                    "Altitude / Depth",
                    &mut text_state.altitude_depth,
                    "ms_text_location",
                    "Location",
                    &mut text_state.location,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_speed",
                    "Speed",
                    &mut text_state.speed,
                    "ms_text_special_headquarters",
                    "Special headquarters",
                    &mut text_state.special_headquarters,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_platform_type",
                    "Platform type",
                    &mut text_state.platform_type,
                    "ms_text_equipment_teardown_time",
                    "Equipment teardown time",
                    &mut text_state.equipment_teardown_time,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_common_identifier",
                    "Common identifier",
                    &mut text_state.common_identifier,
                    "ms_text_auxiliary_equipment_indicator",
                    "Auxiliary equipment indicator",
                    &mut text_state.auxiliary_equipment_indicator,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_headquarters_element",
                    "Headquarters element",
                    &mut text_state.headquarters_element,
                    "ms_text_installation_composition",
                    "Installation composition",
                    &mut text_state.installation_composition,
                    colors,
                );

                ui.add_space(10.0);

                changed |= text_field_pair(
                    ui,
                    "ms_text_guarded_unit",
                    "Guarded unit",
                    &mut text_state.guarded_unit,
                    "ms_text_special_designator",
                    "Special designator",
                    &mut text_state.special_designator,
                    colors,
                );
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
            .stroke(Stroke::new(SW, colors.border))
            .corner_radius(R10)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_min_width((outer_width - 32.0).max(0.0));
                ui.set_max_width((outer_width - 32.0).max(0.0));

                let payload = MilSymbolDragPayload {
                    sidc: sidc.to_string(),
                    label: label.to_string(),
                    text_fields: text_state.to_map(),
                    standard: standard.wire_value(),
                };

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
                                .size(FM)
                                .strong()
                                .color(colors.text),
                        );

                        ui.add_space(4.0);

                        ui.label(
                            RichText::new(shorten(label, 30))
                                .size(FS)
                                .color(colors.muted),
                        );

                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Drag grip to Smart Sidebar")
                                .size(FS)
                                .color(colors.muted),
                        );
                    });

                    ui.add_space(6.0);
                    let drag_id = Id::new("milsym_preview_grip_drag");
                    ui.dnd_drag_source(drag_id, payload, |ui| {
                        if ui.ctx().is_being_dragged(drag_id) {
                            let (preview_rect, _) = ui.allocate_exact_size(
                                vec2(PREVIEW_BOX, PREVIEW_BOX),
                                Sense::hover(),
                            );
                            ui.painter()
                                .rect_filled(preview_rect, 10.0, colors.preview_blue);
                            ui.painter().rect_stroke(
                                preview_rect,
                                10.0,
                                Stroke::new(1.5, colors.preview_blue),
                                egui::StrokeKind::Inside,
                            );
                            self.paint_preview_symbol(
                                ui,
                                preview_rect.shrink(8.0),
                                sidc,
                                text_state,
                                standard,
                            );
                        } else {
                            let (grip_rect, _) =
                                ui.allocate_exact_size(vec2(22.0, PREVIEW_BOX), Sense::hover());
                            paint_milsymbol_drag_grip(ui, grip_rect, colors.text);
                        }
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

        let Some(rendered) = rasterize_symbol_rgba(
            &svg_markup,
            pixel_width,
            pixel_height,
            ui.ctx().pixels_per_point(),
        ) else {
            return;
        };

        let color_image =
            ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);

        let texture = ui
            .ctx()
            .load_texture("milsym_preview", color_image, TextureOptions::LINEAR);

        ComponentMedia::paint_texture_contained(
            ui,
            texture.id(),
            vec2(rendered.width as f32, rendered.height as f32),
            box_rect,
            vec2(PREVIEW_SYMBOL_MAX, PREVIEW_SYMBOL_MAX),
        );
    }
}

fn paint_milsymbol_drag_grip(ui: &Ui, rect: Rect, color: Color32) {
    for row in 0..3 {
        for column in 0..2 {
            let center = pos2(
                rect.center().x + (column as f32 - 0.5) * 5.5,
                rect.center().y + (row as f32 - 1.0) * 5.5,
            );
            ui.painter().circle_filled(center, 1.35, color);
        }
    }
}

fn card(ui: &mut Ui, colors: BuilderColors, add_contents: impl FnOnce(&mut Ui)) {
    let outer_width = ui.available_width();

    Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(SW, colors.border))
        .corner_radius(R10)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width((outer_width - 32.0).max(0.0));
            ui.set_max_width((outer_width - 32.0).max(0.0));

            add_contents(ui);
        });
}

fn section_title(ui: &mut Ui, title: &str, colors: BuilderColors) {
    ui.label(RichText::new(title).size(FS).strong().color(colors.section));
}

fn field_row(ui: &mut Ui, label: &str, colors: BuilderColors, add_field: impl FnOnce(&mut Ui)) {
    if cfg!(any(target_os = "android", feature = "android-preview")) {
        ui.vertical(|ui| {
            ui.label(RichText::new(label).size(FM).color(colors.muted));
            ui.add_space(4.0);

            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), FIELD_H),
                Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(ui.available_width());
                    add_field(ui);
                },
            );
        });
        ui.add_space(8.0);
        return;
    }

    ui.horizontal(|ui| {
        ui.set_min_height(50.0);

        ui.add_sized(
            [FIELD_LABEL_W, 22.0],
            egui::Label::new(RichText::new(label).size(FM).color(colors.muted)),
        );

        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), FIELD_H),
            Layout::left_to_right(egui::Align::Center),
            |ui| {
                let width = ui.available_width();
                ui.set_min_width(width);
                ui.set_max_width(width);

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
    let popup_height = if cfg!(any(target_os = "android", feature = "android-preview")) {
        (ui.ctx().content_rect().height() * 0.5).clamp(140.0, 280.0)
    } else {
        320.0
    };

    ui.scope(|ui| {
        let field_width = ui.available_width();
        let style = ui.style_mut();

        style.spacing.interact_size.y = FIELD_H;

        style.visuals.widgets.inactive.bg_fill = colors.field;
        style.visuals.widgets.hovered.bg_fill = colors.field_hover;
        style.visuals.widgets.active.bg_fill = colors.field_hover;

        style.visuals.widgets.inactive.fg_stroke = Stroke::new(SW, colors.text);
        style.visuals.widgets.hovered.fg_stroke = Stroke::new(SW, colors.text);
        style.visuals.widgets.active.fg_stroke = Stroke::new(SW, colors.text);

        style.visuals.widgets.inactive.bg_stroke = Stroke::new(SW, Color32::from_rgb(82, 82, 85));
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(SW, Color32::from_rgb(96, 96, 99));

        ui.set_min_width(field_width);
        ui.set_max_width(field_width);

        let shown = shorten(selected_text, 18);

        ComboBox::from_id_salt(id)
            .selected_text(RichText::new(shown).color(colors.text).size(FM))
            .width(field_width)
            .height(popup_height)
            .show_ui(ui, add_contents);
    });
}

fn symbol_option_row(
    ui: &mut Ui,
    selected: bool,
    label: &str,
    sidc: &str,
    standard: DStandard,
) -> bool {
    ui.horizontal(|ui| {
        let (image_rect, _) =
            ui.allocate_exact_size(vec2(MAIN_ICON_THUMB, MAIN_ICON_THUMB), Sense::hover());
        let texture = ui
            .is_rect_visible(image_rect)
            .then(|| symbol_thumbnail(ui, sidc, standard))
            .flatten();

        if let Some(texture) = texture {
            ui.put(
                image_rect,
                Image::new(ImageSource::Texture(load::SizedTexture::new(
                    texture.id(),
                    image_rect.size(),
                ))),
            );
        } else {
            ui.put(image_rect, Spinner::new());
        }

        let label_width = ui.available_width().max(1.0);

        ui.add_sized(
            [label_width, MAIN_ICON_THUMB],
            egui::Button::selectable(selected, label).truncate(),
        )
        .on_hover_text(label)
        .clicked()
    })
    .inner
}

fn symbol_thumbnail(ui: &mut Ui, sidc: &str, standard: DStandard) -> Option<TextureHandle> {
    let cache_id = Id::new(("ms_symbol_thumb", standard, sidc));

    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
    {
        return Some(texture);
    }

    let budget_id = Id::new("ms_thumb_budget");
    let used = ui
        .ctx()
        .data(|data| data.get_temp::<usize>(budget_id).unwrap_or_default());

    if used >= 4 {
        ui.ctx().request_repaint();
        return None;
    }

    let options = MilSymbolOptions {
        size: MAIN_ICON_THUMB as f64,
        standard,
        text_fields: TextFields::default(),
        ..Default::default()
    };
    let symbol = MilSymbol::with_options(sidc, options);
    let rendered = rasterize_symbol_rgba(
        symbol.as_svg(),
        MAIN_ICON_THUMB as u32,
        MAIN_ICON_THUMB as u32,
        ui.ctx().pixels_per_point(),
    )?;
    let image =
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);
    let texture_name = format!("ms_symbol_thumb:{standard:?}:{sidc}");
    let texture = ui
        .ctx()
        .load_texture(texture_name, image, TextureOptions::LINEAR);

    ui.ctx().data_mut(|data| {
        data.insert_temp(cache_id, texture.clone());
        data.insert_temp(budget_id, used + 1);
    });
    ui.ctx().request_repaint();

    Some(texture)
}

fn main_icon_texture(
    ui: &mut Ui,
    state: &MilSymbolBuilderState,
    row: &MainIconRow,
) -> Option<TextureHandle> {
    let key = MainIconThumbKey::from_state_and_row(state, row.code6)?;
    let texture_id = Id::new(key.texture_name());

    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(texture_id))
    {
        return Some(texture);
    }

    let budget_id = Id::new("ms_thumb_budget");
    let used = ui
        .ctx()
        .data(|data| data.get_temp::<usize>(budget_id).unwrap_or_default());

    if used >= 4 {
        ui.ctx().request_repaint();
        return None;
    }

    let options = MilSymbolOptions {
        size: MAIN_ICON_THUMB as f64,
        standard: key.get_standard(),
        text_fields: TextFields::default(),
        ..Default::default()
    };
    let symbol = MilSymbol::with_options(&key.sidc(), options);
    let rendered = rasterize_symbol_rgba(
        symbol.as_svg(),
        MAIN_ICON_THUMB as u32,
        MAIN_ICON_THUMB as u32,
        ui.ctx().pixels_per_point(),
    )?;
    let image =
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);
    let texture = ui
        .ctx()
        .load_texture(key.texture_name(), image, TextureOptions::LINEAR);

    ui.ctx().data_mut(|data| {
        data.insert_temp(texture_id, texture.clone());
        data.insert_temp(budget_id, used + 1);
    });
    ui.ctx().request_repaint();

    Some(texture)
}

fn text_field(
    ui: &mut Ui,
    id: &'static str,
    label: &str,
    value: &mut String,
    colors: BuilderColors,
) -> bool {
    let mut changed = false;

    ui.vertical(|ui| {
        ui.label(RichText::new(label).size(FS).color(colors.muted));
        ui.add_space(4.0);

        changed =
            ComponentInputs::text_input(ui, colors.theme(), TextInputSpec::text(id, ""), value);
    });

    changed
}

fn text_field_pair(
    ui: &mut Ui,
    left_id: &'static str,
    left_label: &str,
    left_value: &mut String,
    right_id: &'static str,
    right_label: &str,
    right_value: &mut String,
    colors: BuilderColors,
) -> bool {
    let mut changed = false;

    if cfg!(any(target_os = "android", feature = "android-preview")) {
        changed |= text_field(ui, left_id, left_label, left_value, colors);
        ui.add_space(10.0);
        changed |= text_field(ui, right_id, right_label, right_value, colors);
    } else {
        ui.columns(2, |columns| {
            changed |= text_field(&mut columns[0], left_id, left_label, left_value, colors);
            changed |= text_field(&mut columns[1], right_id, right_label, right_value, colors);
        });
    }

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
    base: MilSymbolBuilderState,
    set_value: impl Fn(&mut MilSymbolBuilderState, char),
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

                let mut preview = base.clone();
                set_value(&mut preview, ch);
                if symbol_option_row(
                    ui,
                    *current == ch,
                    value.text,
                    &preview.to_sidc(),
                    preview.standard,
                ) {
                    *current = ch;
                    changed = true;
                    ui.close();
                }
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
    base: MilSymbolBuilderState,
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
                let mut preview = base.clone();
                preview.symbol_set = (*code).to_string();
                if symbol_option_row(ui, symbol_set == code, name, &preview.to_sidc(), standard) {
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
    base: MilSymbolBuilderState,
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
                let mut preview = base.clone();
                preview.echelon_mobility = value.value.to_string();
                if symbol_option_row(
                    ui,
                    echelon_mobility == value.value,
                    value.text,
                    &preview.to_sidc(),
                    preview.standard,
                ) {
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
