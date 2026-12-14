//! A presentation as a room's content.

use std::sync::Arc;

use super::apply::{apply, out_of_range, validate};
use super::file;
use super::history;
use super::patch;
use super::undo::{Lists, TextTarget};
use super::view::{find_media, info, slide_view};
use super::wire::*;
use super::work::{Work, diff};
use crate::doc_room::{Applied, Committed, Content, Env, FileJob, Outcome, wrong_kind};
use crate::error::{ApiError, ApiResult};
use crate::now_ms;
use crate::protocol::{AppliedOp, DocKind, DocOp, EntryType, HistoryResult, PatchOut, Where};
use crate::room::{Caller, Change, Cmd, Planned, store_error};
use crate::store::{Note, OpRow, Record, StoredKind, VersionRow};

/// Saved versions kept ready for previews.
const PREVIEWS: usize = 4;

pub struct Preview {
    work: Work,
    seq: u64,
}

pub struct SlidesContent {
    pub(crate) seq: u64,
    /// The file the presentation was read from; saving is made over it.
    source: Arc<Vec<u8>>,
    pub(crate) work: Work,
    pub(crate) lists: Lists,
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

/// What a `set_text` at the top of a change names, for joining.
fn text_target(op: &SlidesOp) -> Option<TextTarget> {
    match op {
        SlidesOp::SetText {
            slide, shape, cell, ..
        } => Some(TextTarget {
            slide: *slide,
            shape: *shape,
            cell: *cell,
        }),
        _ => None,
    }
}

impl SlidesContent {
    /// Every slide as a client draws it.
    pub fn views(&self) -> Vec<SlideView> {
        let layouts = self.work.head.layouts.len();
        self.work
            .slides
            .iter()
            .map(|s| slide_view(layouts, s))
            .collect()
    }

    /// Apply `op` as the next change of `who`.
    fn run(&mut self, who: &str, op: SlidesOp, join: Option<u64>, at: i64) -> ApiResult<Applied> {
        let mut work = self.work.clone();
        apply(&mut work, &op)?;
        let delta = diff(&self.work, &work);
        let patch = patch::make(&delta, &work);
        let seq = self.seq + 1;
        self.lists
            .record(who, seq, at, delta, join, text_target(&op));
        self.work = work;
        self.seq = seq;
        Ok(Applied {
            patch: Some(PatchOut::Slides(patch)),
            seq,
            op: AppliedOp::Slides(op.clone()),
            note: note(history::entry_type(&op)),
            record: Record::Slides { op, join },
        })
    }

    /// A change a person or a tool makes, made at `base_seq`.
    pub(crate) fn change(
        &mut self,
        caller: &Caller,
        base_seq: u64,
        op: SlidesOp,
    ) -> ApiResult<Applied> {
        if base_seq > self.seq {
            return Err(out_of_range(
                "base_seq is a change the presentation has not reached",
            ));
        }
        validate(&op, false)?;
        let now = now_ms();
        let join = text_target(&op)
            .and_then(|t| self.lists.joinable(&caller.user.id, &t, now, &self.work));
        self.run(&caller.user.id, op, join, now)
    }

    /// Undo or redo: of the caller's newest step, or (replaying) of the
    /// step that starts at `target`.
    pub(crate) fn swap(
        &mut self,
        who: &str,
        undo: bool,
        target: Option<u64>,
    ) -> ApiResult<Applied> {
        let (first, work) = self.lists.swap(who, undo, target, &self.work)?;
        let delta = diff(&self.work, &work);
        let patch = patch::make(&delta, &work);
        let seq = self.seq + 1;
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
            patch: Some(PatchOut::Slides(patch)),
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
        let presentation = tokio::task::spawn_blocking(move || file::read(bytes, Some(&row)))
            .await
            .map_err(ApiError::internal)?
            .map_err(ApiError::internal)?;
        let preview = Arc::new(Preview {
            work: Work::new(presentation),
            seq,
        });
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

    /// The presentation, or a saved version of it, to read from.
    async fn reading(&mut self, env: &Env<'_>, version: Option<&str>) -> ApiResult<(Work, u64)> {
        match version {
            None => Ok((self.work.clone(), self.seq)),
            Some(version) => {
                let preview = self.preview(env, version).await?;
                Ok((preview.work.clone(), preview.seq))
            }
        }
    }
}

impl Content for SlidesContent {
    const AUTO_EVERY: u64 = 200;
    const KIND: DocKind = DocKind::Slides;
    const WHAT: &'static str = "this method is for presentations";

    fn open(bytes: Vec<u8>, base: &VersionRow) -> ApiResult<Self> {
        let presentation = file::read(bytes.clone(), Some(base))
            .map_err(|e| ApiError::internal(format!("a stored file does not read: {e}")))?;
        Ok(Self {
            seq: base.seq,
            source: Arc::new(bytes),
            work: Work::new(presentation),
            lists: Lists::default(),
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
            Record::Slides { op, join } => {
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
            _ => return Err(format!("change {} is not a presentation change", row.seq)),
        }
        Ok(())
    }

    async fn restore(&mut self, bytes: Vec<u8>, version: &VersionRow, seq: u64) -> ApiResult<()> {
        let row = version.clone();
        let source = bytes.clone();
        let presentation = tokio::task::spawn_blocking(move || file::read(bytes, Some(&row)))
            .await
            .map_err(ApiError::internal)?
            .map_err(|e| ApiError::internal(format!("a stored file does not read: {e}")))?;
        self.source = Arc::new(source);
        self.work = Work::new(presentation);
        self.seq = seq;
        self.lists.clear();
        self.previews.clear();
        Ok(())
    }

    fn slide_ids(&self) -> Vec<Vec<u32>> {
        self.work.ids()
    }

    fn file_job(&self) -> FileJob {
        let source = self.source.clone();
        let presentation = self.work.presentation();
        Box::new(move || file::save(&source, &presentation))
    }

    fn nowhere() -> Where {
        Where::Slides(SlidesPresence {
            slide: None,
            shapes: Vec::new(),
            editing: None,
        })
    }

    fn accepts(&self, at: &Where) -> bool {
        let Where::Slides(place) = at else {
            return false;
        };
        let Some(slide) = place.slide else {
            return place.shapes.is_empty() && place.editing.is_none();
        };
        let Some(i) = self.work.position(slide) else {
            return false;
        };
        let slide = &self.work.slides[i];
        place
            .shapes
            .iter()
            .chain(place.editing.iter())
            .all(|id| slide.shape_with_uid(*id).is_some())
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
            Change::Op(DocOp::Slides(op)) => self.change(caller, base_seq, op),
            Change::Op(_) => Err(wrong_kind("a presentation takes presentation changes")),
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
            Cmd::SlidesInfo { version, reply } => {
                let answer = async {
                    let title = Self::title(env).await?;
                    let (work, seq) = self.reading(env, version.as_deref()).await?;
                    Ok::<SlidesInfo, ApiError>(info(
                        &work.head,
                        &work.order(),
                        env.id,
                        &title,
                        seq,
                    ))
                }
                .await;
                let _ = reply.send(answer);
                Outcome::Done
            }
            Cmd::SlidesRead {
                from,
                limit,
                version,
                reply,
            } => {
                let answer = async {
                    let (work, seq) = self.reading(env, version.as_deref()).await?;
                    let from = (from as usize).min(work.slides.len());
                    let to = (from + limit as usize).min(work.slides.len());
                    let layouts = work.head.layouts.len();
                    Ok::<_, ApiError>(SlidesReadResult {
                        seq,
                        total: work.slides.len() as u64,
                        slides: work.slides[from..to]
                            .iter()
                            .map(|s| slide_view(layouts, s))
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
                    let (work, _) = self.reading(env, version.as_deref()).await?;
                    find_media(work.slides.iter().map(|s| &**s), &media)
                        .map(|(bytes, kind)| (bytes.to_vec(), kind))
                        .ok_or_else(|| ApiError::not_found("no such picture"))
                }
                .await;
                let _ = reply.send(answer);
                Outcome::Done
            }
            Cmd::SlidesPlan {
                caller,
                op_id,
                planner,
                reply,
            } => {
                let plan = match planner(&self.work) {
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
