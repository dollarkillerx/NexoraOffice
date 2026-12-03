//! Links while tracking.
//!
//! - **Linked text typed** ([`insert_link`]) is a tracked insertion like any
//!   typed text: the runs are inserted and carry the link, which is written
//!   as a `w:hyperlink` round them as ever.
//! - **A link put on, or taken off, text that is there**
//!   ([`super::set_link`]) is *not* recorded. The file format has no record
//!   for a hyperlink (there is no `w:hyperlinkChange`; the link is an
//!   element round the runs, not a property of them), so a rejection could
//!   not take it away again. Word does not track it either. The command makes
//!   its change as an ordinary edit while tracking is on, one step of undo,
//!   and a typed or deleted text round it is recorded as it is.

use crate::track::Reviewer;
use crate::{Document, Link, Pos};

use super::locate;
use super::record::mark_inserted;

/// Type `text` at `at` as a link; with `who` the text is a tracked
/// insertion.
pub fn insert_link(
    doc: &mut Document,
    who: Option<&Reviewer>,
    at: &Pos,
    text: &str,
    link: Link,
) -> Pos {
    let Some(who) = who else {
        return super::insert_link(doc, at, text, link);
    };
    let Some(start) = locate(doc, at) else {
        return at.clone();
    };
    let end = super::insert_link(doc, &start, text, link);
    mark_inserted(doc, who, &start, &end);
    end
}
