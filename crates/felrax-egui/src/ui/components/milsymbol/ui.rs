use super::super::tokens::{FM, FS, R10, SW};
use super::{BuilderColors, FIELD_LABEL_W, MAIN_ICON_THUMB_H, MAIN_ICON_THUMB_W};
use crate::ui::components::{ComponentInputs, ComponentMedia, ComponentSelect, TextInputSpec};
use eframe::egui::{
    self, Align2, Color32, ComboBox, FontId, Frame, Id, Image, ImageSource, Layout, Margin, Popup,
    Rect, RichText, Sense, Spinner, Stroke, TextureHandle, TextureOptions, Ui, UiBuilder, load,
    pos2, vec2,
};
use felrax_core::map::rasterize_symbol_rgba_contained;
use felrax_core::milsymbol::{
    MainIconRow, MainIconThumbKey, MilSymbol, MilSymbolBuilderState, MilSymbolOptions,
    MilSymbolTextState, TextFields, ValueText, amplifiers, first_selectable_main_icon,
    main_icon_is_selectable, main_icons, selectable_main_icon, symbol_set, symbol_sets,
    text_field_is_shown, text_inputs, value_table,
};
use felrax_core::ui_profile;

pub(super) fn card(ui: &mut Ui, colors: BuilderColors, add_contents: impl FnOnce(&mut Ui)) {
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

pub(super) fn section_title(ui: &mut Ui, title: &str, colors: BuilderColors) {
    ui.label(RichText::new(title).size(FS).strong().color(colors.section));
}

pub(super) fn field_row(
    ui: &mut Ui,
    label: &str,
    colors: BuilderColors,
    add_field: impl FnOnce(&mut Ui),
) {
    ComponentSelect::field_row(ui, label, colors.theme(), FIELD_LABEL_W, 50.0, add_field);
}

pub(super) fn styled_combo(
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

pub(super) fn symbol_option_row(ui: &mut Ui, selected: bool, label: &str, sidc: &str) -> bool {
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

pub(super) fn symbol_thumbnail(ui: &mut Ui, sidc: &str) -> Option<TextureHandle> {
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

pub(super) fn main_icon_texture(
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

pub(super) fn text_field(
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

pub(super) fn show_text_inputs(
    ui: &mut Ui,
    text_state: &mut MilSymbolTextState,
    symbol_set: &str,
    main_icon_code6: &str,
    colors: BuilderColors,
) -> bool {
    let mut changed = false;
    let visible = text_inputs()
        .iter()
        .filter(|row| text_field_is_shown(symbol_set, main_icon_code6, &row.field))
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

pub(super) fn paint_chevron(ui: &mut Ui, center: egui::Pos2, open: bool, color: Color32) {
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

pub(super) struct ValueComboCharArgs<'a> {
    pub(super) id_salt: &'a str,
    pub(super) label: &'a str,
    pub(super) current: &'a mut char,
    pub(super) variants: &'a [ValueText],
    pub(super) colors: BuilderColors,
    pub(super) base: MilSymbolBuilderState,
}

pub(super) fn value_combo_char(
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

pub(super) fn symbol_set_combo(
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

pub(super) fn echelon_mobility_combo(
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

pub(super) fn selected_main_icon_label(state: &MilSymbolBuilderState) -> String {
    selectable_main_icon(&state.symbol_set, &state.main_icon_code6)
        .or_else(|| first_selectable_main_icon(&state.symbol_set))
        .map(|row| row.path.clone())
        .unwrap_or_else(|| "Select icon".to_string())
}

pub(super) fn normalize_main_icon_selection(state: &mut MilSymbolBuilderState) -> bool {
    if selectable_main_icon(&state.symbol_set, &state.main_icon_code6).is_some() {
        return false;
    }
    let Some(row) = first_selectable_main_icon(&state.symbol_set) else {
        return false;
    };
    state.main_icon_code6 = row.code6.clone();
    true
}

pub(super) fn shorten(text: &str, max: usize) -> String {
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
