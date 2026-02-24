use std::collections::{HashMap, VecDeque};

use crate::label_input;
use crate::{overlay::marker::MarkerMetaHandle, util::usvg_fontdb};
use eframe::egui::{
    CollapsingHeader, ColorImage, ComboBox, Id, Image, ImageSource, ScrollArea, Sense, Spinner,
    TextureHandle, TextureOptions, Ui, Vec2, load,
};

use felrax_core::milsymbol::{
    CONTEXT_VALUES, DStandard, ECHELON_VALUES, HQ_TF_DUMMY_VALUES, LEADERSHIP_VALUES,
    MOBILITY_VALUES, MainIconRow, MilSymbol, MilSymbolOptions, SID_VALUES, STATUS_VALUES,
    TOWED_ARRAY_VALUES, TextFields, ValueText, main_icons,
};
use log::debug;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct MainIconThumbKey {
    standard: DStandard,
    symbol_set: [u8; 2],
    em: [u8; 2],
    code6: [u8; 6],
    context: char,
    sid: char,
    status: char,
    hq_tf_dummy: char,
}

impl MainIconThumbKey {
    fn from_state_and_row(state: &MilSymbolBuilderState, code6: &str) -> Option<Self> {
        let ss = normalize_digits(&state.symbol_set, 2);
        let em = normalize_digits(&state.echelon_mobility, 2);
        let c6s = normalize_digits(code6, 6);

        let ssb = ss.as_bytes();
        let emb = em.as_bytes();
        let c6b = c6s.as_bytes();

        if ssb.len() != 2 || emb.len() != 2 || c6b.len() != 6 {
            return None;
        }

        Some(Self {
            standard: state.standard,
            symbol_set: [ssb[0], ssb[1]],
            em: [emb[0], emb[1]],
            code6: [c6b[0], c6b[1], c6b[2], c6b[3], c6b[4], c6b[5]],
            context: state.context,
            sid: state.sid,
            status: state.status,
            hq_tf_dummy: state.hq_tf_dummy,
        })
    }

    fn texture_name(self) -> String {
        format!(
            "ms_icon:{:?}:{}{}:{}{}{}{}:{}{}:{}{}{}{}{}{}",
            self.standard,
            self.symbol_set[0] as char,
            self.symbol_set[1] as char,
            self.context,
            self.sid,
            self.status,
            self.hq_tf_dummy,
            self.em[0] as char,
            self.em[1] as char,
            self.code6[0] as char,
            self.code6[1] as char,
            self.code6[2] as char,
            self.code6[3] as char,
            self.code6[4] as char,
            self.code6[5] as char,
        )
    }

    fn sidc(self) -> String {
        let mut s = String::with_capacity(20);
        s.push_str("10");
        s.push(self.context);
        s.push(self.sid);
        s.push(self.symbol_set[0] as char);
        s.push(self.symbol_set[1] as char);
        s.push(self.status);
        s.push(self.hq_tf_dummy);
        s.push(self.em[0] as char);
        s.push(self.em[1] as char);
        s.push(self.code6[0] as char);
        s.push(self.code6[1] as char);
        s.push(self.code6[2] as char);
        s.push(self.code6[3] as char);
        s.push(self.code6[4] as char);
        s.push(self.code6[5] as char);
        s.push_str("0000");
        s
    }
}

enum ThumbState {
    Ready(TextureHandle),
    Pending,
}

#[derive(Debug, Clone)]
pub struct MilSymbolTextState {
    pub quantity: String,
    pub reinforced_reduced: String,
    pub staff_comments: String,
    pub additional_information: String,
    pub evaluation_rating: String,
    pub combat_effectiveness: String,
    pub signature_equipment: String,
    pub higher_formation: String,
    pub hostile: String,
    pub iff_sif: String,
    pub sigint: String,
    pub unique_designation: String,
    pub type_: String,
    pub dtg: String,
    pub altitude_depth: String,
    pub location: String,
    pub speed: String,
    pub special_headquarters: String,
    pub platform_type: String,
    pub equipment_teardown_time: String,
    pub common_identifier: String,
    pub auxiliary_equipment_indicator: String,
    pub headquarters_element: String,
    pub installation_composition: String,
    pub guarded_unit: String,
    pub special_designator: String,
}

impl Default for MilSymbolTextState {
    fn default() -> Self {
        Self {
            quantity: String::new(),
            reinforced_reduced: String::new(),
            staff_comments: String::new(),
            additional_information: String::new(),
            evaluation_rating: String::new(),
            combat_effectiveness: String::new(),
            signature_equipment: String::new(),
            higher_formation: String::new(),
            hostile: String::new(),
            iff_sif: String::new(),
            sigint: String::new(),
            unique_designation: String::new(),
            type_: String::new(),
            dtg: String::new(),
            altitude_depth: String::new(),
            location: String::new(),
            speed: String::new(),
            special_headquarters: String::new(),
            platform_type: String::new(),
            equipment_teardown_time: String::new(),
            common_identifier: String::new(),
            auxiliary_equipment_indicator: String::new(),
            headquarters_element: String::new(),
            installation_composition: String::new(),
            guarded_unit: String::new(),
            special_designator: String::new(),
        }
    }
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

impl From<&MilSymbolTextState> for TextFields {
    fn from(text_state: &MilSymbolTextState) -> Self {
        Self {
            quantity: non_empty(&text_state.quantity),
            reinforced_reduced: non_empty(&text_state.reinforced_reduced),
            staff_comments: non_empty(&text_state.staff_comments),
            additional_information: non_empty(&text_state.additional_information),
            evaluation_rating: non_empty(&text_state.evaluation_rating),
            combat_effectiveness: non_empty(&text_state.combat_effectiveness),
            signature_equipment: non_empty(&text_state.signature_equipment),
            higher_formation: non_empty(&text_state.higher_formation),
            hostile: non_empty(&text_state.hostile),
            iff_sif: non_empty(&text_state.iff_sif),
            sigint: non_empty(&text_state.sigint),
            unique_designation: non_empty(&text_state.unique_designation),
            type_: non_empty(&text_state.type_),
            dtg: non_empty(&text_state.dtg),
            altitude_depth: non_empty(&text_state.altitude_depth),
            location: non_empty(&text_state.location),
            speed: non_empty(&text_state.speed),
            special_headquarters: non_empty(&text_state.special_headquarters),
            platform_type: non_empty(&text_state.platform_type),
            equipment_teardown_time: non_empty(&text_state.equipment_teardown_time),
            common_identifier: non_empty(&text_state.common_identifier),
            auxiliary_equipment_indicator: non_empty(&text_state.auxiliary_equipment_indicator),
            headquarters_element: non_empty(&text_state.headquarters_element),
            installation_composition: non_empty(&text_state.installation_composition),
            guarded_unit: non_empty(&text_state.guarded_unit),
            special_designator: non_empty(&text_state.special_designator),
        }
    }
}

#[derive(Debug, Clone)]
pub struct MilSymbolBuilderState {
    pub standard: DStandard,
    pub context: char,
    pub sid: char,
    pub symbol_set: String,
    pub status: char,
    pub hq_tf_dummy: char,
    pub echelon_mobility: String,
    pub main_icon_search: String,
    pub main_icon_code6: String,

    pub text: MilSymbolTextState,
}

impl Default for MilSymbolBuilderState {
    fn default() -> Self {
        Self {
            standard: DStandard::App6D,

            context: '0',
            sid: '3',
            symbol_set: "10".to_string(),
            status: '0',
            hq_tf_dummy: '0',
            echelon_mobility: "00".to_string(),

            main_icon_search: String::new(),
            main_icon_code6: "000000".to_string(),

            text: MilSymbolTextState::default(),
        }
    }
}

impl MilSymbolBuilderState {
    pub fn to_sidc(&self) -> String {
        // 20-digit numeric SIDC (APP-6D / MIL-STD-2525D):
        // [0..2]   version          "10"
        // [2]      context          '0'=Reality, '1'=Exercise, '2'=Simulation
        // [3]      standard id      '0'..'6'
        // [4..6]   symbol set       "01","10","35", etc.
        // [6]      status           '0'..'5'
        // [7]      HQ/TF/Dummy      '0'..'7'
        // [8..10]  echelon/mobility "00","11","31", etc.
        // [10..20] function ID      (entity 6 digits + modifier1 2 digits + modifier2 2 digits)
        let version = "10";

        let symbol_set = normalize_digits(&self.symbol_set, 2);
        let em = normalize_digits(&self.echelon_mobility, 2);
        let code6 = normalize_digits(&self.main_icon_code6, 6);
        let func10 = format!("{code6}0000");

        format!(
            "{version}{ctx}{sid}{ss}{status}{hq}{em}{func10}",
            ctx = self.context,
            sid = self.sid,
            ss = symbol_set,
            status = self.status,
            hq = self.hq_tf_dummy,
            em = em,
        )
    }
}

fn normalize_digits(input: &str, width: usize) -> String {
    let mut s: String = input.chars().filter(|c| c.is_ascii_digit()).collect();
    while s.len() < width {
        s.push('0');
    }
    s.truncate(width);
    s
}

pub struct MilSymbolBuilder {
    marker_meta: MarkerMetaHandle,
    main_icon_cache: HashMap<String, ThumbState>,
    main_icon_queue: VecDeque<MainIconThumbKey>,
}

impl MilSymbolBuilder {
    pub fn new(marker_meta: MarkerMetaHandle) -> Self {
        Self {
            marker_meta,
            main_icon_cache: HashMap::new(),
            main_icon_queue: VecDeque::new(),
        }
    }

    fn enqueue_thumb(&mut self, key: MainIconThumbKey) {
        let tk = key.texture_name();
        if self.main_icon_cache.contains_key(&tk) {
            return;
        }
        // mark pending by texture name and push full key to queue
        self.main_icon_cache.insert(tk.clone(), ThumbState::Pending);
        self.main_icon_queue.push_back(key);
    }
    fn pump_thumbnails(&mut self, ui: &Ui, budget: usize) {
        for _ in 0..budget {
            let Some(key) = self.main_icon_queue.pop_front() else {
                break;
            };

            let tk = key.texture_name();
            debug!("pump_thumbnails: popped key {}", tk);

            // ensure it's still pending before we do expensive work
            match self.main_icon_cache.get(&tk) {
                Some(ThumbState::Pending) => {}
                Some(ThumbState::Ready(_)) => {
                    debug!("pump_thumbnails: key already ready {}", tk);
                    continue;
                }
                None => {
                    debug!("pump_thumbnails: unexpected missing cache entry for {}", tk);
                    // re-insert as pending and continue
                    self.main_icon_cache.insert(tk.clone(), ThumbState::Pending);
                }
            }

            let sidc = key.sidc();
            debug!("pump_thumbnails: generating symbol for SIDC {}", sidc);

            let opts = MilSymbolOptions {
                size: 32.0,
                standard: key.standard,
                text_fields: TextFields::default(),
                ..Default::default()
            };

            let sym = MilSymbol::with_options(&sidc, opts);
            let svg_markup = sym.as_svg();

            let img_opt = rasterize_svg(svg_markup, 32, 32);
            if img_opt.is_none() {
                debug!("pump_thumbnails: rasterize_svg returned None for {}", tk);
                let blank = ColorImage::from_rgba_unmultiplied([32, 32], &[0u8; 32 * 32 * 4]);
                let tex = ui
                    .ctx()
                    .load_texture(tk.clone(), blank, TextureOptions::LINEAR);
                self.main_icon_cache
                    .insert(tk.clone(), ThumbState::Ready(tex));
                debug!("pump_thumbnails: inserted blank Ready for {}", tk);
                // force repaint so UI updates to the new Ready state
                ui.ctx().request_repaint();
                continue;
            }
            let img = img_opt.unwrap();

            debug!("pump_thumbnails: uploading texture {}", tk);
            let tex = ui
                .ctx()
                .load_texture(tk.clone(), img, TextureOptions::LINEAR);

            self.main_icon_cache
                .insert(tk.clone(), ThumbState::Ready(tex));
            debug!("pump_thumbnails: inserted Ready for {}", tk);

            // force a repaint so rows see the Ready texture immediately
            ui.ctx().request_repaint();

            let ready_count = self
                .main_icon_cache
                .iter()
                .filter(|(_, v)| matches!(v, ThumbState::Ready(_)))
                .count();
            debug!("pump_thumbnails: ready_count={}", ready_count);
        }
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
            ui.heading("MilSymbol Builder");
            ui.add_space(4.0);

            changed |= self.show_standard(ui, &mut state);
            changed |= self.show_numeric_fields(ui, &mut state);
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

        self.show_preview(ui, &sidc, &state.text, state.standard);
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

    fn show_numeric_fields(&self, ui: &mut Ui, state: &mut MilSymbolBuilderState) -> bool {
        let mut changed = false;

        let sid = state.sid;
        let ctx = state.context;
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
                .width(400.0)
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
                            ui.label("…too many results (refine search)");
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

            ui.label("Search:");
            changed |= ui
                .text_edit_singleline(&mut state.main_icon_search)
                .changed();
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
                        standard: k.standard,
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

        // Replace black fill with white for dark UI backgrounds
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

        ui.add(Image::new(ImageSource::Texture(load::SizedTexture::new(
            texture_handle.id(),
            display_size,
        ))));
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

fn value_combo_char(
    ui: &mut Ui,
    id_salt: &str,
    label_text: &str,
    current: &mut char,
    variants: &[ValueText],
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
                    if ui.selectable_value(current, ch, v.text).changed() {
                        changed = true;
                    }
                }
            });
    });

    changed
}

fn symbol_set_combo(ui: &mut Ui, symbol_set: &mut String, standard: DStandard) -> bool {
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
        ("50", "Signals Intelligence – Space"),
        ("51", "Signals Intelligence – Air"),
        ("52", "Signals Intelligence – Land"),
        ("53", "Signals Intelligence – Surface"),
        ("54", "Signals Intelligence – Subsurface"),
        ("60", "Cyberspace"),
    ];

    let all = match standard {
        DStandard::App6D => app6d,
        DStandard::MilStd2525D => m2525d,
    };

    let current_symbol_set = symbol_set.clone();
    let selected_text = all
        .iter()
        .find(|(code, _)| *code == current_symbol_set.as_str())
        .map(|(_, name)| *name)
        .unwrap_or(current_symbol_set.as_str());

    ui.horizontal(|ui| {
        ui.label("Symbol set:");
        ComboBox::from_id_salt("ms_symbolset")
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                let mut picked: Option<&str> = None;

                for (code, name) in all {
                    if ui
                        .selectable_label(current_symbol_set.as_str() == *code, *name)
                        .clicked()
                    {
                        picked = Some(*code);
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

fn echelon_mobility_combo(ui: &mut Ui, em: &mut String, symbol_set: &str) -> bool {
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
                    if ui
                        .selectable_label(current.as_str() == v.value, v.text)
                        .clicked()
                    {
                        *em = v.value.to_string();
                        changed = true;
                    }
                }
            });
    });

    changed
}

fn rasterize_svg(svg_markup: &str, pixel_width: u32, pixel_height: u32) -> Option<ColorImage> {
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
        ("50", "Signals Intelligence – Space"),
        ("51", "Signals Intelligence – Air"),
        ("52", "Signals Intelligence – Land"),
        ("53", "Signals Intelligence – Surface"),
        ("54", "Signals Intelligence – Subsurface"),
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
