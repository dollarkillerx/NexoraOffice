//! A Word document as a room's content.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use aster_writer::{Block, Document, Path};

use super::apply::{Rec, Work, apply, validate};
use super::file;
use super::history;
use super::ids::{Id, Ids};
use super::moving::{Effect, move_through};
use super::patch;
use super::undo::{Lists, vanished};
use super::view::{block_view, find_media, info};
use super::wire::{WriterBlocksResult, WriterInfo, WriterOp};
use crate::doc_room::{Applied, Committed, Content, Env, FileJob, Outcome, wrong_kind};
use crate::error::{ApiError, ApiResult};
use crate::now_ms;
use crate::protocol::{
    AppliedOp, DocKind, DocOp, EntryType, HistoryResult, PatchOut, Where, WriterPresence,
};
use crate::room::{Caller, Change, Cmd, Planned, store_error};
use crate::store::{Note, OpRow, Record, StoredKind, VersionRow};
use crate::text::units::utf16_len;

/// The changes kept for moving others through.
const WINDOW: usize = 1_000;
/// Saved versions kept ready for previews.
const PREVIEWS: usize = 4;

pub struct Preview {
    doc: Document,
    ids: Ids,
    seq: u64,
}

pub struct WordContent {
    pub(crate) seq: u64,
    /// The file the document was read from; saving is made over it.
    source: Arc<Vec<u8>>,
    pub(crate) work: Work,
    pub(crate) lists: Lists,
    window: VecDeque<Effect>,
    /// Changes at or before this one are no longer in `window`.
    floor: u64,
    previews: Vec<(String, Arc<Preview>)>,
}

fn note(kind: EntryType) -> Note {
    Note {
        kind,
        sheet_name: None,
        range: None,
        cells: 0,
        detail: None,
    }
}

impl WordContent {
    fn push_effect(&mut self, effect: Effect) {
        self.window.push_back(effect);
        while self.window.len() > WINDOW {
            if let Some(old) = self.window.pop_front() {
                self.floor = old.seq;
            }
        }
    }

    /// Apply `op` (already moved) as the next change of `who`.
    fn run(&mut self, who: &str, op: WriterOp, join: Option<u64>, at: i64) -> ApiResult<Applied> {
        let mut work = self.work.clone();
        let mut rec = Rec::new(&work, &op);
        apply(&mut work, &op, &mut rec, self.lists.reserved())?;
        let patch = patch::diff(&self.work, &work, &rec.tables);
        let seq = self.seq + 1;
        let text_para: Option<Id> = match &op {
            WriterOp::Text { block, .. } => Some(Arc::from(block.as_str())),
            _ => None,
        };
        self.lists.record(who, seq, at, &rec, join, text_para);
        self.push_effect(Effect {
            seq,
            removed: rec.removed.clone(),
            hard: rec.hard.clone(),
            tables: rec.tables.clone(),
            events: rec.events.clone(),
        });
        self.work = work;
        self.seq = seq;
        Ok(Applied {
            patch: Some(PatchOut::Writer(patch)),
            seq,
            op: AppliedOp::Writer(op.clone()),
            note: note(history::entry_type(&op)),
            record: Record::Writer { op, join },
        })
    }

    /// A change a person or a tool makes, made at `base_seq`.
    pub(crate) fn change(
        &mut self,
        caller: &Caller,
        base_seq: u64,
        op: WriterOp,
    ) -> ApiResult<Applied> {
        if base_seq > self.seq {
            return Err(super::apply::out_of_range(
                "base_seq is a change the document has not reached",
            ));
        }
        validate(&op, false)?;
        if base_seq < self.floor {
            return Err(ApiError::conflict(
                "this change is too old to be moved: read the document again",
            ));
        }
        let unseen: Vec<&Effect> = self.window.iter().filter(|e| e.seq > base_seq).collect();
        if unseen.len() as u64 != self.seq - base_seq {
            return Err(ApiError::conflict(
                "the changes since base_seq are not all kept: read the document again",
            ));
        }
        let moved = move_through(&op, &unseen, &self.work.doc, &self.work.ids)?;
        let now = now_ms();
        let join = match &moved {
            WriterOp::Text { block, .. } => self.lists.joinable(&caller.user.id, block, now),
            _ => None,
        };
        self.run(&caller.user.id, moved, join, now)
    }

    /// Undo or redo: of the caller's newest step, or (replaying) of the
    /// step that starts at `target`.
    pub(crate) fn swap(
        &mut self,
        who: &str,
        undo: bool,
        target: Option<u64>,
    ) -> ApiResult<Applied> {
        let (first, work, ids) = self.lists.swap(who, undo, target, &self.work)?;
        let patch = patch::diff(&self.work, &work, &Default::default());
        let seq = self.seq + 1;
        let removed = vanished(&self.work, &work, &ids);
        self.push_effect(Effect {
            seq,
            removed,
            hard: ids,
            tables: Default::default(),
            events: Vec::new(),
        });
        self.work = work;
        self.seq = seq;
        let (op, record, kind) = if undo {
            (
                AppliedOp::Undo { target_seq: first },
                Record::Undo { target_seq: first },
                EntryType::Undo,
            )
        } else {
            (
                AppliedOp::Redo { target_seq: first },
                Record::Redo { target_seq: first },
                EntryType::Redo,
            )
        };
        Ok(Applied {
            patch: Some(PatchOut::Writer(patch)),
            seq,
            op,
            record,
            note: note(kind),
        })
    }

    async fn preview(&mut self, env: &Env<'_>, version: &str) -> ApiResult<Arc<Preview>> {
        if let Some((_, found)) = self.previews.iter().find(|(id, _)| id == version) {
            return Ok(found.clone());
        }
        let row = env
            .store
            .get_version(env.id, version)
            .await
            .map_err(store_error)?
            .filter(|row| row.kind != StoredKind::Origin)
            .ok_or_else(|| ApiError::not_found("no such version"))?;
        let bytes = env
            .store
            .version_bytes(env.id, version)
            .await
            .map_err(store_error)?
            .ok_or_else(|| ApiError::not_found("no such version"))?;
        let seq = row.seq;
        let (doc, ids) = tokio::task::spawn_blocking(move || file::read(bytes, Some(&row)))
            .await
            .map_err(ApiError::internal)?
            .map_err(ApiError::internal)?;
        let preview = Arc::new(Preview { doc, ids, seq });
        self.previews.push((version.to_owned(), preview.clone()));
        if self.previews.len() > PREVIEWS {
            self.previews.remove(0);
        }
        Ok(preview)
    }

    async fn title(env: &Env<'_>) -> ApiResult<String> {
        Ok(env
            .store
            .get_doc(env.id)
            .await
            .map_err(store_error)?
            .map(|row| row.title)
            .unwrap_or_default())
    }

    /// The document, or a saved version of it, to read from.
    async fn reading(
        &mut self,
        env: &Env<'_>,
        version: Option<&str>,
    ) -> ApiResult<(Arc<Preview>, bool)> {
        match version {
            None => Ok((
                Arc::new(Preview {
                    doc: self.work.doc.clone(),
                    ids: self.work.ids.clone(),
                    seq: self.seq,
                }),
                false,
            )),
            Some(version) => Ok((self.preview(env, version).await?, true)),
        }
    }
}

impl Content for WordContent {
    const AUTO_EVERY: u64 = 300;
    const KIND: DocKind = DocKind::Writer;
    const WHAT: &'static str = "this method is for Word documents";

    fn open(bytes: Vec<u8>, base: &VersionRow) -> ApiResult<Self> {
        let (doc, ids) = file::read(bytes.clone(), Some(base))
            .map_err(|e| ApiError::internal(format!("a stored file does not read: {e}")))?;
        Ok(Self {
            seq: base.seq,
            source: Arc::new(bytes),
            work: Work { doc, ids },
            lists: Lists::default(),
            window: VecDeque::new(),
            floor: base.seq,
            previews: Vec::new(),
        })
    }

    fn seq(&self) -> u64 {
        self.seq
    }

    fn replay(&mut self, row: &OpRow) -> Result<(), String> {
        if row.seq != self.seq + 1 {
            return Err(format!("change {} does not follow {}", row.seq, self.seq));
        }
        let fail = |e: ApiError| format!("change {} does not replay: {}", row.seq, e.message);
        match &row.record {
            Record::Writer { op, join } => {
                self.run(&row.user.id, op.clone(), *join, row.at)
                    .map(|_| ())
                    .map_err(fail)?;
            }
            Record::Undo { target_seq } => {
                self.swap(&row.user.id, true, Some(*target_seq))
                    .map(|_| ())
                    .map_err(fail)?;
            }
            Record::Redo { target_seq } => {
                self.swap(&row.user.id, false, Some(*target_seq))
                    .map(|_| ())
                    .map_err(fail)?;
            }
            _ => return Err(format!("change {} is not a Word change", row.seq)),
        }
        Ok(())
    }

    async fn restore(&mut self, bytes: Vec<u8>, version: &VersionRow, seq: u64) -> ApiResult<()> {
        let row = version.clone();
        let source = bytes.clone();
        let (doc, mut ids) = tokio::task::spawn_blocking(move || file::read(bytes, Some(&row)))
            .await
            .map_err(ApiError::internal)?
            .map_err(|e| ApiError::internal(format!("a stored file does not read: {e}")))?;
        ids.next = ids.next.max(self.work.ids.next);
        self.source = Arc::new(source);
        self.work = Work { doc, ids };
        self.seq = seq;
        self.floor = seq;
        self.window.clear();
        self.lists.clear();
        self.previews.clear();
        Ok(())
    }

    fn version_ids(&self) -> (Vec<String>, u32) {
        (self.work.ids.flat(), self.work.ids.next)
    }

    fn file_job(&self) -> FileJob {
        let (source, doc) = (self.source.clone(), self.work.doc.clone());
        Box::new(move || file::save(&source, &doc))
    }

    fn nowhere() -> Where {
        Where::Writer(WriterPresence { cursor: None })
    }

    fn accepts(&self, at: &Where) -> bool {
        let Where::Writer(WriterPresence { cursor }) = at else {
            return false;
        };
        let Some(cursor) = cursor else {
            return true;
        };
        if cursor.seq > self.seq {
            return false;
        }
        [&cursor.anchor, &cursor.head].into_iter().all(|pos| {
            self.work
                .ids
                .find(&pos.block)
                .and_then(|steps| self.work.doc.block(&Path::from(steps)))
                .and_then(Block::as_paragraph)
                .is_some_and(|p| pos.at as usize <= utf16_len(&p.text()))
        })
    }

    async fn apply(
        &mut self,
        _env: &Env<'_>,
        caller: &Caller,
        _op_id: &str,
        base_seq: u64,
        change: Change,
    ) -> ApiResult<Applied> {
        match change {
            Change::Op(DocOp::Writer(op)) => self.change(caller, base_seq, op),
            Change::Op(_) => Err(wrong_kind("a Word document takes Word changes")),
            Change::Undo => self.swap(&caller.user.id, true, None),
            Change::Redo => self.swap(&caller.user.id, false, None),
        }
    }

    async fn history(
        &self,
        env: &Env<'_>,
        before: Option<u64>,
        limit: u32,
    ) -> ApiResult<HistoryResult> {
        history::page(env.store, env.id, before, limit).await
    }

    async fn command(&mut self, env: &Env<'_>, cmd: Cmd) -> Outcome {
        match cmd {
            Cmd::WriterInfo { version, reply } => {
                let answer = async {
                    let title = Self::title(env).await?;
                    let (read, _) = self.reading(env, version.as_deref()).await?;
                    Ok::<WriterInfo, ApiError>(info(&read.doc, env.id, &title, read.seq))
                }
                .await;
                let _ = reply.send(answer);
                Outcome::Done
            }
            Cmd::WriterBlocks {
                from,
                limit,
                version,
                reply,
            } => {
                let answer = async {
                    let (read, _) = self.reading(env, version.as_deref()).await?;
                    let all = &read.doc.body.blocks;
                    let from = (from as usize).min(all.len());
                    let to = (from + limit as usize).min(all.len());
                    Ok::<_, ApiError>(WriterBlocksResult {
                        seq: read.seq,
                        total: all.len() as u64,
                        blocks: all[from..to]
                            .iter()
                            .zip(&read.ids.body[from..to])
                            .map(|(block, node)| block_view(&read.doc, block, node))
                            .collect(),
                    })
                }
                .await;
                let _ = reply.send(answer);
                Outcome::Done
            }
            Cmd::WriterMedia {
                media,
                version,
                reply,
            } => {
                let answer = async {
                    let (read, _) = self.reading(env, version.as_deref()).await?;
                    find_media(&read.doc, &media)
                        .map(|(bytes, kind)| (bytes.to_vec(), kind))
                        .ok_or_else(|| ApiError::not_found("no such picture"))
                }
                .await;
                let _ = reply.send(answer);
                Outcome::Done
            }
            Cmd::WriterPlan {
                caller,
                op_id,
                planner,
                reply,
            } => {
                let plan = match planner(&self.work.doc, &self.work.ids) {
                    Ok(plan) => plan,
                    Err(why) => {
                        let _ = reply.send(Err(ApiError::params(why)));
                        return Outcome::Done;
                    }
                };
                let Some(op) = plan.op else {
                    let _ = reply.send(Ok(Planned {
                        seq: None,
                        said: plan.said,
                    }));
                    return Outcome::Done;
                };
                let seq = self.seq;
                match self.change(&caller, seq, op) {
                    Ok(applied) => {
                        let said = plan.said;
                        Outcome::Change(Box::new(Committed {
                            caller,
                            op_id,
                            applied,
                            reply: Box::new(move |seq| {
                                let _ = reply.send(seq.map(|seq| Planned {
                                    seq: Some(seq),
                                    said,
                                }));
                            }),
                        }))
                    }
                    Err(error) => {
                        let _ = reply.send(Err(error));
                        Outcome::Done
                    }
                }
            }
            other => Outcome::Foreign(Box::new(other)),
        }
    }
}

#[allow(dead_code)]
fn _unused(_: &HashMap<u8, u8>) {}
