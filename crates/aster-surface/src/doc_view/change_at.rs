//! Which tracked change the selection is on, for the window's status bar.

use aster_writer::track::ChangeInfo;
use aster_writer::track_object::{self, ObjectKind};

use super::DocView;

impl DocView {
    /// What kind of object a tracked change is about: `Some` for an insertion
    /// of objects only (pictures, text boxes, shapes, groups, charts) and for
    /// a deletion of objects only, `None` for text and for any other kind of
    /// change. The window says "picture deleted" for `Some(Picture)` where it
    /// says "text deleted" for `None` (see [`ChangeInfo::kind`]).
    pub fn change_object(&self, change: &ChangeInfo) -> Option<ObjectKind> {
        track_object::change_object(&self.document, change)
    }

    /// The tracked change the caret is in or the selection is on, `None` when
    /// there is none (or no selection, or an input method composes).
    ///
    /// The change whose two ends are exactly the selection wins (that is what
    /// stepping with [`DocView::next_change`] leaves selected). Otherwise the
    /// first change, in reading order, the selection touches, by the rule
    /// accepting uses: a caret touches what it is in or at the edge of; a
    /// selection touches a change that shares at least one character with it,
    /// and a change of no width (a deletion, a mark) when it lies strictly
    /// inside the selection. The rule is applied to the ends of the entries
    /// of [`DocView::changes`], so a change the entries do not place (a
    /// whole-paragraph formatting change) is found by its paragraph's ends.
    pub fn change_at_caret(&self) -> Option<ChangeInfo> {
        if self.compose.is_some() {
            return None;
        }
        let sel = self.selection_value()?;
        let (from, to) = sel.ordered();
        // A header or footer not made yet has the caret, the selection is
        // still the body's.
        if from.path.story != to.path.story || self.active_story() != from.path.story {
            return None;
        }
        let changes = self.document.changes();
        if let Some(exact) = changes
            .iter()
            .find(|c| c.start == from && c.end == to && from != to)
        {
            return Some(exact.clone());
        }
        // A cell that is inserted or deleted is the change its content is in,
        // not the text change inside it.
        if let Some(cell) = aster_writer::track_table::cell_change_at(&self.document, &from, &to) {
            return Some(cell);
        }
        changes
            .into_iter()
            .filter(|c| c.start.path.story == from.path.story)
            .find(|c| {
                if from == to {
                    c.start <= from && from <= c.end
                } else if c.start == c.end {
                    from < c.start && c.start < to
                } else {
                    c.start < to && from < c.end
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aster_writer::track::ChangeKind;
    use aster_writer::{
        Annotation, Block, Change, Document, Paragraph, Path, Pos, Run, RunLook, Story,
    };

    use super::*;

    fn look() -> RunLook {
        RunLook {
            size: 10.0,
            ..RunLook::default()
        }
    }

    fn view() -> DocView {
        let mut inserted = Run::text("two", look());
        inserted.annotation = Some(Annotation::Inserted(Arc::new(Change {
            id: 1,
            author: Arc::from("Ann"),
            date: None,
            moved: false,
        })));
        let paragraph = Paragraph {
            runs: vec![
                Run::text("one ", look()),
                inserted,
                Run::text(" end", look()),
            ],
            base: look(),
            mark: look(),
            ..Paragraph::default()
        };
        DocView::new(Document {
            body: Story {
                blocks: vec![Block::paragraph(paragraph)],
                part: None,
            },
            ..Document::default()
        })
    }

    fn pos(offset: usize) -> Pos {
        Pos::new(Path::body(0), offset)
    }

    #[test]
    fn the_change_under_the_caret_or_selection_is_found() {
        let mut view = view();
        view.set_selection(pos(0), pos(0));
        assert_eq!(view.change_at_caret(), None);
        // Inside the insertion, and at either edge of it.
        for at in [5, 4, 7] {
            view.set_selection(pos(at), pos(at));
            let found = view.change_at_caret().expect("on the insertion");
            assert_eq!(found.kind, ChangeKind::Inserted);
            assert_eq!(found.author.as_deref(), Some("Ann"));
        }
        view.set_selection(pos(8), pos(8));
        assert_eq!(view.change_at_caret(), None);
        // A selection that only ends where the change begins is not on it.
        view.set_selection(pos(0), pos(4));
        assert_eq!(view.change_at_caret(), None);
        view.set_selection(pos(0), pos(6));
        assert!(view.change_at_caret().is_some());
        // Stepping to it leaves exactly it selected.
        view.set_selection(pos(0), pos(0));
        assert!(view.next_change());
        assert_eq!(
            view.change_at_caret().map(|c| c.kind),
            Some(ChangeKind::Inserted)
        );
        assert_eq!(DocView::new(Document::default()).change_at_caret(), None);
    }
}
