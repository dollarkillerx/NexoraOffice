//! What the status bar says of a tracked change of a Word document: whose it
//! is and what kind it is, in the interface language.

use aster_surface::doc_view::DocView;
use aster_writer::track::{Annotation, ChangeInfo, ChangeKind};
use aster_writer::{Document, Inline};

use crate::i18n::{self, Strings};

/// The words for a kind of change (`inserted a cell`). The match has no
/// catch-all arm: a kind added later does not compile until it is named.
pub fn kind_name(strings: &Strings, kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Inserted => strings.change_inserted,
        ChangeKind::Deleted => strings.change_deleted,
        ChangeKind::MarkInserted => strings.change_mark_inserted,
        ChangeKind::MarkDeleted => strings.change_mark_deleted,
        ChangeKind::Formatting => strings.change_formatting,
        ChangeKind::CellInserted => strings.change_cell_inserted,
        ChangeKind::CellDeleted => strings.change_cell_deleted,
        ChangeKind::CellMerged => strings.change_cell_merged,
        ChangeKind::CellFormatting => strings.change_cell_formatting,
        ChangeKind::RowFormatting => strings.change_row_formatting,
        ChangeKind::RowInserted => strings.change_row_inserted,
        ChangeKind::RowDeleted => strings.change_row_deleted,
        ChangeKind::TableFormatting => strings.change_table_formatting,
        ChangeKind::SectionFormatting => strings.change_section_formatting,
        // The window agent writes texts of their own.
        ChangeKind::CellsMerged => strings.change_cells_merged,
        ChangeKind::CellsSplit => strings.change_cells_split,
        ChangeKind::TableInserted => strings.change_table_inserted,
        ChangeKind::TableDeleted => strings.change_table_deleted,
    }
}

/// Whether an insertion or a deletion is of objects only (a picture, text
/// box, shape, group or chart), not of text. The view's [`ChangeInfo`] has the
/// kind `Inserted` or `Deleted` for both, so the runs are looked at: an
/// insertion is the runs between its ends, a deletion the runs its marker
/// holds. Anything else, and a change that mixes text and objects, is text.
pub fn is_object_change(doc: &Document, change: &ChangeInfo) -> bool {
    let Some(paragraph) = doc.paragraph(&change.start.path) else {
        return false;
    };
    match change.kind {
        ChangeKind::Inserted => {
            if change.start.path != change.end.path {
                return false;
            }
            let (from, to) = (change.start.offset, change.end.offset);
            let mut at = 0;
            let mut objects = 0;
            for run in &paragraph.runs {
                let end = at + run.text.len();
                if !run.text.is_empty() && at < to && end > from {
                    if matches!(run.kind, Inline::Drawing(_)) {
                        objects += 1;
                    } else {
                        return false;
                    }
                }
                at = end;
            }
            objects > 0
        }
        ChangeKind::Deleted => {
            let author = change.author.as_deref().unwrap_or("");
            let mut at = 0;
            for run in &paragraph.runs {
                if at == change.start.offset
                    && let Some(Annotation::Deleted(deleted)) = &run.annotation
                    && &*deleted.change.author == author
                    && !deleted.runs.is_empty()
                    && deleted
                        .runs
                        .iter()
                        .all(|r| matches!(r.kind, Inline::Drawing(_)))
                {
                    return true;
                }
                at += run.text.len();
            }
            false
        }
        _ => false,
    }
}

/// A date as the status bar shows it: the day and the time, from the file's
/// `2024-05-01T09:30:00Z`; anything else the file has is kept as is.
fn short_date(date: &str) -> String {
    match date.split_once('T') {
        Some((day, time)) => format!("{day} {}", time.get(..5).unwrap_or(time)),
        None => date.to_owned(),
    }
}

/// The line for the status bar: `Change: Ann · inserted a cell · 2024-05-01
/// 09:30`. Without an author the line starts at the kind; without a date it
/// ends there.
pub fn change_text(strings: &Strings, change: &ChangeInfo) -> String {
    change_text_of(strings, change, false)
}

/// [`change_text`], with `object` saying that an insertion or deletion is of
/// an object (see [`is_object_change`]).
pub fn change_text_of(strings: &Strings, change: &ChangeInfo, object: bool) -> String {
    let what = match (change.kind, object) {
        (ChangeKind::Inserted, true) => strings.change_object_inserted,
        (ChangeKind::Deleted, true) => strings.change_object_deleted,
        (kind, _) => kind_name(strings, kind),
    };
    let author = change
        .author
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty());
    let mut text = match author {
        Some(author) => i18n::fill(
            &i18n::fill(strings.status_change, "author", author),
            "what",
            what,
        ),
        None => i18n::fill(strings.status_change_anonymous, "what", what),
    };
    if let Some(date) = change.date.as_deref().filter(|d| !d.is_empty()) {
        text.push_str(" · ");
        text.push_str(&short_date(date));
    }
    text
}

/// The line for the change the caret is in or the selection is on, `None`
/// when there is none.
pub fn at_caret(strings: &Strings, view: &DocView) -> Option<String> {
    view.change_at_caret().map(|change| {
        let object = is_object_change(view.document(), &change);
        change_text_of(strings, &change, object)
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aster_writer::{Path, Pos};

    use super::*;
    use crate::i18n::Language;

    const KINDS: [ChangeKind; 18] = [
        ChangeKind::Inserted,
        ChangeKind::Deleted,
        ChangeKind::MarkInserted,
        ChangeKind::MarkDeleted,
        ChangeKind::Formatting,
        ChangeKind::CellInserted,
        ChangeKind::CellDeleted,
        ChangeKind::CellMerged,
        ChangeKind::CellFormatting,
        ChangeKind::RowFormatting,
        ChangeKind::RowInserted,
        ChangeKind::RowDeleted,
        ChangeKind::TableFormatting,
        ChangeKind::SectionFormatting,
        ChangeKind::CellsMerged,
        ChangeKind::CellsSplit,
        ChangeKind::TableInserted,
        ChangeKind::TableDeleted,
    ];

    fn info(kind: ChangeKind, author: Option<&str>, date: Option<&str>) -> ChangeInfo {
        let at = Pos::new(Path::body(0), 0);
        ChangeInfo {
            kind,
            start: at.clone(),
            end: at,
            author: author.map(Arc::from),
            date: date.map(Arc::from),
        }
    }

    #[test]
    fn every_kind_has_its_own_words_in_every_language() {
        for language in Language::ALL {
            let strings = language.strings();
            let mut names: Vec<_> = KINDS.iter().map(|k| kind_name(strings, *k)).collect();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), KINDS.len(), "{language:?}");
        }
    }

    #[test]
    fn the_line_names_the_author_the_kind_and_the_date() {
        let zh = Language::ZhHans.strings();
        assert_eq!(
            change_text(zh, &info(ChangeKind::CellInserted, Some("张三"), None)),
            "修订：张三 · 插入了单元格"
        );
        assert_eq!(
            change_text(
                zh,
                &info(
                    ChangeKind::SectionFormatting,
                    Some("李四"),
                    Some("2024-05-01T09:30:00Z")
                )
            ),
            "修订：李四 · 更改了节的页面设置 · 2024-05-01 09:30"
        );
        let en = Language::En.strings();
        assert_eq!(
            change_text(en, &info(ChangeKind::RowDeleted, None, None)),
            "Change: deleted a row"
        );
        assert_eq!(
            change_text(en, &info(ChangeKind::Inserted, Some("  "), None)),
            "Change: inserted text"
        );
    }
}
