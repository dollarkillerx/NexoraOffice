//! Undo and redo of a Word document: each caller has a list of steps, and a
//! step keeps the blocks it changed as they were before it.
//!
//! The granularity is the top-level block: a step that changed a paragraph
//! inside a table keeps the table. A step is undone by putting those blocks
//! back (and taking away the ones it made); the same swap gives the step
//! that redoes it.

use std::collections::{HashMap, HashSet};

use super::apply::{Rec, Saved, Work};
use super::ids::{Id, IdNode};
use crate::error::{ApiError, ApiResult, reason};

/// The most steps a caller keeps.
pub const MAX_STEPS: usize = 100;

#[derive(Clone, Debug)]
pub struct Step {
    /// The `seq` of the first change in the step; how stored undos name it.
    pub first_seq: u64,
    pub last_seq: u64,
    /// When the last change of it was made (milliseconds).
    pub at: i64,
    pub entries: Vec<Saved>,
    /// Every id the step has in its blocks, before or after.
    pub ids: HashSet<Id>,
    /// Set while the step is only `text` changes to this paragraph.
    pub text_para: Option<Id>,
    /// Someone else has changed a block of it since.
    pub stale: bool,
}

fn ids_of(entries: &[Saved]) -> HashSet<Id> {
    let mut ids = HashSet::new();
    for entry in entries {
        ids.insert(entry.id.clone());
        if let Some((_, node)) = &entry.state {
            node.each(&mut |id| {
                ids.insert(id.clone());
            });
        }
    }
    ids
}

#[derive(Default)]
pub struct Lists {
    undo: HashMap<String, Vec<Step>>,
    redo: HashMap<String, Vec<Step>>,
    /// Every id of every step: not to be used for a new block.
    reserved: HashSet<Id>,
}

impl Lists {
    pub fn clear(&mut self) {
        *self = Lists::default();
    }

    pub fn reserved(&self) -> &HashSet<Id> {
        &self.reserved
    }

    fn refresh(&mut self) {
        self.reserved = self
            .undo
            .values()
            .chain(self.redo.values())
            .flatten()
            .flat_map(|step| step.ids.iter().cloned())
            .collect();
    }

    /// The caller's newest step, when a text change at `now` to `para` may
    /// join it.
    pub fn joinable(&self, who: &str, para: &str, now: i64) -> Option<u64> {
        let step = self.undo.get(who)?.last()?;
        (!step.stale
            && step.text_para.as_deref() == Some(para)
            && now - step.at < 1000
            && now >= step.at)
            .then_some(step.first_seq)
    }

    /// A change by `who` was made: it is a step of its own, or (`join`) goes
    /// on the step that starts at that `seq`. Others' steps that name what
    /// the change names are stale from now on.
    pub fn record(
        &mut self,
        who: &str,
        seq: u64,
        at: i64,
        rec: &Rec,
        join: Option<u64>,
        text_para: Option<Id>,
    ) {
        for (owner, steps) in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if owner != who {
                for step in steps {
                    if !step.stale && step.ids.iter().any(|id| rec.names.contains(id)) {
                        step.stale = true;
                    }
                }
            }
        }
        // A new change takes away what the caller could redo.
        self.redo.remove(who);
        let list = self.undo.entry(who.to_owned()).or_default();
        if let Some(first) = join
            && let Some(step) = list.iter_mut().rev().find(|s| s.first_seq == first)
        {
            step.last_seq = seq;
            step.at = at;
            let have: HashSet<Id> = step.entries.iter().map(|e| e.id.clone()).collect();
            let more: Vec<Saved> = rec
                .saved
                .iter()
                .filter(|e| !have.contains(&e.id))
                .cloned()
                .collect();
            step.ids.extend(ids_of(&more));
            step.entries.extend(more);
        } else {
            let mut entries = rec.saved.clone();
            entries.sort_by_key(|e| e.pos);
            list.push(Step {
                first_seq: seq,
                last_seq: seq,
                at,
                ids: ids_of(&entries),
                entries,
                text_para,
                stale: false,
            });
            if list.len() > MAX_STEPS {
                list.remove(0);
            }
        }
        self.refresh();
    }

    /// Others' steps that name any of `ids` are stale.
    fn stale_for(&mut self, who: &str, ids: &HashSet<Id>) {
        for (owner, steps) in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if owner != who {
                for step in steps {
                    if step.ids.iter().any(|id| ids.contains(id)) {
                        step.stale = true;
                    }
                }
            }
        }
    }

    /// The `seq` the caller's next undo (or redo) takes back.
    pub fn next(&self, who: &str, undo: bool) -> Option<u64> {
        let map = if undo { &self.undo } else { &self.redo };
        map.get(who)?.last().map(|s| s.first_seq)
    }

    /// Undo (or redo) the step that starts at `target` (the caller's newest
    /// when `None`), on a copy of `work`. A step that cannot be done leaves
    /// the list (`Err` is then a conflict).
    pub fn swap(
        &mut self,
        who: &str,
        undo: bool,
        target: Option<u64>,
        work: &Work,
    ) -> ApiResult<(u64, Work, HashSet<Id>)> {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let list = from.entry(who.to_owned()).or_default();
        // A step above the target was dropped when it was found impossible.
        if let Some(target) = target {
            while list.last().is_some_and(|s| s.first_seq > target) {
                list.pop();
            }
        }
        let Some(step) = list.pop() else {
            return Err(ApiError::invalid_op(
                if undo {
                    reason::NOTHING_TO_UNDO
                } else {
                    reason::NOTHING_TO_REDO
                },
                if undo {
                    "there is nothing to undo"
                } else {
                    "there is nothing to redo"
                },
            ));
        };
        if target.is_some_and(|t| t != step.first_seq) {
            self.refresh();
            return Err(ApiError::internal(
                "a stored undo names a step that is not there",
            ));
        }
        let result = if step.stale {
            Err(ApiError::conflict(
                "someone else has changed what this would put back",
            ))
        } else {
            apply_step(work, &step)
        };
        match result {
            Ok((new, inverse)) => {
                let ids = step.ids.clone();
                let mut back = Step {
                    first_seq: step.first_seq,
                    last_seq: step.last_seq,
                    at: step.at,
                    ids: ids_of(&inverse),
                    entries: inverse,
                    text_para: None,
                    stale: false,
                };
                back.ids.extend(ids.iter().cloned());
                to.entry(who.to_owned()).or_default().push(back);
                self.stale_for(who, &ids);
                self.refresh();
                Ok((step.first_seq, new, ids))
            }
            Err(error) => {
                self.refresh();
                Err(error)
            }
        }
    }
}

/// Put the blocks of `step` back on a copy of `work`; the entries of the
/// step that does the opposite come with it.
fn apply_step(work: &Work, step: &Step) -> ApiResult<(Work, Vec<Saved>)> {
    let conflict = || ApiError::conflict("a block it would put back has lost its place");
    let mut new = work.clone();
    // What is there now, for the step that undoes this one.
    let mut inverse: Vec<Saved> = step
        .entries
        .iter()
        .map(|entry| {
            let index = new.ids.body.iter().position(|n| n.id() == &entry.id);
            Saved {
                id: entry.id.clone(),
                state: index.map(|i| (new.doc.body.blocks[i].clone(), new.ids.body[i].clone())),
                pos: index.unwrap_or(usize::MAX),
                after: index
                    .and_then(|i| i.checked_sub(1))
                    .map(|j| new.ids.body[j].id().clone()),
            }
        })
        .collect();
    inverse.sort_by_key(|e| e.pos);
    for entry in &step.entries {
        let index = new.ids.body.iter().position(|n| n.id() == &entry.id);
        match (&entry.state, index) {
            (Some((block, node)), Some(i)) => {
                new.doc.body.blocks[i] = block.clone();
                new.ids.body[i] = node.clone();
            }
            (Some((block, node)), None) => {
                let at = match &entry.after {
                    None => 0,
                    Some(after) => {
                        new.ids
                            .body
                            .iter()
                            .position(|n| n.id() == after)
                            .ok_or_else(conflict)?
                            + 1
                    }
                };
                new.doc.body.blocks.insert(at, block.clone());
                new.ids.body.insert(at, node.clone());
            }
            (None, Some(i)) => {
                new.doc.body.blocks.remove(i);
                new.ids.body.remove(i);
            }
            (None, None) => {}
        }
    }
    if new.doc.body.blocks.is_empty() {
        return Err(conflict());
    }
    new.doc.renumber();
    if !new.same_shape() {
        return Err(ApiError::internal("an undo broke the shape of the ids"));
    }
    Ok((new, inverse))
}

/// The ids that were in the blocks of `before` and are not in `after`.
pub fn vanished(before: &Work, after: &Work, among: &HashSet<Id>) -> HashSet<Id> {
    let now = after.ids.set();
    let was = before.ids.set();
    among
        .iter()
        .filter(|id| was.contains(*id) && !now.contains(*id))
        .cloned()
        .collect()
}

#[allow(dead_code)]
fn _unused(_: &IdNode) {}
