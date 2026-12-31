use crate::milsymbol::text_field_is_shown;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Default)]
pub struct TextFields {
    pub quantity: Option<String>,
    pub reinforced_reduced: Option<String>,
    pub staff_comments: Option<String>,
    pub additional_information: Option<String>,
    pub evaluation_rating: Option<String>,
    pub combat_effectiveness: Option<String>,
    pub signature_equipment: Option<String>,
    pub higher_formation: Option<String>,
    pub iff_sif: Option<String>,
    pub sigint_mobility: Option<String>,
    pub unique_designation: Option<String>,
    pub type_: Option<String>,
    pub dtg: Option<String>,
    pub dtg_period: Option<String>,
    pub altitude_depth: Option<String>,
    pub location: Option<String>,
    pub speed: Option<String>,
    pub special_headquarters: Option<String>,
    pub engagement_bar_text: Option<String>,
    pub unlisted_point_information: Option<String>,
    pub boundary_unique_identifier: Option<String>,
    pub controlling_headquarters: Option<String>,
    pub platform_type: Option<String>,
    pub equipment_teardown_time: Option<String>,
    pub common_identifier: Option<String>,
    pub installation_capacity: Option<String>,
    pub network_identifier: Option<String>,
    pub headquarters_element: Option<String>,
    pub installation_composition: Option<String>,
    pub guarded_unit: Option<String>,
    pub special_designator: Option<String>,
    pub target_number: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, Default)]
pub struct MilSymbolTextState {
    pub quantity: String,
    pub reinforced_reduced: String,
    pub staff_comments: String,
    pub additional_information: String,
    pub evaluation_rating: String,
    pub combat_effectiveness: String,
    pub signature_equipment: String,
    pub higher_formation: String,
    pub iff_sif: String,
    pub sigint_mobility: String,
    pub unique_designation: String,
    pub type_: String,
    pub dtg: String,
    pub dtg_period: String,
    pub altitude_depth: String,
    pub location: String,
    pub speed: String,
    pub special_headquarters: String,
    pub engagement_bar_text: String,
    pub unlisted_point_information: String,
    pub boundary_unique_identifier: String,
    pub controlling_headquarters: String,
    pub platform_type: String,
    pub equipment_teardown_time: String,
    pub common_identifier: String,
    pub installation_capacity: String,
    pub network_identifier: String,
    pub headquarters_element: String,
    pub installation_composition: String,
    pub guarded_unit: String,
    pub special_designator: String,
    #[serde(default)]
    pub target_number: String,
    #[serde(default)]
    pub extra_fields: BTreeMap<String, String>,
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
            iff_sif: non_empty(&text_state.iff_sif),
            sigint_mobility: non_empty(&text_state.sigint_mobility),
            unique_designation: non_empty(&text_state.unique_designation),
            type_: non_empty(&text_state.type_),
            dtg: non_empty(&text_state.dtg),
            dtg_period: non_empty(&text_state.dtg_period),
            altitude_depth: non_empty(&text_state.altitude_depth),
            location: non_empty(&text_state.location),
            speed: non_empty(&text_state.speed),
            special_headquarters: non_empty(&text_state.special_headquarters),
            engagement_bar_text: non_empty(&text_state.engagement_bar_text),
            unlisted_point_information: non_empty(&text_state.unlisted_point_information),
            boundary_unique_identifier: non_empty(&text_state.boundary_unique_identifier),
            controlling_headquarters: non_empty(&text_state.controlling_headquarters),
            platform_type: non_empty(&text_state.platform_type),
            equipment_teardown_time: non_empty(&text_state.equipment_teardown_time),
            common_identifier: non_empty(&text_state.common_identifier),
            installation_capacity: non_empty(&text_state.installation_capacity),
            network_identifier: non_empty(&text_state.network_identifier),
            headquarters_element: non_empty(&text_state.headquarters_element),
            installation_composition: non_empty(&text_state.installation_composition),
            guarded_unit: non_empty(&text_state.guarded_unit),
            special_designator: non_empty(&text_state.special_designator),
            target_number: non_empty(&text_state.target_number),
        }
    }
}

impl MilSymbolTextState {
    pub fn to_map(&self) -> std::collections::HashMap<String, String> {
        let mut fields = self
            .extra_fields
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<HashMap<_, _>>();

        macro_rules! insert {
            ($($name:ident),* $(,)?) => {
                $(if !self.$name.is_empty() {
                    fields.insert(stringify!($name).to_string(), self.$name.clone());
                })*
            };
        }

        insert!(
            quantity,
            reinforced_reduced,
            staff_comments,
            additional_information,
            evaluation_rating,
            combat_effectiveness,
            signature_equipment,
            higher_formation,
            iff_sif,
            sigint_mobility,
            unique_designation,
            type_,
            dtg,
            dtg_period,
            altitude_depth,
            location,
            speed,
            special_headquarters,
            engagement_bar_text,
            unlisted_point_information,
            boundary_unique_identifier,
            controlling_headquarters,
            platform_type,
            equipment_teardown_time,
            common_identifier,
            installation_capacity,
            network_identifier,
            headquarters_element,
            installation_composition,
            guarded_unit,
            special_designator,
            target_number,
        );

        fields
    }

    pub fn from_map(fields: &HashMap<String, String>) -> Self {
        let mut state = Self::default();

        macro_rules! assign {
            ($($name:ident),* $(,)?) => {
                $(if let Some(value) = fields.get(stringify!($name)) {
                    state.$name = value.clone();
                })*
            };
        }

        assign!(
            quantity,
            reinforced_reduced,
            staff_comments,
            additional_information,
            evaluation_rating,
            combat_effectiveness,
            signature_equipment,
            higher_formation,
            iff_sif,
            sigint_mobility,
            unique_designation,
            type_,
            dtg,
            dtg_period,
            altitude_depth,
            location,
            speed,
            special_headquarters,
            engagement_bar_text,
            unlisted_point_information,
            boundary_unique_identifier,
            controlling_headquarters,
            platform_type,
            equipment_teardown_time,
            common_identifier,
            installation_capacity,
            network_identifier,
            headquarters_element,
            installation_composition,
            guarded_unit,
            special_designator,
            target_number,
        );

        state.extra_fields = fields
            .iter()
            .filter(|(key, _)| state.value_mut(key).is_none())
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();

        state
    }

    pub fn value_mut(&mut self, key: &str) -> Option<&mut String> {
        match key {
            "quantity" => Some(&mut self.quantity),
            "reinforced_reduced" => Some(&mut self.reinforced_reduced),
            "staff_comments" => Some(&mut self.staff_comments),
            "additional_information" => Some(&mut self.additional_information),
            "evaluation_rating" => Some(&mut self.evaluation_rating),
            "combat_effectiveness" => Some(&mut self.combat_effectiveness),
            "signature_equipment" => Some(&mut self.signature_equipment),
            "higher_formation" => Some(&mut self.higher_formation),
            "iff_sif" => Some(&mut self.iff_sif),
            "sigint_mobility" => Some(&mut self.sigint_mobility),
            "unique_designation" => Some(&mut self.unique_designation),
            "type_" => Some(&mut self.type_),
            "dtg" => Some(&mut self.dtg),
            "dtg_period" => Some(&mut self.dtg_period),
            "altitude_depth" => Some(&mut self.altitude_depth),
            "location" => Some(&mut self.location),
            "speed" => Some(&mut self.speed),
            "special_headquarters" => Some(&mut self.special_headquarters),
            "engagement_bar_text" => Some(&mut self.engagement_bar_text),
            "unlisted_point_information" => Some(&mut self.unlisted_point_information),
            "boundary_unique_identifier" => Some(&mut self.boundary_unique_identifier),
            "controlling_headquarters" => Some(&mut self.controlling_headquarters),
            "platform_type" => Some(&mut self.platform_type),
            "equipment_teardown_time" => Some(&mut self.equipment_teardown_time),
            "common_identifier" => Some(&mut self.common_identifier),
            "installation_capacity" => Some(&mut self.installation_capacity),
            "network_identifier" => Some(&mut self.network_identifier),
            "headquarters_element" => Some(&mut self.headquarters_element),
            "installation_composition" => Some(&mut self.installation_composition),
            "guarded_unit" => Some(&mut self.guarded_unit),
            "special_designator" => Some(&mut self.special_designator),
            "target_number" => Some(&mut self.target_number),
            _ => None,
        }
    }
}

impl TextFields {
    pub fn from_map(fields: &std::collections::HashMap<String, String>) -> Self {
        let get = |name: &str| fields.get(name).filter(|value| !value.is_empty()).cloned();

        Self {
            quantity: get("quantity"),
            reinforced_reduced: get("reinforced_reduced"),
            staff_comments: get("staff_comments"),
            additional_information: get("additional_information"),
            evaluation_rating: get("evaluation_rating"),
            combat_effectiveness: get("combat_effectiveness"),
            signature_equipment: get("signature_equipment"),
            higher_formation: get("higher_formation"),
            iff_sif: get("iff_sif"),
            sigint_mobility: get("sigint_mobility"),
            unique_designation: get("unique_designation"),
            type_: get("type_"),
            dtg: get("dtg"),
            dtg_period: get("dtg_period"),
            altitude_depth: get("altitude_depth"),
            location: get("location"),
            speed: get("speed"),
            special_headquarters: get("special_headquarters"),
            engagement_bar_text: get("engagement_bar_text"),
            unlisted_point_information: get("unlisted_point_information"),
            boundary_unique_identifier: get("boundary_unique_identifier"),
            controlling_headquarters: get("controlling_headquarters"),
            platform_type: get("platform_type"),
            equipment_teardown_time: get("equipment_teardown_time"),
            common_identifier: get("common_identifier"),
            installation_capacity: get("installation_capacity"),
            network_identifier: get("network_identifier"),
            headquarters_element: get("headquarters_element"),
            installation_composition: get("installation_composition"),
            guarded_unit: get("guarded_unit"),
            special_designator: get("special_designator"),
            target_number: get("target_number"),
        }
    }
}

fn draws_target_number(sidc: &str) -> bool {
    let (Some(symbol_set), Some(code6)) = (sidc.get(4..6), sidc.get(10..16)) else {
        return false;
    };
    text_field_is_shown(symbol_set, code6, "AP")
}

pub fn symbol_name<'a>(sidc: &str, fields: &'a HashMap<String, String>) -> Option<&'a str> {
    let mut keys = ["unique_designation", "target_number"];
    if draws_target_number(sidc) {
        keys.reverse();
    }
    keys.into_iter()
        .filter_map(|key| fields.get(key))
        .map(String::as_str)
        .find(|value| !value.trim().is_empty())
}
