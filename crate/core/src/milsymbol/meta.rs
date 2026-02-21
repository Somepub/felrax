use super::MilSymbolOptions;
use super::types::*;

#[derive(Debug, Clone)]
pub struct SymbolMetadata {
    pub affiliation: Affiliation,
    pub dimension: Dimension,
    pub context: Context,
    pub base_affiliation: Affiliation,
    pub base_dimension: Dimension,
    pub civilian: bool,
    pub space: bool,
    pub activity: bool,
    pub installation: bool,
    pub cyberspace: bool,
    pub headquarters: bool,
    pub task_force: bool,
    pub feint_dummy: bool,
    pub echelon: Option<Echelon>,
    pub mobility: Option<Mobility>,
    pub condition: Option<Condition>,
    pub not_present: Option<&'static str>,
    pub frame: bool,
    pub fill: bool,
    pub dimension_unknown: bool,
    pub joker: bool,
    pub faker: bool,
    pub number_sidc: bool,
    pub function_id: String,
}

pub fn parse_sidc(sidc: &str, opts: &MilSymbolOptions) -> SymbolMetadata {
    let sidc_bytes = sidc.as_bytes();
    let is_num =
        sidc_bytes.len() >= 2 && sidc_bytes[0].is_ascii_digit() && sidc_bytes[1].is_ascii_digit();
    if is_num {
        parse_number(sidc, opts)
    } else {
        parse_letter(sidc, opts)
    }
}

fn char_at(s: &str, i: usize) -> char {
    s.as_bytes().get(i).map(|&b| b as char).unwrap_or('-')
}

fn slice_or_empty(s: &str, start: usize, len: usize) -> &str {
    let end = (start + len).min(s.len());
    if start >= s.len() { "" } else { &s[start..end] }
}

fn parse_letter(raw: &str, opts: &MilSymbolOptions) -> SymbolMetadata {
    let sidc: String = raw.to_ascii_uppercase();
    let sidc_str = sidc.as_str();

    let coding_scheme = char_at(sidc_str, 0);
    let aff_char = char_at(sidc_str, 1);
    let dimension_char = char_at(sidc_str, 2);
    let status_char = char_at(sidc_str, 3);
    let function_id_raw = if sidc_str.len() >= 10 {
        &sidc_str[4..10]
    } else {
        "------"
    };
    let modifier1 = char_at(sidc_str, 10);
    let modifier2 = char_at(sidc_str, 11);

    let mut affiliation = match aff_char {
        'H' | 'S' | 'J' | 'K' => Affiliation::Hostile,
        'F' | 'A' | 'D' | 'M' => Affiliation::Friend,
        'N' | 'L' => Affiliation::Neutral,
        _ => Affiliation::Unknown,
    };
    let base_aff = affiliation;

    let mut dimension = match dimension_char {
        'P' | 'A' => Dimension::Air,
        'G' | 'Z' | 'F' | 'X' => Dimension::Ground,
        'S' => Dimension::Sea,
        'U' => Dimension::Subsurface,
        _ => Dimension::Ground,
    };
    let base_dim = dimension;

    let ctx = if matches!(aff_char, 'G' | 'W' | 'D' | 'L' | 'M' | 'J' | 'K') {
        Context::Exercise
    } else {
        Context::Reality
    };

    let space = dimension_char == 'P' && coding_scheme != 'O';
    let activity = coding_scheme == 'O' && matches!(dimension_char, 'V' | 'O' | 'R');
    let installation = modifier1 == 'H';
    let civilian = (dimension_char == 'A' && function_id_raw.starts_with('C'))
        || (dimension_char == 'G' && function_id_raw.starts_with("EVC"))
        || (dimension_char == 'S' && function_id_raw.starts_with('X'));

    let mut not_present: Option<&'static str> = None;
    if opts.frame && status_char == 'A' {
        not_present = Some("8,12");
    }
    if opts.frame && matches!(aff_char, 'P' | 'A' | 'S' | 'G' | 'M') {
        not_present = Some("4,4");
    }

    let condition = match status_char {
        'C' => Some(Condition::FullyCapable),
        'D' => Some(Condition::Damaged),
        'X' => Some(Condition::Destroyed),
        'F' => Some(Condition::FullToCapacity),
        _ => None,
    };

    let joker = aff_char == 'J';
    let faker = aff_char == 'K';
    if joker || faker {
        affiliation = Affiliation::Friend;
    }

    if coding_scheme == 'O' || coding_scheme == 'E' {
        dimension = Dimension::Ground;
    }
    if coding_scheme == 'S' && dimension_char == 'G' && function_id_raw.starts_with('E') {
        dimension = Dimension::Sea;
    }
    if coding_scheme == 'I' && dimension_char == 'G' {
        dimension = Dimension::Sea;
    }

    let mut dimension_unknown = false;
    if dimension_char == 'Z' || dimension_char == 'X' {
        if matches!(
            aff_char,
            'P' | 'U' | 'F' | 'N' | 'H' | 'A' | 'S' | 'G' | 'W'
        ) {
            dimension_unknown = true;
        }
        if matches!(aff_char, 'F' | 'A') {
            dimension = Dimension::Sea;
        }
    }

    let mut frame = opts.frame;
    let mut fill = opts.fill;
    if coding_scheme == 'G' {
        frame = false;
    }
    if dimension_char == 'S'
        && matches!(
            function_id_raw,
            "O-----" | "ED----" | "EP----" | "EV----" | "ZM----" | "ZN----" | "ZI----"
        )
    {
        frame = false;
    }
    if opts.mono_color {
        fill = false;
    }

    let feint_dummy =
        matches!(modifier1, 'F' | 'G' | 'C' | 'D') || (modifier1 == 'H' && modifier2 == 'B');
    let mut headquarters = matches!(modifier1, 'A' | 'B' | 'C' | 'D');
    if dimension_char == 'G' && function_id_raw == "UH----" {
        headquarters = true;
    }
    let task_force = matches!(modifier1, 'E' | 'B' | 'G' | 'D');

    let echelon = match modifier2 {
        'A' => Some(Echelon::TeamCrew),
        'B' if modifier1 != 'H' => Some(Echelon::Squad),
        'C' => Some(Echelon::Section),
        'D' => Some(Echelon::PlatoonDetachment),
        'E' => Some(Echelon::CompanyBatteryTroop),
        'F' => Some(Echelon::BattalionSquadron),
        'G' => Some(Echelon::RegimentGroup),
        'H' => Some(Echelon::Brigade),
        'I' => Some(Echelon::Division),
        'J' => Some(Echelon::CorpsMef),
        'K' => Some(Echelon::Army),
        'L' if modifier1 != 'N' => Some(Echelon::ArmyGroupFront),
        'M' => Some(Echelon::RegionTheater),
        'N' => Some(Echelon::Command),
        _ => None,
    };

    let mobility = if modifier1 == 'M' {
        match modifier2 {
            'O' => Some(Mobility::WheeledLimited),
            'P' => Some(Mobility::WheeledCrossCountry),
            'Q' => Some(Mobility::Tracked),
            'R' => Some(Mobility::WheeledAndTracked),
            'S' => Some(Mobility::Towed),
            'T' => Some(Mobility::Rail),
            'U' => Some(Mobility::OverSnow),
            'V' => Some(Mobility::Sled),
            'W' => Some(Mobility::PackAnimals),
            'X' => Some(Mobility::Barge),
            'Y' => Some(Mobility::Amphibious),
            _ => None,
        }
    } else if modifier1 == 'N' {
        match modifier2 {
            'S' => Some(Mobility::ShortTowedArray),
            'L' => Some(Mobility::LongTowedArray),
            _ => None,
        }
    } else {
        None
    };

    SymbolMetadata {
        affiliation,
        dimension,
        context: ctx,
        base_affiliation: base_aff,
        base_dimension: base_dim,
        civilian,
        space,
        activity,
        installation,
        cyberspace: false,
        headquarters,
        task_force,
        feint_dummy,
        echelon,
        mobility,
        condition,
        not_present,
        frame,
        fill,
        dimension_unknown,
        joker,
        faker,
        number_sidc: false,
        function_id: function_id_raw.to_string(),
    }
}

fn parse_number(sidc: &str, opts: &MilSymbolOptions) -> SymbolMetadata {
    let coding_scheme_char = char_at(sidc, 2);
    let aff_char_num = char_at(sidc, 3);
    let subsector = slice_or_empty(sidc, 4, 2);
    let status_char = char_at(sidc, 6);
    let htd_char = char_at(sidc, 7);
    let em: u32 = slice_or_empty(sidc, 8, 2).parse().unwrap_or(0);
    let function_id = slice_or_empty(sidc, 10, 10).to_string();

    let mut aff = match aff_char_num {
        '0' | '1' => Affiliation::Unknown,
        '2' | '3' => Affiliation::Friend,
        '4' => Affiliation::Neutral,
        '5' | '6' => Affiliation::Hostile,
        _ => Affiliation::Unknown,
    };
    let base_aff = aff;

    let dimension = match subsector {
        "01" | "02" | "05" | "06" | "50" | "51" => Dimension::Air,
        "10" | "11" | "12" | "20" | "40" | "60" => Dimension::Ground,
        "00" | "30" | "53" => Dimension::Sea,
        "35" | "36" | "39" | "54" => Dimension::Subsurface,
        "15" | "52" => Dimension::Sea,
        "27" => Dimension::LandDismountedIndividual,
        _ => Dimension::Ground,
    };
    let base_dim = dimension;

    let ctx = match coding_scheme_char {
        '1' => Context::Exercise,
        '2' => Context::Simulation,
        _ => Context::Reality,
    };
    let space = matches!(subsector, "05" | "06" | "50");
    let activity = subsector == "40";
    let installation = subsector == "20";
    let cyberspace = subsector == "60";

    let civilian = (subsector == "01" && function_id.starts_with("12"))
        || (subsector == "05" && function_id.starts_with("12"))
        || subsector == "11"
        || (subsector == "12" && function_id.starts_with("12"))
        || (subsector == "15" && function_id.starts_with("16"))
        || (subsector == "30" && function_id.starts_with("14"))
        || (subsector == "35" && function_id.starts_with("12"));

    let mut not_present: Option<&'static str> = None;
    if status_char == '1' {
        not_present = Some("8,12");
    }
    if matches!(aff_char_num, '0' | '2' | '5') {
        not_present = Some("4,4");
    }

    let condition = match status_char {
        '2' => Some(Condition::FullyCapable),
        '3' => Some(Condition::Damaged),
        '4' => Some(Condition::Destroyed),
        '5' => Some(Condition::FullToCapacity),
        _ => None,
    };

    let joker = aff_char_num == '5' && coding_scheme_char == '1';
    let faker = aff_char_num == '6' && coding_scheme_char == '1';
    if joker || faker {
        aff = Affiliation::Friend;
    }

    let dimension_unknown = subsector == "00";
    let mut frame = opts.frame;
    let mut fill = opts.fill;
    if subsector == "36" {
        fill = false;
    }
    if subsector == "25" {
        frame = false;
    }
    if opts.mono_color {
        fill = false;
    }

    let feint_dummy = matches!(htd_char, '1' | '3' | '5' | '7');
    let headquarters = matches!(htd_char, '2' | '3' | '6' | '7');
    let task_force = matches!(htd_char, '4' | '5' | '6' | '7');

    let echelon = match em {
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
    };
    let mobility = match em {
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
    };

    SymbolMetadata {
        affiliation: aff,
        dimension,
        context: ctx,
        base_affiliation: base_aff,
        base_dimension: base_dim,
        civilian,
        space,
        activity,
        installation,
        cyberspace,
        headquarters,
        task_force,
        feint_dummy,
        echelon,
        mobility,
        condition,
        not_present,
        frame,
        fill,
        dimension_unknown,
        joker,
        faker,
        number_sidc: true,
        function_id,
    }
}
