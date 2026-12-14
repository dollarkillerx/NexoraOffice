//! `history.list` for a text document: stored changes folded into entries.
//!
//! Edits by one author that follow each other with less than a minute
//! between them, and with no one else's change in between, are one entry.

use crate::error::ApiResult;
use crate::protocol::{EntryType, HistoryEntry, HistoryResult};
use crate::room::store_error;
use crate::store::{OpRow, Record, Storage};

use super::units::utf16_len;

/// Edits closer than this (milliseconds) to the one before are one entry.
const GROUP_GAP: i64 = 60_000;
/// Rows read from the store at a time.
const BATCH: u32 = 500;

fn counts(row: &OpRow) -> Option<(u64, u64)> {
    let Record::Edit { edits } = &row.record else {
        return None;
    };
    Some((
        edits.iter().map(|e| utf16_len(&e.ins) as u64).sum(),
        edits.iter().map(|e| e.del).sum(),
    ))
}

fn entry_of(row: &OpRow) -> HistoryEntry {
    let (added, removed) = counts(row).unzip();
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
        added,
        removed,
    }
}

/// One page, newest first: at most `limit` entries made of the changes below
/// `before`. A page ends where an entry ends, so the next page (asked for
/// with the `from_seq` of the last entry, or its `seq`) begins a new entry.
pub async fn page(
    store: &dyn Storage,
    doc: &str,
    before: Option<u64>,
    limit: u32,
) -> ApiResult<HistoryResult> {
    let limit = limit.clamp(1, 200) as usize;
    let mut entries: Vec<HistoryEntry> = Vec::new();
    let mut open: Option<HistoryEntry> = None;
    // `at` of the oldest change in the open entry.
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
                entry.kind == EntryType::Edit
                    && row.note.kind == EntryType::Edit
                    && entry.by.id == row.user.id
                    && oldest_at - row.at < GROUP_GAP
            });
            if joins && let Some(entry) = open.as_mut() {
                let (added, removed) = counts(row).unwrap_or((0, 0));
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
