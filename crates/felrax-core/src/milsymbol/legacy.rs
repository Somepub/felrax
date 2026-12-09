use serde::Deserialize;
use std::{io::Read, sync::OnceLock};

use flate2::read::GzDecoder;

#[derive(Debug, Deserialize)]
struct LegacySidcMapping {
    pattern: String,
    sidc: String,
    symbol_set: String,
    entity: String,
    modifier_1: String,
    modifier_2: String,
}

fn mappings() -> &'static [LegacySidcMapping] {
    static MAPPINGS: OnceLock<Vec<LegacySidcMapping>> = OnceLock::new();
    MAPPINGS.get_or_init(|| {
        let compressed = include_bytes!("../../assets/milsymbol/2525c_to_2525d.json.gz");
        let mut decoder = GzDecoder::new(compressed.as_slice());
        let mut json = Vec::new();
        decoder
            .read_to_end(&mut json)
            .expect("embedded 2525C-to-2525D mapping must decompress");
        serde_json::from_slice(&json).expect("embedded 2525C-to-2525D mapping is valid JSON")
    })
}

pub(crate) fn letter_sidc_to_number(sidc: &str) -> Option<String> {
    let mut sidc = sidc
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    if !sidc.is_ascii() || sidc.len() < 10 || !sidc.starts_with('S') {
        return None;
    }
    let mut bytes = sidc.into_bytes();
    if matches!(bytes[3], b'*' | b'-') {
        bytes[3] = b'P';
    }
    for byte in &mut bytes[4..10] {
        if *byte == b'*' {
            *byte = b'-';
        }
    }
    sidc = String::from_utf8(bytes).ok()?;
    let legacy_prefix = &sidc[..10];
    let mapping = mappings()
        .iter()
        .filter(|mapping| matches_pattern(&mapping.pattern, legacy_prefix))
        .max_by_key(|mapping| {
            (
                pattern_specificity(&mapping.pattern),
                mapping_score(mapping, &sidc),
            )
        });
    let mapping = mapping?;
    let identity = identity_to_number(sidc.as_bytes().get(1).copied().unwrap_or(b'U'));
    let status = status_to_number(sidc.as_bytes().get(3).copied().unwrap_or(b'P'));
    let (hq_tf_fd, echelon_mobility) = legacy_modifiers_to_number(&sidc);
    let modifier_1 = &mapping.modifier_1;
    let modifier_2 = &mapping.modifier_2;
    Some(format!(
        "110{identity}{}{status}{hq_tf_fd}{echelon_mobility}{}{}{}",
        mapping.symbol_set, mapping.entity, modifier_1, modifier_2,
    ))
}

pub(crate) fn number_sidc_to_letter(sidc: &str) -> Option<String> {
    let sidc = sidc.trim();
    if sidc.len() < 20 || !sidc.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let symbol_set = &sidc[4..6];
    let entity = &sidc[10..16];
    let modifier_1 = &sidc[16..18];
    let modifier_2 = &sidc[18..20];
    let mapping = mappings()
        .iter()
        .filter(|mapping| {
            mapping.symbol_set == symbol_set
                && mapping.entity == entity
                && mapping.modifier_1 == modifier_1
                && mapping.modifier_2 == modifier_2
        })
        .max_by_key(|mapping| {
            (
                pattern_specificity(&mapping.pattern),
                mapping.sidc[4..10]
                    .bytes()
                    .filter(u8::is_ascii_alphanumeric)
                    .count(),
            )
        })?;
    let mut legacy = mapping.sidc.clone().into_bytes();
    if legacy.len() != 15 {
        return None;
    }
    legacy[1] = identity_to_letter(sidc.as_bytes()[3]);
    legacy[3] = status_to_letter(sidc.as_bytes()[6]);
    if let Some(modifier_1) = hq_tf_fd_to_legacy(sidc.as_bytes()[7]) {
        legacy[10] = modifier_1;
    }
    if let Some((modifier_1, modifier_2)) = echelon_mobility_to_legacy(&sidc[8..10]) {
        if modifier_1 != b'-' {
            legacy[10] = modifier_1;
        }
        legacy[11] = modifier_2;
    }
    String::from_utf8(legacy).ok()
}

fn legacy_modifiers_to_number(sidc: &str) -> (char, &'static str) {
    let bytes = sidc.as_bytes();
    let modifier_1 = bytes.get(10).copied().unwrap_or(b'-');
    let modifier_2 = bytes.get(11).copied().unwrap_or(b'-');
    let hq_tf_fd = legacy_hq_tf_fd(modifier_1, modifier_2);
    let echelon_mobility = legacy_echelon_mobility(modifier_1, modifier_2);
    (hq_tf_fd, echelon_mobility)
}

fn legacy_hq_tf_fd(modifier_1: u8, modifier_2: u8) -> char {
    let headquarters = matches!(modifier_1, b'A' | b'B' | b'C' | b'D');
    let task_force = matches!(modifier_1, b'B' | b'D' | b'E' | b'G');
    let feint_dummy = matches!(modifier_1, b'C' | b'D' | b'F' | b'G')
        || (modifier_1 == b'H' && modifier_2 == b'B');
    match (headquarters, task_force, feint_dummy) {
        (false, false, false) => '0',
        (false, false, true) => '1',
        (true, false, false) => '2',
        (true, false, true) => '3',
        (false, true, false) => '4',
        (false, true, true) => '5',
        (true, true, false) => '6',
        (true, true, true) => '7',
    }
}

fn legacy_echelon_mobility(modifier_1: u8, modifier_2: u8) -> &'static str {
    match (modifier_1, modifier_2) {
        (b'M', b'O') => "31",
        (b'M', b'P') => "32",
        (b'M', b'Q') => "33",
        (b'M', b'R') => "34",
        (b'M', b'S') => "35",
        (b'M', b'T') => "36",
        (b'M', b'U') => "41",
        (b'M', b'W') => "37",
        (b'M', b'V') => "42",
        (b'M', b'X') => "51",
        (b'M', b'Y') => "52",
        (b'N', b'S') => "61",
        (b'N', b'L') => "62",
        (_, b'A') => "11",
        (modifier_1, b'B') if modifier_1 != b'H' => "12",
        (_, b'C') => "13",
        (_, b'D') => "14",
        (_, b'E') => "15",
        (_, b'F') => "16",
        (_, b'G') => "17",
        (_, b'H') => "18",
        (_, b'I') => "21",
        (_, b'J') => "22",
        (_, b'K') => "23",
        (modifier_1, b'L') if modifier_1 != b'N' => "24",
        (_, b'M') => "25",
        (_, b'N') => "26",
        _ => "00",
    }
}

fn hq_tf_fd_to_legacy(code: u8) -> Option<u8> {
    match code {
        b'0' => None,
        b'1' => Some(b'F'),
        b'2' => Some(b'A'),
        b'3' => Some(b'C'),
        b'4' => Some(b'E'),
        b'5' => Some(b'G'),
        b'6' => Some(b'B'),
        b'7' => Some(b'D'),
        _ => None,
    }
}

fn echelon_mobility_to_legacy(code: &str) -> Option<(u8, u8)> {
    Some(match code {
        "11" => (b'-', b'A'),
        "12" => (b'-', b'B'),
        "13" => (b'-', b'C'),
        "14" => (b'-', b'D'),
        "15" => (b'-', b'E'),
        "16" => (b'-', b'F'),
        "17" => (b'-', b'G'),
        "18" => (b'-', b'H'),
        "21" => (b'-', b'I'),
        "22" => (b'-', b'J'),
        "23" => (b'-', b'K'),
        "24" => (b'-', b'L'),
        "25" => (b'-', b'M'),
        "26" => (b'-', b'N'),
        "31" => (b'M', b'O'),
        "32" => (b'M', b'P'),
        "33" => (b'M', b'Q'),
        "34" => (b'M', b'R'),
        "35" => (b'M', b'S'),
        "36" => (b'M', b'T'),
        "37" => (b'M', b'W'),
        "41" => (b'M', b'U'),
        "42" => (b'M', b'V'),
        "51" => (b'M', b'X'),
        "52" => (b'M', b'Y'),
        "61" => (b'N', b'S'),
        "62" => (b'N', b'L'),
        _ => return None,
    })
}

fn mapping_score(mapping: &LegacySidcMapping, sidc: &str) -> u8 {
    if sidc.len() >= 12 && mapping.sidc.as_bytes().get(10..12) == sidc.as_bytes().get(10..12) {
        2
    } else if mapping.modifier_1 == "00" && mapping.modifier_2 == "00" {
        1
    } else {
        0
    }
}

fn pattern_specificity(pattern: &str) -> usize {
    pattern.bytes().filter(|byte| *byte != b'*').count()
}

fn matches_pattern(pattern: &str, value: &str) -> bool {
    pattern.len() == value.len()
        && pattern
            .bytes()
            .zip(value.bytes())
            .all(|(expected, actual)| expected == b'*' || expected == actual)
}

fn identity_to_number(identity: u8) -> char {
    match identity {
        b'A' => '2',
        b'F' | b'D' | b'M' => '3',
        b'N' | b'L' => '4',
        b'S' | b'J' => '5',
        b'H' | b'K' => '6',
        b'P' => '0',
        _ => '1',
    }
}

fn identity_to_letter(identity: u8) -> u8 {
    match identity {
        b'2' => b'A',
        b'3' => b'F',
        b'4' => b'N',
        b'5' => b'S',
        b'6' => b'H',
        b'0' => b'P',
        _ => b'U',
    }
}

fn status_to_number(status: u8) -> char {
    match status {
        b'A' => '1',
        b'C' => '2',
        b'D' => '3',
        b'X' => '4',
        b'F' => '5',
        _ => '0',
    }
}

fn status_to_letter(status: u8) -> u8 {
    match status {
        b'1' => b'A',
        b'2' => b'C',
        b'3' => b'D',
        b'4' => b'X',
        b'5' => b'F',
        _ => b'P',
    }
}

#[cfg(test)]
mod tests {
    use super::{letter_sidc_to_number, number_sidc_to_letter};

    #[test]
    fn wildcard_status_legacy_sidc_resolves_to_its_catalog_icon() {
        let sidc = letter_sidc_to_number("SNG*UCI---******").unwrap();

        assert_eq!(&sidc[4..6], "10");
        assert_eq!(&sidc[10..16], "121100");
    }

    #[test]
    fn armored_legacy_sidc_roundtrips_with_its_main_icon() {
        let sidc = letter_sidc_to_number("SFGPUCIZ--*****").unwrap();

        assert_eq!(&sidc[10..16], "121102");
        assert_eq!(
            number_sidc_to_letter(&sidc).as_deref(),
            Some("SFGPUCIZ-------")
        );
    }

    #[test]
    fn legacy_echelon_and_mobility_roundtrip() {
        let brigade = letter_sidc_to_number("SFGP-------H***").unwrap();
        assert_eq!(&brigade[8..10], "18");
        let legacy_brigade = number_sidc_to_letter(&brigade).unwrap();
        assert_eq!(&legacy_brigade[10..12], "-H");

        let tracked = letter_sidc_to_number("SFGP------MQ***").unwrap();
        assert_eq!(&tracked[8..10], "33");
        let legacy_tracked = number_sidc_to_letter(&tracked).unwrap();
        assert_eq!(&legacy_tracked[10..12], "MQ");
    }

    #[test]
    fn legacy_headquarters_and_task_force_roundtrip() {
        let headquarters = letter_sidc_to_number("SFGP------A***").unwrap();
        assert_eq!(&headquarters[7..8], "2");
        let legacy_headquarters = number_sidc_to_letter(&headquarters).unwrap();
        assert_eq!(&legacy_headquarters[10..11], "A");

        let task_force = letter_sidc_to_number("SFGP------E***").unwrap();
        assert_eq!(&task_force[7..8], "4");
        let legacy_task_force = number_sidc_to_letter(&task_force).unwrap();
        assert_eq!(&legacy_task_force[10..11], "E");
    }
}
