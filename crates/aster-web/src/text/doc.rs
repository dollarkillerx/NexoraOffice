//! One text document as a room holds it: the text, and the newest changes
//! kept in memory so that an incoming change made on an older text can be
//! moved through what it has not seen.

use std::collections::VecDeque;

use super::units::{MAX_UNITS, utf16_len};
use super::walk::{Walk, apply, transform};
use super::{TextError, check_edits};
use crate::protocol::{TextChange, TextEdit, TextOp, User};
use crate::store::{OpRow, Record};

/// How many recent changes stay in memory.
pub const WINDOW_CHANGES: usize = 1_000;
/// The most inserted text, in bytes, that stays in memory with them (the
/// newest change always stays).
pub const WINDOW_BYTES: usize = 4 * 1024 * 1024;
/// An edit made on a text more than this many changes old is not moved
/// through them (`conflict`): its sender reads the text again.
pub const MAX_BEHIND: u64 = 10_000;

/// A change checked and moved, ready to be stored and then committed.
#[derive(Debug)]
pub struct Resolved {
    /// The edits as they apply to the text now, in normal form.
    pub edits: Vec<TextEdit>,
    text: String,
    units: usize,
}

pub struct TextDoc {
    text: String,
    units: usize,
    seq: u64,
    /// The newest changes, oldest first; their `seq` run from `floor + 1`
    /// to `seq` without a gap.
    window: VecDeque<TextChange>,
    weight: usize,
    /// Changes at or below this `seq` are not in memory.
    floor: u64,
}

/// The change a stored row stands for; `None` for a row that is not an
/// edit (a restore).
pub fn change_of(row: &OpRow) -> Option<TextChange> {
    let Record::Edit { edits } = &row.record else {
        return None;
    };
    Some(TextChange {
        seq: row.seq,
        op_id: row.op_id.clone(),
        by: row.user.clone(),
        op: TextOp::Edit {
            edits: edits.clone(),
        },
    })
}

fn edits_of(change: &TextChange) -> &[TextEdit] {
    let TextOp::Edit { edits } = &change.op;
    edits
}

fn weight_of(change: &TextChange) -> usize {
    edits_of(change).iter().map(|e| e.ins.len() + 32).sum()
}

/// How much longer (or shorter) a change makes the text.
fn delta(edits: &[TextEdit]) -> i64 {
    edits
        .iter()
        .map(|e| utf16_len(&e.ins) as i64 - e.del as i64)
        .sum()
}

impl TextDoc {
    /// A document that holds `text` after change `seq`.
    pub fn open(text: String, seq: u64) -> Result<Self, TextError> {
        let units = utf16_len(&text);
        if units > MAX_UNITS {
            return Err(TextError::TooLarge);
        }
        Ok(Self {
            text,
            units,
            seq,
            window: VecDeque::new(),
            weight: 0,
            floor: seq,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn units(&self) -> usize {
        self.units
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// Changes at or below this `seq` are not in memory: an op made on a text
    /// that old needs them from the store.
    pub fn floor(&self) -> u64 {
        self.floor
    }

    /// Is an edit made at `base_seq` too old to be moved to the text of now?
    pub fn too_far_behind(&self, base_seq: u64) -> bool {
        self.seq.saturating_sub(base_seq) > MAX_BEHIND
    }

    /// Make the document equal to `text`, which is what change `seq` (a
    /// restore) left. What was kept in memory belongs to the old text.
    pub fn reset(&mut self, text: String, seq: u64) -> Result<(), TextError> {
        let units = utf16_len(&text);
        if units > MAX_UNITS {
            return Err(TextError::TooLarge);
        }
        self.text = text;
        self.units = units;
        self.seq = seq;
        self.window.clear();
        self.weight = 0;
        self.floor = seq;
        Ok(())
    }

    /// Check `edits`, made on the text as it was after change `base_seq`,
    /// and move them through every change after it. `older` holds the
    /// changes between `base_seq` and [`TextDoc::floor`], oldest first: the
    /// caller reads them from the store when `base_seq` is below the floor.
    pub fn resolve(
        &self,
        base_seq: u64,
        edits: &[TextEdit],
        older: &[TextChange],
    ) -> Result<Resolved, TextError> {
        if base_seq > self.seq {
            return Err(TextError::OutOfRange);
        }
        check_edits(edits)?;
        let unseen: Vec<&TextChange> = older
            .iter()
            .chain(self.window.iter())
            .filter(|c| c.seq > base_seq)
            .collect();
        // The ones the caller handed over must lead on without a gap.
        let complete = unseen.len() as u64 == self.seq - base_seq
            && unseen
                .iter()
                .zip(base_seq + 1..)
                .all(|(change, seq)| change.seq == seq);
        if !complete {
            return Err(TextError::Conflict);
        }
        let passed: i64 = unseen.iter().map(|c| delta(edits_of(c))).sum();
        let mut len =
            usize::try_from(self.units as i64 - passed).map_err(|_| TextError::Conflict)?;
        let mut mine = Walk::from_edits(edits, len)?;
        for change in unseen {
            let theirs =
                Walk::from_edits(edits_of(change), len).map_err(|_| TextError::Conflict)?;
            mine = transform(&theirs, &mine).1;
            len = theirs.after();
        }
        if mine.after() > MAX_UNITS {
            return Err(TextError::TooLarge);
        }
        let edits = mine.to_edits();
        let text = apply(&self.text, &edits)?;
        Ok(Resolved {
            edits,
            text,
            units: mine.after(),
        })
    }

    /// Take a resolved change in as change `seq() + 1`.
    pub fn commit(&mut self, resolved: Resolved, op_id: String, by: User) -> u64 {
        let seq = self.seq + 1;
        let change = TextChange {
            seq,
            op_id,
            by,
            op: TextOp::Edit {
                edits: resolved.edits,
            },
        };
        self.text = resolved.text;
        self.units = resolved.units;
        self.push(change);
        seq
    }

    /// Take in a stored change when a room loads. It must be the next one.
    pub fn replay(&mut self, row: &OpRow) -> Result<(), String> {
        let change = change_of(row).ok_or("a stored change is not an edit")?;
        if change.seq != self.seq + 1 {
            return Err(format!("change {} follows change {}", change.seq, self.seq));
        }
        let text = apply(&self.text, edits_of(&change))
            .map_err(|_| format!("change {} does not replay", change.seq))?;
        self.units = utf16_len(&text);
        self.text = text;
        self.push(change);
        Ok(())
    }

    fn push(&mut self, change: TextChange) {
        self.seq = change.seq;
        self.weight += weight_of(&change);
        self.window.push_back(change);
        while self.window.len() > 1
            && (self.window.len() > WINDOW_CHANGES || self.weight > WINDOW_BYTES)
        {
            if let Some(old) = self.window.pop_front() {
                self.weight -= weight_of(&old);
                self.floor = old.seq;
            }
        }
    }

    /// The changes after `after`, at most `limit`, and whether more follow;
    /// `None` when they are not all in memory.
    pub fn changes_after(&self, after: u64, limit: usize) -> Option<(Vec<TextChange>, bool)> {
        if after < self.floor {
            return None;
        }
        let mut rest = self.window.iter().filter(|c| c.seq > after);
        let changes: Vec<TextChange> = rest.by_ref().take(limit).cloned().collect();
        Some((changes, rest.next().is_some()))
    }
}
