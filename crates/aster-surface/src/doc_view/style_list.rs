//! What the style, bullets and numbering, tab stops and clear-formatting
//! commands of the menus and dialogs need.
//!
//! Lengths here are points (the model's twips divided by 20), as in the
//! Paragraph and Font dialogs ([`super::dialog_format`]). Every command that
//! changes the document is one step of undo and does nothing while an input
//! method composes (`false`, `Ok(false)` or `Err` is not returned for that:
//! the answer is the same as for "nothing changed"). Style changes are not
//! recorded as tracked changes; list kind, tab stops and clear formatting
//! are, as formatting changes, while tracking is on.

use aster_writer::edit::list::{self, ListKind, NumberingState};
use aster_writer::edit::style::{self as model_style, StyleError, StylePatch};
use aster_writer::edit::{self, TabError, record};
use aster_writer::{Align, TabAlign, TabLeader, TabStop, Underline, UnderlineStyle};

use super::DocView;
use super::dialog_format::{LineRule, points, twips};
use crate::text_surface::Rgba8;

/// What the style dialog shows for a paragraph style: the style as it comes
/// to, down to the document defaults. Lengths and the size are points.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleDialog {
    pub id: String,
    pub name: String,
    pub based_on: Option<String>,
    /// The styles to choose from as the one this style is based on: id and
    /// name, best first (not this style, none that is based on it).
    pub based_on_choices: Vec<(String, String)>,
    /// The style of the paragraph after one of this style; `None` for the
    /// same style.
    pub next: Option<String>,
    /// The Latin typeface; `None` for the document's own.
    pub font: Option<String>,
    pub east_asian_font: Option<String>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// `None` for automatic.
    pub color: Option<Rgba8>,
    pub align: Align,
    pub left_indent: f32,
    pub right_indent: f32,
    /// Positive for a first-line indent, negative for a hanging one.
    pub first_line: f32,
    pub space_before: f32,
    pub space_after: f32,
    pub line: LineRule,
    pub keep_with_next: bool,
    pub page_break_before: bool,
}

/// The fields of a style to change: only what is `Some` is set. Lengths and
/// the size are points. Ranges are those of the paragraph and font dialogs;
/// the size is 1 to 1638 points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleChange {
    /// `Some(None)` for the document's own typeface.
    pub font: Option<Option<String>>,
    pub east_asian_font: Option<Option<String>>,
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    /// `Some(None)` for automatic.
    pub color: Option<Option<Rgba8>>,
    pub align: Option<Align>,
    pub left_indent: Option<f32>,
    pub right_indent: Option<f32>,
    pub first_line: Option<f32>,
    pub space_before: Option<f32>,
    pub space_after: Option<f32>,
    pub line: Option<LineRule>,
    pub keep_with_next: Option<bool>,
    pub page_break_before: Option<bool>,
    /// The style after this one; `Some(None)` for the same style.
    pub next: Option<Option<String>>,
    /// The style this one is based on; `Some(None)` for none. A style of
    /// another kind, the style itself and a style that is based on it are
    /// refused (`BasedOnWrongKind`, `BasedOnSelf`, `BasedOnCycle`).
    pub based_on: Option<Option<String>>,
}

/// One tab stop in the dialog: the position from the left margin in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStopDialog {
    pub position: f32,
    pub align: TabAlign,
    pub leader: TabLeader,
}

fn arc(name: &str) -> std::sync::Arc<str> {
    name.into()
}

impl DocView {
    // --- Styles ---

    /// What the style dialog shows for the paragraph style `id`; `None` for
    /// an id that is no paragraph style of the document. The paragraph
    /// styles to offer are [`DocView::paragraph_styles`].
    pub fn style_format(&self, id: &str) -> Option<StyleDialog> {
        let f = model_style::style_format(&self.document, id)?;
        Some(StyleDialog {
            id: f.id.to_string(),
            name: f.name,
            based_on: f.based_on.map(|s| s.to_string()),
            based_on_choices: f
                .based_on_choices
                .into_iter()
                .map(|r| (r.id.to_string(), r.name))
                .collect(),
            next: f.next.map(|s| s.to_string()),
            font: f.font.map(|s| s.to_string()),
            east_asian_font: f.east_asian_font.map(|s| s.to_string()),
            size: f.size,
            bold: f.bold,
            italic: f.italic,
            underline: f.underline.is_some(),
            color: f.color,
            align: f.align,
            left_indent: points(Some(f.left_indent)).unwrap_or(0.0),
            right_indent: points(Some(f.right_indent)).unwrap_or(0.0),
            first_line: points(Some(f.first_line)).unwrap_or(0.0),
            space_before: points(Some(f.space_before)).unwrap_or(0.0),
            space_after: points(Some(f.space_after)).unwrap_or(0.0),
            line: LineRule::of(f.line),
            keep_with_next: f.keep_with_next,
            page_break_before: f.page_break_before,
        })
    }

    /// The style commands can be used: an input method is not composing.
    pub fn can_edit_styles(&self) -> bool {
        self.compose.is_none() && self.new_marginal.is_none()
    }

    /// Set the fields of `change` on the paragraph style `id` and resolve
    /// everything that takes its look from it again: the styles based on it
    /// and every paragraph and run (direct formatting stays). One step of
    /// undo, not recorded as a tracked change. `Ok(true)` when something
    /// changed; `Ok(false)` when nothing did or an input method is
    /// composing; `Err` for a style that is not in the document or is not
    /// a paragraph style, and for a value out of range (naming the field),
    /// changing nothing.
    pub fn modify_style(&mut self, id: &str, change: &StyleChange) -> Result<bool, StyleError> {
        let patch = patch_of(change)?;
        if !self.can_edit_styles() {
            return Ok(false);
        }
        // Check on a copy first so that an error changes nothing.
        let mut probe = self.document.clone();
        model_style::modify_style(&mut probe, id, &patch)?;
        let id = id.to_owned();
        Ok(self.apply(None, true, |document, selection| {
            matches!(model_style::modify_style(document, &id, &patch), Ok(true))
                .then(|| selection.clone())
        }))
    }

    /// Make a new paragraph style named `name` (1 to 100 characters, not
    /// that of a style, ignoring case), based on the paragraph style
    /// `based_on` (`None`: the style of the paragraph at the caret when
    /// `from_caret`, else the document's default), and return its id. With
    /// `from_caret` the style takes the direct formatting of the paragraph
    /// the caret is in and the character formatting all of its text has in
    /// common, and the paragraph is given the style. One step of undo, not
    /// recorded. `Err` changes nothing; `Err(NoParagraph)` is also what an
    /// input method composing gives.
    pub fn add_style(
        &mut self,
        name: &str,
        based_on: Option<&str>,
        from_caret: bool,
    ) -> Result<String, StyleError> {
        if !self.can_edit_styles() {
            return Err(StyleError::NoParagraph);
        }
        let from = if from_caret { self.caret_pos() } else { None };
        if from_caret && from.is_none() {
            return Err(StyleError::NoParagraph);
        }
        let mut probe = self.document.clone();
        let id = model_style::add_style(&mut probe, name, based_on, from.as_ref())?;
        let (name, based_on) = (name.to_owned(), based_on.map(str::to_owned));
        let made = self.apply(None, true, |document, selection| {
            model_style::add_style(document, &name, based_on.as_deref(), from.as_ref())
                .ok()
                .map(|_| selection.clone())
        });
        if made {
            Ok(id.to_string())
        } else {
            Err(StyleError::NoParagraph)
        }
    }

    /// Word's "update style to match selection": the paragraph style `id`
    /// takes the formatting of the paragraph at the caret (see
    /// [`DocView::add_style`]). One step of undo. `Ok(false)` where the
    /// paragraph already looks like the style or an input method composes.
    pub fn update_style_from_selection(&mut self, id: &str) -> Result<bool, StyleError> {
        if !self.can_edit_styles() {
            return Ok(false);
        }
        let Some(at) = self.caret_pos() else {
            return Err(StyleError::NoParagraph);
        };
        let mut probe = self.document.clone();
        model_style::update_style_from(&mut probe, id, &at)?;
        let id = id.to_owned();
        Ok(self.apply(None, true, |document, selection| {
            matches!(model_style::update_style_from(document, &id, &at), Ok(true))
                .then(|| selection.clone())
        }))
    }

    // --- Lists ---

    /// The kind of list the paragraphs of the selection are items of, for
    /// the check marks of the bullets and numbering menus; `None` where they
    /// are not all items of one kind (or of another shape).
    pub fn list_kind(&self) -> Option<ListKind> {
        let (from, to) = self.look_ends()?;
        list::list_kind_at(&self.document, &from, &to)
    }

    /// Make the paragraphs of the selection items of a list of `kind`, each
    /// at its level. One step of undo, recorded as a formatting change while
    /// tracking. `false` where nothing changed or an input method composes.
    pub fn set_list_kind(&mut self, kind: ListKind) -> bool {
        if self.compose.is_some() {
            return false;
        }
        self.paragraph_edit(move |d, f, t| {
            list::set_list_kind(d, f, t, kind);
        })
    }

    /// Which numbering commands apply to the paragraph at the caret (all
    /// false when an input method composes).
    pub fn numbering_state(&self) -> NumberingState {
        match self.caret_pos() {
            Some(at) if self.compose.is_none() => list::numbering_state(&self.document, &at),
            _ => NumberingState::default(),
        }
    }

    /// The item at the caret starts again at 1, and the items of its list
    /// after it follow. One step of undo. `false` where it does not apply.
    pub fn restart_numbering(&mut self) -> bool {
        self.numbering_edit(list::restart_numbering)
    }

    /// The item at the caret and the items of its list after it go on
    /// counting the nearest earlier list of the same kind and level.
    pub fn continue_numbering(&mut self) -> bool {
        self.numbering_edit(list::continue_numbering)
    }

    /// The item at the caret gets the number `n` (1 to 32767), and the items
    /// after it count on from there. `false` for another `n` or where it
    /// does not apply.
    pub fn set_number_value(&mut self, n: u32) -> bool {
        self.numbering_edit(move |d, at| list::set_number_value(d, at, n))
    }

    fn numbering_edit(
        &mut self,
        change: impl FnOnce(&mut aster_writer::Document, &aster_writer::Pos) -> bool,
    ) -> bool {
        if self.compose.is_some() {
            return false;
        }
        let Some(at) = self.caret_pos() else {
            return false;
        };
        self.apply(None, true, |document, selection| {
            change(document, &at).then(|| selection.clone())
        })
    }

    // --- Tab stops ---

    /// The tab stops of the paragraphs of the selection; `None` where they
    /// differ. Positions are points from the left margin.
    pub fn tab_stops(&self) -> Option<Vec<TabStopDialog>> {
        let (from, to) = self.look_ends()?;
        let stops = edit::tab_stops(&self.document, &from, &to)?;
        Some(
            stops
                .into_iter()
                .map(|s| TabStopDialog {
                    position: s.position as f32 / 20.0,
                    align: s.align,
                    leader: s.leader,
                })
                .collect(),
        )
    }

    /// Give the paragraphs of the selection these tab stops (0 to 1584
    /// points each, at most 50, no two closer than 1 point; held to a
    /// twip). One step of undo, recorded as a formatting change while
    /// tracking. `Err` names what is wrong and changes nothing; `Ok(false)`
    /// where the paragraphs already have them or an input method composes.
    pub fn set_tab_stops(&mut self, stops: &[TabStopDialog]) -> Result<bool, TabError> {
        let model: Vec<TabStop> = stops
            .iter()
            .map(|s| TabStop {
                position: if s.position.is_finite() {
                    twips(s.position)
                } else {
                    i32::MAX
                },
                align: s.align,
                leader: s.leader,
            })
            .collect();
        edit::validate_stops(&model)?;
        if self.compose.is_some() {
            return Ok(false);
        }
        let who = self.recorder();
        Ok(self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            let mut changed = false;
            record::format(document, who.as_ref(), &from, &to, |d| {
                changed = matches!(edit::set_tab_stops(d, &from, &to, &model), Ok(true));
            });
            changed.then(|| selection.clone())
        }))
    }

    /// The distance between the default tab stops, points.
    pub fn default_tab(&self) -> f32 {
        edit::default_tab(&self.document) as f32 / 20.0
    }

    /// Set the distance between the default tab stops (1 twip to 1584
    /// points; held to a twip). One step of undo. `Err` changes nothing;
    /// `Ok(false)` where it already is that, or an input method composes.
    pub fn set_default_tab(&mut self, points: f32) -> Result<bool, TabError> {
        let value = if points.is_finite() { twips(points) } else { 0 };
        if !(1..=edit::MAX_TAB_POSITION).contains(&value) {
            return Err(TabError::DefaultOutOfRange);
        }
        if self.compose.is_some() {
            return Ok(false);
        }
        Ok(self.apply(None, true, |document, selection| {
            matches!(edit::set_default_tab(document, value), Ok(true)).then(|| selection.clone())
        }))
    }

    /// Both of the above at once, for a dialog that changes the stops of the
    /// selection and the default distance together: one step of undo. Both
    /// are checked before either is set, so an `Err` changes nothing.
    /// `None` leaves that one as it is.
    pub fn set_tabs(
        &mut self,
        stops: Option<&[TabStopDialog]>,
        default: Option<f32>,
    ) -> Result<bool, TabError> {
        let model: Option<Vec<TabStop>> = stops.map(|stops| {
            stops
                .iter()
                .map(|s| TabStop {
                    position: if s.position.is_finite() {
                        twips(s.position)
                    } else {
                        i32::MAX
                    },
                    align: s.align,
                    leader: s.leader,
                })
                .collect()
        });
        if let Some(model) = &model {
            edit::validate_stops(model)?;
        }
        let default = match default {
            Some(points) => {
                let value = if points.is_finite() { twips(points) } else { 0 };
                if !(1..=edit::MAX_TAB_POSITION).contains(&value) {
                    return Err(TabError::DefaultOutOfRange);
                }
                Some(value)
            }
            None => None,
        };
        if self.compose.is_some() {
            return Ok(false);
        }
        let who = self.recorder();
        Ok(self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            let mut changed = false;
            if let Some(model) = &model {
                record::format(document, who.as_ref(), &from, &to, |d| {
                    changed = matches!(edit::set_tab_stops(d, &from, &to, model), Ok(true));
                });
            }
            if let Some(value) = default {
                changed |= matches!(edit::set_default_tab(document, value), Ok(true));
            }
            changed.then(|| selection.clone())
        }))
    }

    // --- Clear formatting ---

    /// Clear formatting: the direct character formatting of the selection
    /// and its character style go, as Word's Ctrl+Space does (links, notes, drawings, comments and tracked changes stay); at
    /// a caret the format waiting for the next typed text goes and so does
    /// the formatting of the word the caret is in; where the selection
    /// covers whole paragraphs their direct alignment, indents, spacing,
    /// line spacing and tab stops go too (not the style, not the list). One
    /// step of undo, recorded as formatting changes while tracking. `false`
    /// where there was nothing to clear or an input method composes.
    pub fn clear_formatting(&mut self) -> bool {
        if self.compose.is_some() {
            return false;
        }
        let Some((from, to)) = self.look_ends() else {
            return false;
        };
        let had_pending = self.pending.take().is_some();
        let (from, to) = if from == to {
            self.word_around(&from)
        } else {
            (from, to)
        };
        let who = self.recorder();
        let changed = self.apply(None, true, |document, selection| {
            let mut changed = false;
            record::format(document, who.as_ref(), &from, &to, |d| {
                changed = edit::clear_formatting(d, &from, &to);
            });
            changed.then(|| selection.clone())
        });
        if had_pending && !changed {
            self.touch();
        }
        changed || had_pending
    }

    /// The word the caret is in or ends; the caret itself where it is in
    /// none.
    pub(super) fn word_around(
        &self,
        at: &aster_writer::Pos,
    ) -> (aster_writer::Pos, aster_writer::Pos) {
        let Some(paragraph) = self.document.paragraph(&at.path) else {
            return (at.clone(), at.clone());
        };
        let text = paragraph.text();
        let before = text
            .get(..at.offset)
            .and_then(|head| head.char_indices().next_back())
            .map(|(i, _)| i);
        for probe in [Some(at.offset), before].into_iter().flatten() {
            let (start, end) = self.unit_range(&aster_writer::Pos::new(at.path.clone(), probe), 2);
            let word = text.get(start.offset..end.offset).unwrap_or("");
            if start != end
                && at.offset >= start.offset
                && at.offset <= end.offset
                && word.chars().any(char::is_alphanumeric)
            {
                return (start, end);
            }
        }
        (at.clone(), at.clone())
    }
}

/// The model's patch for a change in points.
fn patch_of(c: &StyleChange) -> Result<StylePatch, StyleError> {
    use aster_writer::edit::style::StyleField;
    let len = |v: Option<f32>, field| match v {
        Some(p) if !p.is_finite() => Err(StyleError::BadValue(field)),
        Some(p) => Ok(Some(twips(p))),
        None => Ok(None),
    };
    let line = match c.line {
        Some(LineRule::Multiple(m)) if m.is_nan() => {
            return Err(StyleError::BadValue(StyleField::LineSpacing));
        }
        Some(rule) => Some(rule.to_model()),
        None => None,
    };
    Ok(StylePatch {
        font: c.font.as_ref().map(|f| f.as_deref().map(arc)),
        east_asian_font: c.east_asian_font.as_ref().map(|f| f.as_deref().map(arc)),
        size: c.size,
        bold: c.bold,
        italic: c.italic,
        underline: c.underline.map(|on| {
            on.then_some(Underline {
                style: UnderlineStyle::Single,
                color: None,
            })
        }),
        color: c.color,
        align: c.align,
        left_indent: len(c.left_indent, StyleField::LeftIndent)?,
        right_indent: len(c.right_indent, StyleField::RightIndent)?,
        first_line: len(c.first_line, StyleField::FirstLine)?,
        space_before: len(c.space_before, StyleField::SpaceBefore)?,
        space_after: len(c.space_after, StyleField::SpaceAfter)?,
        line,
        keep_with_next: c.keep_with_next,
        page_break_before: c.page_break_before,
        next: c.next.as_ref().map(|n| n.as_deref().map(arc)),
        based_on: c.based_on.as_ref().map(|n| n.as_deref().map(arc)),
    })
}
