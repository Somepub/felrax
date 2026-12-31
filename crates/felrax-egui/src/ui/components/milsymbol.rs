//! UI components for displaying and editing military symbols.

mod ui;

use super::tokens::{FM, FS, R10, SW};
use crate::ui::components::{
    ComponentInputs, ComponentMedia, ComponentRows, ComponentSelect, TextInputSpec, UiTheme,
};
use eframe::egui::{
    self, Align2, Color32, ComboBox, FontId, Frame, Id, Image, ImageSource, Layout, Margin, Popup,
    Rect, RichText, Sense, Spinner, Stroke, TextureHandle, TextureOptions, Ui, UiBuilder, load,
    pos2, vec2,
};
use felrax_core::ui_profile;
use felrax_core::{
    map::{MarkerStateHandle, rasterize_milsymbol, rasterize_symbol_rgba_contained},
    milsymbol::{
        MainIconRow, MainIconThumbKey, MilSymbol, MilSymbolBuilderState, MilSymbolOptions,
        TextFields, ValueText, amplifier_allowed_in_symbolset, amplifiers,
        first_selectable_main_icon, main_icon_is_selectable, main_icons, selectable_main_icon,
        symbol_outline, symbol_set, symbol_sets, text_inputs, value_table,
    },
};

use ui::{
    ValueComboCharArgs, card, echelon_mobility_combo, field_row, main_icon_texture,
    normalize_main_icon_selection, paint_chevron, section_title, selected_main_icon_label, shorten,
    show_text_inputs, styled_combo, symbol_option_row, symbol_set_combo, text_field,
    value_combo_char,
};

const FIELD_LABEL_W: f32 = 156.0;
const FIELD_H: f32 = 38.0;
const TEXT_AMPLIFIERS_OPEN: &str = "ms_text_amplifiers_open";
const PREVIEW_BOX: f32 = 108.0;
const PREVIEW_SYMBOL_MAX: f32 = 82.0;
const MAIN_ICON_ROW_H: f32 = 40.0;
const MAIN_ICON_THUMB_W: f32 = 44.0;
const MAIN_ICON_THUMB_H: f32 = 32.0;

#[derive(Debug, Clone)]
pub struct MilSymbolDragPayload {
    pub sidc: String,
    pub label: String,
    pub outline: Option<bool>,
    pub text_fields: std::collections::HashMap<String, String>,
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
    marker_meta: Option<MarkerStateHandle>,
}

impl MilSymbolBuilder {
    pub fn new(marker_meta: MarkerStateHandle) -> Self {
        Self {
            marker_meta: Some(marker_meta),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let Some(marker_meta) = self.marker_meta.clone() else {
            return;
        };
        let mut state = marker_meta
            .read()
            .milsymbol_builder
            .clone()
            .unwrap_or_default();
        let previous_sidc = state.to_sidc();
        if self.show_state_contents(ui, &mut state, true) {
            let sidc = state.to_sidc();
            let mut meta = marker_meta.write();
            meta.milsymbol_builder = Some(state);
            if sidc != previous_sidc || meta.sidc.is_none() {
                meta.sidc = Some(sidc);
            }
        }
    }

    pub fn open_text_amplifiers(ui: &Ui) {
        ui.ctx()
            .data_mut(|data| data.insert_temp(Id::unique(TEXT_AMPLIFIERS_OPEN), true));
    }

    pub fn show_symbol_state(ui: &mut Ui, state: &mut MilSymbolBuilderState) -> bool {
        let mut builder = Self { marker_meta: None };
        builder.show_state_contents(ui, state, false)
    }

    fn show_state_contents(
        &mut self,
        ui: &mut Ui,
        state: &mut MilSymbolBuilderState,
        show_text_amplifiers: bool,
    ) -> bool {
        ui.ctx().data_mut(|data| {
            data.insert_temp(Id::unique("ms_thumb_budget"), 0usize);
        });

        let colors = BuilderColors::v0();
        let mut changed = normalize_main_icon_selection(state);

        changed |= self.show_symbol_definition_card(ui, state, colors);

        if show_text_amplifiers {
            ui.add_space(14.0);
            let mut outline = symbol_outline(&state.symbol_set, state.outline);
            if ComponentRows::toggle_card(
                ui,
                colors.theme(),
                "White outline",
                "",
                &mut outline,
                40.0,
                false,
            ) {
                state.outline = Some(outline);
                changed = true;
            }
            ui.add_space(14.0);
            changed |= self.show_text_amplifiers_card(ui, state, colors);
            ui.add_space(14.0);
        }

        let sidc = state.to_sidc();
        let label = selected_main_icon_label(state);
        self.show_preview_card(ui, &sidc, state, &label, colors);
        changed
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

            changed |= self.show_symbol_fields(ui, state, colors);
            changed |= normalize_main_icon_selection(state);
            changed |= self.show_main_icon_picker(ui, state, colors);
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
            ValueComboCharArgs {
                id_salt: "ms_context",
                label: "Context",
                current: &mut state.context,
                variants: value_table("context"),
                colors,
                base: base.clone(),
            },
            |state, value| state.context = value,
        );

        changed |= value_combo_char(
            ui,
            ValueComboCharArgs {
                id_salt: "ms_sid",
                label: "Standard identity",
                current: &mut state.sid,
                variants: value_table("standard_identity"),
                colors,
                base: base.clone(),
            },
            |state, value| state.sid = value,
        );

        if symbol_set_combo(ui, &mut state.symbol_set, colors, base.clone()) {
            state.outline = None;
            changed = true;
        }

        changed |= value_combo_char(
            ui,
            ValueComboCharArgs {
                id_salt: "ms_status",
                label: "Status",
                current: &mut state.status,
                variants: value_table("status"),
                colors,
                base: base.clone(),
            },
            |state, value| state.status = value,
        );

        changed |= value_combo_char(
            ui,
            ValueComboCharArgs {
                id_salt: "ms_hqtf",
                label: "HQ / TF / Dummy",
                current: &mut state.hq_tf_dummy,
                variants: value_table("hq_tf_dummy"),
                colors,
                base: base.clone(),
            },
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
                let rows = main_icons()
                    .iter()
                    .filter(|row| {
                        row.symbol_set == state.symbol_set && main_icon_is_selectable(row)
                    })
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
        let (image_rect, image_response) =
            ui.allocate_exact_size(vec2(MAIN_ICON_THUMB_W, MAIN_ICON_THUMB_H), Sense::click());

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

        let label_clicked = ui
            .add_sized(
                [label_width, MAIN_ICON_THUMB_H],
                egui::Button::selectable(selected, row.path.as_str()).truncate(),
            )
            .on_hover_text(row.path.as_str())
            .clicked();

        image_response.clicked() || label_clicked
    }

    fn show_text_amplifiers_card(
        &self,
        ui: &mut Ui,
        state: &mut MilSymbolBuilderState,
        colors: BuilderColors,
    ) -> bool {
        let open_id = Id::unique(TEXT_AMPLIFIERS_OPEN);
        let mut open = ui
            .ctx()
            .data(|data| data.get_temp(open_id).unwrap_or(false));
        let mut changed = false;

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
                changed |= show_text_inputs(
                    ui,
                    &mut state.text,
                    &state.symbol_set,
                    &state.main_icon_code6,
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
        state: &MilSymbolBuilderState,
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

                ui.horizontal(|ui| {
                    let (box_rect, _) =
                        ui.allocate_exact_size(vec2(PREVIEW_BOX, PREVIEW_BOX), Sense::hover());

                    ui.painter().rect_filled(box_rect, 8.0, colors.preview_blue);

                    self.paint_preview_symbol(ui, box_rect, sidc, state);

                    ui.add_space(18.0);

                    ui.vertical(|ui| {
                        ui.add_space(15.0);

                        ui.label(
                            RichText::new(symbol_kind_label(state))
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
                    });
                });
            });
    }

    fn paint_preview_symbol(
        &self,
        ui: &mut Ui,
        box_rect: Rect,
        sidc: &str,
        state: &MilSymbolBuilderState,
    ) {
        let opts = MilSymbolOptions {
            size: 64.0,
            font_color: "black".to_string(),
            text_fields: TextFields::from(&state.text),
            ..Default::default()
        };

        let symbol = MilSymbol::with_options(sidc, opts);
        let outline =
            self.marker_meta.is_some() && symbol_outline(&state.symbol_set, state.outline);
        let Some(rendered) = rasterize_milsymbol(&symbol, 2.0, Some(outline)) else {
            return;
        };
        let Some(rgba) = rendered.image.as_raw() else {
            return;
        };
        let color_image = ComponentMedia::color_image_from_rgba(
            rendered.image.width(),
            rendered.image.height(),
            rgba,
        );

        let texture = ui
            .ctx()
            .load_texture("milsym_preview", color_image, TextureOptions::LINEAR);

        ComponentMedia::paint_texture_contained(
            ui,
            texture.id(),
            vec2(rendered.size.width() as f32, rendered.size.height() as f32),
            box_rect,
            vec2(PREVIEW_SYMBOL_MAX, PREVIEW_SYMBOL_MAX),
        );
    }
}

fn symbol_kind_label(state: &MilSymbolBuilderState) -> String {
    let identity = value_table("standard_identity")
        .iter()
        .find(|value| value.value.starts_with(state.sid))
        .map_or("Unknown", |value| value.text.as_str());
    let kind = symbol_set(&state.symbol_set).map_or("", |set| set.label.as_str());
    format!("{identity} · {kind}")
}

pub(crate) fn thicken_point_symbol_lines(svg: &str) -> String {
    svg.replace("stroke-width=\"3\"", "stroke-width=\"7\"")
}
