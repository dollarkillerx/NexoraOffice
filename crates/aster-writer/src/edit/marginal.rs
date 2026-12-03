//! Options of headers and footers, and the numbering of pages.
//!
//! **Different first page** ([`set_title_page`]) is a property of a section:
//! its first page takes the `first` header and footer. With none of them in
//! the section or in an earlier one that it follows, that page shows no
//! header (as Word does); editing it makes one ([`ensure_marginal`] with
//! [`MarginalSlot::First`]).
//!
//! **Different odd and even pages** ([`set_different_odd_even`]) is a
//! property of the document: even pages take the `even` header and footer.
//!
//! **Link to previous.** The model keeps, for each section, the story each
//! slot shows, the earlier section's included (what a file names is read
//! for the first section that names it and carried on to the ones after). A
//! section is *linked* to the one before when it shows the same story in a
//! slot: it has no reference of its own. The first section is never linked.
//! [`link_to_previous`] makes a section show what the one before shows,
//! [`unlink`] gives it a story of its own that starts as a copy of the one
//! it showed (an empty one where it showed none). The sections after a
//! changed one that were linked to it follow it, as in Word. A story that no
//! section shows any more is taken out of the document ([`Document::marginals`]
//! is renumbered: the indexes of the sections are kept right), and saving
//! drops its part, its relationship and its content-type entry.
//!
//! **Remove header or footer** ([`remove_marginal`]): the section then shows
//! none in that slot. The first section, and a later one whose predecessor
//! shows none, get no reference; a later section after one that shows a
//! story gets an empty story of its own, because no reference would mean
//! "as before". The sections that were linked to it follow.

use std::sync::Arc;

use super::story::{empty_marginal, section_mut};
use crate::track::Annotation;
use crate::{Block, Document, DrawingContent, Inline, MarginalKind, MarginalSlot, Story};

/// The index of the story the section shows for the slot: `None` when there
/// is no such section, `Some(None)` when it shows none.
fn shown(
    doc: &Document,
    section: usize,
    kind: MarginalKind,
    slot: MarginalSlot,
) -> Option<Option<usize>> {
    let sections = doc.sections();
    let (_, found) = sections.get(section)?;
    Some(match kind {
        MarginalKind::Header => found.headers.get(slot),
        MarginalKind::Footer => found.footers.get(slot),
    })
}

fn set_shown(
    doc: &mut Document,
    section: usize,
    kind: MarginalKind,
    slot: MarginalSlot,
    index: Option<usize>,
) -> bool {
    let Some(target) = section_mut(doc, section) else {
        return false;
    };
    let entry = match kind {
        MarginalKind::Header => target.headers.slot_mut(slot),
        MarginalKind::Footer => target.footers.slot_mut(slot),
    };
    *entry = index;
    true
}

/// Make `section` and the sections after it that show `old` in the slot show
/// `new` instead.
fn follow(
    doc: &mut Document,
    section: usize,
    kind: MarginalKind,
    slot: MarginalSlot,
    old: Option<usize>,
    new: Option<usize>,
) {
    let count = doc.sections().len();
    set_shown(doc, section, kind, slot, new);
    for later in section + 1..count {
        if shown(doc, later, kind, slot) != Some(old) {
            break;
        }
        set_shown(doc, later, kind, slot, new);
    }
}

/// Take the story `index` out of the document when no section shows it any
/// more, and renumber what refers to the ones after it.
fn drop_if_unused(doc: &mut Document, index: Option<usize>) {
    let Some(index) = index else {
        return;
    };
    if index >= doc.marginals.len() {
        return;
    }
    let all = |doc: &Document| -> Vec<usize> {
        doc.sections()
            .iter()
            .flat_map(|(_, s)| {
                [&s.headers, &s.footers]
                    .into_iter()
                    .flat_map(|m| [m.default, m.first, m.even])
                    .flatten()
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    if all(doc).contains(&index) {
        return;
    }
    doc.marginals.remove(index);
    let count = doc.sections().len();
    for n in 0..count {
        let needs = doc.sections().get(n).is_some_and(|(_, s)| {
            [&s.headers, &s.footers].into_iter().any(|m| {
                [m.default, m.first, m.even]
                    .iter()
                    .flatten()
                    .any(|&i| i > index)
            })
        });
        if !needs {
            continue;
        }
        if let Some(section) = section_mut(doc, n) {
            for slots in [&mut section.headers, &mut section.footers] {
                for slot in [&mut slots.default, &mut slots.first, &mut slots.even] {
                    if let Some(i) = slot
                        && *i > index
                    {
                        *i -= 1;
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Different first page, different odd and even pages
// ---------------------------------------------------------------------------

/// Whether the first page of the section has headers and footers of its own;
/// `None` for no such section.
pub fn title_page(doc: &Document, section: usize) -> Option<bool> {
    let sections = doc.sections();
    sections.get(section).map(|(_, s)| s.title_page)
}

/// Turn "different first page" of the section on or off. Returns whether
/// anything changed (`false` for no such section).
pub fn set_title_page(doc: &mut Document, section: usize, on: bool) -> bool {
    if title_page(doc, section) != Some(!on) {
        return false;
    }
    match section_mut(doc, section) {
        Some(s) => {
            s.title_page = on;
            true
        }
        None => false,
    }
}

/// Whether even pages have headers and footers of their own.
pub fn different_odd_even(doc: &Document) -> bool {
    doc.settings.even_and_odd_headers
}

/// Turn "different odd and even pages" on or off for the document. Returns
/// whether it changed.
pub fn set_different_odd_even(doc: &mut Document, on: bool) -> bool {
    if doc.settings.even_and_odd_headers == on {
        return false;
    }
    doc.settings.even_and_odd_headers = on;
    true
}

// ---------------------------------------------------------------------------
// Link to previous
// ---------------------------------------------------------------------------

/// Whether the section shows, in the slot, what the section before it shows
/// (it has no reference of its own). Never for the first section or for one
/// that does not exist.
pub fn is_linked(doc: &Document, section: usize, kind: MarginalKind, slot: MarginalSlot) -> bool {
    let Some(before) = section.checked_sub(1) else {
        return false;
    };
    match (
        shown(doc, section, kind, slot),
        shown(doc, before, kind, slot),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Whether the section can be linked to the one before it: it is not the
/// first.
pub fn can_link(doc: &Document, section: usize) -> bool {
    section > 0 && section < doc.sections().len()
}

/// Make the section show what the section before it shows. Returns whether
/// anything changed: `false` for the first section, for one that is already
/// linked, or one that does not exist.
pub fn link_to_previous(
    doc: &mut Document,
    section: usize,
    kind: MarginalKind,
    slot: MarginalSlot,
) -> bool {
    if !can_link(doc, section) || is_linked(doc, section, kind, slot) {
        return false;
    }
    let (Some(old), Some(new)) = (
        shown(doc, section, kind, slot),
        shown(doc, section - 1, kind, slot),
    ) else {
        return false;
    };
    follow(doc, section, kind, slot, old, new);
    drop_if_unused(doc, old);
    true
}

/// Give the section a story of its own in the slot, which starts as a copy of
/// the one it shows (an empty one where it shows none). Returns whether
/// anything changed: `false` for the first section, for one that has its own
/// already, or one that does not exist.
pub fn unlink(doc: &mut Document, section: usize, kind: MarginalKind, slot: MarginalSlot) -> bool {
    if !can_unlink(doc, section, kind, slot) {
        return false;
    }
    let Some(old) = shown(doc, section, kind, slot) else {
        return false;
    };
    let story = match old.and_then(|i| doc.marginals.get(i)) {
        Some(found) => {
            let mut blocks = found.blocks.clone();
            drop_unique_markers(&mut blocks);
            Story { blocks, part: None }
        }
        None => empty_marginal(doc, kind),
    };
    let index = doc.marginals.len();
    doc.marginals.push(Arc::new(story));
    follow(doc, section, kind, slot, old, Some(index));
    true
}

/// Take out of a copied story what must exist once in a document: the
/// markers of bookmarks (a second bookmark of the same name and id) and
/// the markers of comments. Fields, tracked changes and everything else are
/// kept whole. Tables and text boxes are searched too.
fn drop_unique_markers(blocks: &mut [Block]) {
    fn unique(run: &crate::Run) -> bool {
        matches!(
            run.annotation,
            Some(
                Annotation::BookmarkStart { .. }
                    | Annotation::BookmarkEnd(_)
                    | Annotation::CommentStart(_)
                    | Annotation::CommentEnd(_)
                    | Annotation::CommentReference(_)
            )
        )
    }
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                let has_box = paragraph.runs.iter().any(|r| {
                    matches!(&r.kind, Inline::Drawing(d) if matches!(d.content, DrawingContent::TextBox(_)))
                });
                if !has_box && !paragraph.runs.iter().any(unique) {
                    continue;
                }
                let paragraph = Arc::make_mut(paragraph);
                paragraph.runs.retain(|run| !unique(run));
                for run in &mut paragraph.runs {
                    if let Inline::Drawing(drawing) = &mut run.kind {
                        if matches!(drawing.content, DrawingContent::TextBox(_)) {
                            if let DrawingContent::TextBox(text_box) =
                                &mut Arc::make_mut(drawing).content
                            {
                                drop_unique_markers(&mut text_box.blocks);
                            }
                        }
                    }
                }
            }
            Block::Table(table) => {
                for row in &mut Arc::make_mut(table).rows {
                    for cell in &mut row.cells {
                        drop_unique_markers(&mut cell.blocks);
                    }
                }
            }
        }
    }
}

/// Whether [`unlink`] would change anything. It is refused when the story
/// shown holds something a copy cannot carry into a part of its own when
/// saved (a shape, chart or other graphic that is not a picture or a text
/// box, a picture in a format that is not PNG, JPEG, GIF or the like, or a
/// ruby): the copy would lose it.
pub fn can_unlink(doc: &Document, section: usize, kind: MarginalKind, slot: MarginalSlot) -> bool {
    if !can_link(doc, section) || !is_linked(doc, section, kind, slot) {
        return false;
    }
    let Some(Some(index)) = shown(doc, section, kind, slot) else {
        return true;
    };
    let Some(story) = doc.marginals.get(index) else {
        return true;
    };
    !crate::paragraphs_of(&story.blocks).iter().any(|(_, p)| {
        p.runs.iter().any(|run| match &run.kind {
            Inline::Drawing(d) => match &d.content {
                // Shapes, groups and charts are written from the bytes of
                // the part they were read from, like other graphics.
                DrawingContent::Other(_) | DrawingContent::Graphic(_) => true,
                // Saved from the bytes: a format that is not known is lost.
                DrawingContent::Picture(picture) => {
                    super::picture::image_format(&picture.image).is_none()
                }
                DrawingContent::TextBox(_) => false,
            },
            Inline::Ruby(_) => true,
            _ => false,
        })
    })
}

/// Whether the section shows a story in the slot (of its own or the earlier
/// section's).
pub fn has_marginal(
    doc: &Document,
    section: usize,
    kind: MarginalKind,
    slot: MarginalSlot,
) -> bool {
    shown(doc, section, kind, slot)
        .flatten()
        .is_some_and(|i| i < doc.marginals.len())
}

/// A story with no text and nothing else in it: one paragraph without runs.
fn is_blank(story: &Story) -> bool {
    match story.blocks.as_slice() {
        [Block::Paragraph(p)] => p.runs.is_empty() && p.section.is_none(),
        _ => false,
    }
}

/// Whether [`remove_marginal`] would change anything.
pub fn can_remove_marginal(
    doc: &Document,
    section: usize,
    kind: MarginalKind,
    slot: MarginalSlot,
) -> bool {
    let Some(Some(old)) = shown(doc, section, kind, slot) else {
        return false;
    };
    let before = section
        .checked_sub(1)
        .and_then(|b| shown(doc, b, kind, slot))
        .flatten();
    let own_and_blank = before.is_some()
        && !is_linked(doc, section, kind, slot)
        && doc.marginals.get(old).is_some_and(|s| is_blank(s));
    !own_and_blank
}

/// Remove the header or footer the section shows in the slot (see the module
/// documentation). Returns whether anything changed: `false` where the
/// section shows none, or shows an empty story of its own already.
pub fn remove_marginal(
    doc: &mut Document,
    section: usize,
    kind: MarginalKind,
    slot: MarginalSlot,
) -> bool {
    if !can_remove_marginal(doc, section, kind, slot) {
        return false;
    }
    let Some(Some(old)) = shown(doc, section, kind, slot) else {
        return false;
    };
    let before = section
        .checked_sub(1)
        .and_then(|b| shown(doc, b, kind, slot))
        .flatten();
    if before.is_none() {
        follow(doc, section, kind, slot, Some(old), None);
        drop_if_unused(doc, Some(old));
        return true;
    }
    let index = doc.marginals.len();
    doc.marginals.push(Arc::new(empty_marginal(doc, kind)));
    follow(doc, section, kind, slot, Some(old), Some(index));
    drop_if_unused(doc, Some(old));
    true
}
