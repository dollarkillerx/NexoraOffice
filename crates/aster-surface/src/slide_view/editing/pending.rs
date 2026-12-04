//! A character format chosen with the caret where there is no word: between
//! two spaces, after the last one, at the end of a line of text. It is
//! kept (not written anywhere) until the next typed text takes it, shows in
//! the state queries, and goes when the caret moves, another shape or cell
//! is selected, or anything else is done. In an empty paragraph the format
//! is set on the paragraph's end mark as before (`TextBody::format`).

use aster_slides::edit::TextPos;
use aster_slides::{Run, TextBody};

use super::{Selection, TextFormat, TextLook, apply_text_format, look_of_range, tables};
use crate::slide_view::SlideView;

/// The format waiting for typed text, if any.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PendingFormat(Option<Pending>);

/// The format waiting for typed text, and where the caret was.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pending {
    shape: usize,
    cell: Option<(usize, usize)>,
    caret: TextPos,
    /// The run the typed text will be (its text is empty).
    run: Run,
}

/// Whether `format` is one that can wait for typed text.
fn is_character_format(format: &TextFormat) -> bool {
    matches!(
        format,
        TextFormat::Bold
            | TextFormat::Italic
            | TextFormat::Underline
            | TextFormat::Strike
            | TextFormat::Size(_)
            | TextFormat::SizeStep(_)
            | TextFormat::Color(_)
            | TextFormat::Font(_)
            | TextFormat::Superscript
            | TextFormat::Subscript
    )
}

/// Make the text between `start` and `end` of `body` look as `run`.
pub(super) fn restyle(body: &mut TextBody, start: TextPos, end: TextPos, run: &Run) {
    body.format(start, end, |r| {
        let text = std::mem::take(&mut r.text);
        *r = run.clone();
        r.text = text;
    });
}

type CellAt = Option<(usize, usize)>;

impl SlideView {
    /// The caret of a selection that is only a caret in text.
    fn bare_caret(&self) -> Option<(usize, CellAt, TextPos)> {
        match self.selection {
            Selection::Text {
                shape,
                cell,
                anchor,
                caret,
            } if anchor == caret => Some((shape, cell, caret)),
            _ => None,
        }
    }

    /// The pending format, when the caret is still where it was set.
    fn pending_here(&self) -> Option<&Pending> {
        let (shape, cell, caret) = self.bare_caret()?;
        self.pending
            .0
            .as_ref()
            .filter(|p| p.shape == shape && p.cell == cell && p.caret == caret)
    }

    /// Whether a character format waits for the next typed text.
    pub fn has_pending_format(&self) -> bool {
        self.pending_here().is_some()
    }

    fn caret_body(&self, shape: usize, cell: CellAt) -> Option<&TextBody> {
        tables::text_of(
            self.presentation
                .slides
                .get(self.current)?
                .shapes
                .get(shape)?,
            cell,
        )
    }

    /// How the text the caret is in looks with the pending format on it; the
    /// outer `None` when no format is pending.
    pub(super) fn pending_look(&self) -> Option<Option<TextLook>> {
        let pending = self.pending_here()?;
        let mut probe = self.caret_body(pending.shape, pending.cell)?.clone();
        let end = probe.insert(pending.caret, "x");
        restyle(&mut probe, pending.caret, end, &pending.run);
        Some(look_of_range(&probe, pending.caret, end))
    }

    /// Take the format `format` at a caret that touches no word and keep it
    /// for the next typed text; `None` when this is not such a case (the
    /// command goes its usual way).
    pub(super) fn format_pending(&mut self, format: &TextFormat) -> Option<bool> {
        if !is_character_format(format) {
            return None;
        }
        let (shape, cell, caret) = self.bare_caret()?;
        let body = self.caret_body(shape, cell)?;
        let at = body.clamp(caret);
        let word = body.word_for_caret(at);
        if body.paragraphs.get(at.para)?.is_empty() || word.0 != word.1 {
            return None;
        }
        // What the text typed here would be, with the format on it.
        let look = self.look()?;
        let mut probe = body.clone();
        let end = probe.insert(at, "x");
        if let Some(pending) = self.pending_here() {
            restyle(&mut probe, at, end, &pending.run);
        }
        if !apply_text_format(&mut probe, at, end, format, &look) {
            return Some(false);
        }
        let mut run = probe.run_at(end)?.clone();
        run.text.clear();
        self.pending.0 = Some(Pending {
            shape,
            cell,
            caret,
            run,
        });
        Some(true)
    }

    /// The pending format, taken for the text about to be typed.
    pub(super) fn take_pending(&mut self) -> Option<Run> {
        let found = self.pending_here().map(|p| p.run.clone());
        self.pending.0 = None;
        found
    }

    /// Forget the pending format.
    pub(super) fn drop_pending(&mut self) {
        self.pending.0 = None;
    }
}
