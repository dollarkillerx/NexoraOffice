//! The room of every kind of document but a sheet.
//!
//! What all rooms do is here: the people in it, who may do what, renaming,
//! saved versions and restoring one, the history, automatic versions, the
//! rule that a change is stored before anyone hears of it, and what to do
//! when it cannot be stored. What differs by kind is a [`Content`]: the
//! state of one document, how a change of its kind is checked and applied,
//! and the commands only its kind understands. A kind is added by writing a
//! `Content` (see `crate::text` for the first one); the room stays as it is.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use tokio::sync::mpsc;

use crate::access::{RoleCell, Subject};
use crate::error::{ApiError, ApiResult, reason};
use crate::ids::new_id;
use crate::now_ms;
use crate::protocol::{
    AppliedOp, Author, DocKind, DocRenamed, DocReset, EntryType, HistoryResult, JoinResult,
    OpApplied, User, Version, Where, WorkbookInfo,
};
use crate::room::{
    Caller, Change, Cmd, FileOut, Hub, KEEP_AUTO, RoomHandle, clean_title, message, remember_op,
    store_error, wire_version,
};
use crate::roster::{Entrant, Roster};
use crate::store::{Appended, DocRow, Note, OpRow, Record, Storage, StoredKind, VersionRow};

/// Computes the bytes of a document's file, off the room's task.
pub type FileJob = Box<dyn FnOnce() -> Result<Vec<u8>, String> + Send>;

/// What a [`Content`] may use of the world around the room.
pub struct Env<'a> {
    pub store: &'a dyn Storage,
    pub id: &'a str,
}

/// A change that was made to the content and now has to be stored and
/// announced.
#[derive(Debug)]
pub struct Applied {
    /// What `op.applied` carries besides the op, for kinds that have it.
    pub patch: Option<crate::protocol::PatchOut>,
    pub seq: u64,
    /// What `op.applied` says: the change as it was applied.
    pub op: AppliedOp,
    pub record: Record,
    pub note: Note,
}

/// What a command only one kind knows came to.
pub enum Outcome {
    /// Answered.
    Done,
    /// Not a command of this kind: the room turns it away.
    Foreign(Box<Cmd>),
    /// The command made a change. The room stores it, announces it, and then
    /// hands the `seq` it got (or why it failed) to `reply`.
    Change(Box<Committed>),
}

/// A change a command made, to be stored and announced (see
/// [`Outcome::Change`]).
pub struct Committed {
    pub caller: Caller,
    pub op_id: String,
    pub applied: Applied,
    pub reply: Box<dyn FnOnce(ApiResult<u64>) + Send>,
}

/// The state of one open document of some kind, and everything about it
/// that differs from other kinds.
pub trait Content: Send + Sync + Sized + 'static {
    /// A version is taken automatically after this many changes.
    const AUTO_EVERY: u64;
    const KIND: DocKind;
    /// What a refused command says is wrong.
    const WHAT: &'static str;

    /// The document as the stored file `bytes` has it, after change `seq`.
    fn open(bytes: Vec<u8>, base: &VersionRow) -> ApiResult<Self>;
    /// The number of the last change.
    fn seq(&self) -> u64;
    /// Take in a stored change, which must be the next one.
    fn replay(&mut self, row: &OpRow) -> Result<(), String>;
    /// Make the document equal to the stored file `bytes`, which is what
    /// change `seq` (a restore) left.
    fn restore(
        &mut self,
        bytes: Vec<u8>,
        version: &VersionRow,
        seq: u64,
    ) -> impl Future<Output = ApiResult<()>> + Send;
    /// What a version taken now stores with its file: the ids of the
    /// blocks in document order, and the number the next id is made from.
    fn version_ids(&self) -> (Vec<String>, u32) {
        (Vec::new(), 0)
    }
    /// What a version taken now stores of a presentation's ids.
    fn slide_ids(&self) -> Vec<Vec<u32>> {
        Vec::new()
    }
    /// The file of the document as it is now.
    fn file_job(&self) -> FileJob;
    /// Where someone is who has not reported a place.
    fn nowhere() -> Where;
    /// Is this a place that fits the document? A place that does not is
    /// dropped.
    fn accepts(&self, at: &Where) -> bool;
    /// What `doc.reset` carries besides the `seq`, for kinds that have it.
    fn reset_info(&self, _id: &str, _title: &str) -> Option<WorkbookInfo> {
        None
    }
    /// Check a change against the document and make it: the state moves on
    /// and the answer says what to store and announce. A change that is not
    /// of this kind is `wrong_kind`.
    fn apply(
        &mut self,
        env: &Env<'_>,
        caller: &Caller,
        op_id: &str,
        base_seq: u64,
        change: Change,
    ) -> impl Future<Output = ApiResult<Applied>> + Send;
    /// One page of `history.list`.
    fn history(
        &self,
        env: &Env<'_>,
        before: Option<u64>,
        limit: u32,
    ) -> impl Future<Output = ApiResult<HistoryResult>> + Send;
    /// A command that only some kinds understand.
    fn command(&mut self, env: &Env<'_>, cmd: Cmd) -> impl Future<Output = Outcome> + Send;
}

/// Start the room of a document that is loaded.
pub fn spawn<C: Content>(hub: Arc<Hub>, row: DocRow, content: C) -> RoomHandle {
    let (tx, rx) = mpsc::channel(256);
    let last_version_seq = content.seq();
    let room = DocRoom {
        hub,
        id: row.id.clone(),
        title: row.title,
        content,
        roster: Roster::new(row.id),
        last_version_seq,
        recent_ops: HashMap::new(),
        broken: false,
    };
    let handle = RoomHandle { tx: tx.clone() };
    tokio::spawn(room.run(rx, tx));
    handle
}

struct DocRoom<C: Content> {
    hub: Arc<Hub>,
    id: String,
    title: String,
    content: C,
    roster: Roster,
    /// The `seq` of the newest stored version, for the automatic ones.
    last_version_seq: u64,
    recent_ops: HashMap<String, u64>,
    /// A change could not be stored: this room no longer matches the
    /// database and must be loaded again.
    broken: bool,
}

impl<C: Content> DocRoom<C> {
    async fn run(mut self, mut rx: mpsc::Receiver<Cmd>, tx: mpsc::Sender<Cmd>) {
        loop {
            let cmd = if self.roster.is_empty() {
                match tokio::time::timeout(self.hub.idle(), rx.recv()).await {
                    Ok(Some(cmd)) => cmd,
                    Ok(None) | Err(_) => break,
                }
            } else {
                match rx.recv().await {
                    Some(cmd) => cmd,
                    None => break,
                }
            };
            self.handle(cmd).await;
            if self.broken {
                break;
            }
        }
        // A document changed since its last version is saved before the
        // room goes (AI changes can come with nobody connected).
        if !self.broken && self.roster.is_empty() && self.content.seq() > self.last_version_seq {
            let _ = self
                .make_version(StoredKind::Auto, String::new(), None)
                .await;
        }
        self.hub.forget(&self.id, &RoomHandle { tx });
        self.roster.kick_all();
        rx.close();
    }

    async fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Join {
                conn,
                user,
                subject,
                role: cell,
                out,
                reply,
            } => {
                let _ = reply.send(self.join(conn, user, subject, cell, out).await);
            }
            Cmd::Recheck { reply } => {
                self.roster.recheck(&self.hub).await;
                let _ = reply.send(Ok(()));
            }
            Cmd::Leave { conn } => {
                if self.roster.leave(conn)
                    && self.roster.is_empty()
                    && self.content.seq() > self.last_version_seq
                {
                    let _ = self
                        .make_version(StoredKind::Auto, String::new(), None)
                        .await;
                }
            }
            Cmd::Presence { conn, at } => {
                if self.content.accepts(&at) {
                    self.roster.place(conn, at);
                }
            }
            Cmd::RenameUser { conn, user } => self.roster.rename_user(conn, user),
            Cmd::Apply {
                caller,
                op_id,
                base_seq,
                change,
                reply,
            } => {
                let caller = self.roster.shown(caller);
                let _ = reply.send(self.apply(caller, op_id, base_seq, change).await);
            }
            Cmd::Rename { title, reply } => {
                let _ = reply.send(self.rename(title).await);
            }
            Cmd::Versions { reply } => {
                let _ = reply.send(self.versions().await);
            }
            Cmd::CreateVersion {
                caller,
                name,
                reply,
            } => {
                let caller = self.roster.shown(caller);
                let _ = reply.send(self.create_version(caller, name).await);
            }
            Cmd::Restore {
                caller,
                version,
                reply,
            } => {
                let caller = self.roster.shown(caller);
                let _ = reply.send(self.restore(caller, version).await);
            }
            Cmd::History {
                before,
                limit,
                reply,
            } => {
                let store = self.hub.store.clone();
                let env = Env {
                    store: &*store,
                    id: &self.id,
                };
                let _ = reply.send(self.content.history(&env, before, limit).await);
            }
            Cmd::Download { reply } => {
                let _ = reply.send(self.download().await);
            }
            // Sent by the calculation thread of a sheet's room only.
            Cmd::CalcDone(_) => {}
            other => self.kind_command(other).await,
        }
    }

    /// A command that some kinds understand: the content decides.
    async fn kind_command(&mut self, cmd: Cmd) {
        let cmd = match cmd {
            Cmd::TextPlan {
                caller,
                op_id,
                planner,
                reply,
            } => Cmd::TextPlan {
                caller: self.roster.shown(caller),
                op_id,
                planner,
                reply,
            },
            Cmd::WriterPlan {
                caller,
                op_id,
                planner,
                reply,
            } => Cmd::WriterPlan {
                caller: self.roster.shown(caller),
                op_id,
                planner,
                reply,
            },
            Cmd::SlidesPlan {
                caller,
                op_id,
                planner,
                reply,
            } => Cmd::SlidesPlan {
                caller: self.roster.shown(caller),
                op_id,
                planner,
                reply,
            },
            other => other,
        };
        let store = self.hub.store.clone();
        let outcome = {
            let env = Env {
                store: &*store,
                id: &self.id,
            };
            self.content.command(&env, cmd).await
        };
        match outcome {
            Outcome::Done => {}
            Outcome::Foreign(cmd) => {
                cmd.refuse(C::WHAT);
            }
            Outcome::Change(done) => {
                let Committed {
                    caller,
                    op_id,
                    applied,
                    reply,
                } = *done;
                let seq = self.commit(&caller.user, &op_id, applied).await;
                reply(seq);
            }
        }
    }

    async fn join(
        &mut self,
        conn: u64,
        user: User,
        subject: Subject,
        cell: RoleCell,
        out: crate::room::Outbox,
    ) -> ApiResult<JoinResult> {
        let role = self
            .roster
            .join(
                &self.hub,
                Entrant {
                    conn,
                    user,
                    subject,
                    cell,
                    out,
                },
                C::nowhere(),
            )
            .await?;
        Ok(JoinResult {
            doc: self.hub.summary_of(&self.id, role).await?,
            users: self.roster.users(),
            role,
            info: None,
        })
    }

    async fn rename(&mut self, title: String) -> ApiResult<()> {
        let title = clean_title(&title)
            .ok_or_else(|| ApiError::params("a title is 1 to 100 characters"))?;
        self.hub
            .store
            .rename_doc(&self.id, &title, now_ms())
            .await
            .map_err(store_error)?;
        self.title = title.clone();
        self.roster.broadcast(
            &message(
                "doc.renamed",
                &DocRenamed {
                    doc: self.id.clone(),
                    title,
                },
            ),
            None,
        );
        Ok(())
    }

    async fn download(&mut self) -> ApiResult<FileOut> {
        let bytes = self.file().await?;
        Ok(FileOut {
            kind: C::KIND,
            title: self.title.clone(),
            bytes,
        })
    }

    async fn file(&self) -> ApiResult<Vec<u8>> {
        let job = self.content.file_job();
        tokio::task::spawn_blocking(job)
            .await
            .map_err(ApiError::internal)?
            .map_err(ApiError::internal)
    }

    // --- Changing ---

    async fn apply(
        &mut self,
        caller: Caller,
        op_id: String,
        base_seq: u64,
        change: Change,
    ) -> ApiResult<u64> {
        // The same change sent again (after a lost connection) is answered
        // with what it got the first time.
        if let Some(seq) = self.recent_ops.get(&op_id) {
            return Ok(*seq);
        }
        let may_be_old = !matches!(change, Change::Op(_)) || base_seq < self.content.seq();
        if may_be_old
            && let Some(seq) = self
                .hub
                .store
                .op_seq_by_id(&self.id, &op_id)
                .await
                .map_err(store_error)?
        {
            remember_op(&mut self.recent_ops, &op_id, seq);
            return Ok(seq);
        }
        let store = self.hub.store.clone();
        let applied = {
            let env = Env {
                store: &*store,
                id: &self.id,
            };
            self.content
                .apply(&env, &caller, &op_id, base_seq, change)
                .await?
        };
        self.commit(&caller.user, &op_id, applied).await
    }

    /// Store a change that the content has taken in, then tell everyone.
    async fn commit(&mut self, by: &User, op_id: &str, applied: Applied) -> ApiResult<u64> {
        let seq = applied.seq;
        let row = OpRow {
            doc: self.id.clone(),
            seq,
            op_id: op_id.to_owned(),
            user: by.clone(),
            at: now_ms(),
            record: applied.record,
            note: applied.note,
        };
        // Stored before anyone is told, and before the caller is answered.
        match self.hub.store.append_op(&row).await {
            Ok(Appended::Done) => {}
            Ok(Appended::Duplicate(old)) => {
                // Not possible from one server and an honest client; the
                // room has gone ahead of the database, so it starts over.
                self.broken = true;
                return Ok(old);
            }
            Err(error) => {
                self.broken = true;
                return Err(store_error(error));
            }
        }
        remember_op(&mut self.recent_ops, op_id, seq);
        self.roster.broadcast(
            &message(
                "op.applied",
                &OpApplied {
                    doc: self.id.clone(),
                    seq,
                    op_id: op_id.to_owned(),
                    by: by.clone(),
                    op: applied.op,
                    patch: applied.patch,
                },
            ),
            None,
        );
        if self.content.seq() - self.last_version_seq >= C::AUTO_EVERY {
            let _ = self
                .make_version(StoredKind::Auto, String::new(), None)
                .await;
        }
        Ok(seq)
    }

    // --- Versions ---

    async fn make_version(
        &mut self,
        kind: StoredKind,
        name: String,
        by: Option<Author>,
    ) -> ApiResult<VersionRow> {
        let bytes = self.file().await?;
        let (block_ids, next_id) = self.content.version_ids();
        let slide_ids = self.content.slide_ids();
        let row = VersionRow {
            id: new_id("v").map_err(ApiError::internal)?,
            doc: self.id.clone(),
            seq: self.content.seq(),
            name,
            kind,
            created_at: now_ms(),
            by,
            sheet_ids: Vec::new(),
            block_ids,
            slide_ids,
            next_id,
            size: bytes.len() as u64,
        };
        self.hub
            .store
            .add_version(&row, &bytes)
            .await
            .map_err(store_error)?;
        self.last_version_seq = row.seq;
        if kind == StoredKind::Auto {
            self.hub
                .store
                .prune_auto(&self.id, KEEP_AUTO)
                .await
                .map_err(store_error)?;
        }
        self.roster.versions_changed();
        Ok(row)
    }

    async fn versions(&mut self) -> ApiResult<Vec<Version>> {
        let rows = self
            .hub
            .store
            .all_versions(&self.id)
            .await
            .map_err(store_error)?;
        let mut versions: Vec<Version> = rows.iter().filter_map(wire_version).collect();
        versions.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.seq.cmp(&a.seq)));
        Ok(versions)
    }

    async fn create_version(&mut self, caller: Caller, name: String) -> ApiResult<Version> {
        let name = clean_title(&name)
            .ok_or_else(|| ApiError::params("a version name is 1 to 100 characters"))?;
        let by = Some(Author {
            name: caller.user.name.clone(),
            kind: caller.user.kind,
        });
        let row = self.make_version(StoredKind::Named, name, by).await?;
        wire_version(&row).ok_or_else(|| ApiError::internal("a named version has a kind"))
    }

    async fn restore(&mut self, caller: Caller, version: String) -> ApiResult<u64> {
        let store = self.hub.store.clone();
        let target = store
            .get_version(&self.id, &version)
            .await
            .map_err(store_error)?
            .filter(|row| row.kind != StoredKind::Origin)
            .ok_or_else(|| ApiError::not_found("no such version"))?;
        let bytes = store
            .version_bytes(&self.id, &version)
            .await
            .map_err(store_error)?
            .ok_or_else(|| ApiError::not_found("no such version"))?;
        let by = Author {
            name: caller.user.name.clone(),
            kind: caller.user.kind,
        };
        // What is there now is kept first.
        self.make_version(StoredKind::BeforeRestore, String::new(), Some(by))
            .await?;
        let seq = self.content.seq() + 1;
        self.content.restore(bytes, &target, seq).await?;
        let row = OpRow {
            doc: self.id.clone(),
            seq,
            op_id: new_id("op").map_err(ApiError::internal)?,
            user: caller.user.clone(),
            at: now_ms(),
            record: Record::Restore {
                version: version.clone(),
            },
            note: Note {
                kind: EntryType::Restore,
                sheet_name: None,
                range: None,
                cells: 0,
                detail: Some(if target.name.is_empty() {
                    "automatic version".to_owned()
                } else {
                    target.name.clone()
                }),
            },
        };
        if let Err(error) = store.append_op(&row).await {
            self.broken = true;
            return Err(store_error(error));
        }
        self.roster.broadcast(
            &message(
                "doc.reset",
                &DocReset {
                    doc: self.id.clone(),
                    seq,
                    by: caller.user.clone(),
                    info: self.content.reset_info(&self.id, &self.title),
                },
            ),
            None,
        );
        self.roster.versions_changed();
        Ok(seq)
    }
}

/// The error of a change that is not of the document's kind.
pub fn wrong_kind(what: &str) -> ApiError {
    ApiError::invalid_op(reason::WRONG_KIND, what.to_owned())
}
