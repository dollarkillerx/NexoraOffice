//! Rooms: one task per open document, and the hub that finds or loads them.
//!
//! Everything that changes a document goes through its room's queue, people
//! and AI tokens alike, so there is one order. A room is loaded when someone
//! first needs it (the latest stored file plus the changes after it) and
//! dropped a while after the last connection has left and nothing is waiting
//! for a calculation.
//!
//! This file holds the hub, the commands every room understands and the
//! room of a sheet. The room of every other kind of document is
//! [`crate::doc_room`]; both answer `wrong_kind` to a command that is not
//! for their kind.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{Notify, OnceCell, mpsc, oneshot};

use crate::access::{Identity, RoleCell, Subject, token_user};
use crate::auth::Auth;
use crate::book::{Applied, Book, Calc, Note, Record, Who};
use crate::calc::{self, CalcThread, Work};
use crate::doc_room::Content;
use crate::error::{ApiError, ApiResult, reason};
use crate::ids::new_id;
use crate::now_ms;
use crate::protocol::{
    Author, CellsResult, DocKind, DocOp, DocRenamed, DocReset, DocSummary, EntryType, HistoryEntry,
    HistoryResult, OpApplied, Range, Role, SheetPresence, TextChangesResult, TextEdit,
    TextReadResult, UserKind, Where, WorkbookInfo,
};
use crate::protocol::{CellsUpdated, JoinResult, User, Version};
use crate::roster::{Entrant, Roster};
use crate::store::{Appended, DocRow, Listed, OpRow, Storage, StoreError, StoredKind, VersionRow};
use crate::text::TextContent;

/// A version is taken automatically after this many changes.
pub const AUTO_EVERY: u64 = 200;
/// How many automatic versions are kept.
pub const KEEP_AUTO: usize = 20;
/// Messages waiting to be sent to one connection.
pub const OUTBOX: usize = 512;
/// The longest title of a doc or name of a version.
pub const MAX_TITLE: usize = 100;

pub type Reply<T> = oneshot::Sender<ApiResult<T>>;

/// A reading of the doc, made inside the room.
pub type Inspector = Box<dyn FnOnce(&Book, &str) -> Value + Send>;

/// Who is asking, for the room: the user to show and to keep the undo lists
/// of, and whether it is an AI token.
#[derive(Clone, Debug)]
pub struct Caller {
    pub user: User,
    pub ai: bool,
}

pub enum Change {
    Op(DocOp),
    Undo,
    Redo,
}

/// What a tool wants to change in a text, decided inside the room against
/// the text as it is at that moment: it is given the text and answers the
/// edits (in normal form, on that text) and what to tell the caller, or why
/// not.
pub type Planner = Arc<dyn Fn(&str) -> Result<Plan, String> + Send + Sync>;

pub struct Plan {
    pub edits: Vec<TextEdit>,
    /// What was done, in a line, for whoever asked.
    pub said: String,
}

/// What a planned change came to: the `seq` it got, `None` when it changed
/// nothing, and the words the planner gave.
#[derive(Clone, Debug)]
pub struct Planned {
    pub seq: Option<u64>,
    pub said: String,
}

/// The way to a connection: a bounded queue of serialised messages. When it
/// is full the connection is too slow to keep up and is cut off, which the
/// client answers by joining again.
#[derive(Clone)]
pub struct Outbox {
    pub tx: mpsc::Sender<Arc<str>>,
    pub kick: Arc<Notify>,
}

impl Outbox {
    pub fn new() -> (Self, mpsc::Receiver<Arc<str>>) {
        let (tx, rx) = mpsc::channel(OUTBOX);
        (
            Self {
                tx,
                kick: Arc::new(Notify::new()),
            },
            rx,
        )
    }

    pub fn push(&self, message: Arc<str>) -> bool {
        match self.tx.try_send(message) {
            Ok(()) => true,
            Err(_) => {
                self.kick.notify_one();
                false
            }
        }
    }
}

pub enum Cmd {
    /// `subject` is whose role the room looks up (it answers `not_found`
    /// when there is none); the role is also put in `role`, the
    /// connection's own copy, and kept up to date by [`Cmd::Recheck`].
    Join {
        conn: u64,
        user: User,
        subject: Subject,
        role: RoleCell,
        out: Outbox,
        reply: Reply<JoinResult>,
    },
    /// Sharing changed: look up everyone's role again, tell those whose
    /// role changed, and take out those who have none left.
    Recheck {
        reply: Reply<()>,
    },
    Leave {
        conn: u64,
    },
    Presence {
        conn: u64,
        at: Where,
    },
    RenameUser {
        conn: u64,
        user: User,
    },
    Info {
        version: Option<String>,
        reply: Reply<WorkbookInfo>,
    },
    Cells {
        sheet: u32,
        range: Range,
        version: Option<String>,
        reply: Reply<CellsResult>,
    },
    Apply {
        caller: Caller,
        op_id: String,
        base_seq: u64,
        change: Change,
        reply: Reply<u64>,
    },
    Rename {
        title: String,
        reply: Reply<()>,
    },
    Versions {
        reply: Reply<Vec<Version>>,
    },
    CreateVersion {
        caller: Caller,
        name: String,
        reply: Reply<Version>,
    },
    Restore {
        caller: Caller,
        version: String,
        reply: Reply<u64>,
    },
    History {
        before: Option<u64>,
        limit: u32,
        reply: Reply<HistoryResult>,
    },
    Download {
        reply: Reply<FileOut>,
    },
    /// Read something from a sheet inside the room, at one moment.
    Inspect {
        f: Inspector,
        reply: Reply<Value>,
    },
    /// A text document's text, now or as a saved version had it.
    TextRead {
        version: Option<String>,
        reply: Reply<TextReadResult>,
    },
    /// The changes of a text document after `after_seq`, at most `limit`.
    TextChanges {
        after_seq: u64,
        limit: u32,
        reply: Reply<TextChangesResult>,
    },
    /// Change a text by reading it and writing it at one moment.
    TextPlan {
        caller: Caller,
        op_id: String,
        planner: Planner,
        reply: Reply<Planned>,
    },
    /// A Word document's information, now or as a saved version had it.
    WriterInfo {
        version: Option<String>,
        reply: Reply<crate::word::wire::WriterInfo>,
    },
    /// A page of a Word document's blocks.
    WriterBlocks {
        from: u64,
        limit: u64,
        version: Option<String>,
        reply: Reply<crate::word::wire::WriterBlocksResult>,
    },
    /// A picture of a Word document.
    WriterMedia {
        media: String,
        version: Option<String>,
        reply: Reply<(Vec<u8>, &'static str)>,
    },
    /// Change a Word document by reading it and writing it at one moment.
    WriterPlan {
        caller: Caller,
        op_id: String,
        planner: crate::word::tools::WordPlanner,
        reply: Reply<Planned>,
    },
    /// A presentation's information, now or as a saved version had it.
    SlidesInfo {
        version: Option<String>,
        reply: Reply<crate::slides::wire::SlidesInfo>,
    },
    /// A page of a presentation's slides.
    SlidesRead {
        from: u64,
        limit: u64,
        version: Option<String>,
        reply: Reply<crate::slides::wire::SlidesReadResult>,
    },
    /// Change a presentation by reading it and writing it at one moment.
    SlidesPlan {
        caller: Caller,
        op_id: String,
        planner: crate::slides::tools::SlidesPlanner,
        reply: Reply<Planned>,
    },
    CalcDone(calc::Done),
}

/// A document as a file: what a download answers.
#[derive(Clone, Debug)]
pub struct FileOut {
    pub kind: DocKind,
    pub title: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone)]
pub struct RoomHandle {
    pub(crate) tx: mpsc::Sender<Cmd>,
}

impl Cmd {
    /// Turn a command away from a room that is not of its kind: the caller
    /// is told `wrong_kind`. A command every kind understands is handed back.
    pub fn refuse(self, why: &str) -> Option<Cmd> {
        let no = || ApiError::invalid_op(reason::WRONG_KIND, why.to_owned());
        match self {
            Cmd::Info { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::Cells { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::Inspect { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::TextRead { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::TextChanges { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::TextPlan { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::WriterInfo { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::WriterBlocks { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::WriterMedia { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::WriterPlan { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::SlidesInfo { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::SlidesRead { reply, .. } => drop(reply.send(Err(no()))),
            Cmd::SlidesPlan { reply, .. } => drop(reply.send(Err(no()))),
            other => return Some(other),
        }
        None
    }
}

// --- The hub ---

pub struct Hub {
    pub store: Arc<dyn Storage>,
    /// Passwords, the sign-in limit, the setup code and the live sockets.
    pub auth: Auth,
    rooms: Mutex<HashMap<String, Arc<OnceCell<RoomHandle>>>>,
    idle: Duration,
    next_conn: AtomicU64,
}

pub fn store_error(error: StoreError) -> ApiError {
    ApiError::internal(error)
}

impl Hub {
    pub fn new(store: Arc<dyn Storage>, idle: Duration) -> Arc<Self> {
        Self::with_rounds(store, idle, crate::auth::DEFAULT_ROUNDS)
    }

    /// Like [`Hub::new`], with the number of PBKDF2 rounds new password
    /// hashes get (tests use a small one to stay fast).
    pub fn with_rounds(store: Arc<dyn Storage>, idle: Duration, rounds: u32) -> Arc<Self> {
        Arc::new(Self {
            store,
            auth: Auth::new(rounds),
            rooms: Mutex::new(HashMap::new()),
            idle,
            next_conn: AtomicU64::new(1),
        })
    }

    pub(crate) fn idle(&self) -> Duration {
        self.idle
    }

    pub fn next_conn(&self) -> u64 {
        self.next_conn.fetch_add(1, Ordering::Relaxed)
    }

    /// How many rooms are open.
    pub fn open_rooms(&self) -> usize {
        self.rooms
            .lock()
            .map(|rooms| rooms.values().filter(|c| c.get().is_some()).count())
            .unwrap_or(0)
    }

    pub fn summary(row: &DocRow, role: Role, owner: &str) -> DocSummary {
        DocSummary {
            id: row.id.clone(),
            kind: row.kind,
            title: row.title.clone(),
            seq: row.seq,
            updated_at: row.updated_at,
            role,
            owner: owner.to_owned(),
        }
    }

    /// A new document of `owner` (an account id): from a file of its kind,
    /// or empty.
    pub async fn create_doc(
        &self,
        owner: Option<&str>,
        kind: DocKind,
        title: Option<String>,
        bytes: Option<Vec<u8>>,
    ) -> ApiResult<DocRow> {
        let title =
            clean_title(title.as_deref().unwrap_or("")).unwrap_or_else(|| "Untitled".to_owned());
        // Read it now: a file this server cannot open is refused here, not
        // at the first join.
        let (bytes, ids, block_ids, slide_ids, next_id) = match kind {
            DocKind::Sheet => {
                let from_upload = bytes.is_some();
                let bytes = bytes.unwrap_or_else(crate::book::blank);
                let (book, bytes) = tokio::task::spawn_blocking(move || {
                    Book::from_xlsx(bytes.clone(), None, 0).map(|book| (book, bytes))
                })
                .await
                .map_err(ApiError::internal)?
                .map_err(|e| {
                    if from_upload {
                        ApiError::new(
                            crate::error::Kind::BadFile,
                            format!("not an .xlsx this server can read: {e}"),
                        )
                    } else {
                        ApiError::internal(e)
                    }
                })?;
                let (ids, next_id) = book.sheet_ids();
                (bytes, ids.to_vec(), Vec::new(), Vec::new(), next_id)
            }
            DocKind::Markdown => {
                let text = match bytes {
                    Some(bytes) => crate::text::file::read_upload(&bytes)?,
                    None => String::new(),
                };
                (text.into_bytes(), Vec::new(), Vec::new(), Vec::new(), 0)
            }
            DocKind::Slides => {
                let (bytes, slide_ids) = crate::slides::file::first_file(bytes).await?;
                (bytes, Vec::new(), Vec::new(), slide_ids, 0)
            }
            DocKind::Writer => {
                let (bytes, ids, next) = crate::word::file::first_file(bytes).await?;
                (bytes, Vec::new(), ids, Vec::new(), next)
            }
        };
        let now = now_ms();
        let id = new_id("wb").map_err(ApiError::internal)?;
        let row = DocRow {
            id: id.clone(),
            kind,
            title,
            seq: 0,
            created_at: now,
            updated_at: now,
            owner: owner.map(str::to_owned),
        };
        let origin = VersionRow {
            id: new_id("v").map_err(ApiError::internal)?,
            doc: id,
            seq: 0,
            name: String::new(),
            kind: StoredKind::Origin,
            created_at: now,
            by: None,
            sheet_ids: ids,
            block_ids,
            slide_ids,
            next_id,
            size: bytes.len() as u64,
        };
        self.store
            .create_doc(&row, &origin, &bytes)
            .await
            .map_err(store_error)?;
        Ok(row)
    }

    /// The room of a document, loading it if it is not open.
    pub async fn room(self: &Arc<Self>, id: &str) -> ApiResult<RoomHandle> {
        let cell = {
            let mut rooms = self
                .rooms
                .lock()
                .map_err(|_| ApiError::internal("the room table is poisoned"))?;
            rooms.entry(id.to_owned()).or_default().clone()
        };
        let hub = self.clone();
        let wanted = id.to_owned();
        let result = cell
            .get_or_try_init(|| async move {
                let row = hub
                    .store
                    .get_doc(&wanted)
                    .await
                    .map_err(store_error)?
                    .ok_or_else(|| ApiError::not_found(format!("no document {wanted}")))?;
                match row.kind {
                    DocKind::Sheet => {
                        let book = hub.load_book(&row).await?;
                        Ok::<_, ApiError>(spawn_room(hub, row, book))
                    }
                    DocKind::Markdown => {
                        let content = hub.load_content::<TextContent>(&row).await?;
                        Ok(crate::doc_room::spawn(hub, row, content))
                    }
                    DocKind::Writer => {
                        let content = hub
                            .load_content::<crate::word::content::WordContent>(&row)
                            .await?;
                        Ok(crate::doc_room::spawn(hub, row, content))
                    }
                    DocKind::Slides => {
                        let content = hub
                            .load_content::<crate::slides::content::SlidesContent>(&row)
                            .await?;
                        Ok(crate::doc_room::spawn(hub, row, content))
                    }
                }
            })
            .await
            .cloned();
        if result.is_err() {
            // A failed load leaves nothing behind to be found again.
            if let Ok(mut rooms) = self.rooms.lock()
                && rooms.get(id).is_some_and(|c| c.get().is_none())
            {
                rooms.remove(id);
            }
        }
        result
    }

    pub(crate) fn forget(&self, id: &str, handle: &RoomHandle) {
        if let Ok(mut rooms) = self.rooms.lock()
            && rooms
                .get(id)
                .and_then(|c| c.get())
                .is_some_and(|h| h.tx.same_channel(&handle.tx))
        {
            rooms.remove(id);
        }
    }

    /// Ask a room something. A room that has just closed is opened again.
    pub async fn ask<T>(
        self: &Arc<Self>,
        doc: &str,
        make: impl Fn(Reply<T>) -> Cmd,
    ) -> ApiResult<T> {
        for _ in 0..4 {
            let handle = self.room(doc).await?;
            let (tx, rx) = oneshot::channel();
            if handle.tx.send(make(tx)).await.is_err() {
                self.forget(doc, &handle);
                continue;
            }
            match rx.await {
                Ok(answer) => return answer,
                Err(_) => {
                    self.forget(doc, &handle);
                    continue;
                }
            }
        }
        Err(ApiError::internal("the room kept closing"))
    }

    /// Tell a room, without waiting.
    pub async fn tell(self: &Arc<Self>, doc: &str, cmd: Cmd) {
        if let Ok(handle) = self.room(doc).await {
            let _ = handle.tx.send(cmd).await;
        }
    }

    /// Tell a room only if it is open.
    pub async fn tell_open(&self, doc: &str, cmd: Cmd) {
        let handle = self
            .rooms
            .lock()
            .ok()
            .and_then(|rooms| rooms.get(doc).and_then(|c| c.get().cloned()));
        if let Some(handle) = handle {
            let _ = handle.tx.send(cmd).await;
        }
    }

    /// The newest stored file of a document that no undo or redo after it
    /// reaches back past, with the version it is. The file the document
    /// started from always qualifies.
    async fn base_file(&self, id: &str) -> ApiResult<(VersionRow, Vec<u8>)> {
        let store = &self.store;
        let versions = store.all_versions(id).await.map_err(store_error)?;
        // The newest version that no undo or redo after it reaches back
        // past. The file the doc started from always qualifies.
        let mut base = None;
        for version in &versions {
            if version.kind == StoredKind::Origin
                || !store
                    .has_undo_into(id, version.seq)
                    .await
                    .map_err(store_error)?
            {
                base = Some(version.clone());
                break;
            }
        }
        let base = base.ok_or_else(|| ApiError::internal("a doc without its first file"))?;
        let bytes = store
            .version_bytes(id, &base.id)
            .await
            .map_err(store_error)?
            .ok_or_else(|| ApiError::internal("a version without its file"))?;
        Ok((base, bytes))
    }

    /// A sheet as the latest stored file and the changes after it.
    async fn load_book(&self, row: &DocRow) -> ApiResult<Book> {
        let id = &row.id;
        let (base, bytes) = self.base_file(id).await?;
        let (ids, next) = (base.sheet_ids.clone(), base.next_id);
        let seq = base.seq;
        let mut book =
            tokio::task::spawn_blocking(move || Book::from_xlsx(bytes, Some((ids, next)), seq))
                .await
                .map_err(ApiError::internal)?
                .map_err(|e| ApiError::internal(format!("a stored file does not read: {e}")))?;
        loop {
            let ops = self
                .store
                .ops_after(id, book.seq(), 500)
                .await
                .map_err(store_error)?;
            if ops.is_empty() {
                break;
            }
            for op in ops {
                book = self.replay(book, op).await?;
            }
        }
        Ok(book)
    }

    /// A document of any other kind: the latest stored file and the changes
    /// after it, a restore being the file of the version it names.
    pub async fn load_content<C: Content>(&self, row: &DocRow) -> ApiResult<C> {
        let id = &row.id;
        let (base, bytes) = self.base_file(id).await?;
        let mut content = C::open(bytes, &base)?;
        loop {
            let ops = self
                .store
                .ops_after(id, content.seq(), 500)
                .await
                .map_err(store_error)?;
            if ops.is_empty() {
                break;
            }
            for op in ops {
                if let Record::Restore { version } = &op.record {
                    let bytes = self
                        .store
                        .version_bytes(id, version)
                        .await
                        .map_err(store_error)?
                        .ok_or_else(|| ApiError::internal("a restore of a version that is gone"))?;
                    let row = self
                        .store
                        .get_version(id, version)
                        .await
                        .map_err(store_error)?
                        .ok_or_else(|| ApiError::internal("a restore of a version that is gone"))?;
                    content.restore(bytes, &row, op.seq).await?;
                } else {
                    content.replay(&op).map_err(ApiError::internal)?;
                }
            }
        }
        Ok(content)
    }

    async fn replay(&self, mut book: Book, op: OpRow) -> ApiResult<Book> {
        if let Record::Restore { version } = &op.record {
            let bytes = self
                .store
                .version_bytes(&op.doc, version)
                .await
                .map_err(store_error)?
                .ok_or_else(|| ApiError::internal("a restore of a version that is gone"))?;
            let row = self
                .store
                .get_version(&op.doc, version)
                .await
                .map_err(store_error)?
                .ok_or_else(|| ApiError::internal("a restore of a version that is gone"))?;
            let seq = op.seq;
            return tokio::task::spawn_blocking(move || {
                book.restore(bytes, Some((row.sheet_ids, row.next_id)), seq)
                    .map(|()| book)
            })
            .await
            .map_err(ApiError::internal)?
            .map_err(|e| ApiError::internal(format!("a restore does not replay: {e}")));
        }
        tokio::task::spawn_blocking(move || {
            let who = Who {
                id: &op.user.id,
                ai: op.user.kind == UserKind::Ai,
            };
            book.apply(who, op.at, &op.record, false)
                .map_err(|e| format!("change {} does not replay: {e}", op.seq))?;
            if book.seq() != op.seq {
                return Err(format!("change {} replays as {}", op.seq, book.seq()));
            }
            Ok(book)
        })
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)
    }
}

pub fn clean_title(text: &str) -> Option<String> {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TITLE)
        .collect();
    let cleaned = cleaned.trim();
    (!cleaned.is_empty()).then(|| cleaned.to_owned())
}

fn spawn_room(hub: Arc<Hub>, row: DocRow, book: Book) -> RoomHandle {
    let (tx, rx) = mpsc::channel(256);
    let calc = CalcThread::start(tx.clone());
    let last_version_seq = book.seq();
    let mut room = Room {
        hub,
        id: row.id.clone(),
        title: row.title,
        book,
        roster: Roster::new(row.id),
        calc,
        generation: 0,
        calc_outstanding: 0,
        last_version_seq,
        recent_ops: HashMap::new(),
        previews: HashMap::new(),
        broken: false,
    };
    // The values the file was saved with are brought up to date.
    room.recalculate_all(true);
    let handle = RoomHandle { tx: tx.clone() };
    tokio::spawn(room.run(rx, tx));
    handle
}

// --- One room ---

struct Room {
    hub: Arc<Hub>,
    id: String,
    title: String,
    book: Book,
    roster: Roster,
    calc: CalcThread,
    generation: u64,
    calc_outstanding: u64,
    /// The `seq` of the newest stored version, for the automatic ones.
    last_version_seq: u64,
    recent_ops: HashMap<String, u64>,
    previews: HashMap<String, Arc<Book>>,
    /// A change could not be stored: this room no longer matches the
    /// database and must be loaded again.
    broken: bool,
}

pub(crate) fn message<T: Serialize>(method: &str, params: &T) -> Arc<str> {
    let text = serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params,
    }))
    .unwrap_or_else(|_| "{}".to_owned());
    Arc::from(text)
}

/// Keep the `seq` an `op_id` got, so that the same change sent again is
/// answered without asking the store. The table is emptied when it grows
/// past 20,000 (the store still knows).
pub(crate) fn remember_op(recent: &mut HashMap<String, u64>, op_id: &str, seq: u64) {
    if recent.len() >= 20_000 {
        recent.clear();
    }
    recent.insert(op_id.to_owned(), seq);
}

pub(crate) fn wire_version(row: &VersionRow) -> Option<Version> {
    Some(Version {
        id: row.id.clone(),
        seq: row.seq,
        name: row.name.clone(),
        kind: row.kind.wire()?,
        created_at: row.created_at,
        by: row.by.clone(),
        size: row.size,
    })
}

impl Room {
    async fn run(mut self, mut rx: mpsc::Receiver<Cmd>, tx: mpsc::Sender<Cmd>) {
        // Nobody is answered before the values the file was saved with (or
        // the stored changes since) have been calculated: a reader would
        // otherwise see blank formulas. What arrives meanwhile waits.
        let mut backlog = std::collections::VecDeque::new();
        let warming = async {
            while self.calc_outstanding > 0 {
                match rx.recv().await {
                    Some(Cmd::CalcDone(done)) => self.calc_done(done),
                    Some(other) => backlog.push_back(other),
                    None => return false,
                }
            }
            true
        };
        match tokio::time::timeout(Duration::from_secs(60), warming).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(_) => eprintln!(
                "aster-web: the first calculation of {} is taking long",
                self.id
            ),
        }
        loop {
            if let Some(cmd) = backlog.pop_front() {
                self.handle(cmd).await;
                if self.broken {
                    break;
                }
                continue;
            }
            let cmd = if self.roster.is_empty() && self.calc_outstanding == 0 {
                match tokio::time::timeout(self.hub.idle, rx.recv()).await {
                    Ok(Some(cmd)) => cmd,
                    Ok(None) => break,
                    Err(_) => break,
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
        // A doc changed since its last version is saved before the
        // room goes (AI changes can come with nobody connected).
        if !self.broken && self.roster.is_empty() && self.book.seq() > self.last_version_seq {
            let _ = self
                .make_version(StoredKind::Auto, String::new(), None)
                .await;
        }
        let handle = RoomHandle { tx };
        self.hub.forget(&self.id, &handle);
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
                let nowhere = Where::Sheet(SheetPresence {
                    sheet: None,
                    selection: None,
                    active: None,
                    editing: false,
                });
                let joined = self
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
                        nowhere,
                    )
                    .await;
                let _ = reply.send(match joined {
                    Ok(role) => self
                        .hub
                        .summary_of(&self.id, role)
                        .await
                        .map(|doc| JoinResult {
                            doc,
                            users: self.roster.users(),
                            role,
                            info: Some(self.book.info(&self.id, &self.title)),
                        }),
                    Err(error) => Err(error),
                });
            }
            Cmd::Recheck { reply } => {
                self.roster.recheck(&self.hub).await;
                let _ = reply.send(Ok(()));
            }
            Cmd::Leave { conn } => {
                if self.roster.leave(conn)
                    && self.roster.is_empty()
                    && self.book.seq() > self.last_version_seq
                {
                    let _ = self
                        .make_version(StoredKind::Auto, String::new(), None)
                        .await;
                }
            }
            Cmd::Presence { conn, at } => {
                if matches!(at, Where::Sheet(_)) {
                    self.roster.place(conn, at);
                }
            }
            Cmd::RenameUser { conn, user } => self.roster.rename_user(conn, user),
            Cmd::Info { version, reply } => {
                let _ = reply.send(self.info(version).await);
            }
            Cmd::Cells {
                sheet,
                range,
                version,
                reply,
            } => {
                let _ = reply.send(self.cells(sheet, range, version).await);
            }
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
                let _ = reply.send(self.history(before, limit).await);
            }
            Cmd::Download { reply } => {
                let _ = reply.send(self.download().await);
            }
            Cmd::Inspect { f, reply } => {
                let _ = reply.send(Ok(f(&self.book, &self.title)));
            }
            Cmd::CalcDone(done) => self.calc_done(done),
            cmd @ (Cmd::TextRead { .. } | Cmd::TextChanges { .. } | Cmd::TextPlan { .. }) => {
                cmd.refuse("this method is for text documents");
            }
            cmd @ (Cmd::WriterInfo { .. }
            | Cmd::WriterBlocks { .. }
            | Cmd::WriterMedia { .. }
            | Cmd::WriterPlan { .. }) => {
                cmd.refuse("this method is for Word documents");
            }
            cmd @ (Cmd::SlidesInfo { .. } | Cmd::SlidesRead { .. } | Cmd::SlidesPlan { .. }) => {
                cmd.refuse("this method is for presentations");
            }
        }
    }

    // --- Calculation ---

    fn recalculate_all(&mut self, first: bool) {
        self.generation += 1;
        let work = Work::Reload {
            generation: self.generation,
            workbook: Arc::new(self.book.workbook().clone()),
            first,
        };
        if self.calc.send(work) {
            self.calc_outstanding += 1;
        }
    }

    fn calculate(&mut self, calc: Calc) {
        match calc {
            Calc::Nothing => {}
            Calc::Edits(edits) => {
                if edits.is_empty() {
                    return;
                }
                let work = Work::Edits {
                    generation: self.generation,
                    edits,
                };
                if self.calc.send(work) {
                    self.calc_outstanding += 1;
                }
            }
            Calc::Reload => self.recalculate_all(false),
        }
    }

    fn calc_done(&mut self, done: calc::Done) {
        self.calc_outstanding = self.calc_outstanding.saturating_sub(u64::from(done.covers));
        if done.generation != self.generation {
            return;
        }
        match done.results {
            Ok(results) => {
                if let Some(patch) = self.book.apply_results(&results, done.first) {
                    self.roster.broadcast(
                        &message(
                            "cells.updated",
                            &CellsUpdated {
                                doc: self.id.clone(),
                                seq: self.book.seq(),
                                patch,
                            },
                        ),
                        None,
                    );
                }
            }
            Err(error) => {
                eprintln!("aster-web: calculation of {} failed: {error}", self.id);
            }
        }
    }

    // --- Reading ---

    async fn preview(&mut self, id: &str) -> ApiResult<Arc<Book>> {
        if let Some(book) = self.previews.get(id) {
            return Ok(book.clone());
        }
        let store = self.hub.store.clone();
        let row = store
            .get_version(&self.id, id)
            .await
            .map_err(store_error)?
            .filter(|row| row.kind != StoredKind::Origin)
            .ok_or_else(|| ApiError::not_found("no such version"))?;
        let bytes = store
            .version_bytes(&self.id, id)
            .await
            .map_err(store_error)?
            .ok_or_else(|| ApiError::not_found("no such version"))?;
        let book = tokio::task::spawn_blocking(move || {
            Book::from_xlsx(bytes, Some((row.sheet_ids, row.next_id)), row.seq)
        })
        .await
        .map_err(ApiError::internal)?
        .map_err(|e| ApiError::internal(format!("a stored version does not read: {e}")))?;
        let book = Arc::new(book);
        if self.previews.len() >= 4 {
            self.previews.clear();
        }
        self.previews.insert(id.to_owned(), book.clone());
        Ok(book)
    }

    async fn info(&mut self, version: Option<String>) -> ApiResult<WorkbookInfo> {
        match version {
            None => Ok(self.book.info(&self.id, &self.title)),
            Some(id) => Ok(self.preview(&id).await?.info(&self.id, &self.title)),
        }
    }

    async fn cells(
        &mut self,
        sheet: u32,
        range: Range,
        version: Option<String>,
    ) -> ApiResult<CellsResult> {
        match version {
            None => self.book.cells(sheet, range),
            Some(id) => self.preview(&id).await?.cells(sheet, range),
        }
    }

    async fn download(&mut self) -> ApiResult<FileOut> {
        let job = self.book.save_job();
        let bytes = tokio::task::spawn_blocking(move || job.run())
            .await
            .map_err(ApiError::internal)?
            .map_err(ApiError::internal)?;
        Ok(FileOut {
            kind: DocKind::Sheet,
            title: self.title.clone(),
            bytes,
        })
    }

    async fn history(&mut self, before: Option<u64>, limit: u32) -> ApiResult<HistoryResult> {
        let limit = limit.clamp(1, 200);
        let mut rows = self
            .hub
            .store
            .ops_before(&self.id, before, limit + 1)
            .await
            .map_err(store_error)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        Ok(HistoryResult {
            entries: rows
                .into_iter()
                .map(|row| HistoryEntry {
                    seq: row.seq,
                    from_seq: None,
                    at: row.at,
                    by: row.user,
                    kind: row.note.kind,
                    sheet_name: row.note.sheet_name,
                    range: row.note.range,
                    cells: row.note.cells,
                    detail: row.note.detail,
                    added: None,
                    removed: None,
                })
                .collect(),
            more,
        })
    }

    // --- Changing ---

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
        let may_be_old = !matches!(change, Change::Op(_)) || base_seq < self.book.seq();
        if may_be_old
            && let Some(seq) = self
                .hub
                .store
                .op_seq_by_id(&self.id, &op_id)
                .await
                .map_err(store_error)?
        {
            self.remember(&op_id, seq);
            return Ok(seq);
        }
        let who = Who {
            id: &caller.user.id,
            ai: caller.ai,
        };
        let record = match change {
            Change::Op(DocOp::Sheet(op)) => Record::Op {
                op: self.book.resolve(&op, base_seq)?,
            },
            Change::Op(DocOp::Text(_))
            | Change::Op(DocOp::Writer(_))
            | Change::Op(DocOp::Slides(_)) => {
                return Err(ApiError::invalid_op(
                    reason::WRONG_KIND,
                    "a sheet takes sheet changes, not text edits",
                ));
            }
            Change::Undo => Record::Undo {
                target_seq: self.book.next_step(who.id, true).ok_or_else(|| {
                    ApiError::invalid_op(reason::NOTHING_TO_UNDO, "there is nothing to undo")
                })?,
            },
            Change::Redo => Record::Redo {
                target_seq: self.book.next_step(who.id, false).ok_or_else(|| {
                    ApiError::invalid_op(reason::NOTHING_TO_REDO, "there is nothing to redo")
                })?,
            },
        };
        let at = now_ms();
        let applied = self.book.apply(who, at, &record, true)?;
        let seq = applied.seq;
        let row = OpRow {
            doc: self.id.clone(),
            seq,
            op_id: op_id.clone(),
            user: caller.user.clone(),
            at,
            record,
            note: applied.note.clone(),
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
        self.remember(&op_id, seq);
        self.announce(&caller.user, &op_id, applied.clone());
        self.calculate(applied.calc);
        if self.book.seq() - self.last_version_seq >= AUTO_EVERY {
            let _ = self
                .make_version(StoredKind::Auto, String::new(), None)
                .await;
        }
        Ok(seq)
    }

    fn remember(&mut self, op_id: &str, seq: u64) {
        remember_op(&mut self.recent_ops, op_id, seq);
    }

    fn announce(&self, by: &User, op_id: &str, applied: Applied) {
        self.roster.broadcast(
            &message(
                "op.applied",
                &OpApplied {
                    doc: self.id.clone(),
                    seq: applied.seq,
                    op_id: op_id.to_owned(),
                    by: by.clone(),
                    op: applied.op,
                    patch: Some(crate::protocol::PatchOut::Sheet(applied.patch)),
                },
            ),
            None,
        );
    }

    // --- Versions ---

    async fn make_version(
        &mut self,
        kind: StoredKind,
        name: String,
        by: Option<Author>,
    ) -> ApiResult<VersionRow> {
        let job = self.book.save_job();
        let bytes = tokio::task::spawn_blocking(move || job.run())
            .await
            .map_err(ApiError::internal)?
            .map_err(ApiError::internal)?;
        let (ids, next_id) = self.book.sheet_ids();
        let row = VersionRow {
            id: new_id("v").map_err(ApiError::internal)?,
            doc: self.id.clone(),
            seq: self.book.seq(),
            name,
            kind,
            created_at: now_ms(),
            by,
            sheet_ids: ids.to_vec(),
            block_ids: Vec::new(),
            slide_ids: Vec::new(),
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
        let seq = self.book.seq() + 1;
        let ids = Some((target.sheet_ids.clone(), target.next_id));
        let restored = {
            let mut book = std::mem::replace(
                &mut self.book,
                Book::from_xlsx(crate::book::blank(), None, 0).map_err(ApiError::internal)?,
            );
            let (book, result) = tokio::task::spawn_blocking(move || {
                let result = book.restore(bytes, ids, seq);
                (book, result)
            })
            .await
            .map_err(ApiError::internal)?;
            self.book = book;
            result
        };
        restored.map_err(|e| ApiError::internal(format!("a version does not read: {e}")))?;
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
        self.recalculate_all(true);
        self.roster.broadcast(
            &message(
                "doc.reset",
                &DocReset {
                    doc: self.id.clone(),
                    seq,
                    by: caller.user.clone(),
                    info: Some(self.book.info(&self.id, &self.title)),
                },
            ),
            None,
        );
        self.roster.versions_changed();
        Ok(seq)
    }
}

// --- What the carriers ask of the hub ---

impl Hub {
    pub async fn info(
        self: &Arc<Self>,
        doc: &str,
        version: Option<String>,
    ) -> ApiResult<WorkbookInfo> {
        self.ask(doc, |reply| Cmd::Info {
            version: version.clone(),
            reply,
        })
        .await
    }

    pub async fn cells(
        self: &Arc<Self>,
        doc: &str,
        sheet: u32,
        range: Range,
        version: Option<String>,
    ) -> ApiResult<CellsResult> {
        self.ask(doc, |reply| Cmd::Cells {
            sheet,
            range,
            version: version.clone(),
            reply,
        })
        .await
    }

    pub async fn apply(
        self: &Arc<Self>,
        doc: &str,
        caller: &Caller,
        op_id: &str,
        base_seq: u64,
        op: impl Into<DocOp>,
    ) -> ApiResult<u64> {
        let op = op.into();
        self.change(doc, caller, op_id, base_seq, move || Change::Op(op.clone()))
            .await
    }

    pub async fn undo(
        self: &Arc<Self>,
        doc: &str,
        caller: &Caller,
        op_id: &str,
        back: bool,
    ) -> ApiResult<u64> {
        self.change(doc, caller, op_id, 0, move || {
            if back { Change::Undo } else { Change::Redo }
        })
        .await
    }

    async fn change(
        self: &Arc<Self>,
        doc: &str,
        caller: &Caller,
        op_id: &str,
        base_seq: u64,
        make: impl Fn() -> Change,
    ) -> ApiResult<u64> {
        self.ask(doc, |reply| Cmd::Apply {
            caller: caller.clone(),
            op_id: op_id.to_owned(),
            base_seq,
            change: make(),
            reply,
        })
        .await
    }

    pub async fn versions(self: &Arc<Self>, doc: &str) -> ApiResult<Vec<Version>> {
        self.ask(doc, |reply| Cmd::Versions { reply }).await
    }

    pub async fn create_version(
        self: &Arc<Self>,
        doc: &str,
        caller: &Caller,
        name: &str,
    ) -> ApiResult<Version> {
        self.ask(doc, |reply| Cmd::CreateVersion {
            caller: caller.clone(),
            name: name.to_owned(),
            reply,
        })
        .await
    }

    pub async fn restore(
        self: &Arc<Self>,
        doc: &str,
        caller: &Caller,
        version: &str,
    ) -> ApiResult<u64> {
        self.ask(doc, |reply| Cmd::Restore {
            caller: caller.clone(),
            version: version.to_owned(),
            reply,
        })
        .await
    }

    pub async fn history(
        self: &Arc<Self>,
        doc: &str,
        before: Option<u64>,
        limit: Option<u32>,
    ) -> ApiResult<HistoryResult> {
        self.ask(doc, |reply| Cmd::History {
            before,
            limit: limit.unwrap_or(50),
            reply,
        })
        .await
    }

    pub async fn rename(self: &Arc<Self>, doc: &str, title: &str) -> ApiResult<()> {
        self.ask(doc, |reply| Cmd::Rename {
            title: title.to_owned(),
            reply,
        })
        .await
    }

    /// The document as a file, as it is now.
    pub async fn download(self: &Arc<Self>, doc: &str) -> ApiResult<FileOut> {
        self.ask(doc, |reply| Cmd::Download { reply }).await
    }

    /// The file of a stored version.
    pub async fn download_version(&self, doc: &str, version: &str) -> ApiResult<FileOut> {
        let row = self
            .store
            .get_doc(doc)
            .await
            .map_err(store_error)?
            .ok_or_else(|| ApiError::not_found("no such doc"))?;
        let found = self
            .store
            .get_version(doc, version)
            .await
            .map_err(store_error)?
            .filter(|v| v.kind != StoredKind::Origin)
            .ok_or_else(|| ApiError::not_found("no such version"))?;
        let bytes = self
            .store
            .version_bytes(doc, &found.id)
            .await
            .map_err(store_error)?
            .ok_or_else(|| ApiError::not_found("no such version"))?;
        Ok(FileOut {
            kind: row.kind,
            title: row.title,
            bytes,
        })
    }

    pub async fn inspect(
        self: &Arc<Self>,
        doc: &str,
        f: impl Fn(&Book, &str) -> Value + Clone + Send + 'static,
    ) -> ApiResult<Value> {
        self.ask(doc, |reply| Cmd::Inspect {
            f: Box::new(f.clone()),
            reply,
        })
        .await
    }

    /// Every doc the caller has a role on, newest change first.
    pub async fn docs_for(&self, who: &Identity) -> ApiResult<Vec<DocSummary>> {
        let listed: Vec<Listed> = match who {
            Identity::Account { account, .. } => self
                .store
                .list_docs_of(&account.id)
                .await
                .map_err(store_error)?,
            Identity::Guest { session, .. } => self
                .store
                .list_docs_of_guest(session)
                .await
                .map_err(store_error)?,
            Identity::Token(token) => {
                let role = self.role_on(who, &token.doc).await?;
                let row = self.store.get_doc(&token.doc).await.map_err(store_error)?;
                match (row, role) {
                    (Some(row), Some(role)) => vec![Listed {
                        owner_name: self.owner_name(&row).await?,
                        row,
                        role,
                    }],
                    _ => Vec::new(),
                }
            }
        };
        Ok(listed
            .iter()
            .map(|l| Hub::summary(&l.row, l.role, &l.owner_name))
            .collect())
    }

    /// The display name of a doc's owner, empty when it has none.
    pub async fn owner_name(&self, row: &DocRow) -> ApiResult<String> {
        let Some(owner) = &row.owner else {
            return Ok(String::new());
        };
        Ok(self
            .store
            .get_account(owner)
            .await
            .map_err(store_error)?
            .map_or_else(String::new, |a| a.display_name))
    }

    /// One document as the caller, with this role on it, sees it.
    pub async fn summary_of(&self, id: &str, role: Role) -> ApiResult<DocSummary> {
        let row = self
            .store
            .get_doc(id)
            .await
            .map_err(store_error)?
            .ok_or_else(|| ApiError::not_found("no such document"))?;
        let owner = self.owner_name(&row).await?;
        Ok(Hub::summary(&row, role, &owner))
    }

    pub async fn text_read(
        self: &Arc<Self>,
        doc: &str,
        version: Option<String>,
    ) -> ApiResult<TextReadResult> {
        self.ask(doc, |reply| Cmd::TextRead {
            version: version.clone(),
            reply,
        })
        .await
    }

    pub async fn text_changes(
        self: &Arc<Self>,
        doc: &str,
        after_seq: u64,
        limit: Option<u32>,
    ) -> ApiResult<TextChangesResult> {
        self.ask(doc, |reply| Cmd::TextChanges {
            after_seq,
            limit: limit.unwrap_or(500),
            reply,
        })
        .await
    }

    /// Change a text by reading it and writing it inside the room at one
    /// moment (see [`Planner`]).
    pub async fn plan_text(
        self: &Arc<Self>,
        doc: &str,
        caller: &Caller,
        op_id: &str,
        planner: Planner,
    ) -> ApiResult<Planned> {
        self.ask(doc, |reply| Cmd::TextPlan {
            caller: caller.clone(),
            op_id: op_id.to_owned(),
            planner: planner.clone(),
            reply,
        })
        .await
    }

    pub async fn writer_info(
        self: &Arc<Self>,
        doc: &str,
        version: Option<String>,
    ) -> ApiResult<crate::word::wire::WriterInfo> {
        self.ask(doc, |reply| Cmd::WriterInfo {
            version: version.clone(),
            reply,
        })
        .await
    }

    pub async fn writer_blocks(
        self: &Arc<Self>,
        doc: &str,
        from: Option<u64>,
        limit: Option<u64>,
        version: Option<String>,
    ) -> ApiResult<crate::word::wire::WriterBlocksResult> {
        self.ask(doc, |reply| Cmd::WriterBlocks {
            from: from.unwrap_or(0),
            limit: limit.unwrap_or(500).clamp(1, 2_000),
            version: version.clone(),
            reply,
        })
        .await
    }

    pub async fn writer_media(
        self: &Arc<Self>,
        doc: &str,
        media: &str,
        version: Option<String>,
    ) -> ApiResult<(Vec<u8>, &'static str)> {
        self.ask(doc, |reply| Cmd::WriterMedia {
            media: media.to_owned(),
            version: version.clone(),
            reply,
        })
        .await
    }

    /// Change a Word document by reading it and writing it inside the room
    /// at one moment (see [`crate::word::tools::WordPlanner`]).
    pub async fn plan_word(
        self: &Arc<Self>,
        doc: &str,
        caller: &Caller,
        op_id: &str,
        planner: crate::word::tools::WordPlanner,
    ) -> ApiResult<Planned> {
        self.ask(doc, |reply| Cmd::WriterPlan {
            caller: caller.clone(),
            op_id: op_id.to_owned(),
            planner: planner.clone(),
            reply,
        })
        .await
    }

    pub async fn slides_info(
        self: &Arc<Self>,
        doc: &str,
        version: Option<String>,
    ) -> ApiResult<crate::slides::wire::SlidesInfo> {
        self.ask(doc, |reply| Cmd::SlidesInfo {
            version: version.clone(),
            reply,
        })
        .await
    }

    pub async fn slides_read(
        self: &Arc<Self>,
        doc: &str,
        from: Option<u64>,
        limit: Option<u64>,
        version: Option<String>,
    ) -> ApiResult<crate::slides::wire::SlidesReadResult> {
        self.ask(doc, |reply| Cmd::SlidesRead {
            from: from.unwrap_or(0),
            limit: limit.unwrap_or(20).clamp(1, 100),
            version: version.clone(),
            reply,
        })
        .await
    }

    /// Change a presentation by reading it and writing it inside the room
    /// at one moment (see [`crate::slides::tools::SlidesPlanner`]).
    pub async fn plan_slides(
        self: &Arc<Self>,
        doc: &str,
        caller: &Caller,
        op_id: &str,
        planner: crate::slides::tools::SlidesPlanner,
    ) -> ApiResult<Planned> {
        self.ask(doc, |reply| Cmd::SlidesPlan {
            caller: caller.clone(),
            op_id: op_id.to_owned(),
            planner: planner.clone(),
            reply,
        })
        .await
    }

    /// Sharing of a doc changed: its open room looks everyone's role up
    /// again and tells them. Returns when the room has done it, so that the
    /// next call of anyone in it is held to the new roles.
    pub async fn recheck(&self, doc: &str) {
        let handle = self
            .rooms
            .lock()
            .ok()
            .and_then(|rooms| rooms.get(doc).and_then(|c| c.get().cloned()));
        if let Some(handle) = handle {
            let (reply, done) = oneshot::channel();
            if handle.tx.send(Cmd::Recheck { reply }).await.is_ok() {
                let _ = done.await;
            }
        }
    }

    // --- Tokens ---

    /// A token for a doc, made by `maker` (an account id).
    pub async fn create_token(
        &self,
        doc: &str,
        maker: Option<&str>,
        name: &str,
        scope: crate::protocol::Scope,
    ) -> ApiResult<(crate::protocol::TokenInfo, String)> {
        let name = clean_title(name)
            .filter(|n| n.chars().count() <= 40)
            .ok_or_else(|| ApiError::params("a token name is 1 to 40 characters"))?;
        self.store
            .get_doc(doc)
            .await
            .map_err(store_error)?
            .ok_or_else(|| ApiError::not_found("no such doc"))?;
        let secret = crate::ids::new_secret().map_err(ApiError::internal)?;
        let row = crate::store::TokenRow {
            id: new_id("t").map_err(ApiError::internal)?,
            doc: doc.to_owned(),
            name,
            scope,
            maker: maker.map(str::to_owned),
            hash: crate::ids::secret_hash(&secret),
            created_at: now_ms(),
            last_used_at: None,
            calls: 0,
            revoked: false,
        };
        self.store.create_token(&row).await.map_err(store_error)?;
        let by = self.maker_name(&row).await?;
        Ok((token_info(&row, by), secret))
    }

    /// The display name of the account that made a token (the owner's for
    /// one from before there were accounts), empty if there is none.
    async fn maker_name(&self, row: &crate::store::TokenRow) -> ApiResult<String> {
        let id = match &row.maker {
            Some(maker) => Some(maker.clone()),
            None => self
                .store
                .get_doc(&row.doc)
                .await
                .map_err(store_error)?
                .and_then(|w| w.owner),
        };
        let Some(id) = id else {
            return Ok(String::new());
        };
        Ok(self
            .store
            .get_account(&id)
            .await
            .map_err(store_error)?
            .map_or_else(String::new, |a| a.display_name))
    }

    /// The tokens of a doc. With `only_by` (an account id) just the
    /// ones that account made; an old token without a maker is the owner's.
    pub async fn tokens(
        &self,
        doc: &str,
        only_by: Option<&str>,
    ) -> ApiResult<Vec<crate::protocol::TokenInfo>> {
        let rows = self.store.list_tokens(doc).await.map_err(store_error)?;
        let owner = self
            .store
            .get_doc(doc)
            .await
            .map_err(store_error)?
            .and_then(|w| w.owner);
        let mut out = Vec::new();
        for row in &rows {
            let maker = row.maker.as_ref().or(owner.as_ref());
            if only_by.is_some_and(|me| maker.map(String::as_str) != Some(me)) {
                continue;
            }
            let by = self.maker_name(row).await?;
            out.push(token_info(row, by));
        }
        Ok(out)
    }

    /// Revoke a token. With `only_by` only one that account made counts;
    /// any other is `not_found`.
    pub async fn revoke_token(
        &self,
        doc: &str,
        token: &str,
        only_by: Option<&str>,
    ) -> ApiResult<()> {
        let visible = self.tokens(doc, only_by).await?;
        if visible.iter().any(|t| t.id == token)
            && self
                .store
                .revoke_token(doc, token)
                .await
                .map_err(store_error)?
        {
            Ok(())
        } else {
            Err(ApiError::not_found("no such token"))
        }
    }

    /// Make a setup code for a server that has no account, to be printed
    /// for whoever starts it. `None` when there is an account already.
    pub async fn start_setup(&self) -> ApiResult<Option<String>> {
        if self.store.count_accounts().await.map_err(store_error)? > 0 {
            return Ok(None);
        }
        self.auth.setup_code.renew().map(Some)
    }
}

pub fn token_info(row: &crate::store::TokenRow, by: String) -> crate::protocol::TokenInfo {
    crate::protocol::TokenInfo {
        id: row.id.clone(),
        name: row.name.clone(),
        scope: row.scope,
        created_at: row.created_at,
        last_used_at: row.last_used_at,
        calls: row.calls,
        revoked: row.revoked,
        by,
    }
}

/// The caller a token stands for.
pub fn token_caller(row: &crate::store::TokenRow) -> Caller {
    Caller {
        user: token_user(row),
        ai: true,
    }
}
