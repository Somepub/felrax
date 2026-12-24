//! Text input and formatting for Android IME.

use std::ops::Range;

pub(super) fn delete_text_after_in_utf16_code_units(
    text: &mut String,
    selection: &mut Range<usize>,
    mut after: usize,
) {
    if after == 0 {
        return;
    }
    let mut remove_end = selection.end;
    let mut chars = text[selection.end..].chars();

    while after > 0 {
        let Some(ch) = chars.next() else {
            return;
        };
        after = match after.checked_sub(ch.len_utf16()) {
            Some(e) => e,
            None => return,
        };
        remove_end += ch.len_utf8();
    }
    text.replace_range(selection.end..remove_end, "");
}

pub(super) fn delete_text_before_in_utf16_code_units(
    text: &mut String,
    selection: &mut Range<usize>,
    mut before: usize,
) {
    if before == 0 {
        return;
    }

    let mut new_selection_start = selection.start;
    let mut new_selection_end = selection.end;

    while before > 0 {
        new_selection_start = text.floor_char_boundary(new_selection_start.saturating_sub(1));
        new_selection_end = text.floor_char_boundary(new_selection_end.saturating_sub(1));

        let Some(ch) = text[new_selection_start..].chars().next() else {
            return;
        };
        before = match before.checked_sub(ch.len_utf16()) {
            Some(e) => e,
            None => return,
        };
    }

    text.replace_range(new_selection_start..selection.start, "");
    selection.start = new_selection_start;
    selection.end = new_selection_end;
}

pub(super) fn delete_text_after_in_utf16_code_points(
    text: &mut String,
    selection: &mut Range<usize>,
    after: usize,
) {
    if after == 0 {
        return;
    }
    let mut remove_end = selection.end;
    for _ in 0..after {
        remove_end = text.ceil_char_boundary(remove_end.saturating_add(1));
    }
    text.replace_range(selection.end..remove_end, "");
}

pub(super) fn delete_text_before_in_utf16_code_points(
    text: &mut String,
    selection: &mut Range<usize>,
    before: usize,
) {
    if before == 0 {
        return;
    }
    let mut new_selection_start = selection.start;
    let mut new_selection_end = selection.end;

    for _ in 0..before {
        new_selection_start = text.floor_char_boundary(new_selection_start.saturating_sub(1));
        new_selection_end = text.floor_char_boundary(new_selection_end.saturating_sub(1));
    }

    text.replace_range(new_selection_start..selection.start, "");
    selection.start = new_selection_start;
    selection.end = new_selection_end;
}

pub(super) fn get_slice_after(text: &str, index: usize, max_chars_len: usize) -> Option<&str> {
    if !text.is_char_boundary(index) {
        return None;
    }
    let mut end = index;
    for ch in text[index..].chars().take(max_chars_len) {
        end += ch.len_utf8();
    }
    Some(&text[index..end])
}

pub(super) fn get_slice_before(text: &str, index: usize, max_chars_len: usize) -> Option<&str> {
    if !text.is_char_boundary(index) {
        return None;
    }
    let mut start = index;
    for _ in 0..max_chars_len {
        start = match start.checked_sub(1) {
            None => break,
            Some(e) => text.floor_char_boundary(e),
        };
    }
    Some(&text[start..index])
}

pub(super) fn utf16_range_to_byte_range(text: &str, range: Range<usize>) -> Range<usize> {
    let start = utf16_index_to_byte_index(text, range.start.min(range.end));
    let end = utf16_index_to_byte_index(text, range.start.max(range.end));
    start..end
}

fn utf16_index_to_byte_index(text: &str, utf16_index: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        if units >= utf16_index {
            return byte;
        }
        units += ch.len_utf16();
        if units > utf16_index {
            return byte + ch.len_utf8();
        }
    }
    text.len()
}

pub(super) fn byte_range_to_utf16_range(text: &str, range: Range<usize>) -> Range<usize> {
    byte_index_to_utf16_index(text, range.start)..byte_index_to_utf16_index(text, range.end)
}

fn byte_index_to_utf16_index(text: &str, byte_index: usize) -> usize {
    let byte_index = text.floor_char_boundary(byte_index.min(text.len()));
    text[..byte_index].encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::{byte_range_to_utf16_range, utf16_range_to_byte_range};

    #[test]
    fn android_utf16_selection_round_trips_utf8_text() {
        let text = "A😀B";
        assert_eq!(utf16_range_to_byte_range(text, 1..3), 1..5);
        assert_eq!(byte_range_to_utf16_range(text, 1..5), 1..3);
        assert_eq!(utf16_range_to_byte_range(text, 4..4), 6..6);
    }
}
