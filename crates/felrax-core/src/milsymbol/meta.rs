//! Meta handling for the military symbol renderer.

use super::MilSymbolOptions;
use super::{Affiliation, Condition, Context, Dimension, Echelon, Leadership, Mobility, tables};
#[derive(Debug, Clone)]
pub struct SymbolMetadata {
    pub sidc: String,
    pub affiliation: Affiliation,
    pub dimension: Dimension,
    pub context: Context,
    pub base_affiliation: Affiliation,
    pub base_dimension: Dimension,
    pub civilian: bool,
    pub space: bool,
    pub activity: bool,
    pub installation: bool,
    pub headquarters: bool,
    pub task_force: bool,
    pub feint_dummy: bool,
    pub echelon: Option<Echelon>,
    pub mobility: Option<Mobility>,
    pub leadership: Option<Leadership>,
    pub condition: Option<Condition>,
    pub not_present: Option<&'static str>,
    pub frame: bool,
    pub fill: bool,
    pub dimension_unknown: bool,
    pub joker: bool,
    pub faker: bool,
    pub number_sidc: bool,
    pub function_id: String,
    pub symbol_set: String,
}

impl SymbolMetadata {
    pub(crate) fn main_icon(&self) -> Option<&'static tables::IconRow> {
        tables::lookup_icon(
            self.number_sidc,
            &self.symbol_set,
            self.function_id.get(..6)?,
        )
    }

    pub fn modifier_1(&self) -> Option<&str> {
        self.number_sidc.then(|| self.sidc.get(16..18)).flatten()
    }

    pub fn modifier_2(&self) -> Option<&str> {
        self.number_sidc.then(|| self.sidc.get(18..20)).flatten()
    }
}

pub fn is_complete_numeric_sidc(sidc: &str) -> bool {
    sidc.len() == 30 && sidc.bytes().all(|byte| byte.is_ascii_digit())
}

pub fn parse_sidc(sidc: &str, opts: &MilSymbolOptions) -> SymbolMetadata {
    let bytes = sidc.as_bytes();
    let is_num = bytes.len() >= 2 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit();
    if is_num {
        NumberSidc::new(sidc, opts).parse()
    } else {
        LetterSidc::new(sidc, opts).parse()
    }
}

trait SidcParser {
    fn raw(&self) -> &str;

    fn char_at(&self, i: usize) -> char {
        self.raw()
            .as_bytes()
            .get(i)
            .map(|&b| b as char)
            .unwrap_or('-')
    }

    fn slice_or(&self, start: usize, len: usize) -> &str {
        let s = self.raw();
        let end = (start + len).min(s.len());
        s.get(start..end).unwrap_or("")
    }

    fn parse(&self) -> SymbolMetadata;
}

struct LetterSidc {
    raw: String,
    opts: MilSymbolOptions,
}

impl LetterSidc {
    fn new(sidc: &str, opts: &MilSymbolOptions) -> Self {
        Self {
            raw: sidc.to_ascii_uppercase(),
            opts: opts.clone(),
        }
    }

    fn coding(&self) -> char {
        self.char_at(0)
    }
    fn affiliation_code(&self) -> char {
        self.char_at(1)
    }
    fn battle_dimension_code(&self) -> char {
        self.char_at(2)
    }
    fn status(&self) -> char {
        self.char_at(3)
    }
    fn symbol_modifier_1(&self) -> char {
        self.char_at(10)
    }
    fn symbol_modifier_2(&self) -> char {
        self.char_at(11)
    }

    fn func_id(&self) -> &str {
        self.raw.get(4..10).unwrap_or("------")
    }

    fn resolve_affiliation(&self) -> Affiliation {
        match self.affiliation_code() {
            'H' | 'S' | 'J' | 'K' => Affiliation::Hostile,
            'F' | 'A' | 'D' | 'M' => Affiliation::Friend,
            'N' | 'L' => Affiliation::Neutral,
            _ => Affiliation::Unknown,
        }
    }

    fn resolve_dimension(&self) -> Dimension {
        match self.battle_dimension_code() {
            'P' | 'A' => Dimension::Air,
            'G' | 'Z' | 'F' | 'X' => Dimension::Ground,
            'S' => Dimension::Sea,
            'U' => Dimension::Subsurface,
            _ => Dimension::Ground,
        }
    }

    fn resolve_context(&self) -> Context {
        if matches!(
            self.affiliation_code(),
            'G' | 'W' | 'D' | 'L' | 'M' | 'J' | 'K'
        ) {
            Context::Exercise
        } else {
            Context::Reality
        }
    }

    fn resolve_condition(&self) -> Option<Condition> {
        match self.status() {
            'C' => Some(Condition::FullyCapable),
            'D' => Some(Condition::Damaged),
            'X' => Some(Condition::Destroyed),
            'F' => Some(Condition::FullToCapacity),
            _ => None,
        }
    }

    fn resolve_echelon(&self) -> Option<Echelon> {
        match self.symbol_modifier_2() {
            'A' => Some(Echelon::TeamCrew),
            'B' if self.symbol_modifier_1() != 'H' => Some(Echelon::Squad),
            'C' => Some(Echelon::Section),
            'D' => Some(Echelon::PlatoonDetachment),
            'E' => Some(Echelon::CompanyBatteryTroop),
            'F' => Some(Echelon::BattalionSquadron),
            'G' => Some(Echelon::RegimentGroup),
            'H' => Some(Echelon::Brigade),
            'I' => Some(Echelon::Division),
            'J' => Some(Echelon::CorpsMef),
            'K' => Some(Echelon::Army),
            'L' if self.symbol_modifier_1() != 'N' => Some(Echelon::ArmyGroupFront),
            'M' => Some(Echelon::RegionTheater),
            'N' => Some(Echelon::Command),
            _ => None,
        }
    }

    fn resolve_mobility(&self) -> Option<Mobility> {
        match (self.symbol_modifier_1(), self.symbol_modifier_2()) {
            ('M', 'O') => Some(Mobility::WheeledLimited),
            ('M', 'P') => Some(Mobility::WheeledCrossCountry),
            ('M', 'Q') => Some(Mobility::Tracked),
            ('M', 'R') => Some(Mobility::WheeledAndTracked),
            ('M', 'S') => Some(Mobility::Towed),
            ('M', 'T') => Some(Mobility::Rail),
            ('M', 'U') => Some(Mobility::OverSnow),
            ('M', 'V') => Some(Mobility::Sled),
            ('M', 'W') => Some(Mobility::PackAnimals),
            ('M', 'X') => Some(Mobility::Barge),
            ('M', 'Y') => Some(Mobility::Amphibious),
            ('N', 'S') => Some(Mobility::ShortTowedArray),
            ('N', 'L') => Some(Mobility::LongTowedArray),
            _ => None,
        }
    }

    fn resolve_not_present(&self) -> Option<&'static str> {
        if !self.opts.frame {
            return None;
        }
        if matches!(self.affiliation_code(), 'P' | 'A' | 'S' | 'G' | 'M') {
            return Some("4,4");
        }
        if self.status() == 'A' {
            return Some("8,12");
        }
        None
    }

    fn apply_dimension_overrides(&self, dim: &mut Dimension, dim_unknown: &mut bool) {
        let coding = self.coding();
        let dim_ch = self.battle_dimension_code();
        let aff_ch = self.affiliation_code();
        let func_id = self.func_id();

        if coding == 'O' || coding == 'E' {
            *dim = Dimension::Ground;
        }
        if coding == 'S' && dim_ch == 'G' && func_id.starts_with('E') {
            *dim = Dimension::Sea;
        }
        if coding == 'I' && dim_ch == 'G' {
            *dim = Dimension::Sea;
        }
        if dim_ch == 'Z' || dim_ch == 'X' {
            if matches!(aff_ch, 'P' | 'U' | 'F' | 'N' | 'H' | 'A' | 'S' | 'G' | 'W') {
                *dim_unknown = true;
            }
            if matches!(aff_ch, 'F' | 'A') {
                *dim = Dimension::Sea;
            }
        }
    }

    fn apply_frame_fill_overrides(&self, frame: &mut bool, fill: &mut bool) {
        if self.coding() == 'G' {
            *frame = false;
        }
        if self.battle_dimension_code() == 'S'
            && matches!(
                self.func_id(),
                "O-----" | "ED----" | "EP----" | "EV----" | "ZM----" | "ZN----" | "ZI----"
            )
        {
            *frame = false;
        }
        if self.opts.mono_color {
            *fill = false;
        }
    }
}

impl SidcParser for LetterSidc {
    fn raw(&self) -> &str {
        &self.raw
    }

    fn parse(&self) -> SymbolMetadata {
        let base_affiliation = self.resolve_affiliation();
        let base_dimension = self.resolve_dimension();
        let mut affiliation = base_affiliation;
        let mut dimension = base_dimension;
        let mut dimension_unknown = false;

        let joker = self.affiliation_code() == 'J';
        let faker = self.affiliation_code() == 'K';
        if joker || faker {
            affiliation = Affiliation::Friend;
        }

        self.apply_dimension_overrides(&mut dimension, &mut dimension_unknown);

        let mut frame = self.opts.frame;
        let mut fill = self.opts.fill;
        self.apply_frame_fill_overrides(&mut frame, &mut fill);

        let m1 = self.symbol_modifier_1();
        let m2 = self.symbol_modifier_2();
        let dim_ch = self.battle_dimension_code();
        let func_id = self.func_id();

        let feint_dummy = matches!(m1, 'F' | 'G' | 'C' | 'D') || (m1 == 'H' && m2 == 'B');
        let mut headquarters = matches!(m1, 'A' | 'B' | 'C' | 'D');
        if dim_ch == 'G' && func_id == "UH----" {
            headquarters = true;
        }
        let task_force = matches!(m1, 'E' | 'B' | 'G' | 'D');

        let civilian = (dim_ch == 'A' && func_id.starts_with('C'))
            || (dim_ch == 'G' && func_id.starts_with("EVC"))
            || (dim_ch == 'S' && func_id.starts_with('X'));

        SymbolMetadata {
            sidc: self.raw.clone(),
            affiliation,
            dimension,
            context: self.resolve_context(),
            base_affiliation,
            base_dimension,
            civilian,
            space: dim_ch == 'P' && self.coding() != 'O',
            activity: self.coding() == 'O' && matches!(dim_ch, 'V' | 'O' | 'R'),
            installation: m1 == 'H',
            headquarters,
            task_force,
            feint_dummy,
            echelon: self.resolve_echelon(),
            mobility: self.resolve_mobility(),
            leadership: None,
            condition: self.resolve_condition(),
            not_present: self.resolve_not_present(),
            frame,
            fill,
            dimension_unknown,
            joker,
            faker,
            number_sidc: false,
            function_id: func_id.to_string(),
            symbol_set: String::new(),
        }
    }
}

struct NumberSidc {
    raw: String,
    opts: MilSymbolOptions,
}

impl NumberSidc {
    fn new(sidc: &str, opts: &MilSymbolOptions) -> Self {
        Self {
            raw: sidc.to_string(),
            opts: opts.clone(),
        }
    }

    fn coding(&self) -> char {
        self.char_at(2)
    }
    fn affiliation_code(&self) -> char {
        self.char_at(3)
    }
    fn subsector(&self) -> &str {
        self.slice_or(4, 2)
    }
    fn status(&self) -> char {
        self.char_at(6)
    }
    fn hq_tf_fd_code(&self) -> char {
        self.char_at(7)
    }

    fn frame_identifier(&self) -> char {
        self.char_at(22)
    }

    fn echelon_mobility_code(&self) -> u32 {
        self.slice_or(8, 2).parse().unwrap_or(0)
    }

    fn func_id(&self) -> &str {
        self.slice_or(10, 6)
    }

    fn resolve_affiliation(&self) -> Affiliation {
        match self.affiliation_code() {
            '0' | '1' => Affiliation::Unknown,
            '2' | '3' => Affiliation::Friend,
            '4' => Affiliation::Neutral,
            '5' | '6' => Affiliation::Hostile,
            _ => Affiliation::Unknown,
        }
    }

    fn resolve_dimension(&self) -> Dimension {
        match self.frame_identifier() {
            '1' | '2' => Dimension::Air,
            '3' | '5' | '8' | '9' => Dimension::Ground,
            '4' => Dimension::Sea,
            '6' => Dimension::LandDismountedIndividual,
            '7' => Dimension::Subsurface,
            _ => tables::symbol_set(self.subsector())
                .map(|symbol_set| symbol_set.dimension)
                .unwrap_or(Dimension::Ground),
        }
    }

    fn resolve_context(&self) -> Context {
        match self.coding() {
            '1' => Context::Exercise,
            '2' => Context::Simulation,
            _ => Context::Reality,
        }
    }

    fn resolve_condition(&self) -> Option<Condition> {
        match self.status() {
            '2' => Some(Condition::FullyCapable),
            '3' => Some(Condition::Damaged),
            '4' => Some(Condition::Destroyed),
            '5' => Some(Condition::FullToCapacity),
            _ => None,
        }
    }

    fn resolve_echelon(&self) -> Option<Echelon> {
        match self.echelon_mobility_code() {
            11 => Some(Echelon::TeamCrew),
            12 => Some(Echelon::Squad),
            13 => Some(Echelon::Section),
            14 => Some(Echelon::PlatoonDetachment),
            15 => Some(Echelon::CompanyBatteryTroop),
            16 => Some(Echelon::BattalionSquadron),
            17 => Some(Echelon::RegimentGroup),
            18 => Some(Echelon::Brigade),
            21 => Some(Echelon::Division),
            22 => Some(Echelon::CorpsMef),
            23 => Some(Echelon::Army),
            24 => Some(Echelon::ArmyGroupFront),
            25 => Some(Echelon::RegionTheater),
            26 => Some(Echelon::Command),
            _ => None,
        }
    }

    fn resolve_mobility(&self) -> Option<Mobility> {
        match self.echelon_mobility_code() {
            31 => Some(Mobility::WheeledLimited),
            32 => Some(Mobility::WheeledCrossCountry),
            33 => Some(Mobility::Tracked),
            34 => Some(Mobility::WheeledAndTracked),
            35 => Some(Mobility::Towed),
            36 => Some(Mobility::Rail),
            37 => Some(Mobility::PackAnimals),
            41 => Some(Mobility::OverSnow),
            42 => Some(Mobility::Sled),
            51 => Some(Mobility::Barge),
            52 => Some(Mobility::Amphibious),
            61 => Some(Mobility::ShortTowedArray),
            62 => Some(Mobility::LongTowedArray),
            _ => None,
        }
    }

    fn resolve_leadership(&self) -> Option<Leadership> {
        if self.subsector() != "27" {
            return None;
        }
        match self.echelon_mobility_code() {
            71 => Some(Leadership::Leader),
            _ => None,
        }
    }

    fn resolve_not_present(&self) -> Option<&'static str> {
        if matches!(self.affiliation_code(), '0' | '2' | '5') {
            return Some("4,4");
        }
        if self.status() == '1' {
            return Some("8,12");
        }
        None
    }

    fn resolve_civilian(&self) -> bool {
        if self.frame_identifier() != '0' {
            return false;
        }
        let subsec = self.subsector();
        let fid = self.func_id();
        (subsec == "01" && fid.starts_with("12"))
            || (subsec == "05" && fid.starts_with("12"))
            || subsec == "11"
            || (subsec == "15" && fid.starts_with("16"))
            || (subsec == "30" && fid.starts_with("14"))
            || (subsec == "35" && fid.starts_with("12"))
    }
}

impl SidcParser for NumberSidc {
    fn raw(&self) -> &str {
        &self.raw
    }

    fn parse(&self) -> SymbolMetadata {
        let base_affiliation = self.resolve_affiliation();
        let base_dimension = self.resolve_dimension();
        let mut affiliation = base_affiliation;

        let joker = self.affiliation_code() == '5' && self.coding() == '1';
        let faker = self.affiliation_code() == '6' && self.coding() == '1';
        if joker || faker {
            affiliation = Affiliation::Friend;
        }

        let subsec = self.subsector();
        let frame_identifier = self.frame_identifier();
        let mut frame = self.opts.frame;
        let mut fill = self.opts.fill;
        if subsec == "36" {
            fill = false;
        }
        if subsec == "25" {
            frame = false;
        }
        if frame_identifier == 'A' {
            frame = false;
        }
        if self.opts.mono_color {
            fill = false;
        }

        SymbolMetadata {
            sidc: self.raw.clone(),
            affiliation,
            dimension: base_dimension,
            context: self.resolve_context(),
            base_affiliation,
            base_dimension,
            civilian: self.resolve_civilian(),
            space: matches!(subsec, "05" | "06" | "50") || frame_identifier == '1',
            activity: subsec == "40" || frame_identifier == '8',
            installation: subsec == "20" || frame_identifier == '5',
            headquarters: matches!(self.hq_tf_fd_code(), '2' | '3' | '6' | '7'),
            task_force: matches!(self.hq_tf_fd_code(), '4' | '5' | '6' | '7'),
            feint_dummy: matches!(self.hq_tf_fd_code(), '1' | '3' | '5' | '7'),
            echelon: self.resolve_echelon(),
            mobility: self.resolve_mobility(),
            leadership: self.resolve_leadership(),
            condition: self.resolve_condition(),
            not_present: self.resolve_not_present(),
            frame,
            fill,
            dimension_unknown: subsec == "00",
            joker,
            faker,
            number_sidc: true,
            function_id: self.func_id().to_string(),
            symbol_set: self.subsector().to_string(),
        }
    }
}
