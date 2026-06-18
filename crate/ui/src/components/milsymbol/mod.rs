use crate::label_input;
use eframe::egui::{
    CollapsingHeader, ColorImage, ComboBox, Id, Image, ImageSource, ScrollArea, Sense, Spinner,
    TextureHandle, TextureOptions, Ui, Vec2, load,
};

use crate::components::smart_sidebar::MilSymbolDragPayload;
use felrax_core::{
    map::{
        marker::MarkerMetaHandle,
        milsymbol::{
            MainIconThumbKey, MilSymbolBuilderState, MilSymbolTextState, normalize_digits,
        },
    },
    milsymbol::{
        CONTEXT_VALUES, DStandard, ECHELON_VALUES, HQ_TF_DUMMY_VALUES, LEADERSHIP_VALUES,
        MOBILITY_VALUES, MainIconRow, MilSymbol, MilSymbolOptions, SID_VALUES, STATUS_VALUES,
        TOWED_ARRAY_VALUES, TextFields, ValueText, main_icons,
    },
    util::usvg_fontdb,
};

pub struct MilSymbolBuilder {
    marker_meta: MarkerMetaHandle,
}

impl MilSymbolBuilder {
    pub fn new(marker_meta: MarkerMetaHandle) -> Self {
        Self { marker_meta }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        ui.ctx().data_mut(|d| {
            d.insert_temp(Id::new("ms_thumb_budget"), 0usize);
        });

        let mut state = self
            .marker_meta
            .read()
            .milsymbol_builder
            .clone()
            .unwrap_or_default();

        let mut changed = false;

        ui.vertical(|ui| {
            ui.set_max_width(25.0);

            ui.add_space(4.0);

            changed |= self.show_standard(ui, &mut state);
            changed |= self.show_symbol_fields(ui, &mut state);
            changed |= self.show_main_icon_picker(ui, &mut state);

            ui.add_space(8.0);
            ui.separator();

            changed |= self.show_text_amplifiers(ui, &mut state);

            ui.add_space(8.0);
            ui.separator();
        });

        let sidc = state.to_sidc();

        if changed {
            let mut meta = self.marker_meta.write();
            meta.milsymbol_builder = Some(state.clone());
            meta.sidc = Some(sidc.clone());
        }

        let label = selected_main_icon_label(&state);
        self.show_preview(ui, &sidc, &state.text, state.standard, &label);
    }

    fn show_standard(&self, ui: &mut Ui, state: &mut MilSymbolBuilderState) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Standard:");
            ComboBox::from_id_salt("ms_std")
                .selected_text(match state.standard {
                    DStandard::App6D => "APP-6D",
                    DStandard::MilStd2525D => "2525D",
                })
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut state.standard, DStandard::App6D, "APP-6D")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut state.standard, DStandard::MilStd2525D, "2525D")
                        .changed();
                });
        });
        changed
    }

    fn show_symbol_fields(&self, ui: &mut Ui, state: &mut MilSymbolBuilderState) -> bool {
        let mut changed = false;

        let sid = state.sid;
        let ss = state.symbol_set.clone();
        let status = state.status;
        let hq = state.hq_tf_dummy;
        let em = state.echelon_mobility.clone();
        let std = state.standard;

        changed |= value_combo_char_with_thumb(
            ui,
            "ms_ctx",
            "Context:",
            &mut state.context,
            CONTEXT_VALUES,
            std,
            move |v| make_preview_sidc(v, sid, &ss, status, hq, &em),
        );

        let ctx = state.context;
        let ss = state.symbol_set.clone();
        let em = state.echelon_mobility.clone();
        changed |= value_combo_char_with_thumb(
            ui,
            "ms_sid",
            "Standard identity:",
            &mut state.sid,
            SID_VALUES,
            std,
            move |v| make_preview_sidc(ctx, v, &ss, status, hq, &em),
        );

        let ctx = state.context;
        let sid = state.sid;
        let em = state.echelon_mobility.clone();
        changed |= symbol_set_combo_with_thumb(ui, &mut state.symbol_set, std, move |v| {
            make_preview_sidc(ctx, sid, v, status, hq, &em)
        });

        let ctx = state.context;
        let sid = state.sid;
        let ss = state.symbol_set.clone();
        let em = state.echelon_mobility.clone();
        changed |= value_combo_char_with_thumb(
            ui,
            "ms_status",
            "Status:",
            &mut state.status,
            STATUS_VALUES,
            std,
            move |v| make_preview_sidc(ctx, sid, &ss, v, hq, &em),
        );

        let ctx = state.context;
        let sid = state.sid;
        let ss = state.symbol_set.clone();
        let em = state.echelon_mobility.clone();
        changed |= value_combo_char_with_thumb(
            ui,
            "ms_hqtf",
            "HQ/TF/Dummy:",
            &mut state.hq_tf_dummy,
            HQ_TF_DUMMY_VALUES,
            std,
            move |v| make_preview_sidc(ctx, sid, &ss, status, v, &em),
        );

        let ctx = state.context;
        let sid = state.sid;
        let ss = state.symbol_set.clone();
        let ss2 = state.symbol_set.clone();
        let status = state.status;
        let hq = state.hq_tf_dummy;
        changed |= echelon_mobility_combo_with_thumb(
            ui,
            &mut state.echelon_mobility,
            &ss,
            std,
            move |v| make_preview_sidc(ctx, sid, &ss2, status, hq, v),
        );

        changed
    }

    fn show_main_icon_picker(&mut self, ui: &mut Ui, state: &mut MilSymbolBuilderState) -> bool {
        let mut changed = false;

        let search = state.main_icon_search.to_ascii_lowercase();
        let selected_text = selected_main_icon_label(state);

        ui.horizontal(|ui| {
            ui.label("Main icon:");
            ComboBox::from_id_salt("ms_main_icon")
                .selected_text(selected_text)
                .width(25.0)
                .show_ui(ui, |ui| {
                    let mut shown = 0usize;

                    for row in main_icons(state.standard) {
                        if row.symbol_set != state.symbol_set {
                            continue;
                        }
                        if !search.is_empty() && !row.path.to_ascii_lowercase().contains(&search) {
                            continue;
                        }

                        if shown > 300 {
                            ui.label("aEUR|too many results (refine search)");
                            break;
                        }

                        let clicked = self.main_icon_row_ui(ui, state, row);

                        if clicked {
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

    fn main_icon_row_ui(
        &mut self,
        ui: &mut Ui,
        state: &MilSymbolBuilderState,
        row: &'static MainIconRow,
    ) -> bool {
        let selected = state.main_icon_code6 == row.code6;

        let mut tex: Option<TextureHandle> = None;

        if let Some(k) = MainIconThumbKey::from_state_and_row(state, row.code6) {
            let tk = Id::new(k.texture_name());

            let cached: Option<TextureHandle> = ui.ctx().data(|d| d.get_temp(tk));

            if let Some(t) = cached {
                tex = Some(t);
            } else {
                let budget_key = Id::new("ms_thumb_budget");
                let used: usize = ui.ctx().data(|d| d.get_temp(budget_key).unwrap_or(0usize));

                if used < 4 {
                    let sidc = k.sidc();
                    let opts = MilSymbolOptions {
                        size: 32.0,
                        standard: k.getStandard(),
                        text_fields: TextFields::default(),
                        ..Default::default()
                    };
                    let sym = MilSymbol::with_options(&sidc, opts);
                    let img = rasterize_svg(sym.as_svg(), 32, 32).unwrap_or_else(|| {
                        ColorImage::from_rgba_unmultiplied([32, 32], &[0u8; 32 * 32 * 4])
                    });
                    let t = ui
                        .ctx()
                        .load_texture(k.texture_name(), img, TextureOptions::LINEAR);
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(tk, t.clone());
                        let u: usize = d.get_temp(budget_key).unwrap_or(0);
                        d.insert_temp(budget_key, u + 1);
                    });
                    tex = Some(t);
                    ui.ctx().request_repaint();
                } else {
                    ui.ctx().request_repaint();
                }
            }
        }

        let resp = ui.horizontal(|ui| {
            let rect = ui
                .allocate_exact_size(Vec2::new(32.0, 32.0), Sense::hover())
                .0;
            if let Some(t) = tex.as_ref() {
                ui.put(
                    rect,
                    Image::new(ImageSource::Texture(load::SizedTexture::new(
                        t.id(),
                        Vec2::new(32.0, 32.0),
                    ))),
                );
            } else {
                ui.put(rect, Spinner::new());
            }
            ui.selectable_label(selected, row.path)
        });

        resp.inner.clicked()
    }

    fn show_text_amplifiers(&self, ui: &mut Ui, state: &mut MilSymbolBuilderState) -> bool {
        let mut changed = false;

        CollapsingHeader::new("Text amplifiers")
            .default_open(true)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("ms_text_fields_scroll")
                    .max_height(260.0)
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            let text_state = &mut state.text;
                            changed |= label_input!(
                                ui,
                                "ms_text.quantity",
                                "Quantity",
                                &mut text_state.quantity
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.reinforced_reduced",
                                "Reinforced/Reduced",
                                &mut text_state.reinforced_reduced
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.staff_comments",
                                "Staff comments",
                                &mut text_state.staff_comments
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.additional_information",
                                "Additional information",
                                &mut text_state.additional_information
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.evaluation_rating",
                                "Evaluation rating",
                                &mut text_state.evaluation_rating
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.combat_effectiveness",
                                "Combat effectiveness",
                                &mut text_state.combat_effectiveness
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.signature_equipment",
                                "Signature equipment",
                                &mut text_state.signature_equipment
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.higher_formation",
                                "Higher formation",
                                &mut text_state.higher_formation
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.hostile",
                                "Hostile",
                                &mut text_state.hostile
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.iff_sif",
                                "IFF/SIF",
                                &mut text_state.iff_sif
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.sigint",
                                "SIGINT",
                                &mut text_state.sigint
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.unique_designation",
                                "Unique designation",
                                &mut text_state.unique_designation
                            );
                            changed |=
                                label_input!(ui, "ms_text.type", "Type", &mut text_state.type_);
                            changed |= label_input!(ui, "ms_text.dtg", "DTG", &mut text_state.dtg);
                            changed |= label_input!(
                                ui,
                                "ms_text.altitude_depth",
                                "Altitude/Depth",
                                &mut text_state.altitude_depth
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.location",
                                "Location",
                                &mut text_state.location
                            );
                            changed |=
                                label_input!(ui, "ms_text.speed", "Speed", &mut text_state.speed);
                            changed |= label_input!(
                                ui,
                                "ms_text.special_headquarters",
                                "Special HQ",
                                &mut text_state.special_headquarters
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.platform_type",
                                "Platform type",
                                &mut text_state.platform_type
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.equipment_teardown_time",
                                "Equipment teardown time",
                                &mut text_state.equipment_teardown_time
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.common_identifier",
                                "Common identifier",
                                &mut text_state.common_identifier
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.auxiliary_equipment_indicator",
                                "Aux equipment indicator",
                                &mut text_state.auxiliary_equipment_indicator
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.headquarters_element",
                                "HQ element",
                                &mut text_state.headquarters_element
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.installation_composition",
                                "Installation composition",
                                &mut text_state.installation_composition
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.guarded_unit",
                                "Guarded unit",
                                &mut text_state.guarded_unit
                            );
                            changed |= label_input!(
                                ui,
                                "ms_text.special_designator",
                                "Special designator",
                                &mut text_state.special_designator
                            );
                        });
                    });
            });

        changed
    }

    fn show_preview(
        &self,
        ui: &mut Ui,
        sidc: &str,
        text_state: &MilSymbolTextState,
        standard: DStandard,
        label: &str,
    ) {
        #[cfg(not(target_os = "android"))]
        let symbol_size = 64.0;
        #[cfg(target_os = "android")]
        let symbol_size = 128.0;

        let opts = MilSymbolOptions {
            size: symbol_size,
            standard,
            font_color: "white".to_string(),
            text_fields: TextFields::from(text_state),
            ..Default::default()
        };

        let symbol = MilSymbol::with_options(sidc, opts);

        let svg_markup = symbol
            .as_svg()
            .replace(r#"fill="black""#, r#"fill="white""#);
        let pixel_width = symbol.width().ceil() as u32;
        let pixel_height = symbol.height().ceil() as u32;

        if pixel_width == 0 || pixel_height == 0 {
            return;
        }

        let Some(color_image) = rasterize_svg(&svg_markup, pixel_width, pixel_height) else {
            return;
        };

        let texture_handle =
            ui.ctx()
                .load_texture("milsym_preview", color_image, TextureOptions::LINEAR);

        let pixels_per_point = ui.ctx().pixels_per_point();
        #[cfg(target_os = "android")]
        let max_preview_height_px = 220.0_f32;
        #[cfg(not(target_os = "android"))]
        let max_preview_height_px = 120.0_f32;

        let preview_scale = (max_preview_height_px / (pixel_height as f32)).min(1.0);
        let display_size = Vec2::new(
            pixel_width as f32 * preview_scale / pixels_per_point,
            pixel_height as f32 * preview_scale / pixels_per_point,
        );

        let payload = MilSymbolDragPayload {
            sidc: sidc.to_string(),
            label: label.to_string(),
        };

        ui.dnd_drag_source(Id::new("milsym_preview_drag"), payload, |ui| {
            ui.add(Image::new(ImageSource::Texture(load::SizedTexture::new(
                texture_handle.id(),
                display_size,
            ))));
            ui.small("aSz Drag to sidebar");
        });
    }
}

fn selected_main_icon_label(state: &MilSymbolBuilderState) -> String {
    for row in main_icons(state.standard) {
        if row.symbol_set == state.symbol_set && row.code6 == state.main_icon_code6 {
            return row.path.to_string();
        }
    }
    state.main_icon_code6.clone()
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

fn make_preview_sidc(ctx: char, sid: char, ss: &str, status: char, hq: char, em: &str) -> String {
    format!(
        "10{}{}{}{}{}{}0000000000",
        ctx,
        sid,
        normalize_digits(ss, 2),
        status,
        hq,
        normalize_digits(em, 2),
    )
}

fn thumb_for_sidc(ui: &mut Ui, sidc: &str, standard: DStandard) -> Option<TextureHandle> {
    let cache_id = Id::new(sidc);
    let budget_key = Id::new("ms_thumb_budget");

    if let Some(t) = ui.ctx().data(|d| d.get_temp::<TextureHandle>(cache_id)) {
        return Some(t);
    }

    let used: usize = ui.ctx().data(|d| d.get_temp(budget_key).unwrap_or(0usize));
    if used >= 8 {
        ui.ctx().request_repaint();
        return None;
    }

    let opts = MilSymbolOptions {
        size: 32.0,
        standard,
        text_fields: TextFields::default(),
        ..Default::default()
    };
    let sym = MilSymbol::with_options(sidc, opts);
    let img = rasterize_svg(sym.as_svg(), 32, 32)
        .unwrap_or_else(|| ColorImage::from_rgba_unmultiplied([32, 32], &[0u8; 32 * 32 * 4]));
    let t = ui
        .ctx()
        .load_texture(format!("ms_thumb:{}", sidc), img, TextureOptions::LINEAR);

    ui.ctx().data_mut(|d| {
        d.insert_temp(cache_id, t.clone());
        let u: usize = d.get_temp(budget_key).unwrap_or(0);
        d.insert_temp(budget_key, u + 1);
    });
    ui.ctx().request_repaint();
    Some(t)
}

fn value_combo_char_with_thumb(
    ui: &mut Ui,
    id_salt: &str,
    label_text: &str,
    current: &mut char,
    variants: &[ValueText],
    standard: DStandard,
    sidc_for: impl Fn(char) -> String,
) -> bool {
    let mut changed = false;

    let selected_text = variants
        .iter()
        .find(|v| v.value.chars().next() == Some(*current))
        .map(|v| v.text)
        .unwrap_or("Unknown");

    ui.horizontal(|ui| {
        ui.label(label_text);
        ComboBox::from_id_salt(id_salt)
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                for v in variants {
                    let Some(ch) = v.value.chars().next() else {
                        continue;
                    };
                    let sidc = sidc_for(ch);
                    let thumb = thumb_for_sidc(ui, &sidc, standard);
                    let resp = ui.horizontal(|ui| {
                        let rect = ui
                            .allocate_exact_size(Vec2::new(32.0, 32.0), Sense::hover())
                            .0;
                        if let Some(t) = thumb.as_ref() {
                            ui.put(
                                rect,
                                Image::new(ImageSource::Texture(load::SizedTexture::new(
                                    t.id(),
                                    Vec2::new(32.0, 32.0),
                                ))),
                            );
                        } else {
                            ui.put(rect, Spinner::new());
                        }
                        ui.selectable_label(*current == ch, v.text)
                    });
                    if resp.inner.clicked() {
                        *current = ch;
                        changed = true;
                    }
                }
            });
    });

    changed
}

fn symbol_set_combo_with_thumb(
    ui: &mut Ui,
    symbol_set: &mut String,
    standard: DStandard,
    sidc_for: impl Fn(&str) -> String,
) -> bool {
    let mut changed = false;

    let app6d: &[(&str, &str)] = &[
        ("01", "Air"),
        ("02", "Air missile"),
        ("05", "Space"),
        ("10", "Land unit"),
        ("11", "Land civilian unit/Organization"),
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
        ("11", "Land civilian unit/Organization"),
        ("15", "Land equipment"),
        ("20", "Land installations"),
        ("25", "Control measure"),
        ("30", "Sea surface"),
        ("35", "Sea subsurface"),
        ("36", "Mine warfare"),
        ("40", "Activity/Event"),
        ("50", "Signals Intelligence Space"),
        ("51", "Signals Intelligence Air"),
        ("52", "Signals Intelligence Land"),
        ("53", "Signals Intelligence Surface"),
        ("54", "Signals Intelligence Subsurface"),
        ("60", "Cyberspace"),
    ];

    let all = match standard {
        DStandard::App6D => app6d,
        DStandard::MilStd2525D => m2525d,
    };

    let current = symbol_set.clone();
    let selected_text = all
        .iter()
        .find(|(code, _)| *code == current.as_str())
        .map(|(_, name)| *name)
        .unwrap_or(current.as_str());

    ui.horizontal(|ui| {
        ui.label("Symbol set:");
        ComboBox::from_id_salt("ms_symbolset")
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                let mut picked: Option<&str> = None;
                for (code, name) in all {
                    let sidc = sidc_for(code);
                    let thumb = thumb_for_sidc(ui, &sidc, standard);
                    let resp = ui.horizontal(|ui| {
                        let rect = ui
                            .allocate_exact_size(Vec2::new(32.0, 32.0), Sense::hover())
                            .0;
                        if let Some(t) = thumb.as_ref() {
                            ui.put(
                                rect,
                                Image::new(ImageSource::Texture(load::SizedTexture::new(
                                    t.id(),
                                    Vec2::new(32.0, 32.0),
                                ))),
                            );
                        } else {
                            ui.put(rect, Spinner::new());
                        }
                        ui.selectable_label(current.as_str() == *code, *name)
                    });
                    if resp.inner.clicked() {
                        picked = Some(code);
                    }
                }
                if let Some(code) = picked {
                    *symbol_set = code.to_string();
                    changed = true;
                    ui.close();
                }
            });
    });

    changed
}

fn echelon_mobility_combo_with_thumb(
    ui: &mut Ui,
    em: &mut String,
    symbol_set: &str,
    standard: DStandard,
    sidc_for: impl Fn(&str) -> String,
) -> bool {
    let (label, variants): (&str, &[ValueText]) = match symbol_set {
        "10" | "11" => ("Echelon:", ECHELON_VALUES),
        "15" => ("Mobility:", MOBILITY_VALUES),
        "27" => ("Leadership:", LEADERSHIP_VALUES),
        "30" | "35" => ("Towed array:", TOWED_ARRAY_VALUES),
        _ => {
            if em != "00" {
                *em = "00".to_string();
            }
            return false;
        }
    };

    let mut changed = false;
    let current = em.clone();
    let selected_text = variants
        .iter()
        .find(|v| v.value == current.as_str())
        .map(|v| v.text)
        .unwrap_or("Unspecified");

    ui.horizontal(|ui| {
        ui.label(label);
        ComboBox::from_id_salt("ms_em")
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                for v in variants {
                    let sidc = sidc_for(v.value);
                    let thumb = thumb_for_sidc(ui, &sidc, standard);
                    let resp = ui.horizontal(|ui| {
                        let rect = ui
                            .allocate_exact_size(Vec2::new(32.0, 32.0), Sense::hover())
                            .0;
                        if let Some(t) = thumb.as_ref() {
                            ui.put(
                                rect,
                                Image::new(ImageSource::Texture(load::SizedTexture::new(
                                    t.id(),
                                    Vec2::new(32.0, 32.0),
                                ))),
                            );
                        } else {
                            ui.put(rect, Spinner::new());
                        }
                        ui.selectable_label(current.as_str() == v.value, v.text)
                    });
                    if resp.inner.clicked() {
                        *em = v.value.to_string();
                        changed = true;
                    }
                }
            });
    });

    changed
}
