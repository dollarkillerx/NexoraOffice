//! Tables of contents in the view: inserting one, updating the one at the
//! caret or all of them.
//!
//! The model ([`aster_writer::edit::toc`]) builds the entries but does not
//! know the pages. The view lays the document out, reads the label each
//! heading's page shows (the number as its section formats it, after
//! restarts) and writes the labels into the entries. Writing the table
//! changes the pages (it takes room itself), so this is repeated with the
//! pages of the new layout while they change, three times at most. All of it
//! is one step of undo; the change is not recorded as a tracked change, with
//! tracking on or off. Refused while an input method composes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use aster_layout::Layout;
use aster_writer::edit::{self, Selection, Toc, TocEntry, TocError};
use aster_writer::{Document, Path, Pos};

use super::DocView;

/// Builds of the entries one command makes at most: the first with the pages
/// of the layout the view has, the others with the pages the table's own
/// room made different.
const MAX_BUILDS: usize = 3;

/// The tables of contents of a revision of the document.
#[derive(Default)]
pub(super) struct TocCache {
    found: RefCell<Option<(u64, Arc<Vec<Toc>>)>>,
}

/// The label of the page each heading of the body shows, in reading order
/// (all levels).
fn heading_labels(document: &Document, layout: &Layout) -> Vec<String> {
    edit::toc_entries(document, 1..=edit::toc::MAX_LEVEL)
        .iter()
        .map(|heading| {
            layout
                .page_of(&Pos::new(heading.target.clone(), 0))
                .and_then(|page| layout.pages.get(page))
                .map(|page| page.label.clone())
                .unwrap_or_default()
        })
        .collect()
}

/// Set the pages of `entries` (made for `document`) from `labels`, the
/// labels of all its headings in reading order.
fn set_pages(document: &Document, entries: &mut [TocEntry], labels: &[String]) {
    let all = edit::toc_entries(document, 1..=edit::toc::MAX_LEVEL);
    let index: HashMap<&Path, usize> = all
        .iter()
        .enumerate()
        .map(|(i, heading)| (&heading.target, i))
        .collect();
    for entry in entries {
        entry.page = index
            .get(&entry.target)
            .and_then(|i| labels.get(*i))
            .cloned()
            .unwrap_or_default();
    }
}

/// Write the entries of the tables `targets` (indexes into the document's
/// tables of contents) with `labels` for the pages of the headings. The
/// indexes of the tables rebuilt, and the first reason one was not.
fn rebuild(
    document: &mut Document,
    targets: &[usize],
    labels: &[String],
) -> (Vec<usize>, Option<TocError>) {
    let mut rebuilt = Vec::new();
    let mut first_error = None;
    for &index in targets {
        let tocs = document.tocs();
        let Some(toc) = tocs.get(index) else {
            continue;
        };
        let mut entries = edit::toc_entries(document, toc.levels.clone());
        set_pages(document, &mut entries, labels);
        match edit::update_toc(document, toc, &entries) {
            Ok(_) => rebuilt.push(index),
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    (rebuilt, first_error)
}

/// What the document is changed to by a command, and where the caret goes.
struct Built {
    document: Document,
    caret: Pos,
}

impl DocView {
    /// The tables of contents of the document, worked out once for each
    /// revision.
    fn tocs(&self) -> Arc<Vec<Toc>> {
        if let Some((revision, found)) = &*self.toc.found.borrow()
            && *revision == self.revision
        {
            return found.clone();
        }
        let found = Arc::new(self.document.tocs());
        *self.toc.found.borrow_mut() = Some((self.revision, found.clone()));
        found
    }

    /// The table of contents the caret is in.
    fn toc_of_caret(&self) -> Option<Toc> {
        let focus = &self.sel.as_ref()?.focus;
        self.tocs()
            .iter()
            .filter(|toc| toc.contains(&focus.path))
            .min_by_key(|toc| {
                toc.last
                    .steps
                    .last()
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(toc.first.steps.last().copied().unwrap_or(0))
            })
            .cloned()
    }

    /// The caret is in a table of contents (one the file has, or one made
    /// here): [`DocView::update_toc`] updates that one.
    pub fn toc_at_caret(&self) -> bool {
        self.toc_of_caret().is_some()
    }

    /// The document has at least one table of contents.
    pub fn has_toc(&self) -> bool {
        !self.tocs().is_empty()
    }

    /// A table of contents can be inserted now: the caret is in the body
    /// (or one of its table cells), not in a table of contents, and no
    /// input method is composing. Whether there are headings to collect is
    /// told by [`DocView::insert_toc`].
    pub fn can_insert_toc(&self) -> bool {
        self.compose.is_none()
            && !self.is_dragging()
            && self
                .sel
                .as_ref()
                .is_some_and(|sel| sel.focus.path.story.is_body())
            && self.toc_of_caret().is_none()
    }

    /// Insert a table of contents of the headings with outline levels
    /// `levels` (1 for the top level, at most 9) at the caret, or at the
    /// start of the selection: written as Word writes it (see
    /// [`aster_writer::edit::toc`]), with the page numbers as the pages
    /// show them. `Ok(true)` when inserted, `Ok(false)` when it cannot be
    /// done now (see [`DocView::can_insert_toc`]), and
    /// [`TocError::NoHeadings`] when no heading has a level in the range
    /// (nothing is inserted). The caret goes to the start of the table.
    pub fn insert_toc(&mut self, levels: RangeInclusive<u8>) -> Result<bool, TocError> {
        if !self.can_insert_toc() {
            return Ok(false);
        }
        let Some(sel) = self.selection_value() else {
            return Ok(false);
        };
        let (at, _) = sel.ordered();
        let built = match self.build_insert(&at, levels) {
            Ok(built) => built,
            Err(TocError::NotInBody | TocError::InsideToc) => return Ok(false),
            Err(error) => return Err(error),
        };
        Ok(self.commit(built))
    }

    fn build_insert(&mut self, at: &Pos, levels: RangeInclusive<u8>) -> Result<Built, TocError> {
        let mut document = self.document.clone();
        let mut entries = edit::toc_entries(&document, levels.clone());
        if entries.is_empty() {
            return Err(TocError::NoHeadings);
        }
        let labels = heading_labels(&document, &self.layout);
        set_pages(&document, &mut entries, &labels);
        let toc = edit::insert_toc(&mut document, at, levels, &entries)?;
        let caret = Pos::new(toc.first.clone(), 0);
        if let Some(index) = document.tocs().iter().position(|t| t.first == toc.first) {
            self.refine(&mut document, &[index], labels);
        }
        Ok(Built { document, caret })
    }

    /// Update the table of contents the caret is in, or the first one when
    /// it is in none: its entries are made again from the headings with the
    /// pages as they are now. `Ok(true)` when it was updated (even if it
    /// came out the same), `Ok(false)` when nothing could be done now
    /// (an input method composes), [`TocError::NoToc`] when the document
    /// has none, and the reason when this one cannot be rebuilt (a switch
    /// in its code that changes what is collected, a field that is not made
    /// of whole paragraphs, no headings): it is then left as it is.
    pub fn update_toc(&mut self) -> Result<bool, TocError> {
        if self.compose.is_some() || self.is_dragging() {
            return Ok(false);
        }
        let tocs = self.tocs();
        let wanted = self.toc_of_caret().or_else(|| tocs.first().cloned());
        let Some(wanted) = wanted else {
            return Err(TocError::NoToc);
        };
        let Some(index) = tocs.iter().position(|toc| *toc == wanted) else {
            return Err(TocError::NoToc);
        };
        let built = self.build_update(&[index])?;
        Ok(self.commit(built))
    }

    /// Update every table of contents of the document. Returns how many
    /// were rebuilt. The ones that cannot be rebuilt are left as they are;
    /// when none could be, the reason of the first (and
    /// [`TocError::NoToc`] when there is none). `Ok(0)` while an input
    /// method composes.
    pub fn update_all_tocs(&mut self) -> Result<usize, TocError> {
        if self.compose.is_some() || self.is_dragging() {
            return Ok(0);
        }
        let count = self.tocs().len();
        if count == 0 {
            return Err(TocError::NoToc);
        }
        let all: Vec<usize> = (0..count).collect();
        let (built, done) = self.build_many(&all)?;
        self.commit(built);
        Ok(done)
    }

    fn build_update(&mut self, targets: &[usize]) -> Result<Built, TocError> {
        Ok(self.build_many(targets)?.0)
    }

    /// Rebuild the tables `targets` (indexes into the document's tables of
    /// contents) in a copy of the document. Those that cannot be rebuilt are
    /// skipped; an error only when none could be. With the number rebuilt.
    fn build_many(&mut self, targets: &[usize]) -> Result<(Built, usize), TocError> {
        let mut document = self.document.clone();
        let labels = heading_labels(&document, &self.layout);
        let (rebuilt, first_error) = rebuild(&mut document, targets, &labels);
        if rebuilt.is_empty() {
            return Err(first_error.unwrap_or(TocError::NoToc));
        }
        self.refine(&mut document, &rebuilt, labels);
        let caret = match self.sel.as_ref() {
            Some(sel) if document.paragraph(&sel.focus.path).is_some() => sel.focus.clone(),
            _ => self.document.start().unwrap_or_default(),
        };
        Ok((Built { document, caret }, rebuilt.len()))
    }

    /// The tables `targets` have been written with the pages `used`; lay
    /// the document out and write them again with the pages that layout
    /// gives while those differ, in [`MAX_BUILDS`] builds at most (the
    /// first was the caller's).
    fn refine(&mut self, document: &mut Document, targets: &[usize], mut used: Vec<String>) {
        for _ in 1..MAX_BUILDS {
            let layout = self.layouter.layout(document);
            let labels = heading_labels(document, &layout);
            if labels == used {
                break;
            }
            rebuild(document, targets, &labels);
            used = labels;
        }
    }

    /// Make the document `built` the document, as one step of undo.
    fn commit(&mut self, built: Built) -> bool {
        let Built { document, caret } = built;
        self.apply(None, true, move |target, _| {
            *target = document;
            Some(Selection::caret(caret))
        })
    }
}
