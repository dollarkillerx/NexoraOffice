//! A Markdown document as a room's content: one shared text.

use super::TextError;
use super::doc::{TextDoc, change_of};
use super::history;
use crate::doc_room::{Applied, Committed, Content, Env, FileJob, Outcome, wrong_kind};
use crate::error::{ApiError, ApiResult};
use crate::protocol::{
    AppliedOp, DocKind, DocOp, EntryType, HistoryResult, TextChange, TextChangesResult, TextOp,
    TextPresence, TextReadResult, Where,
};
use crate::room::{Caller, Change, Cmd, Planned, store_error};
use crate::store::{Note, OpRow, Record, StoredKind};

/// The most changes `text.changes` answers.
const MAX_CHANGES: u32 = 1_000;
/// Rows read from the store at a time when a change is moved through changes
/// that are no longer in memory.
const BATCH: u32 = 500;

pub struct TextContent {
    doc: TextDoc,
}

fn utf8(bytes: Vec<u8>) -> ApiResult<String> {
    String::from_utf8(bytes).map_err(|_| ApiError::internal("a stored file is not UTF-8"))
}

impl TextContent {
    /// The changes after `base_seq` that are no longer in memory, oldest
    /// first. A restore among them means the text the change was made on is
    /// gone.
    async fn older(&self, env: &Env<'_>, base_seq: u64) -> ApiResult<Vec<TextChange>> {
        let mut older = Vec::new();
        let mut after = base_seq;
        while after < self.doc.floor() {
            let rows = env
                .store
                .ops_after(env.id, after, BATCH)
                .await
                .map_err(store_error)?;
            let Some(last) = rows.last().map(|row| row.seq) else {
                break;
            };
            for row in &rows {
                if row.seq > self.doc.floor() {
                    break;
                }
                older.push(change_of(row).ok_or_else(|| TextError::Conflict.into_api())?);
            }
            after = last;
        }
        Ok(older)
    }

    async fn read(&self, env: &Env<'_>, version: Option<String>) -> ApiResult<TextReadResult> {
        let Some(id) = version else {
            return Ok(TextReadResult {
                seq: self.doc.seq(),
                text: self.doc.text().to_owned(),
            });
        };
        let row = env
            .store
            .get_version(env.id, &id)
            .await
            .map_err(store_error)?
            .filter(|row| row.kind != StoredKind::Origin)
            .ok_or_else(|| ApiError::not_found("no such version"))?;
        let bytes = env
            .store
            .version_bytes(env.id, &id)
            .await
            .map_err(store_error)?
            .ok_or_else(|| ApiError::not_found("no such version"))?;
        Ok(TextReadResult {
            seq: row.seq,
            text: utf8(bytes)?,
        })
    }

    async fn changes(
        &self,
        env: &Env<'_>,
        after_seq: u64,
        limit: u32,
    ) -> ApiResult<TextChangesResult> {
        if after_seq > self.doc.seq() {
            return Err(TextError::OutOfRange.into_api());
        }
        let limit = limit.clamp(1, MAX_CHANGES);
        if let Some((changes, more)) = self.doc.changes_after(after_seq, limit as usize) {
            return Ok(TextChangesResult { changes, more });
        }
        let rows = env
            .store
            .ops_after(env.id, after_seq, limit + 1)
            .await
            .map_err(store_error)?;
        let more = rows.len() > limit as usize;
        let changes = rows
            .iter()
            .take(limit as usize)
            .map(|row| change_of(row).ok_or_else(|| TextError::Conflict.into_api()))
            .collect::<ApiResult<Vec<_>>>()?;
        Ok(TextChangesResult { changes, more })
    }

    /// What a change the text took in is, to store and announce.
    fn applied(seq: u64, edits: Vec<crate::protocol::TextEdit>) -> Applied {
        Applied {
            patch: None,
            seq,
            op: AppliedOp::Text(TextOp::Edit {
                edits: edits.clone(),
            }),
            record: Record::Edit { edits },
            note: Note {
                kind: EntryType::Edit,
                sheet_name: None,
                range: None,
                cells: 0,
                detail: None,
            },
        }
    }
}

impl Content for TextContent {
    const AUTO_EVERY: u64 = 400;
    const KIND: DocKind = DocKind::Markdown;
    const WHAT: &'static str = "this method is for sheets";

    fn open(bytes: Vec<u8>, base: &crate::store::VersionRow) -> ApiResult<Self> {
        let doc = TextDoc::open(utf8(bytes)?, base.seq)
            .map_err(|_| ApiError::internal("a stored text is too large"))?;
        Ok(Self { doc })
    }

    fn seq(&self) -> u64 {
        self.doc.seq()
    }

    fn replay(&mut self, row: &OpRow) -> Result<(), String> {
        self.doc.replay(row)
    }

    async fn restore(
        &mut self,
        bytes: Vec<u8>,
        _version: &crate::store::VersionRow,
        seq: u64,
    ) -> ApiResult<()> {
        self.doc
            .reset(utf8(bytes)?, seq)
            .map_err(|_| ApiError::internal("a stored text is too large"))
    }

    fn file_job(&self) -> FileJob {
        let text = self.doc.text().to_owned();
        Box::new(move || Ok(text.into_bytes()))
    }

    fn nowhere() -> Where {
        Where::Text(TextPresence { cursor: None })
    }

    fn accepts(&self, at: &Where) -> bool {
        match at {
            Where::Text(TextPresence { cursor }) => cursor.is_none_or(|c| c.seq <= self.doc.seq()),
            Where::Sheet(_) | Where::Writer(_) | Where::Slides(_) => false,
        }
    }

    async fn apply(
        &mut self,
        env: &Env<'_>,
        caller: &Caller,
        op_id: &str,
        base_seq: u64,
        change: Change,
    ) -> ApiResult<Applied> {
        let Change::Op(DocOp::Text(TextOp::Edit { edits })) = change else {
            return Err(wrong_kind(
                "a text document takes text edits; undo and redo are the client's",
            ));
        };
        // Before anything is read from the store for it.
        if self.doc.too_far_behind(base_seq) {
            return Err(TextError::Conflict.into_api());
        }
        let older = self.older(env, base_seq).await?;
        let resolved = self
            .doc
            .resolve(base_seq, &edits, &older)
            .map_err(TextError::into_api)?;
        let edits = resolved.edits.clone();
        let seq = self
            .doc
            .commit(resolved, op_id.to_owned(), caller.user.clone());
        Ok(Self::applied(seq, edits))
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
            Cmd::TextRead { version, reply } => {
                let _ = reply.send(self.read(env, version).await);
                Outcome::Done
            }
            Cmd::TextChanges {
                after_seq,
                limit,
                reply,
            } => {
                let _ = reply.send(self.changes(env, after_seq, limit).await);
                Outcome::Done
            }
            Cmd::TextPlan {
                caller,
                op_id,
                planner,
                reply,
            } => {
                let plan = match planner(self.doc.text()) {
                    Ok(plan) => plan,
                    Err(why) => {
                        let _ = reply.send(Err(ApiError::params(why)));
                        return Outcome::Done;
                    }
                };
                if plan.edits.is_empty() {
                    let _ = reply.send(Ok(Planned {
                        seq: None,
                        said: plan.said,
                    }));
                    return Outcome::Done;
                }
                match self.doc.resolve(self.doc.seq(), &plan.edits, &[]) {
                    Ok(resolved) => {
                        let edits = resolved.edits.clone();
                        let seq = self
                            .doc
                            .commit(resolved, op_id.clone(), caller.user.clone());
                        let said = plan.said;
                        Outcome::Change(Box::new(Committed {
                            caller,
                            op_id,
                            applied: Self::applied(seq, edits),
                            reply: Box::new(move |seq| {
                                let _ = reply.send(seq.map(|seq| Planned {
                                    seq: Some(seq),
                                    said,
                                }));
                            }),
                        }))
                    }
                    Err(error) => {
                        let _ = reply.send(Err(error.into_api()));
                        Outcome::Done
                    }
                }
            }
            other => Outcome::Foreign(Box::new(other)),
        }
    }
}
