//! `history.list` for a Word document: stored changes folded into entries.
//!
//! Changes by one author that follow each other with less than a minute
//! between them, and with no one else's change in between, are one entry,
//! whatever their types (a restore stands alone).

use super::wire::WriterOp;
use crate::error::ApiResult;
use crate::protocol::{EntryType, HistoryEntry, HistoryResult};
use crate::room::store_error;
use crate::store::{OpRow, Record, Storage};
use crate::text::units::utf16_len;

const GROUP_GAP: i64 = 60_000;
const BATCH: u32 = 500;

/// The entry type of a change.
pub fn entry_type(op: &WriterOp) -> EntryType {
    match op {
        WriterOp::Text { .. } => EntryType::Text,
        WriterOp::Look { .. } => EntryType::Look,
        WriterOp::Para { .. } => EntryType::Para,
        WriterOp::Split { .. } => EntryType::Split,
        WriterOp::Join { .. } => EntryType::Join,
        WriterOp::Add { .. } => EntryType::Add,
        WriterOp::Remove { .. } => EntryType::Remove,
        WriterOp::Rows { .. } => EntryType::Rows,
        WriterOp::Columns { .. } => EntryType::Columns,
        WriterOp::Batch { .. } => EntryType::Batch,
    }
}

/// UTF-16 units put in and taken out by the text changes of `op`.
pub fn counts_of(op: &WriterOp) -> (u64, u64) {
    let (mut added, mut removed) = (0, 0);
    for member in op.members() {
        if let WriterOp::Text { edits, .. } = member {
            for edit in edits {
                added += utf16_len(&edit.ins) as u64;
                removed += edit.del;
            }
        }
    }
    (added, removed)
}

fn counts(row: &OpRow) -> (u64, u64) {
    match &row.record {
        Record::Writer { op, .. } => counts_of(op),
        _ => (0, 0),
    }
}

fn entry_of(row: &OpRow) -> HistoryEntry {
    let (added, removed) = counts(row);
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
        added: Some(added),
        removed: Some(removed),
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
                let (added, removed) = counts(row);
                entry.from_seq = Some(row.seq);
                entry.added = entry.added.map(|n| n + added);
                entry.removed = entry.removed.map(|n| n + removed);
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
