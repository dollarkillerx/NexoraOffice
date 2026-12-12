//! Where workbooks, changes, versions and tokens are kept.
//!
//! One interface, two implementations: [`MemoryStore`] (tests, and a server
//! started without a database for trying things) and [`crate::pg::PgStore`].
//! The rooms only know this interface.

use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::book::{Note, Record};
use crate::protocol::{Author, Scope, User, VersionKind};

/// Something went wrong keeping or reading data. The text is for the log.
#[derive(Debug)]
pub struct StoreError(pub String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

pub type StoreResult<T> = Result<T, StoreError>;
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = StoreResult<T>> + Send + 'a>>;

#[derive(Clone, Debug, PartialEq)]
pub struct WorkbookRow {
    pub id: String,
    pub title: String,
    pub seq: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A change as stored: the record that replays it and who made it.
#[derive(Clone, Debug, PartialEq)]
pub struct OpRow {
    pub workbook: String,
    pub seq: u64,
    pub op_id: String,
    pub user: User,
    pub at: i64,
    pub record: Record,
    pub note: Note,
}

impl OpRow {
    /// The `seq` an undo or redo points at.
    pub fn target_seq(&self) -> Option<u64> {
        match &self.record {
            Record::Undo { target_seq } | Record::Redo { target_seq } => Some(*target_seq),
            _ => None,
        }
    }

    /// The version a restore made the workbook equal to.
    pub fn ref_version(&self) -> Option<&str> {
        match &self.record {
            Record::Restore { version } => Some(version),
            _ => None,
        }
    }
}

/// What a stored version is for. `Origin` is the file a workbook started
/// from; it is never listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoredKind {
    Origin,
    Named,
    Auto,
    BeforeRestore,
}

impl StoredKind {
    pub fn as_str(self) -> &'static str {
        match self {
            StoredKind::Origin => "origin",
            StoredKind::Named => "named",
            StoredKind::Auto => "auto",
            StoredKind::BeforeRestore => "before_restore",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "origin" => StoredKind::Origin,
            "named" => StoredKind::Named,
            "auto" => StoredKind::Auto,
            "before_restore" => StoredKind::BeforeRestore,
            _ => return None,
        })
    }

    pub fn wire(self) -> Option<VersionKind> {
        match self {
            StoredKind::Origin => None,
            StoredKind::Named => Some(VersionKind::Named),
            StoredKind::Auto => Some(VersionKind::Auto),
            StoredKind::BeforeRestore => Some(VersionKind::BeforeRestore),
        }
    }
}

/// A version without its file.
#[derive(Clone, Debug, PartialEq)]
pub struct VersionRow {
    pub id: String,
    pub workbook: String,
    pub seq: u64,
    pub name: String,
    pub kind: StoredKind,
    pub created_at: i64,
    pub by: Option<Author>,
    /// The id of each sheet in the file's order, and the next id to give.
    pub sheet_ids: Vec<u32>,
    pub next_id: u32,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TokenRow {
    pub id: String,
    pub workbook: String,
    pub name: String,
    pub scope: Scope,
    /// Hex of the SHA-256 of the secret. The secret itself is never kept.
    pub hash: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    pub calls: u64,
    pub revoked: bool,
}

/// What appending a change came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Appended {
    Done,
    /// The caller's `op_id` was stored before, as this `seq`.
    Duplicate(u64),
}

pub trait Storage: Send + Sync {
    fn create_workbook<'a>(
        &'a self,
        row: &'a WorkbookRow,
        origin: &'a VersionRow,
        bytes: &'a [u8],
    ) -> Fut<'a, ()>;
    fn list_workbooks(&self) -> Fut<'_, Vec<WorkbookRow>>;
    fn get_workbook<'a>(&'a self, id: &'a str) -> Fut<'a, Option<WorkbookRow>>;
    fn rename_workbook<'a>(&'a self, id: &'a str, title: &'a str, at: i64) -> Fut<'a, ()>;

    /// Store a change. It is durable when this returns. The workbook's
    /// `seq` and `updated_at` move with it.
    fn append_op<'a>(&'a self, op: &'a OpRow) -> Fut<'a, Appended>;
    fn op_seq_by_id<'a>(&'a self, workbook: &'a str, op_id: &'a str) -> Fut<'a, Option<u64>>;
    /// Changes with a `seq` above `after`, in order, at most `limit`.
    fn ops_after<'a>(&'a self, workbook: &'a str, after: u64, limit: u32) -> Fut<'a, Vec<OpRow>>;
    /// Changes below `before` (or the newest), newest first, at most `limit`.
    fn ops_before<'a>(
        &'a self,
        workbook: &'a str,
        before: Option<u64>,
        limit: u32,
    ) -> Fut<'a, Vec<OpRow>>;
    /// Is there an undo or redo after `seq` that points at a change at or
    /// before `seq`? Replaying from a version at `seq` would then fail.
    fn has_undo_into<'a>(&'a self, workbook: &'a str, seq: u64) -> Fut<'a, bool>;

    fn add_version<'a>(&'a self, row: &'a VersionRow, bytes: &'a [u8]) -> Fut<'a, ()>;
    /// Every version of the workbook with its kind (the origin too), newest
    /// first.
    fn all_versions<'a>(&'a self, workbook: &'a str) -> Fut<'a, Vec<VersionRow>>;
    fn get_version<'a>(&'a self, workbook: &'a str, id: &'a str) -> Fut<'a, Option<VersionRow>>;
    fn version_bytes<'a>(&'a self, workbook: &'a str, id: &'a str) -> Fut<'a, Option<Vec<u8>>>;
    /// Delete the oldest automatic versions beyond the newest `keep`, except
    /// any a restore refers to. Returns how many went.
    fn prune_auto<'a>(&'a self, workbook: &'a str, keep: usize) -> Fut<'a, usize>;

    fn create_token<'a>(&'a self, row: &'a TokenRow) -> Fut<'a, ()>;
    fn list_tokens<'a>(&'a self, workbook: &'a str) -> Fut<'a, Vec<TokenRow>>;
    fn token_by_hash<'a>(&'a self, hash: &'a str) -> Fut<'a, Option<TokenRow>>;
    fn revoke_token<'a>(&'a self, workbook: &'a str, id: &'a str) -> Fut<'a, bool>;
    /// One more call on the token, at `at`.
    fn touch_token<'a>(&'a self, id: &'a str, at: i64) -> Fut<'a, ()>;
}

// --- In memory ---

#[derive(Default)]
struct Memory {
    workbooks: Vec<WorkbookRow>,
    ops: Vec<OpRow>,
    versions: Vec<(VersionRow, Vec<u8>)>,
    tokens: Vec<TokenRow>,
}

/// Everything in memory, lost when the process ends.
#[derive(Default)]
pub struct MemoryStore {
    inner: Mutex<Memory>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut Memory) -> T) -> T {
        // A panic while holding the lock cannot leave half a change behind:
        // every method here is one short step.
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut guard)
    }
}

fn ready<'a, T: Send + 'a>(value: T) -> Fut<'a, T> {
    Box::pin(std::future::ready(Ok(value)))
}

impl Storage for MemoryStore {
    fn create_workbook<'a>(
        &'a self,
        row: &'a WorkbookRow,
        origin: &'a VersionRow,
        bytes: &'a [u8],
    ) -> Fut<'a, ()> {
        self.with(|m| {
            m.workbooks.push(row.clone());
            m.versions.push((
                VersionRow {
                    size: bytes.len() as u64,
                    ..origin.clone()
                },
                bytes.to_vec(),
            ));
        });
        ready(())
    }

    fn list_workbooks(&self) -> Fut<'_, Vec<WorkbookRow>> {
        let mut rows = self.with(|m| m.workbooks.clone());
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
        ready(rows)
    }

    fn get_workbook<'a>(&'a self, id: &'a str) -> Fut<'a, Option<WorkbookRow>> {
        ready(self.with(|m| m.workbooks.iter().find(|w| w.id == id).cloned()))
    }

    fn rename_workbook<'a>(&'a self, id: &'a str, title: &'a str, at: i64) -> Fut<'a, ()> {
        self.with(|m| {
            if let Some(w) = m.workbooks.iter_mut().find(|w| w.id == id) {
                w.title = title.to_owned();
                w.updated_at = at;
            }
        });
        ready(())
    }

    fn append_op<'a>(&'a self, op: &'a OpRow) -> Fut<'a, Appended> {
        ready(self.with(|m| {
            if let Some(old) = m
                .ops
                .iter()
                .find(|o| o.workbook == op.workbook && o.op_id == op.op_id)
            {
                return Appended::Duplicate(old.seq);
            }
            m.ops.push(op.clone());
            if let Some(w) = m.workbooks.iter_mut().find(|w| w.id == op.workbook) {
                w.seq = w.seq.max(op.seq);
                w.updated_at = w.updated_at.max(op.at);
            }
            Appended::Done
        }))
    }

    fn op_seq_by_id<'a>(&'a self, workbook: &'a str, op_id: &'a str) -> Fut<'a, Option<u64>> {
        ready(self.with(|m| {
            m.ops
                .iter()
                .find(|o| o.workbook == workbook && o.op_id == op_id)
                .map(|o| o.seq)
        }))
    }

    fn ops_after<'a>(&'a self, workbook: &'a str, after: u64, limit: u32) -> Fut<'a, Vec<OpRow>> {
        let mut rows: Vec<OpRow> = self.with(|m| {
            m.ops
                .iter()
                .filter(|o| o.workbook == workbook && o.seq > after)
                .cloned()
                .collect()
        });
        rows.sort_by_key(|o| o.seq);
        rows.truncate(limit as usize);
        ready(rows)
    }

    fn ops_before<'a>(
        &'a self,
        workbook: &'a str,
        before: Option<u64>,
        limit: u32,
    ) -> Fut<'a, Vec<OpRow>> {
        let mut rows: Vec<OpRow> = self.with(|m| {
            m.ops
                .iter()
                .filter(|o| o.workbook == workbook && before.is_none_or(|b| o.seq < b))
                .cloned()
                .collect()
        });
        rows.sort_by_key(|o| std::cmp::Reverse(o.seq));
        rows.truncate(limit as usize);
        ready(rows)
    }

    fn has_undo_into<'a>(&'a self, workbook: &'a str, seq: u64) -> Fut<'a, bool> {
        ready(self.with(|m| {
            m.ops.iter().any(|o| {
                o.workbook == workbook && o.seq > seq && o.target_seq().is_some_and(|t| t <= seq)
            })
        }))
    }

    fn add_version<'a>(&'a self, row: &'a VersionRow, bytes: &'a [u8]) -> Fut<'a, ()> {
        self.with(|m| {
            m.versions.push((
                VersionRow {
                    size: bytes.len() as u64,
                    ..row.clone()
                },
                bytes.to_vec(),
            ))
        });
        ready(())
    }

    fn all_versions<'a>(&'a self, workbook: &'a str) -> Fut<'a, Vec<VersionRow>> {
        let mut rows: Vec<VersionRow> = self.with(|m| {
            m.versions
                .iter()
                .filter(|(v, _)| v.workbook == workbook)
                .map(|(v, _)| v.clone())
                .collect()
        });
        rows.sort_by(|a, b| {
            b.seq
                .cmp(&a.seq)
                .then(b.created_at.cmp(&a.created_at))
                .then(b.id.cmp(&a.id))
        });
        ready(rows)
    }

    fn get_version<'a>(&'a self, workbook: &'a str, id: &'a str) -> Fut<'a, Option<VersionRow>> {
        ready(self.with(|m| {
            m.versions
                .iter()
                .find(|(v, _)| v.workbook == workbook && v.id == id)
                .map(|(v, _)| v.clone())
        }))
    }

    fn version_bytes<'a>(&'a self, workbook: &'a str, id: &'a str) -> Fut<'a, Option<Vec<u8>>> {
        ready(self.with(|m| {
            m.versions
                .iter()
                .find(|(v, _)| v.workbook == workbook && v.id == id)
                .map(|(_, b)| b.clone())
        }))
    }

    fn prune_auto<'a>(&'a self, workbook: &'a str, keep: usize) -> Fut<'a, usize> {
        ready(self.with(|m| {
            let mut autos: Vec<(u64, i64, String)> = m
                .versions
                .iter()
                .filter(|(v, _)| v.workbook == workbook && v.kind == StoredKind::Auto)
                .map(|(v, _)| (v.seq, v.created_at, v.id.clone()))
                .collect();
            autos.sort_by(|a, b| b.cmp(a));
            let referred: Vec<String> = m
                .ops
                .iter()
                .filter(|o| o.workbook == workbook)
                .filter_map(|o| o.ref_version().map(str::to_owned))
                .collect();
            let doomed: Vec<String> = autos
                .into_iter()
                .skip(keep)
                .map(|(_, _, id)| id)
                .filter(|id| !referred.contains(id))
                .collect();
            m.versions
                .retain(|(v, _)| !(v.workbook == workbook && doomed.contains(&v.id)));
            doomed.len()
        }))
    }

    fn create_token<'a>(&'a self, row: &'a TokenRow) -> Fut<'a, ()> {
        self.with(|m| m.tokens.push(row.clone()));
        ready(())
    }

    fn list_tokens<'a>(&'a self, workbook: &'a str) -> Fut<'a, Vec<TokenRow>> {
        let mut rows: Vec<TokenRow> = self.with(|m| {
            m.tokens
                .iter()
                .filter(|t| t.workbook == workbook)
                .cloned()
                .collect()
        });
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        ready(rows)
    }

    fn token_by_hash<'a>(&'a self, hash: &'a str) -> Fut<'a, Option<TokenRow>> {
        ready(self.with(|m| m.tokens.iter().find(|t| t.hash == hash).cloned()))
    }

    fn revoke_token<'a>(&'a self, workbook: &'a str, id: &'a str) -> Fut<'a, bool> {
        ready(self.with(|m| {
            match m
                .tokens
                .iter_mut()
                .find(|t| t.workbook == workbook && t.id == id)
            {
                Some(t) => {
                    t.revoked = true;
                    true
                }
                None => false,
            }
        }))
    }

    fn touch_token<'a>(&'a self, id: &'a str, at: i64) -> Fut<'a, ()> {
        self.with(|m| {
            if let Some(t) = m.tokens.iter_mut().find(|t| t.id == id) {
                t.calls += 1;
                t.last_used_at = Some(at);
            }
        });
        ready(())
    }
}
