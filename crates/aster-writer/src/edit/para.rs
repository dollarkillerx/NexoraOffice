//! Paragraph spacing and "page break before", and what the paragraphs of a
//! selection have of them.
//!
//! [`set_space_before`](super::set_space_before) and
//! [`set_space_after`](super::set_space_after) set the space (in twips; a
//! value set by hand replaces an automatic one); [`set_page_break_before`]
//! sets whether the paragraphs start on a new page. [`spacing_state`] says
//! what the paragraphs of the range have, `None` where they differ.

use super::{Document, Pos, Twips, for_paragraphs};

/// The most space before or after a paragraph: Word's own limit of 1584
/// points.
pub const MAX_SPACING: Twips = 31_680;

/// What the paragraphs of a range have of spacing and page breaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpacingState {
    /// Space before, twips; `None` where the paragraphs differ.
    pub before: Option<Twips>,
    pub after: Option<Twips>,
    /// Start on a new page.
    pub page_break_before: Option<bool>,
}

/// Make the paragraphs the range touches start on a new page (or not).
pub fn set_page_break_before(doc: &mut Document, from: &Pos, to: &Pos, on: bool) {
    for_paragraphs(
        doc,
        from,
        to,
        |p| {
            p.props.page_break_before = on;
        },
        |p| p.props.page_break_before != on,
    );
}

/// What the paragraphs from `from` to `to` (in one story) have. `None` in
/// every field for a range that has no paragraph.
pub fn spacing_state(doc: &Document, from: &Pos, to: &Pos) -> SpacingState {
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    if from.path.story != to.path.story {
        return SpacingState::default();
    }
    let mut state: Option<SpacingState> = None;
    for (path, p) in doc.paragraphs_in(from.path.story) {
        if path < from.path || path > to.path {
            continue;
        }
        let now = SpacingState {
            before: Some(p.props.space_before),
            after: Some(p.props.space_after),
            page_break_before: Some(p.props.page_break_before),
        };
        state = Some(match state {
            None => now,
            Some(was) => SpacingState {
                before: was.before.filter(|b| Some(*b) == now.before),
                after: was.after.filter(|a| Some(*a) == now.after),
                page_break_before: was
                    .page_break_before
                    .filter(|b| Some(*b) == now.page_break_before),
            },
        });
    }
    state.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Paragraph, Path, Run, RunLook, Story};

    fn doc(n: usize) -> Document {
        Document {
            body: Story {
                blocks: (0..n)
                    .map(|i| {
                        Block::paragraph(Paragraph {
                            runs: vec![Run::text(format!("p{i}"), RunLook::default())],
                            ..Paragraph::default()
                        })
                    })
                    .collect(),
                part: None,
            },
            ..Document::default()
        }
    }

    fn at(block: usize) -> Pos {
        Pos::new(Path::body(block), 0)
    }

    #[test]
    fn spacing_and_the_page_break_are_set_and_asked() {
        let mut d = doc(3);
        super::super::set_space_before(&mut d, &at(0), &at(1), 240);
        super::super::set_space_after(&mut d, &at(1), &at(2), 120);
        set_page_break_before(&mut d, &at(2), &at(2), true);
        let one = spacing_state(&d, &at(0), &at(0));
        assert_eq!(one.before, Some(240));
        assert_eq!(one.after, Some(0));
        assert_eq!(one.page_break_before, Some(false));
        let all = spacing_state(&d, &at(0), &at(2));
        assert_eq!(all.before, None);
        assert_eq!(all.after, None);
        assert_eq!(all.page_break_before, None);
        let two = spacing_state(&d, &at(1), &at(2));
        assert_eq!((two.before, two.after), (None, Some(120)));
        // The ends in either order.
        assert_eq!(spacing_state(&d, &at(2), &at(1)), two);
        // Turning it off again.
        set_page_break_before(&mut d, &at(0), &at(2), false);
        assert_eq!(
            spacing_state(&d, &at(0), &at(2)).page_break_before,
            Some(false)
        );
    }

    #[test]
    fn what_is_already_so_stays_shared() {
        let mut d = doc(2);
        let before = d.clone();
        set_page_break_before(&mut d, &at(0), &at(1), false);
        assert!(d.body.blocks[0].is(&before.body.blocks[0]));
    }
}
