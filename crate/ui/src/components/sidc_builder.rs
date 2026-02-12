use crate::overlay::marker::MarkerMetaHandle;
use eframe::egui::{ComboBox, Ui};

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

#[derive(Debug, Clone)]
pub struct SidcBuilderState {
    pub affiliation: SidcAffiliation,
    pub dimension: SidcDimension,
    pub status: SidcStatus,
    pub function_id: String,
    pub headquarters: bool,
    pub task_force: bool,
    pub feint_dummy: bool,
    pub installation: bool,
    pub echelon: SidcEchelon,
}

impl Default for SidcBuilderState {
    fn default() -> Self {
        Self {
            affiliation: SidcAffiliation::Friend,
            dimension: SidcDimension::Ground,
            status: SidcStatus::Present,
            function_id: String::from("------"),
            headquarters: false,
            task_force: false,
            feint_dummy: false,
            installation: false,
            echelon: SidcEchelon::None,
        }
    }
}

impl SidcBuilderState {
    pub fn to_sidc(&self) -> String {
        let cs = 'S';
        let af = self.affiliation.code();
        let bd = self.dimension.code();
        let st = self.status.code();

        let fid: String = {
            let mut f = self.function_id.to_ascii_uppercase();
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

pub struct SidcBuilder {
    marker_meta: MarkerMetaHandle,
}

impl SidcBuilder {
    pub fn new(marker_meta: MarkerMetaHandle) -> Self {
        Self { marker_meta }
    }

    pub fn show(&self, ui: &mut Ui) {
        let mut state = self
            .marker_meta
            .read()
            .sidc_state
            .clone()
            .unwrap_or_default();
        let mut changed = false;

        ui.vertical(|ui| {
            ui.heading("Symbol Builder");
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label("Affiliation:");
                ComboBox::from_id_salt("sidc_aff")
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
                ComboBox::from_id_salt("sidc_dim")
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
                ComboBox::from_id_salt("sidc_status")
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

            ui.horizontal(|ui| {
                ui.label("Function ID:");
                if ui.text_edit_singleline(&mut state.function_id).changed() {
                    state.function_id = state
                        .function_id
                        .chars()
                        .take(6)
                        .collect::<String>()
                        .to_ascii_uppercase();
                    changed = true;
                }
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
                ComboBox::from_id_salt("sidc_ech")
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
            let sidc = state.to_sidc();
            ui.horizontal(|ui| {
                ui.label("SIDC:");
                ui.monospace(&sidc);
            });
        });

        if changed {
            let sidc = state.to_sidc();
            let mut meta = self.marker_meta.write();
            meta.sidc_state = Some(state);
            meta.sidc = Some(sidc);
        }
    }
}
