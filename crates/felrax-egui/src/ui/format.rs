//! Display formatting for the Felrax UI.

pub(crate) fn short_object_id(value: &str) -> String {
    const HEAD: usize = 8;
    const TAIL: usize = 4;
    const MIN_SHORTEN: usize = HEAD + TAIL + 2;

    if value.chars().count() <= MIN_SHORTEN {
        return value.to_owned();
    }

    let head = value.chars().take(HEAD).collect::<String>();
    let tail = value
        .chars()
        .rev()
        .take(TAIL)
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    format!("{head}…{tail}")
}

pub(crate) fn format_sidc(value: &str) -> String {
    let compact = value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase();
    if compact.len() != 20 {
        return value.to_ascii_uppercase();
    }

    const GROUPS: [usize; 10] = [2, 1, 1, 2, 1, 1, 2, 6, 2, 2];
    let mut offset = 0;
    GROUPS
        .into_iter()
        .map(|length| {
            let part = compact[offset..offset + length].to_owned();
            offset += length;
            part
        })
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests {
    use super::{format_sidc, short_object_id};

    #[test]
    fn formats_app6_sidc_groups() {
        assert_eq!(
            format_sidc("10031000001105010004"),
            "10-0-3-10-0-0-00-110501-00-04"
        );
    }

    #[test]
    fn shortens_long_ids_without_losing_both_ends() {
        assert_eq!(short_object_id("1234567890abcdef"), "12345678…cdef");
        assert_eq!(short_object_id("short"), "short");
    }
}
