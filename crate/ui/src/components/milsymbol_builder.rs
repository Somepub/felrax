use crate::label_input;
use crate::{overlay::marker::MarkerMetaHandle, util::usvg_fontdb};
use eframe::egui::{
    CollapsingHeader, ColorImage, ComboBox, Image, ImageSource, ScrollArea, TextureOptions, Ui,
    Vec2, load,
};
use felrax_core::milsymbol::{MilSymbol, MilSymbolOptions, TextFields};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidcAffiliation {
    Friend,
    Hostile,
    Neutral,
    Unknown,
    AssumedFriend,
    Suspect,
    Pending,
    Joker,
    Faker,
}

impl SidcAffiliation {
    pub const ALL: &[Self] = &[
        Self::Friend,
        Self::Hostile,
        Self::Neutral,
        Self::Unknown,
        Self::AssumedFriend,
        Self::Suspect,
        Self::Pending,
        Self::Joker,
        Self::Faker,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Friend => "Friend",
            Self::Hostile => "Hostile",
            Self::Neutral => "Neutral",
            Self::Unknown => "Unknown",
            Self::AssumedFriend => "Assumed Friend",
            Self::Suspect => "Suspect",
            Self::Pending => "Pending",
            Self::Joker => "Joker",
            Self::Faker => "Faker",
        }
    }

    pub fn code(self) -> char {
        match self {
            Self::Friend => 'F',
            Self::Hostile => 'H',
            Self::Neutral => 'N',
            Self::Unknown => 'U',
            Self::AssumedFriend => 'A',
            Self::Suspect => 'S',
            Self::Pending => 'P',
            Self::Joker => 'J',
            Self::Faker => 'K',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidcDimension {
    Air,
    Ground,
    Sea,
    Subsurface,
    SOF,
    Other,
}

impl SidcDimension {
    pub const ALL: &[Self] = &[
        Self::Air,
        Self::Ground,
        Self::Sea,
        Self::Subsurface,
        Self::SOF,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Air => "Air",
            Self::Ground => "Ground",
            Self::Sea => "Sea",
            Self::Subsurface => "Subsurface",
            Self::SOF => "SOF",
            Self::Other => "Other",
        }
    }

    pub fn code(self) -> char {
        match self {
            Self::Air => 'A',
            Self::Ground => 'G',
            Self::Sea => 'S',
            Self::Subsurface => 'U',
            Self::SOF => 'F',
            Self::Other => 'X',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidcStatus {
    Present,
    Anticipated,
    FullyCapable,
    Damaged,
    Destroyed,
    FullToCapacity,
}

impl SidcStatus {
    pub const ALL: &[Self] = &[
        Self::Present,
        Self::Anticipated,
        Self::FullyCapable,
        Self::Damaged,
        Self::Destroyed,
        Self::FullToCapacity,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Present => "Present",
            Self::Anticipated => "Anticipated",
            Self::FullyCapable => "Fully Capable",
            Self::Damaged => "Damaged",
            Self::Destroyed => "Destroyed",
            Self::FullToCapacity => "Full to Capacity",
        }
    }

    pub fn code(self) -> char {
        match self {
            Self::Present => 'P',
            Self::Anticipated => 'A',
            Self::FullyCapable => 'C',
            Self::Damaged => 'D',
            Self::Destroyed => 'X',
            Self::FullToCapacity => 'F',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidcEchelon {
    None,
    TeamCrew,
    Squad,
    Section,
    PlatoonDetachment,
    CompanyBatteryTroop,
    BattalionSquadron,
    RegimentGroup,
    Brigade,
    Division,
    CorpsMef,
    Army,
    ArmyGroupFront,
    RegionTheater,
    Command,
}

impl SidcEchelon {
    pub const ALL: &[Self] = &[
        Self::None,
        Self::TeamCrew,
        Self::Squad,
        Self::Section,
        Self::PlatoonDetachment,
        Self::CompanyBatteryTroop,
        Self::BattalionSquadron,
        Self::RegimentGroup,
        Self::Brigade,
        Self::Division,
        Self::CorpsMef,
        Self::Army,
        Self::ArmyGroupFront,
        Self::RegionTheater,
        Self::Command,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::TeamCrew => "Team/Crew",
            Self::Squad => "Squad",
            Self::Section => "Section",
            Self::PlatoonDetachment => "Platoon/Detachment",
            Self::CompanyBatteryTroop => "Company/Battery/Troop",
            Self::BattalionSquadron => "Battalion/Squadron",
            Self::RegimentGroup => "Regiment/Group",
            Self::Brigade => "Brigade",
            Self::Division => "Division",
            Self::CorpsMef => "Corps/MEF",
            Self::Army => "Army",
            Self::ArmyGroupFront => "Army Group/Front",
            Self::RegionTheater => "Region/Theater",
            Self::Command => "Command",
        }
    }

    pub fn code(self) -> char {
        match self {
            Self::None => '-',
            Self::TeamCrew => 'A',
            Self::Squad => 'B',
            Self::Section => 'C',
            Self::PlatoonDetachment => 'D',
            Self::CompanyBatteryTroop => 'E',
            Self::BattalionSquadron => 'F',
            Self::RegimentGroup => 'G',
            Self::Brigade => 'H',
            Self::Division => 'I',
            Self::CorpsMef => 'J',
            Self::Army => 'K',
            Self::ArmyGroupFront => 'L',
            Self::RegionTheater => 'M',
            Self::Command => 'N',
        }
    }
}

#[derive(Debug, Clone, Default)]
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

#[derive(Debug, Clone)]
pub struct MilSymbolBuilderState {
    pub affiliation: SidcAffiliation,
    pub dimension: SidcDimension,
    pub status: SidcStatus,
    pub symbol_code: String,
    pub headquarters: bool,
    pub task_force: bool,
    pub feint_dummy: bool,
    pub installation: bool,
    pub echelon: SidcEchelon,
    pub text: MilSymbolTextState,
}

impl Default for MilSymbolBuilderState {
    fn default() -> Self {
        Self {
            affiliation: SidcAffiliation::Friend,
            dimension: SidcDimension::Ground,
            status: SidcStatus::Present,
            symbol_code: "------".to_string(),
            headquarters: false,
            task_force: false,
            feint_dummy: false,
            installation: false,
            echelon: SidcEchelon::None,
            text: MilSymbolTextState::default(),
        }
    }
}

impl MilSymbolBuilderState {
    pub fn to_sidc(&self) -> String {
        let cs = 'S';
        let af = self.affiliation.code();
        let bd = self.dimension.code();
        let st = self.status.code();

        let fid: String = {
            let mut f = self.symbol_code.to_ascii_uppercase();
            if f.is_empty() {
                f = "------".to_string();
            }
            while f.len() < 6 {
                f.push('-');
            }
            f.truncate(6);
            f
        };

        let sm1 = if self.installation {
            'H'
        } else {
            match (self.headquarters, self.task_force, self.feint_dummy) {
                (false, false, false) => '-',
                (true, false, false) => 'A',
                (true, true, false) => 'B',
                (true, false, true) => 'C',
                (true, true, true) => 'D',
                (false, true, false) => 'E',
                (false, false, true) => 'F',
                (false, true, true) => 'G',
            }
        };

        let sm2 = self.echelon.code();

        format!("{cs}{af}{bd}{st}{fid}{sm1}{sm2}***")
    }
}

pub struct MilSymbolBuilder {
    marker_meta: MarkerMetaHandle,
}

impl MilSymbolBuilder {
    pub fn new(marker_meta: MarkerMetaHandle) -> Self {
        Self { marker_meta }
    }

    pub fn show(&self, ui: &mut Ui) {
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

            ui.horizontal(|ui| {
                ui.label("Affiliation:");
                ComboBox::from_id_salt("ms_aff")
                    .selected_text(state.affiliation.label())
                    .show_ui(ui, |ui| {
                        for &val in SidcAffiliation::ALL {
                            if ui
                                .selectable_value(&mut state.affiliation, val, val.label())
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });

            ui.horizontal(|ui| {
                ui.label("Dimension:");
                ComboBox::from_id_salt("ms_dim")
                    .selected_text(state.dimension.label())
                    .show_ui(ui, |ui| {
                        for &val in SidcDimension::ALL {
                            if ui
                                .selectable_value(&mut state.dimension, val, val.label())
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });

            ui.horizontal(|ui| {
                ui.label("Status:");
                ComboBox::from_id_salt("ms_status")
                    .selected_text(state.status.label())
                    .show_ui(ui, |ui| {
                        for &val in SidcStatus::ALL {
                            if ui
                                .selectable_value(&mut state.status, val, val.label())
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });

            ui.add_space(4.0);
            ui.label("Modifiers:");

            ui.horizontal(|ui| {
                if ui.checkbox(&mut state.headquarters, "HQ").changed() {
                    changed = true;
                }
                if ui.checkbox(&mut state.task_force, "Task Force").changed() {
                    changed = true;
                }
                if ui.checkbox(&mut state.feint_dummy, "Feint/Dummy").changed() {
                    changed = true;
                }
                if ui
                    .checkbox(&mut state.installation, "Installation")
                    .changed()
                {
                    changed = true;
                }
            });

            ui.horizontal(|ui| {
                ui.label("Echelon:");
                ComboBox::from_id_salt("ms_ech")
                    .selected_text(state.echelon.label())
                    .show_ui(ui, |ui| {
                        for &val in SidcEchelon::ALL {
                            if ui
                                .selectable_value(&mut state.echelon, val, val.label())
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });

            ui.add_space(8.0);
            ui.separator();

            CollapsingHeader::new("Text amplifiers")
                .default_open(true)
                .show(ui, |ui| {
                    let mut any = false;

                    ScrollArea::vertical()
                        .id_salt("ms_text_fields_scroll")
                        .max_height(260.0)
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                any |= label_input!(
                                    ui,
                                    "ms_text.quantity",
                                    "Quantity",
                                    &mut state.text.quantity
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.reinforced_reduced",
                                    "Reinforced/Reduced",
                                    &mut state.text.reinforced_reduced
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.staff_comments",
                                    "Staff comments",
                                    &mut state.text.staff_comments
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.additional_information",
                                    "Additional information",
                                    &mut state.text.additional_information
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.evaluation_rating",
                                    "Evaluation rating",
                                    &mut state.text.evaluation_rating
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.combat_effectiveness",
                                    "Combat effectiveness",
                                    &mut state.text.combat_effectiveness
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.signature_equipment",
                                    "Signature equipment",
                                    &mut state.text.signature_equipment
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.higher_formation",
                                    "Higher formation",
                                    &mut state.text.higher_formation
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.hostile",
                                    "Hostile",
                                    &mut state.text.hostile
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.iff_sif",
                                    "IFF/SIF",
                                    &mut state.text.iff_sif
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.sigint",
                                    "SIGINT",
                                    &mut state.text.sigint
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.unique_designation",
                                    "Unique designation",
                                    &mut state.text.unique_designation
                                );
                                any |=
                                    label_input!(ui, "ms_text.type", "Type", &mut state.text.type_);
                                any |= label_input!(ui, "ms_text.dtg", "DTG", &mut state.text.dtg);
                                any |= label_input!(
                                    ui,
                                    "ms_text.altitude_depth",
                                    "Altitude/Depth",
                                    &mut state.text.altitude_depth
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.location",
                                    "Location",
                                    &mut state.text.location
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.speed",
                                    "Speed",
                                    &mut state.text.speed
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.special_headquarters",
                                    "Special HQ",
                                    &mut state.text.special_headquarters
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.platform_type",
                                    "Platform type",
                                    &mut state.text.platform_type
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.equipment_teardown_time",
                                    "Equipment teardown time",
                                    &mut state.text.equipment_teardown_time
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.common_identifier",
                                    "Common identifier",
                                    &mut state.text.common_identifier
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.auxiliary_equipment_indicator",
                                    "Aux equipment indicator",
                                    &mut state.text.auxiliary_equipment_indicator
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.headquarters_element",
                                    "HQ element",
                                    &mut state.text.headquarters_element
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.installation_composition",
                                    "Installation composition",
                                    &mut state.text.installation_composition
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.guarded_unit",
                                    "Guarded unit",
                                    &mut state.text.guarded_unit
                                );
                                any |= label_input!(
                                    ui,
                                    "ms_text.special_designator",
                                    "Special designator",
                                    &mut state.text.special_designator
                                );
                            });
                        });

                    if any {
                        changed = true;
                    }
                });

            ui.add_space(8.0);
            ui.separator();
        });

        let sidc = state.to_sidc();

        if changed {
            let mut meta = self.marker_meta.write();
            meta.milsymbol_builder = Some(state.clone());
            meta.sidc = Some(sidc.clone());
        }

        let t = &state.text;
        // TODO:: Maybe get rid all this shit clones?
        let text_fields = TextFields {
            quantity: (!t.quantity.is_empty()).then(|| t.quantity.clone()),
            reinforced_reduced: (!t.reinforced_reduced.is_empty())
                .then(|| t.reinforced_reduced.clone()),
            staff_comments: (!t.staff_comments.is_empty()).then(|| t.staff_comments.clone()),
            additional_information: (!t.additional_information.is_empty())
                .then(|| t.additional_information.clone()),
            evaluation_rating: (!t.evaluation_rating.is_empty())
                .then(|| t.evaluation_rating.clone()),
            combat_effectiveness: (!t.combat_effectiveness.is_empty())
                .then(|| t.combat_effectiveness.clone()),
            signature_equipment: (!t.signature_equipment.is_empty())
                .then(|| t.signature_equipment.clone()),
            higher_formation: (!t.higher_formation.is_empty()).then(|| t.higher_formation.clone()),
            hostile: (!t.hostile.is_empty()).then(|| t.hostile.clone()),
            iff_sif: (!t.iff_sif.is_empty()).then(|| t.iff_sif.clone()),
            sigint: (!t.sigint.is_empty()).then(|| t.sigint.clone()),
            unique_designation: (!t.unique_designation.is_empty())
                .then(|| t.unique_designation.clone()),
            type_: (!t.type_.is_empty()).then(|| t.type_.clone()),
            dtg: (!t.dtg.is_empty()).then(|| t.dtg.clone()),
            altitude_depth: (!t.altitude_depth.is_empty()).then(|| t.altitude_depth.clone()),
            location: (!t.location.is_empty()).then(|| t.location.clone()),
            speed: (!t.speed.is_empty()).then(|| t.speed.clone()),
            special_headquarters: (!t.special_headquarters.is_empty())
                .then(|| t.special_headquarters.clone()),
            platform_type: (!t.platform_type.is_empty()).then(|| t.platform_type.clone()),
            equipment_teardown_time: (!t.equipment_teardown_time.is_empty())
                .then(|| t.equipment_teardown_time.clone()),
            common_identifier: (!t.common_identifier.is_empty())
                .then(|| t.common_identifier.clone()),
            auxiliary_equipment_indicator: (!t.auxiliary_equipment_indicator.is_empty())
                .then(|| t.auxiliary_equipment_indicator.clone()),
            headquarters_element: (!t.headquarters_element.is_empty())
                .then(|| t.headquarters_element.clone()),
            installation_composition: (!t.installation_composition.is_empty())
                .then(|| t.installation_composition.clone()),
            guarded_unit: (!t.guarded_unit.is_empty()).then(|| t.guarded_unit.clone()),
            special_designator: (!t.special_designator.is_empty())
                .then(|| t.special_designator.clone()),
        };

        #[cfg(not(target_os = "android"))]
        let size = 64.0;
        #[cfg(target_os = "android")]
        let size = 128.0;

        let opts = MilSymbolOptions {
            size,
            font_color: "white".to_string(),
            text_fields,
            ..Default::default()
        };

        let sym = MilSymbol::with_options(&sidc, opts);

        let svg = sym.as_svg().replace(r#"fill="black""#, r#"fill="white""#);
        let w = sym.width().ceil() as u32;
        let h = sym.height().ceil() as u32;

        if w == 0 || h == 0 {
            return;
        }

        let mut opt = resvg::usvg::Options::default();
        opt.fontdb = usvg_fontdb();

        let Ok(tree) = resvg::usvg::Tree::from_str(&svg, &opt) else {
            return;
        };

        let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(w, h) else {
            return;
        };

        let svg_size = tree.size();
        let sx = w as f32 / svg_size.width();
        let sy = h as f32 / svg_size.height();
        let transform = resvg::tiny_skia::Transform::from_scale(sx, sy);
        resvg::render(&tree, transform, &mut pixmap.as_mut());

        let rgba: Vec<u8> = pixmap
            .pixels()
            .iter()
            .flat_map(|px| {
                let a = px.alpha();
                if a == 0 {
                    [0u8, 0u8, 0u8, 0u8]
                } else {
                    let r = ((px.red() as u16 * 255) / a as u16) as u8;
                    let g = ((px.green() as u16 * 255) / a as u16) as u8;
                    let b = ((px.blue() as u16 * 255) / a as u16) as u8;
                    [r, g, b, a]
                }
            })
            .collect();

        let color_image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);

        let tex = ui
            .ctx()
            .load_texture("milsym_preview", color_image, TextureOptions::LINEAR);

        let ppp = ui.ctx().pixels_per_point();
        #[cfg(target_os = "android")]
        let max_px = 220.0_f32;
        #[cfg(not(target_os = "android"))]
        let max_px = 120.0_f32;
        let scale = (max_px / (h as f32)).min(1.0);
        let size = Vec2::new(w as f32 * scale / ppp, h as f32 * scale / ppp);

        ui.add(Image::new(ImageSource::Texture(load::SizedTexture::new(
            tex.id(),
            size,
        ))));
    }
}
