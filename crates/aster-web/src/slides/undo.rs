//! Undo and redo of a presentation: each caller has a list of steps, and a
//! step is what its changes did ([`Delta`]).
//!
//! A step can be undone when what it changed is still as it left it: the
//! shapes (and slide settings, and for a step that added, removed or moved
//! slides, the list of slides) are equal to what the step made. When someone
//! else has changed one of them the step is a `conflict` and leaves the
//! list. Undoing makes the shapes as they were, puts back what the step
//! took away and takes away what it made; the step that redoes it is the
//! same delta turned round.

use std::collections::HashMap;

use super::wire::{CellRef, ShapeId, SlideId};
use super::work::{Delta, Work, revert, stands};
use crate::error::{ApiError, ApiResult, reason};

/// The most steps a caller keeps.
pub const MAX_STEPS: usize = 100;
/// How old the step before may be for a text change to join it, in
/// milliseconds.
pub const JOIN_MS: i64 = 2_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextTarget {
    pub slide: SlideId,
    pub shape: ShapeId,
    pub cell: Option<CellRef>,
}

#[derive(Clone, Debug)]
pub struct Step {
    /// The `seq` of the first change in the step; how stored undos name it.
    pub first_seq: u64,
    pub at: i64,
    pub delta: Delta,
    /// Set while the step is only text changes to this shape.
    pub text: Option<TextTarget>,
}

#[derive(Default)]
pub struct Lists {
    undo: HashMap<String, Vec<Step>>,
    redo: HashMap<String, Vec<Step>>,
}

impl Lists {
    pub fn clear(&mut self) {
        *self = Lists::default();
    }

    /// The caller's newest step, when a text change at `now` to `target`
    /// may join it: nobody has changed what it names since.
    pub fn joinable(&self, who: &str, target: &TextTarget, now: i64, work: &Work) -> Option<u64> {
        let step = self.undo.get(who)?.last()?;
        (step.text.as_ref() == Some(target)
            && now >= step.at
            && now - step.at < JOIN_MS
            && stands(work, &step.delta))
        .then_some(step.first_seq)
    }

    /// A change by `who` was made: it is a step of its own, or (`join`) goes
    /// on the step that starts at that `seq`.
    pub fn record(
        &mut self,
        who: &str,
        seq: u64,
        at: i64,
        delta: Delta,
        join: Option<u64>,
        text: Option<TextTarget>,
    ) {
        // A new change takes away what the caller could redo.
        self.redo.remove(who);
        let list = self.undo.entry(who.to_owned()).or_default();
        if let Some(first) = join
            && let Some(step) = list.iter_mut().rev().find(|s| s.first_seq == first)
        {
            step.at = at;
            step.delta.join(delta);
            return;
        }
        if delta.is_empty() {
            return;
        }
        list.push(Step {
            first_seq: seq,
            at,
            delta,
            text,
        });
        if list.len() > MAX_STEPS {
            list.remove(0);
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
    ) -> ApiResult<(u64, Work)> {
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
            return Err(ApiError::internal(
                "a stored undo names a step that is not there",
            ));
        }
        let conflict = || {
            ApiError::conflict("someone else has changed what this would put back")
        };
        if !stands(work, &step.delta) {
            return Err(conflict());
        }
        let Some(new) = revert(work, &step.delta) else {
            return Err(conflict());
        };
        to.entry(who.to_owned()).or_default().push(Step {
            first_seq: step.first_seq,
            at: step.at,
            delta: step.delta.reversed(),
            text: None,
        });
        Ok((step.first_seq, new))
    }
}
