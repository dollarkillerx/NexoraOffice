//! Where the text commands of this folder act: the text with the caret or
//! the selected range, all the text of the selected shapes, the text of the
//! selected cells; and the one way they change it (one step of undo).
//!
//! The commands are those of bullets and indents (`bullets.rs`), more
//! character formats (`charfmt.rs`), text box options (`boxopts.rs`) and
//! copying a look (`looks.rs`).

use aster_slides::TextBody;
use aster_slides::edit::TextPos;

use super::{Selection, SlideView, tables};

/// A text a command acts on: a shape's, or a table cell's; the range of it
/// (`None`: all of it).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Target {
    pub shape: usize,
    pub cell: Option<(usize, usize)>,
    pub range: Option<(TextPos, TextPos)>,
}

impl Target {
    /// The range in `body`: as set, or all of the text; a caret stands for
    /// the word it touches (`TextBody::word_for_caret`), so that what a
    /// command changes and what a state query reads are the same range.
    pub fn bounds(&self, body: &TextBody) -> (TextPos, TextPos) {
        match self.range {
            Some((start, end)) => body.command_range(start, end),
            None => (TextPos::default(), body.end()),
        }
    }
}

impl SlideView {
    /// The texts the commands of bullets, indents, character formats and
    /// looks act on now: the text with the caret (the range selected),
    /// all of the text of each selected shape that takes text, the cells
    /// of selected tables or of the selected range of cells.
    pub(super) fn text_targets(&self) -> Vec<Target> {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        match &self.selection {
            Selection::Text {
                shape,
                cell,
                anchor,
                caret,
            } => out.push(Target {
                shape: *shape,
                cell: *cell,
                range: Some((*anchor.min(caret), *anchor.max(caret))),
            }),
            Selection::None => {}
            Selection::Shape(_)
            | Selection::Shapes(_)
            | Selection::Objects { .. }
            | Selection::Cells { .. } => {
                if !matches!(self.selection, Selection::Cells { .. }) {
                    for i in self.selection.shapes() {
                        let Some(shape) = slide.shapes.get(i) else {
                            continue;
                        };
                        if shape.table.is_none() && shape.takes_text() && shape.text.is_some() {
                            out.push(Target {
                                shape: i,
                                cell: None,
                                range: None,
                            });
                        }
                    }
                }
                for (shape, range) in self.cell_ranges() {
                    let Some(table) = slide.shapes.get(shape).and_then(|s| s.table.as_ref()) else {
                        continue;
                    };
                    for at in tables::origins(table, range) {
                        out.push(Target {
                            shape,
                            cell: Some(at),
                            range: None,
                        });
                    }
                }
            }
        }
        out.retain(|t| slide.shapes.get(t.shape).is_some_and(|s| !s.inherited));
        out.sort_by_key(|t| (t.shape, t.cell));
        out
    }

    /// The text of a target.
    pub(super) fn target_body(&self, target: &Target) -> Option<&TextBody> {
        let shape = self
            .presentation
            .slides
            .get(self.current)?
            .shapes
            .get(target.shape)?;
        tables::text_of(shape, target.cell)
    }

    /// Whether the commands of this folder have text to act on, and may
    /// act: no show is running and no composition is in progress.
    pub fn can_format_text(&self) -> bool {
        !self.presenting && !self.is_composing() && !self.text_targets().is_empty()
    }

    /// Change the texts of the targets in one step of undo. `f` gets each
    /// body and the range of it (all of it for a shape or cell selected as
    /// a whole) and returns whether it changed it. A composition in
    /// progress is committed first, like the toolbar's commands do.
    pub(super) fn edit_text(
        &mut self,
        f: impl Fn(&mut TextBody, TextPos, TextPos) -> bool,
    ) -> bool {
        self.commit_preedit();
        if self.presenting {
            return false;
        }
        let targets = self.text_targets();
        if targets.is_empty() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for target in &targets {
                let Some(body) = tables::text_of_mut(slide, target.shape, target.cell) else {
                    continue;
                };
                let (start, end) = target.bounds(body);
                changed |= f(body, start, end);
            }
            changed
        })
    }

    /// What `f` gives for the text of each target, all together, in order.
    pub(super) fn gather<T>(&self, f: impl Fn(&TextBody, TextPos, TextPos) -> Vec<T>) -> Vec<T> {
        let mut out = Vec::new();
        for target in self.text_targets() {
            if let Some(body) = self.target_body(&target) {
                let (start, end) = target.bounds(body);
                out.extend(f(body, start, end));
            }
        }
        out
    }
}

/// What a state query says of the values the texts have: `None` when there
/// are none, `Some(None)` when they differ, else the one value.
pub(super) fn reduce<T: PartialEq>(values: Vec<T>) -> Option<Option<T>> {
    let mut all = values.into_iter();
    let first = all.next()?;
    Some(all.all(|v| v == first).then_some(first))
}
