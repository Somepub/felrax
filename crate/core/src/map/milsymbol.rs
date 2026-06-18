use crate::{
    map::marker::MarkerMetaHandle,
    milsymbol::{DStandard, TextFields},
};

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
}
