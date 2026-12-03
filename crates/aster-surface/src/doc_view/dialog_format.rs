//! What the Paragraph and Font dialogs show and set: every field of the
//! paragraphs and of the text of the selection, with the fields that differ
//! reported as mixed, and a call that sets only the fields given.
//!
//! Lengths here are points (the model's twips divided by 20). Each setter is
//! one step of undo, does nothing while an input method composes (`Ok(false)`),
//! and refuses a value out of range with the field's name, changing nothing.
//! See [`aster_writer::edit`] (`para.rs`) for the limits of the paragraph
//! fields.

use aster_writer::edit::{self, ParagraphField, ParagraphFormat, ParagraphFormatError, record};
use aster_writer::{LineSpacing, RunPatch, Twips};

use super::DocView;
use super::format::Tri;

/// Twips in a point.
const TWIPS_PT: f32 = 20.0;

/// The most characters are spaced out or pulled together, in points (the
/// model's limit of 1584 points).
pub const MAX_CHAR_SPACING: f32 = 1584.0;
/// The most text is raised or lowered, in points (what a file can say).
pub const MAX_RAISE: f32 = 1500.0;

/// How lines are spaced, as the Paragraph dialog offers it. The three
/// multiples are what the model holds as `Multiple(1.0)`, `Multiple(1.5)`
/// and `Multiple(2.0)`: reading gives them back by those names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineRule {
    Single,
    OnePointFive,
    Double,
    /// At least this many points.
    AtLeast(f32),
    /// Exactly this many points.
    Exactly(f32),
    /// This multiple of the single line height (0.06 to 132).
    Multiple(f32),
}

impl LineRule {
    pub(super) fn of(line: LineSpacing) -> LineRule {
        match line {
            LineSpacing::Multiple(1.0) => LineRule::Single,
            LineSpacing::Multiple(1.5) => LineRule::OnePointFive,
            LineSpacing::Multiple(2.0) => LineRule::Double,
            LineSpacing::Multiple(m) => LineRule::Multiple(m),
            LineSpacing::AtLeast(t) => LineRule::AtLeast(t as f32 / TWIPS_PT),
            LineSpacing::Exactly(t) => LineRule::Exactly(t as f32 / TWIPS_PT),
        }
    }

    /// The model's value; a point value that is not a number is kept out
    /// of range so that validation names the field.
    pub(super) fn to_model(self) -> LineSpacing {
        match self {
            LineRule::Single => LineSpacing::Multiple(1.0),
            LineRule::OnePointFive => LineSpacing::Multiple(1.5),
            LineRule::Double => LineSpacing::Multiple(2.0),
            LineRule::AtLeast(p) => LineSpacing::AtLeast(twips(p)),
            LineRule::Exactly(p) => LineSpacing::Exactly(twips(p)),
            LineRule::Multiple(m) => LineSpacing::Multiple(if m.is_nan() { 0.0 } else { m }),
        }
    }
}

/// Points to twips, rounded; a value that is not a number, or too big, comes
/// out beyond every limit so that validation refuses it.
pub(super) fn twips(points: f32) -> Twips {
    if points.is_nan() {
        return Twips::MAX;
    }
    (points * TWIPS_PT).round().clamp(-1.0e9, 1.0e9) as Twips
}

pub(super) fn points(twips: Option<Twips>) -> Option<f32> {
    twips.map(|t| t as f32 / TWIPS_PT)
}

/// The paragraph fields of the dialog, in points. From
/// [`DocView::paragraph_format`] a field is `None` where the paragraphs of
/// the selection differ; given to [`DocView::set_paragraph_format`] a
/// `None` field is left as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ParagraphDialog {
    pub left_indent: Option<f32>,
    pub right_indent: Option<f32>,
    /// The first line's extra indent: positive for a first-line indent,
    /// negative for a hanging indent (the dialog's "special" and "by").
    pub first_line: Option<f32>,
    pub space_before: Option<f32>,
    pub space_after: Option<f32>,
    pub line: Option<LineRule>,
    pub keep_with_next: Option<bool>,
    pub keep_lines_together: Option<bool>,
    pub widow_control: Option<bool>,
    pub page_break_before: Option<bool>,
}

/// The character fields of the dialog for the selection (or the caret).
/// `Tri::Mixed` where the text differs; `None` for the two lengths where it
/// differs. Points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CharacterDialog {
    pub superscript: Tri,
    pub subscript: Tri,
    pub small_caps: Tri,
    pub all_caps: Tri,
    pub double_strike: Tri,
    pub hidden: Tri,
    /// Added between characters; negative for condensed.
    pub spacing: Option<f32>,
    /// Raised above the baseline; negative for lowered.
    pub raise: Option<f32>,
}

/// What to set: only the fields that are `Some`. Superscript and subscript
/// cannot both be set (a refusal naming [`CharacterField::Script`]); double
/// strikethrough replaces single strikethrough.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CharacterPatch {
    pub superscript: Option<bool>,
    pub subscript: Option<bool>,
    pub small_caps: Option<bool>,
    pub all_caps: Option<bool>,
    pub double_strike: Option<bool>,
    pub hidden: Option<bool>,
    /// Points, -1584 to 1584 (held to a twip).
    pub spacing: Option<f32>,
    /// Points, -1500 to 1500 (held to half a point).
    pub raise: Option<f32>,
}

/// A field of [`CharacterPatch`], for a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharacterField {
    Spacing,
    Raise,
    /// Superscript and subscript were both asked for.
    Script,
}

/// Why a character format was refused: the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharacterFormatError(pub CharacterField);

impl DocView {
    // --- Paragraph ---

    /// What the Paragraph dialog shows for the paragraphs of the selection
    /// (the caret's paragraph for a caret): see [`ParagraphDialog`]. All
    /// `None` when there is no selection.
    pub fn paragraph_format(&self) -> ParagraphDialog {
        let Some((from, to)) = self.look_ends() else {
            return ParagraphDialog::default();
        };
        let f = edit::paragraph_format(&self.document, &from, &to);
        ParagraphDialog {
            left_indent: points(f.left_indent),
            right_indent: points(f.right_indent),
            first_line: points(f.first_line),
            space_before: points(f.space_before),
            space_after: points(f.space_after),
            line: f.line.map(LineRule::of),
            keep_with_next: f.keep_with_next,
            keep_lines_together: f.keep_lines_together,
            widow_control: f.widow_control,
            page_break_before: f.page_break_before,
        }
    }

    /// Set the fields of `patch` that are `Some` on every paragraph of the
    /// selection, as one step of undo (see [`ParagraphDialog`]).
    /// `Ok(true)` when something changed; `Ok(false)` when nothing did (the
    /// paragraphs already had it, or an input method is composing); `Err`
    /// with the field that is out of range, changing nothing, whatever else
    /// holds. Outside the body "page break before" is left out, as in
    /// [`DocView::set_page_break_before`].
    pub fn set_paragraph_format(
        &mut self,
        patch: ParagraphDialog,
    ) -> Result<bool, ParagraphFormatError> {
        let mut format = ParagraphFormat {
            left_indent: patch.left_indent.map(twips),
            right_indent: patch.right_indent.map(twips),
            first_line: patch.first_line.map(twips),
            space_before: patch.space_before.map(twips),
            space_after: patch.space_after.map(twips),
            line: patch.line.map(LineRule::to_model),
            keep_with_next: patch.keep_with_next,
            keep_lines_together: patch.keep_lines_together,
            widow_control: patch.widow_control,
            page_break_before: patch.page_break_before,
        };
        // A line spacing that is not a number names its field.
        if let Some(LineRule::Multiple(m)) = patch.line
            && m.is_nan()
        {
            return Err(ParagraphFormatError(ParagraphField::LineSpacing));
        }
        edit::validate_paragraph_format(&format)?;
        if self.compose.is_some() || self.new_marginal.is_some() {
            return Ok(false);
        }
        if !self.active_story().is_body() {
            format.page_break_before = None;
        }
        // While tracking, the change is recorded as a paragraph property
        // change (`pPrChange`) like the other paragraph settings.
        let who = self.recorder();
        Ok(self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            let mut changed = false;
            record::format(document, who.as_ref(), &from, &to, |d| {
                changed = matches!(edit::set_paragraph_format(d, &from, &to, &format), Ok(true));
            });
            changed.then(|| selection.clone())
        }))
    }

    // --- Character ---

    /// What the Font dialog shows for the text of the selection (the text
    /// typed next at a caret): see [`CharacterDialog`].
    pub fn character_format(&self) -> CharacterDialog {
        use aster_writer::VertAlign;
        let looks = self.looks();
        let same = |f: &dyn Fn(&aster_writer::RunLook) -> f32| -> Option<f32> {
            let first = looks.first().map(f)?;
            looks.iter().all(|l| f(l) == first).then_some(first)
        };
        CharacterDialog {
            superscript: Tri::of(looks.iter().map(|l| l.position == VertAlign::Superscript)),
            subscript: Tri::of(looks.iter().map(|l| l.position == VertAlign::Subscript)),
            small_caps: Tri::of(looks.iter().map(|l| l.small_caps)),
            all_caps: Tri::of(looks.iter().map(|l| l.caps)),
            double_strike: Tri::of(looks.iter().map(|l| l.double_strike)),
            hidden: Tri::of(looks.iter().map(|l| l.hidden)),
            spacing: same(&|l| l.spacing as f32 / TWIPS_PT),
            raise: same(&|l| l.raise),
        }
    }

    /// Set the fields of `patch` that are `Some` on the text of the selection
    /// (at a caret on the text typed next), as one step of undo. `Ok(true)`
    /// when something changed or is waiting for typed text; `Ok(false)` when
    /// nothing did (the text already had it, or an input method is
    /// composing); `Err` with the field that is out of range, changing
    /// nothing.
    pub fn set_character_format(
        &mut self,
        patch: CharacterPatch,
    ) -> Result<bool, CharacterFormatError> {
        let bad = |field| Err(CharacterFormatError(field));
        if patch.superscript == Some(true) && patch.subscript == Some(true) {
            return bad(CharacterField::Script);
        }
        let spacing = match patch.spacing {
            Some(p) if !p.is_finite() || p.abs() > MAX_CHAR_SPACING => {
                return bad(CharacterField::Spacing);
            }
            Some(p) => Some(twips(p)),
            None => None,
        };
        let raise = match patch.raise {
            Some(p) if !p.is_finite() || p.abs() > MAX_RAISE => {
                return bad(CharacterField::Raise);
            }
            // The file holds half points.
            Some(p) => Some((p * 2.0).round() / 2.0),
            None => None,
        };
        if self.compose.is_some() {
            return Ok(false);
        }
        let run = RunPatch {
            superscript: patch.superscript,
            subscript: patch.subscript,
            small_caps: patch.small_caps,
            caps: patch.all_caps,
            double_strike: patch.double_strike,
            hidden: patch.hidden,
            spacing,
            raise,
            ..RunPatch::default()
        };
        if run.is_empty() {
            return Ok(false);
        }
        self.ensure_paragraph();
        Ok(self.patch_run(run))
    }
}
