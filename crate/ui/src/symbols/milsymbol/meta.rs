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
    let b = sidc.as_bytes();
    let is_num = b.len() >= 2 && b[0].is_ascii_digit() && b[1].is_ascii_digit();
    if is_num {
        parse_number(sidc, opts)
    } else {
        parse_letter(sidc, opts)
    }
}

fn ch(s: &str, i: usize) -> char {
    s.as_bytes().get(i).map(|&b| b as char).unwrap_or('-')
}

fn sub(s: &str, start: usize, len: usize) -> &str {
    let end = (start + len).min(s.len());
    if start >= s.len() { "" } else { &s[start..end] }
}

fn parse_letter(raw: &str, opts: &MilSymbolOptions) -> SymbolMetadata {
    let sidc: String = raw.to_ascii_uppercase();
    let s = sidc.as_str();

    let cs = ch(s, 0);
    let af = ch(s, 1);
    let bd = ch(s, 2);
    let st = ch(s, 3);
    let fid = if s.len() >= 10 { &s[4..10] } else { "------" };
    let sm1 = ch(s, 10);
    let sm2 = ch(s, 11);

    let mut aff = match af {
        'H' | 'S' | 'J' | 'K' => Affiliation::Hostile,
        'F' | 'A' | 'D' | 'M' => Affiliation::Friend,
        'N' | 'L' => Affiliation::Neutral,
        _ => Affiliation::Unknown,
    };
    let base_aff = aff;

    let mut dim = match bd {
        'P' | 'A' => Dimension::Air,
        'G' | 'Z' | 'F' | 'X' => Dimension::Ground,
        'S' => Dimension::Sea,
        'U' => Dimension::Subsurface,
        _ => Dimension::Ground,
    };
    let base_dim = dim;

    let ctx = if matches!(af, 'G' | 'W' | 'D' | 'L' | 'M' | 'J' | 'K') {
        Context::Exercise
    } else {
        Context::Reality
    };

    let space = bd == 'P' && cs != 'O';
    let activity = cs == 'O' && matches!(bd, 'V' | 'O' | 'R');
    let installation = sm1 == 'H';
    let civilian = (bd == 'A' && fid.starts_with('C'))
        || (bd == 'G' && fid.starts_with("EVC"))
        || (bd == 'S' && fid.starts_with('X'));

    let mut not_present: Option<&'static str> = None;
    if opts.frame && st == 'A' {
        not_present = Some("8,12");
    }
    if opts.frame && matches!(af, 'P' | 'A' | 'S' | 'G' | 'M') {
        not_present = Some("4,4");
    }

    let condition = match st {
        'C' => Some(Condition::FullyCapable),
        'D' => Some(Condition::Damaged),
        'X' => Some(Condition::Destroyed),
        'F' => Some(Condition::FullToCapacity),
        _ => None,
    };

    let joker = af == 'J';
    let faker = af == 'K';
    if joker || faker {
        aff = Affiliation::Friend;
    }

    if cs == 'O' || cs == 'E' {
        dim = Dimension::Ground;
    }
    if cs == 'S' && bd == 'G' && fid.starts_with('E') {
        dim = Dimension::Sea;
    }
    if cs == 'I' && bd == 'G' {
        dim = Dimension::Sea;
    }

    let mut dimension_unknown = false;
    if bd == 'Z' || bd == 'X' {
        if matches!(af, 'P' | 'U' | 'F' | 'N' | 'H' | 'A' | 'S' | 'G' | 'W') {
            dimension_unknown = true;
        }
        if matches!(af, 'F' | 'A') {
            dim = Dimension::Sea;
        }
    }

    let mut frame = opts.frame;
    let mut fill = opts.fill;
    if cs == 'G' {
        frame = false;
    }
    if bd == 'S'
        && matches!(
            fid,
            "O-----" | "ED----" | "EP----" | "EV----" | "ZM----" | "ZN----" | "ZI----"
        )
    {
        frame = false;
    }
    if opts.mono_color {
        fill = false;
    }

    let feint_dummy = matches!(sm1, 'F' | 'G' | 'C' | 'D') || (sm1 == 'H' && sm2 == 'B');
    let mut headquarters = matches!(sm1, 'A' | 'B' | 'C' | 'D');
    if bd == 'G' && fid == "UH----" {
        headquarters = true;
    }
    let task_force = matches!(sm1, 'E' | 'B' | 'G' | 'D');

    let echelon = match sm2 {
        'A' => Some(Echelon::TeamCrew),
        'B' if sm1 != 'H' => Some(Echelon::Squad),
        'C' => Some(Echelon::Section),
        'D' => Some(Echelon::PlatoonDetachment),
        'E' => Some(Echelon::CompanyBatteryTroop),
        'F' => Some(Echelon::BattalionSquadron),
        'G' => Some(Echelon::RegimentGroup),
        'H' => Some(Echelon::Brigade),
        'I' => Some(Echelon::Division),
        'J' => Some(Echelon::CorpsMef),
        'K' => Some(Echelon::Army),
        'L' if sm1 != 'N' => Some(Echelon::ArmyGroupFront),
        'M' => Some(Echelon::RegionTheater),
        'N' => Some(Echelon::Command),
        _ => None,
    };

    let mobility = if sm1 == 'M' {
        match sm2 {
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
    } else if sm1 == 'N' {
        match sm2 {
            'S' => Some(Mobility::ShortTowedArray),
            'L' => Some(Mobility::LongTowedArray),
            _ => None,
        }
    } else {
        None
    };

    SymbolMetadata {
        affiliation: aff,
        dimension: dim,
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
        function_id: fid.to_string(),
    }
}

fn parse_number(sidc: &str, opts: &MilSymbolOptions) -> SymbolMetadata {
    let si1 = ch(sidc, 2);
    let si2 = ch(sidc, 3);
    let ss = sub(sidc, 4, 2);
    let st = ch(sidc, 6);
    let htd = ch(sidc, 7);
    let em: u32 = sub(sidc, 8, 2).parse().unwrap_or(0);
    let fid = sub(sidc, 10, 10).to_string();

    let mut aff = match si2 {
        '0' | '1' => Affiliation::Unknown,
        '2' | '3' => Affiliation::Friend,
        '4' => Affiliation::Neutral,
        '5' | '6' => Affiliation::Hostile,
        _ => Affiliation::Unknown,
    };
    let base_aff = aff;

    let mut dim = match ss {
        "01" | "02" | "05" | "06" | "50" | "51" => Dimension::Air,
        "10" | "11" | "12" | "20" | "40" | "60" => Dimension::Ground,
        "00" | "30" | "53" => Dimension::Sea,
        "35" | "36" | "39" | "54" => Dimension::Subsurface,
        "15" | "52" => Dimension::Sea,
        "27" => Dimension::LandDismountedIndividual,
        _ => Dimension::Ground,
    };
    let base_dim = dim;

    let ctx = match si1 {
        '1' => Context::Exercise,
        '2' => Context::Simulation,
        _ => Context::Reality,
    };
    let space = matches!(ss, "05" | "06" | "50");
    let activity = ss == "40";
    let installation = ss == "20";
    let cyberspace = ss == "60";

    let civilian = (ss == "01" && fid.starts_with("12"))
        || (ss == "05" && fid.starts_with("12"))
        || ss == "11"
        || (ss == "12" && fid.starts_with("12"))
        || (ss == "15" && fid.starts_with("16"))
        || (ss == "30" && fid.starts_with("14"))
        || (ss == "35" && fid.starts_with("12"));

    let mut not_present: Option<&'static str> = None;
    if st == '1' {
        not_present = Some("8,12");
    }
    if matches!(si2, '0' | '2' | '5') {
        not_present = Some("4,4");
    }

    let condition = match st {
        '2' => Some(Condition::FullyCapable),
        '3' => Some(Condition::Damaged),
        '4' => Some(Condition::Destroyed),
        '5' => Some(Condition::FullToCapacity),
        _ => None,
    };

    let joker = si2 == '5' && si1 == '1';
    let faker = si2 == '6' && si1 == '1';
    if joker || faker {
        aff = Affiliation::Friend;
    }

    let dimension_unknown = ss == "00";
    let mut frame = opts.frame;
    let mut fill = opts.fill;
    if ss == "36" {
        fill = false;
    }
    if ss == "25" {
        frame = false;
    }
    if opts.mono_color {
        fill = false;
    }

    let feint_dummy = matches!(htd, '1' | '3' | '5' | '7');
    let headquarters = matches!(htd, '2' | '3' | '6' | '7');
    let task_force = matches!(htd, '4' | '5' | '6' | '7');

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
        dimension: dim,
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
        function_id: fid,
    }
}
