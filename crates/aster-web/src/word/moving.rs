//! Moving a change through the ones that came after its `base_seq`
//! (`api/protocol.md`, "Moving a change through earlier ones").
//!
//! The text of a paragraph is moved with the same walks a Markdown document
//! uses (`crate::text::walk`); this module only decides which paragraphs
//! those are and what else a change must keep clear of.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use aster_writer::{Block, Document, Path};

use super::apply::Ev;
use super::ids::{Id, Ids};
use super::wire::WriterOp;
use crate::error::{ApiError, ApiResult};
use crate::protocol::TextEdit;
use crate::text::TextError;
use crate::text::units::utf16_len;
use crate::text::walk::{Ins, Step, Walk, transform};

/// What a change that is kept for moving others through did.
#[derive(Clone, Debug, Default)]
pub struct Effect {
    pub seq: u64,
    /// Ids that were taken away.
    pub removed: HashSet<Id>,
    /// Paragraphs that were cut in two, or that an undo or redo changed or
    /// brought back.
    pub hard: HashSet<Id>,
    /// Tables whose rows or columns changed.
    pub tables: HashSet<Id>,
    /// What happened to the text of paragraphs, in order.
    pub events: Vec<(Id, Ev)>,
}

fn conflict() -> ApiError {
    ApiError::conflict(
        "a block this change names was changed or taken away: read the document again",
    )
}

fn walk_of(ev: &Ev, len: usize) -> ApiResult<Walk> {
    match ev {
        Ev::Edits(edits) => Walk::from_edits(edits, len).map_err(|_| conflict()),
        Ev::Append(n) => {
            let mut steps = Vec::new();
            if len > 0 {
                steps.push(Step::Keep(len));
            }
            steps.push(Step::Ins(Ins {
                text: Arc::from(""),
                units: *n,
            }));
            Ok(Walk { steps, before: len })
        }
    }
}

fn delta(ev: &Ev) -> i64 {
    match ev {
        Ev::Edits(edits) => edits
            .iter()
            .map(|e| utf16_len(&e.ins) as i64 - e.del as i64)
            .sum(),
        Ev::Append(n) => *n as i64,
    }
}

/// Where `pos` goes when `walk` is done first. A place at which text is put
/// in stays before it, or with `past` moves after it.
pub fn map_pos(walk: &Walk, pos: usize, past: bool) -> usize {
    let (mut old, mut new) = (0usize, 0usize);
    for step in &walk.steps {
        match step {
            Step::Keep(k) => {
                if pos < old + k {
                    return new + (pos - old);
                }
                old += k;
                new += k;
            }
            Step::Del(d) => {
                if pos < old + d {
                    return new;
                }
                old += d;
            }
            Step::Ins(ins) => {
                if pos == old && !past {
                    return new;
                }
                new += ins.units;
            }
        }
    }
    new + (pos - old)
}

struct Moving<'a> {
    removed: HashSet<&'a Id>,
    hard: HashSet<&'a Id>,
    tables: HashSet<&'a Id>,
    /// The walks of L per paragraph, which are moved through the text
    /// members of the change as they come.
    events: HashMap<Id, Vec<Walk>>,
    /// Paragraphs whose walks no longer fit what comes next.
    broken: HashSet<Id>,
}

impl Moving<'_> {
    fn gone(&self, id: &str) -> bool {
        self.removed.iter().any(|r| &***r == id)
    }
    fn hard(&self, id: &str) -> bool {
        self.hard.iter().any(|r| &***r == id)
    }

    fn check(&self, id: &str) -> ApiResult<()> {
        if self.gone(id) || self.hard(id) || self.broken.contains(id) {
            return Err(conflict());
        }
        Ok(())
    }

    fn member(&mut self, op: &WriterOp) -> ApiResult<WriterOp> {
        Ok(match op {
            WriterOp::Text { block, edits } => {
                self.check(block)?;
                let Some(walks) = self.events.get_mut(block.as_str()) else {
                    return Ok(op.clone());
                };
                let mut mine = Walk::from_edits(edits, walks[0].before).map_err(|e| match e {
                    TextError::OutOfRange => conflict(),
                    other => other.into_api(),
                })?;
                for walk in walks.iter_mut() {
                    let (theirs, moved) = transform(walk, &mine);
                    *walk = theirs;
                    mine = moved;
                }
                WriterOp::Text {
                    block: block.clone(),
                    edits: mine.to_edits(),
                }
            }
            WriterOp::Look {
                block,
                from,
                to,
                set,
            } => {
                self.check(block)?;
                let (mut f, mut t) = (*from as usize, *to as usize);
                if let Some(walks) = self.events.get(block.as_str()) {
                    for walk in walks {
                        f = map_pos(walk, f, false);
                        t = map_pos(walk, t, false);
                    }
                }
                WriterOp::Look {
                    block: block.clone(),
                    from: f as u64,
                    to: t as u64,
                    set: set.clone(),
                }
            }
            WriterOp::Para { blocks, set } => WriterOp::Para {
                blocks: blocks.iter().filter(|b| !self.gone(b)).cloned().collect(),
                set: set.clone(),
            },
            WriterOp::Split { block, at, id } => {
                self.check(block)?;
                let mut place = *at as usize;
                if let Some(walks) = self.events.remove(block.as_str()) {
                    for walk in &walks {
                        place = map_pos(walk, place, true);
                    }
                    // The text of both halves is no longer what the later
                    // members of the change were made on: places in them
                    // cannot be trusted.
                    self.broken.insert(Arc::from(block.as_str()));
                    self.broken.insert(Arc::from(id.as_str()));
                }
                WriterOp::Split {
                    block: block.clone(),
                    at: place as u64,
                    id: id.clone(),
                }
            }
            WriterOp::Join { block, next } => {
                self.check(block)?;
                self.check(next)?;
                // Either half having other text than the change was made
                // on makes places in the joined paragraph untrustworthy for
                // the members that follow.
                let first = self.events.remove(block.as_str()).is_some();
                let second = self.events.remove(next.as_str()).is_some();
                if first || second {
                    self.broken.insert(Arc::from(block.as_str()));
                }
                op.clone()
            }
            WriterOp::Add { at, .. } => {
                let anchor = match at {
                    super::wire::Place::After(id) | super::wire::Place::Before(id) => id,
                };
                if self.gone(anchor) {
                    return Err(conflict());
                }
                op.clone()
            }
            WriterOp::Remove { blocks } => WriterOp::Remove {
                blocks: blocks.iter().filter(|b| !self.gone(b)).cloned().collect(),
            },
            WriterOp::Rows { table, .. } | WriterOp::Columns { table, .. } => {
                if self.gone(table) || self.tables.iter().any(|t| &***t == table.as_str()) {
                    return Err(conflict());
                }
                op.clone()
            }
            WriterOp::Batch { ops } => {
                let mut out = Vec::with_capacity(ops.len());
                for op in ops {
                    out.push(self.member(op)?);
                }
                WriterOp::Batch { ops: out }
            }
        })
    }
}

/// `op`, made at a document the changes in `unseen` (oldest first) came
/// after, as it must be applied to the document as it is now.
pub fn move_through(
    op: &WriterOp,
    unseen: &[&Effect],
    doc: &Document,
    ids: &Ids,
) -> ApiResult<WriterOp> {
    if unseen.is_empty() {
        return Ok(op.clone());
    }
    let mut moving = Moving {
        removed: unseen.iter().flat_map(|e| &e.removed).collect(),
        hard: unseen.iter().flat_map(|e| &e.hard).collect(),
        tables: unseen.iter().flat_map(|e| &e.tables).collect(),
        events: HashMap::new(),
        broken: HashSet::new(),
    };
    // The text events of each paragraph, with the length it had before the
    // first of them.
    let mut per: HashMap<Id, Vec<&Ev>> = HashMap::new();
    for effect in unseen {
        for (id, ev) in &effect.events {
            per.entry(id.clone()).or_default().push(ev);
        }
    }
    for (id, evs) in per {
        if moving.gone(&id) {
            continue;
        }
        let Some(steps) = ids.find(&id) else {
            continue;
        };
        let Some(Block::Paragraph(p)) = doc.block(&Path::from(steps)) else {
            continue;
        };
        let total: i64 = evs.iter().map(|ev| delta(ev)).sum();
        let now = utf16_len(&p.text()) as i64;
        let mut len = usize::try_from(now - total).map_err(|_| conflict())?;
        let mut walks = Vec::with_capacity(evs.len());
        for ev in evs {
            let walk = walk_of(ev, len)?;
            len = walk.after();
            walks.push(walk);
        }
        moving.events.insert(id, walks);
    }
    moving.member(op)
}

/// The edits of `Ev::Edits`, for readers that want them plain.
pub fn edits_of(ev: &Ev) -> Option<&[TextEdit]> {
    match ev {
        Ev::Edits(edits) => Some(edits),
        Ev::Append(_) => None,
    }
}
