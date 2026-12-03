//! The switch for formatting marks (paragraph ends, spaces, tabs, breaks).
//!
//! A setting of the view, not of the document: it is not saved, not
//! undoable and off when a view is made. The marks are display items the
//! layout puts in the pages when asked ([`aster_layout::Layouter::set_marks`]);
//! where text, lines and pages are does not depend on them, and neither
//! does a click or a caret movement. PDF export lays the document out on its
//! own and never has them.

use aster_layout::MarkLabels;

use super::DocView;

impl DocView {
    /// Formatting marks are shown on the pages.
    pub fn show_marks(&self) -> bool {
        self.layouter.marks()
    }

    /// Show or hide formatting marks. Returns whether it changed.
    pub fn set_show_marks(&mut self, on: bool) -> bool {
        if on == self.show_marks() {
            return false;
        }
        self.layouter.set_marks(on);
        self.refresh();
        if !on {
            self.leave_hidden_text();
        }
        // What a search finds depends on what is shown.
        if let Some(query) = self.find_query().cloned() {
            self.set_find(query);
        }
        true
    }

    /// The words on the dotted lines of page, column and section breaks.
    /// The view has none of its own: the shell translates them. Empty
    /// labels give dotted lines without text.
    pub fn set_mark_labels(&mut self, labels: MarkLabels) {
        if *self.layouter.mark_labels() == labels {
            return;
        }
        self.layouter.set_mark_labels(labels);
        if self.show_marks() {
            self.refresh();
        }
    }

    pub fn mark_labels(&self) -> &MarkLabels {
        self.layouter.mark_labels()
    }

    fn refresh(&mut self) {
        let anchor = self.anchor();
        self.relayout();
        self.restore(anchor);
        self.shots.clear();
        self.band = None;
        self.clamp();
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aster_layout::{Item, MarkKind};
    use aster_writer::{
        Block, Document, Margins, Paragraph, Path, Pos, Run, RunLook, Section, Story,
    };

    use super::*;
    use crate::doc_view::Zoom;

    fn para(text: &str) -> Block {
        let look = RunLook {
            size: 10.0,
            ..RunLook::default()
        };
        Block::paragraph(Paragraph {
            runs: vec![Run::text(text, look.clone())],
            base: look.clone(),
            mark: look,
            ..Paragraph::default()
        })
    }

    fn view() -> DocView {
        let blocks = (0..60)
            .map(|i| para(&format!("line {i} of some text")))
            .collect();
        let document = Document {
            body: Story { blocks, part: None },
            last_section: Arc::new(Section {
                page: (6_000, 4_000),
                margins: Margins {
                    top: 400,
                    right: 400,
                    bottom: 400,
                    left: 400,
                    header: 200,
                    footer: 200,
                    gutter: 0,
                },
                ..Section::default()
            }),
            ..Document::default()
        };
        let mut view = DocView::new(document);
        view.resize(600, 500, 1.0);
        view.set_zoom(Zoom::Percent(100.0));
        view
    }

    fn marks_on_pages(view: &DocView) -> Vec<MarkKind> {
        view.layout()
            .pages
            .iter()
            .flat_map(|p| p.items.iter())
            .filter_map(|i| match i {
                Item::Mark(m) => Some(m.kind),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn marks_are_a_view_setting_that_moves_nothing() {
        let mut view = view();
        assert!(!view.show_marks());
        assert!(marks_on_pages(&view).is_empty());
        let pages = view.page_count();
        let caret = |view: &mut DocView| {
            view.go_to(&Pos::new(Path::body(5), 4));
            view.caret_rect()
        };
        let before = caret(&mut view);
        assert!(view.set_show_marks(true));
        assert!(!view.set_show_marks(true));
        assert!(view.show_marks());
        let marks = marks_on_pages(&view);
        assert_eq!(
            marks.iter().filter(|k| **k == MarkKind::Paragraph).count(),
            60
        );
        assert!(marks.iter().filter(|k| **k == MarkKind::Space).count() >= 60 * 4);
        assert_eq!(view.page_count(), pages);
        assert_eq!(caret(&mut view), before);
        // The view still paints.
        let _ = view.render();
        // Not an edit.
        assert!(!view.is_modified());
        assert!(!view.undo());
        assert!(view.set_show_marks(false));
        assert!(marks_on_pages(&view).is_empty());
    }

    #[test]
    fn the_labels_come_from_the_shell() {
        let mut view = view();
        let labels = MarkLabels {
            page_break: "Seitenumbruch".into(),
            ..MarkLabels::default()
        };
        // Set while off: kept for when they are turned on.
        view.set_mark_labels(labels.clone());
        assert_eq!(view.mark_labels(), &labels);
        assert!(view.set_show_marks(true));
        assert_eq!(view.mark_labels(), &labels);
    }
}
