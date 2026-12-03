//! Paragraph spacing and "page break before", and what the paragraphs of a
//! selection have of them.
//!
//! [`set_space_before`](super::set_space_before) and
//! [`set_space_after`](super::set_space_after) set the space (in twips; a
//! value set by hand replaces an automatic one); [`set_page_break_before`]
//! sets whether the paragraphs start on a new page. [`spacing_state`] says
//! what the paragraphs of the range have, `None` where they differ.
//!
//! **The paragraph dialog.** [`paragraph_format`] says what the paragraphs of
//! a range have of indents, spacing, line spacing and the pagination switches
//! (keep with next, keep lines together, widow and orphan control, page break
//! before), a field `None` where they differ. [`set_paragraph_format`] sets
//! the fields given (a [`ParagraphFormat`] used as a patch: `None` leaves the
//! field alone) on every paragraph of the range, as one edit; a value out of
//! range is refused, naming the field, and nothing changes. All lengths are
//! twips. The first-line indent is signed: positive indents the first line,
//! negative is a hanging indent. Spacing set by hand replaces an automatic
//! space, as [`set_space_before`](super::set_space_before) does.

use super::{Document, Pos, Twips, for_paragraphs};
use crate::{LineSpacing, ParaProps};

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

/// The most an indent can be, and the least (negative: into the margin), in
/// twips: Word's own limit of 22 inches.
pub const MAX_INDENT: Twips = 31_680;
/// The smallest exact line height, in twips (0.7 points, as in Word).
pub const MIN_EXACT_LINE: Twips = 14;
/// The smallest and largest line-spacing multiple (Word's 0.06 and 132).
pub const MIN_MULTIPLE: f32 = 0.06;
pub const MAX_MULTIPLE: f32 = 132.0;

/// The fields of the paragraph dialog. As a state every field is `None`
/// where the paragraphs differ (and for a range with no paragraph); as a
/// patch for [`set_paragraph_format`] `None` leaves the field as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ParagraphFormat {
    /// From the margin to the text, twips.
    pub left_indent: Option<Twips>,
    pub right_indent: Option<Twips>,
    /// The first line's extra indent, twips: positive for a first-line
    /// indent, negative for a hanging one, 0 for neither.
    pub first_line: Option<Twips>,
    pub space_before: Option<Twips>,
    pub space_after: Option<Twips>,
    pub line: Option<LineSpacing>,
    pub keep_with_next: Option<bool>,
    pub keep_lines_together: Option<bool>,
    pub widow_control: Option<bool>,
    pub page_break_before: Option<bool>,
}

/// A field of [`ParagraphFormat`], for a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParagraphField {
    LeftIndent,
    RightIndent,
    FirstLine,
    SpaceBefore,
    SpaceAfter,
    LineSpacing,
}

/// Why a paragraph format was refused: the field that is out of range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParagraphFormatError(pub ParagraphField);

/// Whether every field given is in range: an indent within
/// [`MAX_INDENT`] either way, spacing 0 to [`MAX_SPACING`], a line spacing
/// that is a finite multiple of [`MIN_MULTIPLE`] to [`MAX_MULTIPLE`], an
/// at-least height 0 to [`MAX_SPACING`] or an exact one [`MIN_EXACT_LINE`]
/// to [`MAX_SPACING`].
pub fn validate_format(patch: &ParagraphFormat) -> Result<(), ParagraphFormatError> {
    let within = |v: Option<Twips>, low: Twips, field| match v {
        Some(v) if !(low..=MAX_INDENT).contains(&v) => Err(ParagraphFormatError(field)),
        _ => Ok(()),
    };
    within(patch.left_indent, -MAX_INDENT, ParagraphField::LeftIndent)?;
    within(patch.right_indent, -MAX_INDENT, ParagraphField::RightIndent)?;
    within(patch.first_line, -MAX_INDENT, ParagraphField::FirstLine)?;
    within(patch.space_before, 0, ParagraphField::SpaceBefore)?;
    within(patch.space_after, 0, ParagraphField::SpaceAfter)?;
    let bad = ParagraphFormatError(ParagraphField::LineSpacing);
    match patch.line {
        Some(LineSpacing::Multiple(m)) if !(MIN_MULTIPLE..=MAX_MULTIPLE).contains(&m) => Err(bad),
        Some(LineSpacing::AtLeast(h)) if !(0..=MAX_SPACING).contains(&h) => Err(bad),
        Some(LineSpacing::Exactly(h)) if !(MIN_EXACT_LINE..=MAX_SPACING).contains(&h) => Err(bad),
        _ => Ok(()),
    }
}

fn format_of(p: &ParaProps) -> ParagraphFormat {
    ParagraphFormat {
        left_indent: Some(p.indent_left),
        right_indent: Some(p.indent_right),
        first_line: Some(p.first_line),
        space_before: Some(p.space_before),
        space_after: Some(p.space_after),
        line: Some(p.line),
        keep_with_next: Some(p.keep_next),
        keep_lines_together: Some(p.keep_lines),
        widow_control: Some(p.widow_control),
        page_break_before: Some(p.page_break_before),
    }
}

fn put(props: &mut ParaProps, patch: &ParagraphFormat) {
    if let Some(v) = patch.left_indent {
        props.indent_left = v;
    }
    if let Some(v) = patch.right_indent {
        props.indent_right = v;
    }
    if let Some(v) = patch.first_line {
        props.first_line = v;
    }
    if let Some(v) = patch.space_before {
        props.space_before = v;
        props.space_before_auto = false;
    }
    if let Some(v) = patch.space_after {
        props.space_after = v;
        props.space_after_auto = false;
    }
    if let Some(v) = patch.line {
        props.line = v;
    }
    if let Some(v) = patch.keep_with_next {
        props.keep_next = v;
    }
    if let Some(v) = patch.keep_lines_together {
        props.keep_lines = v;
    }
    if let Some(v) = patch.widow_control {
        props.widow_control = v;
    }
    if let Some(v) = patch.page_break_before {
        props.page_break_before = v;
    }
}

/// Give the paragraphs the range touches the fields of `patch` (see the
/// module documentation). Returns whether anything changed; `Err` (and no
/// change) when a field is out of range. Paragraphs that already have it
/// stay shared.
pub fn set_paragraph_format(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    patch: &ParagraphFormat,
) -> Result<bool, ParagraphFormatError> {
    validate_format(patch)?;
    let mut changed = false;
    for_paragraphs(
        doc,
        from,
        to,
        |p| {
            put(&mut p.props, patch);
            changed = true;
        },
        |p| {
            let mut after = p.props.clone();
            put(&mut after, patch);
            after != p.props
        },
    );
    Ok(changed)
}

/// What the paragraphs from `from` to `to` (in one story) have of the
/// dialog's fields; `None` in a field where they differ, and in every field
/// for a range that has no paragraph.
pub fn paragraph_format(doc: &Document, from: &Pos, to: &Pos) -> ParagraphFormat {
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    if from.path.story != to.path.story {
        return ParagraphFormat::default();
    }
    let mut state: Option<ParagraphFormat> = None;
    for (path, p) in doc.paragraphs_in(from.path.story) {
        if path < from.path || path > to.path {
            continue;
        }
        let now = format_of(&p.props);
        state = Some(match state {
            None => now,
            Some(was) => ParagraphFormat {
                left_indent: was.left_indent.filter(|v| Some(*v) == now.left_indent),
                right_indent: was.right_indent.filter(|v| Some(*v) == now.right_indent),
                first_line: was.first_line.filter(|v| Some(*v) == now.first_line),
                space_before: was.space_before.filter(|v| Some(*v) == now.space_before),
                space_after: was.space_after.filter(|v| Some(*v) == now.space_after),
                line: was.line.filter(|v| Some(*v) == now.line),
                keep_with_next: was
                    .keep_with_next
                    .filter(|v| Some(*v) == now.keep_with_next),
                keep_lines_together: was
                    .keep_lines_together
                    .filter(|v| Some(*v) == now.keep_lines_together),
                widow_control: was.widow_control.filter(|v| Some(*v) == now.widow_control),
                page_break_before: was
                    .page_break_before
                    .filter(|v| Some(*v) == now.page_break_before),
            },
        });
    }
    state.unwrap_or_default()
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
    fn the_paragraph_format_is_asked_with_mixed_fields_and_set_as_given() {
        let mut d = doc(3);
        let patch = ParagraphFormat {
            left_indent: Some(720),
            first_line: Some(-360),
            line: Some(LineSpacing::Exactly(300)),
            keep_with_next: Some(true),
            ..ParagraphFormat::default()
        };
        assert_eq!(
            set_paragraph_format(&mut d, &at(0), &at(1), &patch),
            Ok(true)
        );
        let two = paragraph_format(&d, &at(0), &at(1));
        assert_eq!(two.left_indent, Some(720));
        assert_eq!(two.first_line, Some(-360));
        assert_eq!(two.line, Some(LineSpacing::Exactly(300)));
        assert_eq!(two.keep_with_next, Some(true));
        // Fields not given kept what they had.
        assert_eq!(two.right_indent, Some(0));
        assert_eq!(two.widow_control, Some(true));
        // Over the third paragraph too, the fields that differ are mixed.
        let all = paragraph_format(&d, &at(2), &at(0));
        assert_eq!(all.left_indent, None);
        assert_eq!(all.line, None);
        assert_eq!(all.keep_with_next, None);
        assert_eq!(all.right_indent, Some(0));
        // Setting the same again changes nothing.
        assert_eq!(
            set_paragraph_format(&mut d, &at(0), &at(1), &patch),
            Ok(false)
        );
    }

    #[test]
    fn a_value_out_of_range_is_refused_naming_the_field() {
        let mut d = doc(1);
        let before = d.clone();
        let only = ParagraphFormat::default();
        let bad =
            |patch: ParagraphFormat| set_paragraph_format(&mut d.clone(), &at(0), &at(0), &patch);
        let field = |f| Err(ParagraphFormatError(f));
        assert_eq!(
            bad(ParagraphFormat {
                left_indent: Some(40_000),
                ..only
            }),
            field(ParagraphField::LeftIndent)
        );
        assert_eq!(
            bad(ParagraphFormat {
                right_indent: Some(-40_000),
                ..only
            }),
            field(ParagraphField::RightIndent)
        );
        assert_eq!(
            bad(ParagraphFormat {
                first_line: Some(-40_000),
                ..only
            }),
            field(ParagraphField::FirstLine)
        );
        assert_eq!(
            bad(ParagraphFormat {
                space_before: Some(-1),
                ..only
            }),
            field(ParagraphField::SpaceBefore)
        );
        assert_eq!(
            bad(ParagraphFormat {
                space_after: Some(40_000),
                ..only
            }),
            field(ParagraphField::SpaceAfter)
        );
        for line in [
            LineSpacing::Multiple(f32::NAN),
            LineSpacing::Multiple(0.0),
            LineSpacing::Multiple(200.0),
            LineSpacing::AtLeast(-5),
            LineSpacing::Exactly(0),
        ] {
            assert_eq!(
                bad(ParagraphFormat {
                    line: Some(line),
                    ..only
                }),
                field(ParagraphField::LineSpacing),
                "{line:?}"
            );
        }
        // A good field beside a bad one: nothing is set.
        let mixed = ParagraphFormat {
            keep_lines_together: Some(true),
            space_after: Some(-3),
            ..only
        };
        assert!(set_paragraph_format(&mut d, &at(0), &at(0), &mixed).is_err());
        assert_eq!(d, before);
    }

    #[test]
    fn a_spacing_set_here_replaces_an_automatic_one() {
        let mut d = doc(1);
        if let Some(p) = d.paragraph_mut(&at(0).path) {
            p.props.space_before_auto = true;
            p.props.space_before = 280;
        }
        let patch = ParagraphFormat {
            space_before: Some(280),
            ..ParagraphFormat::default()
        };
        assert_eq!(
            set_paragraph_format(&mut d, &at(0), &at(0), &patch),
            Ok(true)
        );
        assert!(!d.paragraph(&at(0).path).unwrap().props.space_before_auto);
    }

    #[test]
    fn what_is_already_so_stays_shared() {
        let mut d = doc(2);
        let before = d.clone();
        set_page_break_before(&mut d, &at(0), &at(1), false);
        assert!(d.body.blocks[0].is(&before.body.blocks[0]));
        let same = ParagraphFormat {
            widow_control: Some(true),
            ..ParagraphFormat::default()
        };
        assert_eq!(
            set_paragraph_format(&mut d, &at(0), &at(1), &same),
            Ok(false)
        );
        assert!(d.body.blocks[1].is(&before.body.blocks[1]));
    }
}
