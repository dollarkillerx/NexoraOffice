//! Where docs, changes, versions, tokens, accounts, sessions and
//! sharing are kept.
//!
//! One interface, two implementations: [`MemoryStore`] (tests, and a server
//! started without a database for trying things) and [`crate::pg::PgStore`].
//! The rooms only know this interface.

use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::protocol::{
    Author, DocKind, EntryType, Grant, Op, Role, Scope, TextEdit, User, VersionKind,
};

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

/// A change as it is kept in the `ops` table. Everything a replay needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Record {
    Op {
        op: Op,
    },
    /// A text change as it was applied (already moved through the changes
    /// that came before it).
    Edit {
        edits: Vec<TextEdit>,
    },
    Undo {
        target_seq: u64,
    },
    Redo {
        target_seq: u64,
    },
    /// A Word document's change as it was applied (already moved through
    /// the changes that came before it). `join` is the `seq` of the first
    /// change of the undo step this one went on, when it joined one.
    Writer {
        op: crate::word::wire::WriterOp,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        join: Option<u64>,
    },
    /// A presentation's change as it was applied. `join` as for `Writer`.
    Slides {
        op: crate::slides::wire::SlidesOp,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        join: Option<u64>,
    },
    /// The document was made equal to a saved version.
    Restore {
        version: String,
    },
}

/// The history entry of a change, as it is kept with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    #[serde(rename = "type")]
    pub kind: EntryType,
    pub sheet_name: Option<String>,
    pub range: Option<String>,
    pub cells: u64,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DocRow {
    pub id: String,
    pub kind: DocKind,
    pub title: String,
    pub seq: u64,
    pub created_at: i64,
    pub updated_at: i64,
    /// The id of the owning account. Workbooks from before there were
    /// accounts have none until the first account is made.
    pub owner: Option<String>,
}

/// A doc as one caller sees it in a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub row: DocRow,
    pub role: Role,
    /// The owner's display name, empty when there is no owner.
    pub owner_name: String,
}

/// An account without its password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRow {
    pub id: String,
    /// Lower case.
    pub username: String,
    pub display_name: String,
    pub admin: bool,
    pub disabled: bool,
    pub must_change_password: bool,
    pub created_at: i64,
}

/// What an update of an account changes; `None` leaves a field alone. It
/// has no `Debug` on purpose: it can carry a password hash.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AccountPatch {
    pub display_name: Option<String>,
    pub admin: Option<bool>,
    pub disabled: Option<bool>,
    pub must_change_password: Option<bool>,
    pub password_hash: Option<String>,
}

/// A sign-in: an account's, or a guest's with a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRow {
    pub id: String,
    /// Hex of the SHA-256 of the cookie's value. The value itself is never
    /// kept.
    pub hash: String,
    pub account: Option<String>,
    pub guest_name: Option<String>,
    pub created_at: i64,
    pub last_seen: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberRow {
    pub doc: String,
    pub account: String,
    pub role: Grant,
    /// The share link they came through; `None` when added by name.
    pub via_link: Option<String>,
    pub added_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRow {
    pub id: String,
    pub doc: String,
    /// Kept readable, so that the owner can copy the link again.
    pub secret: String,
    pub role: Grant,
    pub guests: bool,
    pub created_at: i64,
    pub opens: u64,
}

/// A change as stored: the record that replays it and who made it.
#[derive(Clone, Debug, PartialEq)]
pub struct OpRow {
    pub doc: String,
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

    /// The version a restore made the doc equal to.
    pub fn ref_version(&self) -> Option<&str> {
        match &self.record {
            Record::Restore { version } => Some(version),
            _ => None,
        }
    }
}

/// What a stored version is for. `Origin` is the file a doc started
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
    pub doc: String,
    pub seq: u64,
    pub name: String,
    pub kind: StoredKind,
    pub created_at: i64,
    pub by: Option<Author>,
    /// The id of each sheet in the file's order, and the next id to give.
    pub sheet_ids: Vec<u32>,
    /// A Word document's block ids in document order (see `crate::word`).
    pub block_ids: Vec<String>,
    /// A presentation's ids: for each slide in order, its id and then the
    /// ids of its own shapes in drawing order (see `crate::slides`).
    pub slide_ids: Vec<Vec<u32>>,
    /// The next sheet id, or the number the next block id is made from.
    pub next_id: u32,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TokenRow {
    pub id: String,
    pub doc: String,
    pub name: String,
    pub scope: Scope,
    /// The account that made it. Tokens from before there were accounts
    /// have none and count as the owner's.
    pub maker: Option<String>,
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
    fn create_doc<'a>(
        &'a self,
        row: &'a DocRow,
        origin: &'a VersionRow,
        bytes: &'a [u8],
    ) -> Fut<'a, ()>;
    fn list_docs(&self) -> Fut<'_, Vec<DocRow>>;
    /// Every doc the account owns or is a member of, newest change
    /// first.
    fn list_docs_of<'a>(&'a self, account: &'a str) -> Fut<'a, Vec<Listed>>;
    /// Every doc a guest session has a role on through a link that
    /// still takes guests.
    fn list_docs_of_guest<'a>(&'a self, session: &'a str) -> Fut<'a, Vec<Listed>>;
    fn get_doc<'a>(&'a self, id: &'a str) -> Fut<'a, Option<DocRow>>;
    /// The role an enabled account has on a doc: `Owner` for the
    /// owner, else a member's role. `None` for a disabled account.
    fn account_role<'a>(&'a self, doc: &'a str, account: &'a str) -> Fut<'a, Option<Role>>;
    /// The highest role a guest session has on a doc through the links
    /// it came through that still take guests.
    fn guest_role<'a>(&'a self, doc: &'a str, session: &'a str) -> Fut<'a, Option<Grant>>;
    fn rename_doc<'a>(&'a self, id: &'a str, title: &'a str, at: i64) -> Fut<'a, ()>;

    /// Store a change. It is durable when this returns. The doc's
    /// `seq` and `updated_at` move with it.
    fn append_op<'a>(&'a self, op: &'a OpRow) -> Fut<'a, Appended>;
    fn op_seq_by_id<'a>(&'a self, doc: &'a str, op_id: &'a str) -> Fut<'a, Option<u64>>;
    /// Changes with a `seq` above `after`, in order, at most `limit`.
    fn ops_after<'a>(&'a self, doc: &'a str, after: u64, limit: u32) -> Fut<'a, Vec<OpRow>>;
    /// Changes below `before` (or the newest), newest first, at most `limit`.
    fn ops_before<'a>(
        &'a self,
        doc: &'a str,
        before: Option<u64>,
        limit: u32,
    ) -> Fut<'a, Vec<OpRow>>;
    /// Is there an undo or redo after `seq` that points at a change at or
    /// before `seq`? Replaying from a version at `seq` would then fail.
    fn has_undo_into<'a>(&'a self, doc: &'a str, seq: u64) -> Fut<'a, bool>;

    fn add_version<'a>(&'a self, row: &'a VersionRow, bytes: &'a [u8]) -> Fut<'a, ()>;
    /// Every version of the doc with its kind (the origin too), newest
    /// first.
    fn all_versions<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<VersionRow>>;
    fn get_version<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, Option<VersionRow>>;
    fn version_bytes<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, Option<Vec<u8>>>;
    /// Delete the oldest automatic versions beyond the newest `keep`, except
    /// any a restore refers to. Returns how many went.
    fn prune_auto<'a>(&'a self, doc: &'a str, keep: usize) -> Fut<'a, usize>;

    fn create_token<'a>(&'a self, row: &'a TokenRow) -> Fut<'a, ()>;
    fn list_tokens<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<TokenRow>>;
    fn token_by_hash<'a>(&'a self, hash: &'a str) -> Fut<'a, Option<TokenRow>>;
    fn revoke_token<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, bool>;
    /// One more call on the token, at `at`.
    fn touch_token<'a>(&'a self, id: &'a str, at: i64) -> Fut<'a, ()>;

    // --- Accounts ---

    fn count_accounts(&self) -> Fut<'_, u64>;
    /// Make the first account, but only if there is none: decided in one
    /// step, so two requests at once make one account. The account takes
    /// every doc that has no owner. `false`: there was an account.
    fn create_first_account<'a>(&'a self, row: &'a AccountRow, hash: &'a str) -> Fut<'a, bool>;
    /// `false`: the username is taken.
    fn create_account<'a>(&'a self, row: &'a AccountRow, hash: &'a str) -> Fut<'a, bool>;
    fn get_account<'a>(&'a self, id: &'a str) -> Fut<'a, Option<AccountRow>>;
    /// The account with this (lower-case) username and its password hash.
    fn login_record<'a>(&'a self, username: &'a str) -> Fut<'a, Option<(AccountRow, String)>>;
    fn account_by_username<'a>(&'a self, username: &'a str) -> Fut<'a, Option<AccountRow>>;
    fn password_hash<'a>(&'a self, id: &'a str) -> Fut<'a, Option<String>>;
    /// By username.
    fn list_accounts(&self) -> Fut<'_, Vec<AccountRow>>;
    fn update_account<'a>(
        &'a self,
        id: &'a str,
        patch: &'a AccountPatch,
    ) -> Fut<'a, Option<AccountRow>>;

    // --- Sessions ---

    fn create_session<'a>(&'a self, row: &'a SessionRow) -> Fut<'a, ()>;
    fn session_by_hash<'a>(&'a self, hash: &'a str) -> Fut<'a, Option<SessionRow>>;
    fn get_session<'a>(&'a self, id: &'a str) -> Fut<'a, Option<SessionRow>>;
    fn touch_session<'a>(&'a self, id: &'a str, at: i64) -> Fut<'a, ()>;
    fn set_guest_name<'a>(&'a self, id: &'a str, name: &'a str) -> Fut<'a, ()>;
    /// The links a guest came through go with the session.
    fn delete_session<'a>(&'a self, id: &'a str) -> Fut<'a, bool>;
    /// All sessions of an account but `keep`; the ids that went.
    fn delete_sessions_of<'a>(
        &'a self,
        account: &'a str,
        keep: Option<&'a str>,
    ) -> Fut<'a, Vec<String>>;
    /// Sessions last used before `before`; the ids that went.
    fn delete_sessions_before(&self, before: i64) -> Fut<'_, Vec<String>>;
    /// The guest session may open the doc of the link. Doing it twice
    /// is the same as once; `true` when the link is new to the session.
    fn add_guest_link<'a>(&'a self, session: &'a str, link: &'a str) -> Fut<'a, bool>;

    // --- Members and links ---

    /// Make or change a member: role and the link they came through are
    /// set, the time they were first added is kept.
    fn upsert_member<'a>(&'a self, row: &'a MemberRow) -> Fut<'a, ()>;
    fn remove_member<'a>(&'a self, doc: &'a str, account: &'a str) -> Fut<'a, bool>;
    /// With their accounts, by display name.
    fn list_members<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<(MemberRow, AccountRow)>>;
    fn create_link<'a>(&'a self, row: &'a LinkRow) -> Fut<'a, ()>;
    /// Oldest first.
    fn list_links<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<LinkRow>>;
    fn link_by_secret<'a>(&'a self, secret: &'a str) -> Fut<'a, Option<LinkRow>>;
    /// A new role also becomes the role of the members who came through the
    /// link; `guests: false` sends its guests away for good.
    fn update_link<'a>(
        &'a self,
        doc: &'a str,
        id: &'a str,
        role: Option<Grant>,
        guests: Option<bool>,
    ) -> Fut<'a, Option<LinkRow>>;
    /// Takes the members who came through it and its guests with it.
    fn delete_link<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, bool>;
    /// One more use of the link.
    fn bump_link<'a>(&'a self, id: &'a str) -> Fut<'a, ()>;
}

// --- In memory ---

#[derive(Default)]
struct Memory {
    docs: Vec<DocRow>,
    ops: Vec<OpRow>,
    versions: Vec<(VersionRow, Vec<u8>)>,
    tokens: Vec<TokenRow>,
    accounts: Vec<(AccountRow, String)>,
    sessions: Vec<SessionRow>,
    /// (session id, link id)
    guest_links: Vec<(String, String)>,
    members: Vec<MemberRow>,
    links: Vec<LinkRow>,
}

impl Memory {
    fn account(&self, id: &str) -> Option<&AccountRow> {
        self.accounts.iter().map(|(a, _)| a).find(|a| a.id == id)
    }

    fn owner_name(&self, row: &DocRow) -> String {
        row.owner
            .as_deref()
            .and_then(|id| self.account(id))
            .map_or_else(String::new, |a| a.display_name.clone())
    }

    fn guest_role(&self, doc: &str, session: &str) -> Option<Grant> {
        self.guest_links
            .iter()
            .filter(|(s, _)| s == session)
            .filter_map(|(_, l)| self.links.iter().find(|x| x.id == *l))
            .filter(|l| l.doc == doc && l.guests)
            .map(|l| l.role)
            .max()
    }

    /// Drop a session and what hangs on it.
    fn drop_sessions(&mut self, gone: &[String]) {
        self.sessions.retain(|s| !gone.contains(&s.id));
        self.guest_links.retain(|(s, _)| !gone.contains(s));
    }
}

fn newest_first(list: &mut [Listed]) {
    list.sort_by(|a, b| {
        b.row
            .updated_at
            .cmp(&a.row.updated_at)
            .then(a.row.id.cmp(&b.row.id))
    });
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
    fn create_doc<'a>(
        &'a self,
        row: &'a DocRow,
        origin: &'a VersionRow,
        bytes: &'a [u8],
    ) -> Fut<'a, ()> {
        self.with(|m| {
            m.docs.push(row.clone());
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

    fn list_docs(&self) -> Fut<'_, Vec<DocRow>> {
        let mut rows = self.with(|m| m.docs.clone());
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
        ready(rows)
    }

    fn get_doc<'a>(&'a self, id: &'a str) -> Fut<'a, Option<DocRow>> {
        ready(self.with(|m| m.docs.iter().find(|w| w.id == id).cloned()))
    }

    fn rename_doc<'a>(&'a self, id: &'a str, title: &'a str, at: i64) -> Fut<'a, ()> {
        self.with(|m| {
            if let Some(w) = m.docs.iter_mut().find(|w| w.id == id) {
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
                .find(|o| o.doc == op.doc && o.op_id == op.op_id)
            {
                return Appended::Duplicate(old.seq);
            }
            m.ops.push(op.clone());
            if let Some(w) = m.docs.iter_mut().find(|w| w.id == op.doc) {
                w.seq = w.seq.max(op.seq);
                w.updated_at = w.updated_at.max(op.at);
            }
            Appended::Done
        }))
    }

    fn op_seq_by_id<'a>(&'a self, doc: &'a str, op_id: &'a str) -> Fut<'a, Option<u64>> {
        ready(self.with(|m| {
            m.ops
                .iter()
                .find(|o| o.doc == doc && o.op_id == op_id)
                .map(|o| o.seq)
        }))
    }

    fn ops_after<'a>(&'a self, doc: &'a str, after: u64, limit: u32) -> Fut<'a, Vec<OpRow>> {
        let mut rows: Vec<OpRow> = self.with(|m| {
            m.ops
                .iter()
                .filter(|o| o.doc == doc && o.seq > after)
                .cloned()
                .collect()
        });
        rows.sort_by_key(|o| o.seq);
        rows.truncate(limit as usize);
        ready(rows)
    }

    fn ops_before<'a>(
        &'a self,
        doc: &'a str,
        before: Option<u64>,
        limit: u32,
    ) -> Fut<'a, Vec<OpRow>> {
        let mut rows: Vec<OpRow> = self.with(|m| {
            m.ops
                .iter()
                .filter(|o| o.doc == doc && before.is_none_or(|b| o.seq < b))
                .cloned()
                .collect()
        });
        rows.sort_by_key(|o| std::cmp::Reverse(o.seq));
        rows.truncate(limit as usize);
        ready(rows)
    }

    fn has_undo_into<'a>(&'a self, doc: &'a str, seq: u64) -> Fut<'a, bool> {
        ready(self.with(|m| {
            m.ops
                .iter()
                .any(|o| o.doc == doc && o.seq > seq && o.target_seq().is_some_and(|t| t <= seq))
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

    fn all_versions<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<VersionRow>> {
        let mut rows: Vec<VersionRow> = self.with(|m| {
            m.versions
                .iter()
                .filter(|(v, _)| v.doc == doc)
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

    fn get_version<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, Option<VersionRow>> {
        ready(self.with(|m| {
            m.versions
                .iter()
                .find(|(v, _)| v.doc == doc && v.id == id)
                .map(|(v, _)| v.clone())
        }))
    }

    fn version_bytes<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, Option<Vec<u8>>> {
        ready(self.with(|m| {
            m.versions
                .iter()
                .find(|(v, _)| v.doc == doc && v.id == id)
                .map(|(_, b)| b.clone())
        }))
    }

    fn prune_auto<'a>(&'a self, doc: &'a str, keep: usize) -> Fut<'a, usize> {
        ready(self.with(|m| {
            let mut autos: Vec<(u64, i64, String)> = m
                .versions
                .iter()
                .filter(|(v, _)| v.doc == doc && v.kind == StoredKind::Auto)
                .map(|(v, _)| (v.seq, v.created_at, v.id.clone()))
                .collect();
            autos.sort_by(|a, b| b.cmp(a));
            let referred: Vec<String> = m
                .ops
                .iter()
                .filter(|o| o.doc == doc)
                .filter_map(|o| o.ref_version().map(str::to_owned))
                .collect();
            let doomed: Vec<String> = autos
                .into_iter()
                .skip(keep)
                .map(|(_, _, id)| id)
                .filter(|id| !referred.contains(id))
                .collect();
            m.versions
                .retain(|(v, _)| !(v.doc == doc && doomed.contains(&v.id)));
            doomed.len()
        }))
    }

    fn create_token<'a>(&'a self, row: &'a TokenRow) -> Fut<'a, ()> {
        self.with(|m| m.tokens.push(row.clone()));
        ready(())
    }

    fn list_tokens<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<TokenRow>> {
        let mut rows: Vec<TokenRow> =
            self.with(|m| m.tokens.iter().filter(|t| t.doc == doc).cloned().collect());
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        ready(rows)
    }

    fn token_by_hash<'a>(&'a self, hash: &'a str) -> Fut<'a, Option<TokenRow>> {
        ready(self.with(|m| m.tokens.iter().find(|t| t.hash == hash).cloned()))
    }

    fn revoke_token<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, bool> {
        ready(self.with(
            |m| match m.tokens.iter_mut().find(|t| t.doc == doc && t.id == id) {
                Some(t) => {
                    t.revoked = true;
                    true
                }
                None => false,
            },
        ))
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

    fn list_docs_of<'a>(&'a self, account: &'a str) -> Fut<'a, Vec<Listed>> {
        let mut list: Vec<Listed> = self.with(|m| {
            m.docs
                .iter()
                .filter_map(|w| {
                    let role = if w.owner.as_deref() == Some(account) {
                        Role::Owner
                    } else {
                        m.members
                            .iter()
                            .find(|x| x.doc == w.id && x.account == account)?
                            .role
                            .role()
                    };
                    Some(Listed {
                        row: w.clone(),
                        role,
                        owner_name: m.owner_name(w),
                    })
                })
                .collect()
        });
        newest_first(&mut list);
        ready(list)
    }

    fn list_docs_of_guest<'a>(&'a self, session: &'a str) -> Fut<'a, Vec<Listed>> {
        let mut list: Vec<Listed> = self.with(|m| {
            m.docs
                .iter()
                .filter_map(|w| {
                    Some(Listed {
                        row: w.clone(),
                        role: m.guest_role(&w.id, session)?.role(),
                        owner_name: m.owner_name(w),
                    })
                })
                .collect()
        });
        newest_first(&mut list);
        ready(list)
    }

    fn account_role<'a>(&'a self, doc: &'a str, account: &'a str) -> Fut<'a, Option<Role>> {
        ready(self.with(|m| {
            if m.account(account)?.disabled {
                return None;
            }
            let w = m.docs.iter().find(|w| w.id == doc)?;
            if w.owner.as_deref() == Some(account) {
                return Some(Role::Owner);
            }
            m.members
                .iter()
                .find(|x| x.doc == doc && x.account == account)
                .map(|x| x.role.role())
        }))
    }

    fn guest_role<'a>(&'a self, doc: &'a str, session: &'a str) -> Fut<'a, Option<Grant>> {
        ready(self.with(|m| m.guest_role(doc, session)))
    }

    fn count_accounts(&self) -> Fut<'_, u64> {
        ready(self.with(|m| m.accounts.len() as u64))
    }

    fn create_first_account<'a>(&'a self, row: &'a AccountRow, hash: &'a str) -> Fut<'a, bool> {
        ready(self.with(|m| {
            if !m.accounts.is_empty() {
                return false;
            }
            m.accounts.push((row.clone(), hash.to_owned()));
            for w in m.docs.iter_mut().filter(|w| w.owner.is_none()) {
                w.owner = Some(row.id.clone());
            }
            true
        }))
    }

    fn create_account<'a>(&'a self, row: &'a AccountRow, hash: &'a str) -> Fut<'a, bool> {
        ready(self.with(|m| {
            if m.accounts.iter().any(|(a, _)| a.username == row.username) {
                return false;
            }
            m.accounts.push((row.clone(), hash.to_owned()));
            true
        }))
    }

    fn get_account<'a>(&'a self, id: &'a str) -> Fut<'a, Option<AccountRow>> {
        ready(self.with(|m| m.account(id).cloned()))
    }

    fn login_record<'a>(&'a self, username: &'a str) -> Fut<'a, Option<(AccountRow, String)>> {
        ready(self.with(|m| {
            m.accounts
                .iter()
                .find(|(a, _)| a.username == username)
                .cloned()
        }))
    }

    fn account_by_username<'a>(&'a self, username: &'a str) -> Fut<'a, Option<AccountRow>> {
        ready(self.with(|m| {
            m.accounts
                .iter()
                .map(|(a, _)| a)
                .find(|a| a.username == username)
                .cloned()
        }))
    }

    fn password_hash<'a>(&'a self, id: &'a str) -> Fut<'a, Option<String>> {
        ready(self.with(|m| {
            m.accounts
                .iter()
                .find(|(a, _)| a.id == id)
                .map(|(_, h)| h.clone())
        }))
    }

    fn list_accounts(&self) -> Fut<'_, Vec<AccountRow>> {
        let mut rows: Vec<AccountRow> =
            self.with(|m| m.accounts.iter().map(|(a, _)| a.clone()).collect());
        rows.sort_by(|a, b| a.username.cmp(&b.username));
        ready(rows)
    }

    fn update_account<'a>(
        &'a self,
        id: &'a str,
        patch: &'a AccountPatch,
    ) -> Fut<'a, Option<AccountRow>> {
        ready(self.with(|m| {
            let (row, hash) = m.accounts.iter_mut().find(|(a, _)| a.id == id)?;
            if let Some(name) = &patch.display_name {
                row.display_name = name.clone();
            }
            if let Some(admin) = patch.admin {
                row.admin = admin;
            }
            if let Some(disabled) = patch.disabled {
                row.disabled = disabled;
            }
            if let Some(must) = patch.must_change_password {
                row.must_change_password = must;
            }
            if let Some(new) = &patch.password_hash {
                hash.clone_from(new);
            }
            Some(row.clone())
        }))
    }

    fn create_session<'a>(&'a self, row: &'a SessionRow) -> Fut<'a, ()> {
        self.with(|m| m.sessions.push(row.clone()));
        ready(())
    }

    fn session_by_hash<'a>(&'a self, hash: &'a str) -> Fut<'a, Option<SessionRow>> {
        ready(self.with(|m| m.sessions.iter().find(|s| s.hash == hash).cloned()))
    }

    fn get_session<'a>(&'a self, id: &'a str) -> Fut<'a, Option<SessionRow>> {
        ready(self.with(|m| m.sessions.iter().find(|s| s.id == id).cloned()))
    }

    fn touch_session<'a>(&'a self, id: &'a str, at: i64) -> Fut<'a, ()> {
        self.with(|m| {
            if let Some(s) = m.sessions.iter_mut().find(|s| s.id == id) {
                s.last_seen = at;
            }
        });
        ready(())
    }

    fn set_guest_name<'a>(&'a self, id: &'a str, name: &'a str) -> Fut<'a, ()> {
        self.with(|m| {
            if let Some(s) = m
                .sessions
                .iter_mut()
                .find(|s| s.id == id && s.guest_name.is_some())
            {
                s.guest_name = Some(name.to_owned());
            }
        });
        ready(())
    }

    fn delete_session<'a>(&'a self, id: &'a str) -> Fut<'a, bool> {
        ready(self.with(|m| {
            let found = m.sessions.iter().any(|s| s.id == id);
            m.drop_sessions(&[id.to_owned()]);
            found
        }))
    }

    fn delete_sessions_of<'a>(
        &'a self,
        account: &'a str,
        keep: Option<&'a str>,
    ) -> Fut<'a, Vec<String>> {
        ready(self.with(|m| {
            let gone: Vec<String> = m
                .sessions
                .iter()
                .filter(|s| s.account.as_deref() == Some(account) && Some(s.id.as_str()) != keep)
                .map(|s| s.id.clone())
                .collect();
            m.drop_sessions(&gone);
            gone
        }))
    }

    fn delete_sessions_before(&self, before: i64) -> Fut<'_, Vec<String>> {
        ready(self.with(|m| {
            let gone: Vec<String> = m
                .sessions
                .iter()
                .filter(|s| s.last_seen < before)
                .map(|s| s.id.clone())
                .collect();
            m.drop_sessions(&gone);
            gone
        }))
    }

    fn add_guest_link<'a>(&'a self, session: &'a str, link: &'a str) -> Fut<'a, bool> {
        ready(self.with(|m| {
            let pair = (session.to_owned(), link.to_owned());
            if m.guest_links.contains(&pair) {
                false
            } else {
                m.guest_links.push(pair);
                true
            }
        }))
    }

    fn upsert_member<'a>(&'a self, row: &'a MemberRow) -> Fut<'a, ()> {
        self.with(|m| {
            match m
                .members
                .iter_mut()
                .find(|x| x.doc == row.doc && x.account == row.account)
            {
                Some(old) => {
                    old.role = row.role;
                    old.via_link.clone_from(&row.via_link);
                }
                None => m.members.push(row.clone()),
            }
        });
        ready(())
    }

    fn remove_member<'a>(&'a self, doc: &'a str, account: &'a str) -> Fut<'a, bool> {
        ready(self.with(|m| {
            let before = m.members.len();
            m.members
                .retain(|x| !(x.doc == doc && x.account == account));
            m.members.len() != before
        }))
    }

    fn list_members<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<(MemberRow, AccountRow)>> {
        let mut rows: Vec<(MemberRow, AccountRow)> = self.with(|m| {
            m.members
                .iter()
                .filter(|x| x.doc == doc)
                .filter_map(|x| Some((x.clone(), m.account(&x.account)?.clone())))
                .collect()
        });
        rows.sort_by(|a, b| {
            a.1.display_name
                .cmp(&b.1.display_name)
                .then(a.1.username.cmp(&b.1.username))
        });
        ready(rows)
    }

    fn create_link<'a>(&'a self, row: &'a LinkRow) -> Fut<'a, ()> {
        self.with(|m| m.links.push(row.clone()));
        ready(())
    }

    fn list_links<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<LinkRow>> {
        let mut rows: Vec<LinkRow> =
            self.with(|m| m.links.iter().filter(|l| l.doc == doc).cloned().collect());
        rows.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        ready(rows)
    }

    fn link_by_secret<'a>(&'a self, secret: &'a str) -> Fut<'a, Option<LinkRow>> {
        ready(self.with(|m| m.links.iter().find(|l| l.secret == secret).cloned()))
    }

    fn update_link<'a>(
        &'a self,
        doc: &'a str,
        id: &'a str,
        role: Option<Grant>,
        guests: Option<bool>,
    ) -> Fut<'a, Option<LinkRow>> {
        ready(self.with(|m| {
            let link = m.links.iter_mut().find(|l| l.doc == doc && l.id == id)?;
            if let Some(role) = role {
                link.role = role;
            }
            if let Some(guests) = guests {
                link.guests = guests;
            }
            let link = link.clone();
            if role.is_some() {
                for member in m
                    .members
                    .iter_mut()
                    .filter(|x| x.via_link.as_deref() == Some(id))
                {
                    member.role = link.role;
                }
            }
            if guests == Some(false) {
                m.guest_links.retain(|(_, l)| l != id);
            }
            Some(link)
        }))
    }

    fn delete_link<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, bool> {
        ready(self.with(|m| {
            let before = m.links.len();
            m.links.retain(|l| !(l.doc == doc && l.id == id));
            let found = m.links.len() != before;
            if found {
                m.members.retain(|x| x.via_link.as_deref() != Some(id));
                m.guest_links.retain(|(_, l)| l != id);
            }
            found
        }))
    }

    fn bump_link<'a>(&'a self, id: &'a str) -> Fut<'a, ()> {
        self.with(|m| {
            if let Some(l) = m.links.iter_mut().find(|l| l.id == id) {
                l.opens += 1;
            }
        });
        ready(())
    }
}
