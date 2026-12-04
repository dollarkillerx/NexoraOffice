//! More character formats for the selected text: strikethrough (single or
//! double), kinds of underline, character spacing, highlight, capitals,
//! change of case, and "clear formatting".
//!
//! They act on the text with the caret (the word it is in, or what is typed
//! next in an empty paragraph), the selected range, all the text of the
//! selected shapes, or of the selected cells; each is one step of undo and
//! commits a composition first. A state query gives `None` where there is
//! no text and, inside the state, `None` for a value that differs among the
//! runs.

use aster_slides::{Caps, CaseChange, Rgba, Run, UnderlineKind};
use aster_slides::edit::TextPos;

use super::SlideView;
use super::targets::reduce;

/// Strikethrough of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strike {
    None,
    Single,
    Double,
}

/// The character formats of the selected text, as a toolbar or a font
/// dialog shows them. `None` in a field: the runs differ.
#[derive(Clone, Debug, PartialEq)]
pub struct CharState {
    pub strike: Option<Strike>,
    /// Inner `None`: no underline.
    pub underline: Option<Option<UnderlineKind>>,
    /// Points added after each character.
    pub spacing: Option<f32>,
    /// Inner `None`: no highlight.
    pub highlight: Option<Option<Rgba>>,
    pub caps: Option<Caps>,
}

fn strike_of(run: &Run) -> Strike {
    match (run.strike, run.strike_double) {
        (false, _) => Strike::None,
        (true, false) => Strike::Single,
        (true, true) => Strike::Double,
    }
}

impl SlideView {
    /// The character formats of the selected text.
    pub fn char_state(&self) -> Option<CharState> {
        let runs = self.gather(|body, start, end| {
            body.runs_in(start, end)
                .into_iter()
                .map(|r| {
                    (
                        strike_of(r),
                        r.underline.then_some(r.underline_kind),
                        r.spacing,
                        r.highlight,
                        r.caps,
                    )
                })
                .collect()
        });
        Some(CharState {
            strike: reduce(runs.iter().map(|r| r.0).collect())?,
            underline: reduce(runs.iter().map(|r| r.1).collect())?,
            spacing: reduce(runs.iter().map(|r| r.2).collect())?,
            highlight: reduce(runs.iter().map(|r| r.3).collect())?,
            caps: reduce(runs.iter().map(|r| r.4).collect())?,
        })
    }

    /// Strike the selected text through once, twice, or not.
    pub fn set_strike(&mut self, strike: Strike) -> bool {
        self.format_runs(move |r| {
            r.strike = strike != Strike::None;
            r.strike_double = strike == Strike::Double;
        })
    }

    /// Underline the selected text in a kind, or not at all.
    pub fn set_underline_kind(&mut self, kind: Option<UnderlineKind>) -> bool {
        self.format_runs(move |r| {
            r.underline = kind.is_some();
            if let Some(kind) = kind {
                r.underline_kind = kind;
            }
        })
    }

    /// Space the characters of the selected text: points added after each,
    /// from -100 to 1000 (negative tightens). Values outside are brought
    /// inside; one that is not a number is refused.
    pub fn set_char_spacing(&mut self, points: f32) -> bool {
        if !points.is_finite() {
            self.commit_preedit();
            return false;
        }
        let points = points.clamp(-100.0, 1_000.0);
        // Hundredths of a point is what the file holds.
        let points = (points * 100.0).round() / 100.0;
        self.format_runs(move |r| r.spacing = points)
    }

    /// Put a colour behind the selected text, or take it off.
    pub fn set_highlight(&mut self, color: Option<Rgba>) -> bool {
        self.format_runs(move |r| r.highlight = color)
    }

    /// Draw the selected text in capitals or small capitals, or as typed.
    pub fn set_caps(&mut self, caps: Caps) -> bool {
        self.format_runs(move |r| r.caps = caps)
    }

    /// Change the case of the selected text (the word at a caret): the text
    /// changes letter by letter, runs keep their formats, and a selected
    /// range stays selected, ending where its last paragraph now ends.
    /// Returns whether any letter changed.
    pub fn change_case(&mut self, change: CaseChange) -> bool {
        self.commit_preedit();
        if self.presenting {
            return false;
        }
        let targets = self.text_targets();
        if targets.is_empty() {
            return false;
        }
        self.edit(None, move |slide, selection, _| {
            let mut changed = false;
            for target in &targets {
                let Some(body) = super::tables::text_of_mut(slide, target.shape, target.cell)
                else {
                    continue;
                };
                let (start, end) = target.bounds(body);
                let last = |body: &aster_slides::TextBody| {
                    body.paragraphs.get(end.para).map_or(0, |p| p.len())
                };
                let before = last(body);
                if !body.change_case(start, end, change) {
                    continue;
                }
                changed = true;
                let after = last(body);
                // A longer or shorter result ("ß" to "SS") moves the end.
                if let super::Selection::Text { anchor, caret, .. } = selection
                    && start != end
                {
                    for pos in [anchor, caret] {
                        if pos.para == end.para && pos.offset == end.offset {
                            pos.offset = (pos.offset + after).saturating_sub(before);
                        }
                    }
                }
            }
            changed
        })
    }

    /// Take off what was set on the selected text, back to what its level
    /// gives: size, bold, italic, colour and typeface, underline,
    /// strikethrough, raising and lowering, spacing, highlight and
    /// capitals.
    pub fn clear_formatting(&mut self) -> bool {
        self.edit_text(|body, start, end| {
            let before = body.clone();
            let levels = body.level_looks();
            for i in body.paragraphs_in(start, end) {
                let len = body.paragraphs[i].len();
                let (first, last) = (body.clamp(start.min(end)), body.clamp(start.max(end)));
                let from = if i == first.para { first.offset } else { 0 };
                let to = if i == last.para { last.offset } else { len };
                let level = body.paragraphs[i].level;
                body.format(TextPos::new(i, from), TextPos::new(i, to), |r| {
                    r.clear_format(level, &levels);
                });
            }
            *body != before
        })
    }

    /// Apply `f` to the runs of the selected text; returns whether any run
    /// changed.
    fn format_runs(&mut self, f: impl Fn(&mut Run)) -> bool {
        self.edit_text(move |body, start, end| {
            let before = body.clone();
            body.format(start, end, |r| f(r));
            *body != before
        })
    }
}
