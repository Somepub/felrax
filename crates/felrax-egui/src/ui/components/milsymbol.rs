//! UI components for displaying and editing military symbols.

use super::tokens::*;
use crate::ui::components::{
    ComponentInputs, ComponentMedia, ComponentSelect, TextInputSpec, UiTheme,
};
use eframe::egui::{
    self, Align2, Color32, ComboBox, FontId, Frame, Id, Image, ImageSource, Layout, Margin, Popup,
    Rect, RichText, Sense, Spinner, Stroke, TextureHandle, TextureOptions, Ui, UiBuilder, load,
    pos2, vec2,
};
use felrax_core::ui_profile;
use felrax_core::{
    map::{MarkerStateHandle, rasterize_symbol_rgba, rasterize_symbol_rgba_contained},
    milsymbol::{
        MainIconRow, MainIconThumbKey, MilSymbol, MilSymbolBuilderState, MilSymbolOptions,
        MilSymbolTextState, TextFields, ValueText, amplifier_allowed_in_symbolset, amplifiers,
        first_selectable_main_icon, main_icon_is_selectable, main_icons, selectable_main_icon,
        symbol_set, symbol_sets, text_inputs, value_table,
    },
};

const FIELD_LABEL_W: f32 = 156.0;
const FIELD_H: f32 = 38.0;
const PREVIEW_BOX: f32 = 108.0;
const PREVIEW_SYMBOL_MAX: f32 = 82.0;
const MAIN_ICON_ROW_H: f32 = 40.0;
const MAIN_ICON_THUMB_W: f32 = 44.0;
const MAIN_ICON_THUMB_H: f32 = 32.0;

#[derive(Debug, Clone)]
pub struct MilSymbolDragPayload {
    pub sidc: String,
    pub label: String,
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
        if self.show_state_contents(ui, &mut state, true) {
            let sidc = state.to_sidc();
            let mut meta = marker_meta.write();
            meta.milsymbol_builder = Some(state);
            meta.sidc = Some(sidc);
        }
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
            changed |= self.show_text_amplifiers_card(ui, state, colors);
            ui.add_space(14.0);
        }

        let sidc = state.to_sidc();
        let label = selected_main_icon_label(state);
        self.show_preview_card(ui, &sidc, &state.text, &label, colors);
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

        changed |= symbol_set_combo(ui, &mut state.symbol_set, colors, base.clone());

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
        let open_id = Id::unique("ms_text_amplifiers_open");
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
                changed |= show_text_inputs(ui, &mut state.text, &state.symbol_set, colors);
            }
        });

        changed
    }

    fn show_preview_card(
        &self,
        ui: &mut Ui,
        sidc: &str,
        text_state: &MilSymbolTextState,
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

                    self.paint_preview_symbol(ui, box_rect, sidc, text_state);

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
    ) {
        let opts = MilSymbolOptions {
            size: 64.0,
            font_color: "black".to_string(),
            text_fields: TextFields::from(text_state),
            ..Default::default()
        };

        let symbol = MilSymbol::with_options(sidc, opts);
        let svg_markup = symbol.as_svg();

        let pixel_width = symbol.width().ceil().max(1.0) as u32;
        let pixel_height = symbol.height().ceil().max(1.0) as u32;

        let Some(rendered) = rasterize_symbol_rgba(
            svg_markup,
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
    ComponentSelect::field_row(ui, label, colors.theme(), FIELD_LABEL_W, 50.0, add_field);
}

fn styled_combo(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    selected_text: &str,
    colors: BuilderColors,
    add_contents: impl FnOnce(&mut Ui),
) {
    let popup_height = if ui_profile::compact_ui() {
        (ui.ctx().content_rect().height() * 0.5).clamp(140.0, 280.0)
    } else {
        320.0
    };
    ComponentSelect::combo(
        ui,
        colors.theme(),
        id,
        &shorten(selected_text, 18),
        popup_height,
        add_contents,
    );
}

fn symbol_option_row(ui: &mut Ui, selected: bool, label: &str, sidc: &str) -> bool {
    ComponentSelect::option_row(
        ui,
        ("milsymbol_option", sidc),
        selected,
        label,
        |ui, image_rect| {
            let texture = ui
                .is_rect_visible(image_rect)
                .then(|| symbol_thumbnail(ui, sidc))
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
        },
    )
}

fn symbol_thumbnail(ui: &mut Ui, sidc: &str) -> Option<TextureHandle> {
    let dark_mode = ui.visuals().dark_mode;
    let cache_id = Id::unique(("ms_symbol_thumb", sidc, dark_mode));

    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
    {
        return Some(texture);
    }

    let budget_id = Id::unique("ms_thumb_budget");
    let used = ui
        .ctx()
        .data(|data| data.get_temp::<usize>(budget_id).unwrap_or_default());

    if used >= 4 {
        ui.ctx().request_repaint();
        return None;
    }

    let options = MilSymbolOptions {
        size: MAIN_ICON_THUMB_H as f64,
        outside_frame_color: dark_mode.then_some("white"),
        text_fields: TextFields::default(),
        ..Default::default()
    };
    let symbol = MilSymbol::with_options(sidc, options);
    let rendered = rasterize_symbol_rgba_contained(
        symbol.as_svg(),
        MAIN_ICON_THUMB_W as u32,
        MAIN_ICON_THUMB_H as u32,
        ui.ctx().pixels_per_point(),
    )?;
    let image =
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);
    let texture_name = format!("ms_symbol_thumb:{sidc}:{dark_mode}");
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
    let key = MainIconThumbKey::from_state_and_row(state, &row.code6)?;
    let dark_mode = ui.visuals().dark_mode;
    let texture_id = Id::unique((key.texture_name(), dark_mode));

    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(texture_id))
    {
        return Some(texture);
    }

    let budget_id = Id::unique("ms_thumb_budget");
    let used = ui
        .ctx()
        .data(|data| data.get_temp::<usize>(budget_id).unwrap_or_default());

    if used >= 4 {
        ui.ctx().request_repaint();
        return None;
    }

    let options = MilSymbolOptions {
        size: MAIN_ICON_THUMB_H as f64,
        outside_frame_color: dark_mode.then_some("white"),
        text_fields: TextFields::default(),
        ..Default::default()
    };
    let symbol = MilSymbol::with_options(&key.sidc(), options);
    let rendered = rasterize_symbol_rgba_contained(
        symbol.as_svg(),
        MAIN_ICON_THUMB_W as u32,
        MAIN_ICON_THUMB_H as u32,
        ui.ctx().pixels_per_point(),
    )?;
    let image =
        ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba);
    let texture_name = format!("{}:{dark_mode}", key.texture_name());
    let texture = ui
        .ctx()
        .load_texture(texture_name, image, TextureOptions::LINEAR);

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
    max_chars: Option<usize>,
) -> bool {
    let mut changed = false;

    ui.vertical(|ui| {
        ui.label(RichText::new(label).size(FS).color(colors.muted));
        ui.add_space(4.0);

        let spec = TextInputSpec::text(id, "");
        let spec = max_chars.map_or(spec, |max_chars| spec.max_chars(max_chars));
        changed = ComponentInputs::text_input(ui, colors.theme(), spec, value);
    });

    changed
}

fn show_text_inputs(
    ui: &mut Ui,
    text_state: &mut MilSymbolTextState,
    symbol_set: &str,
    colors: BuilderColors,
) -> bool {
    let mut changed = false;
    let visible = text_inputs()
        .iter()
        .filter(|row| amplifier_allowed_in_symbolset(symbol_set, &row.field))
        .collect::<Vec<_>>();

    if ui_profile::compact_ui() {
        for row in visible {
            if let Some(value) = text_state.value_mut(&row.key) {
                let max_chars = amplifiers()
                    .iter()
                    .find(|amplifier| amplifier.field == row.field)
                    .and_then(|amplifier| amplifier.max_length);
                changed |= text_field(ui, row.key.as_str(), &row.label, value, colors, max_chars);
                ui.add_space(10.0);
            }
        }
    } else {
        for pair in visible.chunks(2) {
            ui.columns(2, |columns| {
                for (column, row) in pair.iter().enumerate() {
                    if let Some(value) = text_state.value_mut(&row.key) {
                        let max_chars = amplifiers()
                            .iter()
                            .find(|amplifier| amplifier.field == row.field)
                            .and_then(|amplifier| amplifier.max_length);
                        changed |= text_field(
                            &mut columns[column],
                            row.key.as_str(),
                            &row.label,
                            value,
                            colors,
                            max_chars,
                        );
                    }
                }
            });
            ui.add_space(10.0);
        }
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

struct ValueComboCharArgs<'a> {
    id_salt: &'a str,
    label: &'a str,
    current: &'a mut char,
    variants: &'a [ValueText],
    colors: BuilderColors,
    base: MilSymbolBuilderState,
}

fn value_combo_char(
    ui: &mut Ui,
    args: ValueComboCharArgs<'_>,
    set_value: impl Fn(&mut MilSymbolBuilderState, char),
) -> bool {
    let ValueComboCharArgs {
        id_salt,
        label,
        current,
        variants,
        colors,
        base,
    } = args;
    let mut changed = false;

    let selected_text = variants
        .iter()
        .find(|value| value.value.starts_with(*current))
        .map(|value| value.text.as_str())
        .unwrap_or("Unknown");

    field_row(ui, label, colors, |ui| {
        styled_combo(ui, id_salt, selected_text, colors, |ui| {
            for value in variants {
                let Some(ch) = value.value.chars().next() else {
                    continue;
                };

                let mut preview = base.clone();
                set_value(&mut preview, ch);
                if symbol_option_row(ui, *current == ch, &value.text, &preview.to_sidc()) {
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
    colors: BuilderColors,
    base: MilSymbolBuilderState,
) -> bool {
    let mut changed = false;
    let values = symbol_sets()
        .iter()
        .filter(|row| row.main_icon_selectable)
        .collect::<Vec<_>>();
    let selected_text = values
        .iter()
        .find(|row| row.code == *symbol_set)
        .map(|row| row.label.clone())
        .unwrap_or_else(|| symbol_set.clone());

    field_row(ui, "Symbol set", colors, |ui| {
        styled_combo(ui, "ms_symbolset", &selected_text, colors, |ui| {
            for row in values {
                let mut preview = base.clone();
                preview.symbol_set = row.code.clone();
                preview.main_icon_code6 = first_selectable_main_icon(&row.code)
                    .map(|icon| icon.code6.clone())
                    .unwrap_or_default();
                if symbol_option_row(ui, *symbol_set == row.code, &row.label, &preview.to_sidc()) {
                    *symbol_set = row.code.clone();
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
    symbol_set_code: &str,
    colors: BuilderColors,
    base: MilSymbolBuilderState,
) -> bool {
    let Some(table_name) =
        symbol_set(symbol_set_code).and_then(|row| row.modifier_table.as_deref())
    else {
        if echelon_mobility != "00" {
            *echelon_mobility = "00".to_string();
        }
        return false;
    };
    let label = match table_name {
        "echelon" => "Echelon",
        "mobility" => "Mobility",
        "leadership" => "Leadership",
        "towed_array" => "Towed array",
        _ => return false,
    };
    let variants = value_table(table_name);

    let mut changed = false;

    let selected_text = variants
        .iter()
        .find(|value| value.value == echelon_mobility.as_str())
        .map(|value| value.text.as_str())
        .unwrap_or("Unspecified");

    field_row(ui, label, colors, |ui| {
        styled_combo(ui, "ms_echelon_mobility", selected_text, colors, |ui| {
            for value in variants {
                let mut preview = base.clone();
                preview.echelon_mobility = value.value.to_string();
                if symbol_option_row(
                    ui,
                    echelon_mobility.as_str() == value.value,
                    &value.text,
                    &preview.to_sidc(),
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
    selectable_main_icon(&state.symbol_set, &state.main_icon_code6)
        .or_else(|| first_selectable_main_icon(&state.symbol_set))
        .map(|row| row.path.clone())
        .unwrap_or_else(|| "Select icon".to_string())
}

fn normalize_main_icon_selection(state: &mut MilSymbolBuilderState) -> bool {
    if selectable_main_icon(&state.symbol_set, &state.main_icon_code6).is_some() {
        return false;
    }
    let Some(row) = first_selectable_main_icon(&state.symbol_set) else {
        return false;
    };
    state.main_icon_code6 = row.code6.clone();
    true
}

fn shorten(text: &str, max: usize) -> String {
    let compact = text
        .split('/')
        .next_back()
        .unwrap_or(text)
        .trim()
        .to_string();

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
