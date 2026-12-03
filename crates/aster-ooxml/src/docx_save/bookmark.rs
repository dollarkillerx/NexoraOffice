//! Bookmarks and field markers made here.
//!
//! A bookmark's two ends are markers; one read from the file is copied as it
//! was. One made here is written as `w:bookmarkStart` and `w:bookmarkEnd`,
//! a field as `w:fldChar` and `w:instrText` runs, the way Word writes them.
//!
//! Bookmark ids must not repeat in a part. The model hands out ids above
//! every one it knows, including bookmarks between blocks and in table
//! rows (kept in `Paragraph::lead`); only one at the very end of a part, with
//! no paragraph after it, is not in the model, so an id from such a marker
//! could still collide. A marker made here whose id the part already uses gets a new
//! one (the same for both ends of the bookmark).

use std::collections::{HashMap, HashSet};

use aster_writer::Annotation;

use crate::xml_edit::{attribute, escape, escape_attribute, find_all};

/// The ids of the bookmarks of a part, and what a marker made here that
/// collides with one is given instead.
#[derive(Default)]
pub(super) struct BookmarkIds {
    raw: HashSet<i64>,
    map: HashMap<i64, i64>,
    next: i64,
}

impl BookmarkIds {
    /// The ids `text` (a part) uses; `model_max` is the highest id the
    /// model's markers have.
    pub(super) fn new(text: &str, model_max: i64) -> Self {
        let raw: HashSet<i64> = find_all(text, "bookmarkStart")
            .iter()
            .filter_map(|span| attribute(&text[span.start..span.end], "id"))
            .filter_map(|id| id.trim().parse::<i64>().ok())
            .collect();
        let top = raw.iter().copied().max().unwrap_or(-1).max(model_max);
        Self {
            raw,
            map: HashMap::new(),
            next: top.saturating_add(1),
        }
    }

    /// The id to write for a marker made here with model id `id`.
    pub(super) fn id(&mut self, id: i64) -> i64 {
        if !self.raw.contains(&id) {
            return id;
        }
        let next = &mut self.next;
        *self.map.entry(id).or_insert_with(|| {
            let fresh = *next;
            *next = next.saturating_add(1);
            fresh
        })
    }
}

/// The element for a marker made here, with the prefix `w` (with its
/// colon). `None` for any other annotation.
pub(super) fn element(
    w: &str,
    annotation: &Annotation,
    ids: &mut dyn FnMut(i64) -> i64,
) -> Option<String> {
    Some(match annotation {
        Annotation::BookmarkStart { id, name } => format!(
            "<{w}bookmarkStart {w}id=\"{}\" {w}name=\"{}\"/>",
            ids(*id),
            escape_attribute(name)
        ),
        Annotation::BookmarkEnd(id) => format!("<{w}bookmarkEnd {w}id=\"{}\"/>", ids(*id)),
        Annotation::FieldBegin => format!("<{w}r><{w}fldChar {w}fldCharType=\"begin\"/></{w}r>"),
        Annotation::FieldSeparate => {
            format!("<{w}r><{w}fldChar {w}fldCharType=\"separate\"/></{w}r>")
        }
        Annotation::FieldEnd => format!("<{w}r><{w}fldChar {w}fldCharType=\"end\"/></{w}r>"),
        Annotation::FieldCode(code) => format!(
            "<{w}r><{w}instrText xml:space=\"preserve\">{}</{w}instrText></{w}r>",
            escape(code)
        ),
        _ => return None,
    })
}
