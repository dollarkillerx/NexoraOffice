//! A section break made while tracking is two records with one id: the
//! inserted paragraph mark that carries it, and the record of how the
//! section after it started before ([`crate::SectionWas`]). Resolving the
//! mark resolves the record with it, so that rejecting the break gives back
//! the old way the section after it began.

use std::sync::Arc;

use crate::{Document, StoryId};

use super::track_table::resolve_section;

/// The ids of the inserted marks of the body paragraphs that end a section.
pub(super) fn open_marks(doc: &Document) -> Vec<i64> {
    doc.paragraphs_in(StoryId::Body)
        .iter()
        .filter(|(_, p)| p.section.is_some())
        .filter_map(|(_, p)| p.changes.inserted_mark.as_ref().map(|c| c.id))
        .collect()
}

/// Resolve the section records of the marks in `ids` that are not there any
/// more (resolved by the paragraph pass).
pub(super) fn settle(doc: &mut Document, ids: &[i64], accept: bool) {
    if ids.is_empty() {
        return;
    }
    let present: Vec<i64> = open_marks(doc);
    let gone = |id: i64| ids.contains(&id) && !present.contains(&id);
    let carriers: Vec<_> = doc
        .paragraphs_in(StoryId::Body)
        .iter()
        .filter(|(_, p)| {
            p.section
                .as_ref()
                .and_then(|s| s.was.as_ref())
                .is_some_and(|w| !w.rejected && gone(w.change.id))
        })
        .map(|(path, _)| path.clone())
        .collect();
    for path in carriers {
        if let Some(section) = doc.paragraph_mut(&path).and_then(|p| p.section.as_mut()) {
            resolve_section(Arc::make_mut(section), accept);
        }
    }
    if doc
        .last_section
        .was
        .as_ref()
        .is_some_and(|w| !w.rejected && gone(w.change.id))
    {
        resolve_section(Arc::make_mut(&mut doc.last_section), accept);
    }
}
