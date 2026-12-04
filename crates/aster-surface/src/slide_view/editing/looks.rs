//! Copying a look from one place to another (the format painter): the
//! character and paragraph formats at the start of a text, or all of a
//! shape's look (fill, outline, text box options, the formats of its first
//! run), and giving it to other text or shapes.
//!
//! A [`Look`] holds values: colours are final and what a text inherited
//! from its layout is spelled out, so a look can be pasted into another
//! presentation and looks the same there.

use aster_slides::edit::TextPos;
use aster_slides::format::{BodyFormat, CharFormat, Look, ParaFormat, ShapeFormat};
use aster_slides::{Fill, Run, TextBody};

use super::targets::Target;
use super::{Selection, SlideView};
use crate::slide_view::styling::{takes_fill, takes_line};

/// The formats of the text of `body` at `start` (the first character of a
/// range; a caret's own run): the run and the paragraph.
fn text_look(body: &TextBody, start: TextPos, end: TextPos) -> Option<(CharFormat, ParaFormat)> {
    let (start, end) = body.command_range(start, end);
    let at = if start == end {
        start
    } else {
        body.after(start).unwrap_or(start)
    };
    let at = body.clamp(at);
    let paragraph = body.paragraphs.get(at.para)?;
    let run: &Run = body.run_at(at).unwrap_or(&paragraph.end);
    Some((CharFormat::of(run), ParaFormat::of(paragraph)))
}

impl SlideView {
    /// Whether there is something to copy a look from: text with the caret
    /// or a selection, a selected shape, or selected cells.
    pub fn can_copy_look(&self) -> bool {
        !self.presenting && self.copy_look().is_some()
    }

    /// The look at the start of the selection: for a caret or selected
    /// text the character and paragraph formats there; for a selected shape
    /// (the first of several) also its fill, its outline, its text box
    /// options and the formats of its first run. `None` when nothing is
    /// selected that has a look.
    pub fn copy_look(&self) -> Option<Look> {
        let slide = self.presentation.slides.get(self.current)?;
        let mut look = Look::default();
        if let Selection::Shape(_) | Selection::Shapes(_) | Selection::Objects { .. } =
            self.selection
        {
            let shape = slide
                .shapes
                .get(*self.selection.shapes().first()?)
                .filter(|s| !s.inherited)?;
            if takes_fill(shape) || takes_line(shape) {
                look.shape = Some(ShapeFormat {
                    // A picture fill is the picture's, not part of a look.
                    fill: (takes_fill(shape) && !matches!(shape.fill, Some(Fill::Picture(_))))
                        .then(|| shape.fill.clone()),
                    line: takes_line(shape).then_some(shape.line),
                    shadow: Some(shape.shadow),
                });
            }
            if let Some(body) = shape.text.as_ref().filter(|_| shape.takes_text()) {
                look.body = Some(BodyFormat::of(body));
            }
        }
        if let Some(target) = self.text_targets().first()
            && let Some(body) = self.target_body(target)
        {
            let (start, end) = target.bounds(body);
            if let Some((character, paragraph)) = text_look(body, start, end) {
                look.character = Some(character);
                look.paragraph = Some(paragraph);
            }
        }
        (look != Look::default()).then_some(look)
    }

    /// Whether [`SlideView::paste_look`] has something to give a look to.
    pub fn can_paste_look(&self) -> bool {
        !self.presenting
            && !self.is_composing()
            && (!self.text_targets().is_empty() || !self.look_shapes().is_empty())
    }

    /// The selected shapes whose own look (fill, outline, box options) a
    /// pasted look changes.
    fn look_shapes(&self) -> Vec<usize> {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return Vec::new();
        };
        if !matches!(
            self.selection,
            Selection::Shape(_) | Selection::Shapes(_) | Selection::Objects { .. }
        ) {
            return Vec::new();
        }
        self.selection
            .shapes()
            .into_iter()
            .filter(|&i| {
                slide.shapes.get(i).is_some_and(|s| {
                    !s.inherited && (takes_fill(s) || takes_line(s) || s.takes_text())
                })
            })
            .collect()
    }

    /// Give `look` to the selection, as one step of undo. Onto selected
    /// text: the character formats (of the word at a caret), and the
    /// paragraph formats of the paragraphs it covers whole (or of the one
    /// with the caret). Onto selected shapes: their fill and outline (the
    /// ones that take them), their text box options, and the character and
    /// paragraph formats of all their text. Onto selected cells: the formats
    /// of all their text. False where there is nothing to give it to or
    /// nothing changes.
    pub fn paste_look(&mut self, look: &Look) -> bool {
        self.commit_preedit();
        if self.presenting {
            return false;
        }
        let targets = self.text_targets();
        let shapes = self.look_shapes();
        if targets.is_empty() && shapes.is_empty() {
            return false;
        }
        let Some(mut slide) = self.presentation.slides.get(self.current).cloned() else {
            return false;
        };
        let mut changed = false;
        for &i in &shapes {
            let Some(shape) = slide.shapes.get_mut(i) else {
                continue;
            };
            if let Some(format) = &look.shape {
                if let Some(fill) = &format.fill
                    && takes_fill(shape)
                    && shape.fill != *fill
                {
                    shape.fill = fill.clone();
                    changed = true;
                }
                if let Some(shadow) = &format.shadow
                    && (takes_fill(shape) || takes_line(shape))
                    && shape.shadow != *shadow
                {
                    shape.shadow = *shadow;
                    changed = true;
                }
                if let Some(line) = format.line
                    && takes_line(shape)
                {
                    // The arrowheads belong to the line it is pasted on.
                    let kept = shape.line;
                    let wanted = line.map(|mut line| {
                        line.head = kept.and_then(|k| k.head);
                        line.tail = kept.and_then(|k| k.tail);
                        line
                    });
                    if shape.line != wanted {
                        shape.line = wanted;
                        changed = true;
                    }
                }
            }
            if let Some(format) = &look.body
                && shape.takes_text()
                && let Some(body) = shape.text.as_mut()
            {
                let before = BodyFormat::of(body);
                if before != *format {
                    format.apply(body);
                    changed = true;
                }
            }
        }
        for target in &targets {
            let Some(body) = super::tables::text_of_mut(&mut slide, target.shape, target.cell)
            else {
                continue;
            };
            changed |= give_text_look(body, target, look);
        }
        if !changed {
            return false;
        }
        // Boxes that shrink their text or grow with it are fitted again.
        for i in shapes {
            if let Some(shape) = slide.shapes.get_mut(i) {
                super::body::shrink_to_fit(&mut self.shaper, shape);
                super::body::grow_to_fit(&mut self.shaper, shape);
            }
        }
        self.edit(None, move |current, _, _| {
            *current = slide;
            true
        })
    }
}

/// The character formats of `look` onto the range of `target` in `body`,
/// and the paragraph formats onto the paragraphs the range covers whole (or
/// the one a caret is in). Returns whether anything changed.
fn give_text_look(body: &mut TextBody, target: &Target, look: &Look) -> bool {
    let before = body.clone();
    let (start, end) = target.bounds(body);
    if let Some(format) = &look.character {
        body.format(start, end, |run| format.apply(run));
    }
    if let Some(format) = &look.paragraph {
        let (first, last) = (body.clamp(start.min(end)), body.clamp(start.max(end)));
        for i in body.paragraphs_in(first, last) {
            let len = body.paragraphs[i].len();
            let whole = first == last
                || ((i > first.para || first.offset == 0) && (i < last.para || last.offset >= len));
            if whole {
                format.apply(&mut body.paragraphs[i]);
            }
        }
        body.renumber();
    }
    *body != before
}
