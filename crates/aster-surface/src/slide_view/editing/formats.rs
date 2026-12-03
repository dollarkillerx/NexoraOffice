//! Text formats on several shapes: every selected shape that takes text (or
//! is a table) gets the format, as it does when it is selected alone, and
//! the whole is one step of undo.

use super::{Change, Selection, SlideView, Step, TextFormat, TextLook, merge_looks};
use aster_slides::Shape;

impl SlideView {
    /// Whether a shape of a selection of several has text the toolbar acts
    /// on: its own, or its table's cells.
    fn formattable(shape: &Shape) -> bool {
        !shape.inherited && (shape.table.is_some() || shape.takes_text())
    }

    /// The shapes of `list` whose text a format acts on.
    fn format_targets(&self, list: &[usize]) -> Vec<usize> {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return Vec::new();
        };
        list.iter()
            .copied()
            .filter(|&i| slide.shapes.get(i).is_some_and(Self::formattable))
            .collect()
    }

    /// The look of the whole text of a shape selected as a whole (a table:
    /// all its cells).
    fn whole_look(&self, shape: usize) -> Option<TextLook> {
        let found = self
            .presentation
            .slides
            .get(self.current)?
            .shapes
            .get(shape)?;
        if let Some(table) = &found.table {
            let last = (
                table.rows.len().checked_sub(1)?,
                table.columns.len().checked_sub(1)?,
            );
            return self.table_look(shape, aster_slides::CellRange::new((0, 0), last));
        }
        let body = found.text.as_ref()?;
        super::look_of_range(body, Default::default(), body.end())
    }

    /// The common look of the text of several shapes: the first one's, with
    /// spacing and font `None` where they differ.
    pub(super) fn shapes_look(&self, list: &[usize]) -> Option<TextLook> {
        merge_looks(
            self.format_targets(list)
                .into_iter()
                .filter_map(|i| self.whole_look(i)),
        )
    }

    /// A format on all the text of several shapes, as one step. A toggle
    /// (bold, bullets ...) sets every shape to what the first one becomes.
    pub(super) fn format_shapes(&mut self, list: &[usize], format: &TextFormat) -> bool {
        let targets = self.format_targets(list);
        let saved = self.selection.clone();
        let looks: Vec<Option<TextLook>> = targets.iter().map(|&i| self.whole_look(i)).collect();
        let toggled = |look: &TextLook| match format {
            TextFormat::Bold => Some(look.bold),
            TextFormat::Italic => Some(look.italic),
            TextFormat::Underline => Some(look.underline),
            TextFormat::Strike => Some(look.strike),
            TextFormat::Bullets => Some(look.bullets),
            TextFormat::Numbering => Some(look.numbered),
            TextFormat::Superscript => Some(look.superscript),
            TextFormat::Subscript => Some(look.subscript),
            _ => None,
        };
        let first = looks.iter().flatten().next().and_then(toggled);
        let depth = self.history.undo.len();
        for (shape, look) in targets.into_iter().zip(looks) {
            let Some(look) = look else {
                continue;
            };
            if let (Some(first), Some(now)) = (first, toggled(&look))
                && first != now
            {
                continue;
            }
            self.selection = Selection::Shape(shape);
            self.format(format.clone());
        }
        self.selection = saved.clone();
        self.join_steps(depth, saved)
    }

    /// Several formats on the text the toolbar acts on, as one step of
    /// undo (a dialog that sets line spacing and the space before and after
    /// at once). Each format is refused or taken as [`SlideView::format`]
    /// does, a composition in progress is committed first, and the
    /// selection after is the one before. Returns whether any changed
    /// anything.
    pub fn format_all(&mut self, formats: &[TextFormat]) -> bool {
        self.commit_preedit();
        let saved = self.selection.clone();
        let depth = self.history.undo.len();
        let mut changed = false;
        for format in formats {
            changed |= self.format(format.clone());
        }
        if !changed {
            return false;
        }
        self.selection = saved.clone();
        self.join_steps(depth, saved)
    }

    /// Make the steps of the history after the first `depth` one step that
    /// restores `selection`. Returns whether there were any.
    pub(super) fn join_steps(&mut self, depth: usize, selection: Selection) -> bool {
        if self.history.undo.len() <= depth {
            return false;
        }
        let steps: Vec<Step> = self.history.undo.drain(depth..).collect();
        let (Some(first), Some(last)) = (steps.first(), steps.last()) else {
            return false;
        };
        if let (Change::Slide(i, before, _), Change::Slide(_, _, after)) =
            (&first.change, &last.change)
        {
            self.history.undo.push(Step {
                change: Change::Slide(*i, before.clone(), after.clone()),
                before: (first.before.0, selection.clone()),
                after: (last.after.0, selection),
                typing: None,
            });
        }
        self.touch();
        true
    }
}
