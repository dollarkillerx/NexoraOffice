//! `history.list` for a presentation: stored changes folded into entries.
//!
//! Changes by one author that follow each other with less than a minute
//! between them, and with no one else's change in between, are one entry,
//! whatever their types (a restore stands alone). A presentation's entries
//! carry no counts of text units.

use super::wire::SlidesOp;
use crate::error::ApiResult;
use crate::protocol::{EntryType, HistoryEntry, HistoryResult};
use crate::room::store_error;
use crate::store::{OpRow, Storage};

const GROUP_GAP: i64 = 60_000;
const BATCH: u32 = 500;

/// The entry type of a change.
pub fn entry_type(op: &SlidesOp) -> EntryType {
    match op {
        SlidesOp::AddSlide { .. } => EntryType::AddSlide,
        SlidesOp::DuplicateSlide { .. } => EntryType::DuplicateSlide,
        SlidesOp::DeleteSlides { .. } => EntryType::DeleteSlides,
        SlidesOp::MoveSlides { .. } => EntryType::MoveSlides,
        SlidesOp::SetSlide { .. } => EntryType::SetSlide,
        SlidesOp::AddShape { .. } => EntryType::AddShape,
        SlidesOp::DuplicateShapes { .. } => EntryType::DuplicateShapes,
        SlidesOp::SetShapes { .. } => EntryType::SetShapes,
        SlidesOp::DeleteShapes { .. } => EntryType::DeleteShapes,
        SlidesOp::Order { .. } => EntryType::Order,
        SlidesOp::SetText { .. } => EntryType::SetText,
        SlidesOp::Batch { .. } => EntryType::Batch,
    }
}

fn entry_of(row: &OpRow) -> HistoryEntry {
    HistoryEntry {
        seq: row.seq,
        from_seq: None,
        at: row.at,
        by: row.user.clone(),
        kind: row.note.kind,
        sheet_name: None,
        range: None,
        cells: 0,
        detail: row.note.detail.clone(),
        added: None,
        removed: None,
    }
}

pub async fn page(
    store: &dyn Storage,
    doc: &str,
    before: Option<u64>,
    limit: u32,
) -> ApiResult<HistoryResult> {
    let limit = limit.clamp(1, 200) as usize;
    let mut entries: Vec<HistoryEntry> = Vec::new();
    let mut open: Option<HistoryEntry> = None;
    let mut oldest_at = 0i64;
    let mut cursor = before;
    loop {
        let rows = store
            .ops_before(doc, cursor, BATCH)
            .await
            .map_err(store_error)?;
        let Some(last) = rows.last().map(|row| row.seq) else {
            break;
        };
        let full = rows.len() == BATCH as usize;
        for row in &rows {
            let joins = open.as_ref().is_some_and(|entry| {
                entry.kind != EntryType::Restore
                    && row.note.kind != EntryType::Restore
                    && entry.by.id == row.user.id
                    && oldest_at - row.at < GROUP_GAP
            });
            if joins && let Some(entry) = open.as_mut() {
                entry.from_seq = Some(row.seq);
                oldest_at = row.at;
                continue;
            }
            if let Some(done) = open.take() {
                entries.push(done);
                if entries.len() == limit {
                    return Ok(HistoryResult {
                        entries,
                        more: true,
                    });
                }
            }
            oldest_at = row.at;
            open = Some(entry_of(row));
        }
        if !full {
            break;
        }
        cursor = Some(last);
    }
    entries.extend(open);
    Ok(HistoryResult {
        entries,
        more: false,
    })
}
