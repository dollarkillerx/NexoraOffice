//! UTF-16 positions over UTF-8 text.
//!
//! The wire counts what a JavaScript string counts: UTF-16 code units. A
//! Rust `String` is UTF-8. Every conversion here walks the text once, for a
//! whole list of positions, so an op with a thousand edits costs one pass
//! over the text and not a thousand.

/// The most a text document may hold, in UTF-16 units.
pub const MAX_UNITS: usize = 2_000_000;

/// How many UTF-16 units `text` takes.
pub fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// The byte offset of every position in `positions`, which must not go
/// down. `Err` holds the index of the first one that is past the end of the
/// text or falls inside a surrogate pair (so the text could not be cut
/// there).
pub fn byte_offsets(text: &str, positions: &[usize]) -> Result<Vec<usize>, usize> {
    let mut out = Vec::with_capacity(positions.len());
    let mut chars = text.char_indices();
    let mut units = 0usize;
    let mut byte = 0usize;
    for (index, &wanted) in positions.iter().enumerate() {
        while units < wanted {
            let Some((at, c)) = chars.next() else {
                return Err(index);
            };
            byte = at + c.len_utf8();
            units += c.len_utf16();
        }
        if units != wanted {
            return Err(index);
        }
        out.push(byte);
    }
    Ok(out)
}

/// `text` cut after `units` UTF-16 units; `None` when that is not a place
/// it can be cut.
pub fn split_units(text: &str, units: usize) -> Option<(&str, &str)> {
    let at = *byte_offsets(text, &[units]).ok()?.first()?;
    Some(text.split_at(at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_count_utf16_units() {
        assert_eq!(utf16_len(""), 0);
        assert_eq!(utf16_len("a中"), 2);
        assert_eq!(utf16_len("a😀"), 3);
        assert_eq!(utf16_len("𝄞"), 2);
    }

    #[test]
    fn offsets_come_from_one_pass_and_refuse_a_cut_pair() {
        let text = "a😀中b";
        assert_eq!(
            byte_offsets(text, &[0, 1, 3, 4, 5]),
            Ok(vec![0, 1, 5, 8, 9])
        );
        assert_eq!(byte_offsets(text, &[2]), Err(0));
        assert_eq!(byte_offsets(text, &[1, 6]), Err(1));
        assert_eq!(byte_offsets("", &[0]), Ok(vec![0]));
        assert_eq!(byte_offsets("", &[1]), Err(0));
    }

    #[test]
    fn splitting_follows_the_same_rule() {
        assert_eq!(split_units("a😀b", 3), Some(("a😀", "b")));
        assert_eq!(split_units("a😀b", 2), None);
        assert_eq!(split_units("a😀b", 9), None);
    }
}
