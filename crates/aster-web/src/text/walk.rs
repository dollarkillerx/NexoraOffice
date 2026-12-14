//! Operations on text as walks, and what is done with them: moving one
//! through another (`transform`), joining two (`compose`) and turning one
//! round (`invert`). The rules are those of `api/protocol.md` ("Text") and
//! `api/text-vectors.json` holds cases for all three.
//!
//! An op on the wire is a list of edits at positions in the text it was made
//! on. Here it is written as a walk over that text instead: keep so much,
//! put this in, take so much out. Two walks over the same text can then be
//! read side by side, which is all that moving one through the other is.

use std::sync::Arc;

use super::TextError;
use super::units::{byte_offsets, utf16_len};
use crate::protocol::TextEdit;

/// Text put in by a walk, with its length in UTF-16 units. Cheap to clone:
/// walks are copied while they are moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ins {
    pub text: Arc<str>,
    pub units: usize,
}

impl Ins {
    fn new(text: &str) -> Self {
        Self {
            units: utf16_len(text),
            text: Arc::from(text),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Leave this many units as they are.
    Keep(usize),
    /// Take this many units out.
    Del(usize),
    Ins(Ins),
}

/// An op written as a walk over a text `before` units long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walk {
    pub steps: Vec<Step>,
    pub before: usize,
}

/// Steps being built: neighbours of one kind are one step, and empty ones
/// are not made.
#[derive(Default)]
struct Out(Vec<Step>);

impl Out {
    fn keep(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        if let Some(Step::Keep(last)) = self.0.last_mut() {
            *last += n;
        } else {
            self.0.push(Step::Keep(n));
        }
    }

    fn del(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        if let Some(Step::Del(last)) = self.0.last_mut() {
            *last += n;
        } else {
            self.0.push(Step::Del(n));
        }
    }

    /// What is put in goes before what is taken out next to it, as the
    /// walk of an edit list is made (an edit puts in, then takes out). The
    /// order is the same wherever a walk comes from, so that a walk moved
    /// again and again equals one made again from its edits after each move.
    fn put(&mut self, ins: Ins) {
        if ins.units == 0 {
            return;
        }
        match self.0.last() {
            Some(Step::Del(_)) => {
                let at = self.0.len() - 1;
                self.0.insert(at, Step::Ins(ins));
            }
            _ => self.0.push(Step::Ins(ins)),
        }
    }
}

impl Walk {
    /// The walk of `edits` over a text of `before` units. The edits must
    /// rise and not overlap; one that reaches past the text is
    /// `OutOfRange`.
    pub fn from_edits(edits: &[TextEdit], before: usize) -> Result<Self, TextError> {
        let mut out = Out::default();
        let mut pos = 0usize;
        for edit in edits {
            let at = usize::try_from(edit.at).map_err(|_| TextError::OutOfRange)?;
            let del = usize::try_from(edit.del).map_err(|_| TextError::OutOfRange)?;
            let end = at.checked_add(del).ok_or(TextError::OutOfRange)?;
            if at < pos || end > before {
                return Err(if at < pos {
                    TextError::BadEdits
                } else {
                    TextError::OutOfRange
                });
            }
            out.keep(at - pos);
            out.put(Ins::new(&edit.ins));
            out.del(del);
            pos = end;
        }
        out.keep(before - pos);
        Ok(Self {
            steps: out.0,
            before,
        })
    }

    /// How many units the text has after the walk.
    pub fn after(&self) -> usize {
        self.steps
            .iter()
            .map(|step| match step {
                Step::Keep(n) => *n,
                Step::Del(_) => 0,
                Step::Ins(ins) => ins.units,
            })
            .sum()
    }

    /// The edits of the walk in normal form: a put-in that follows a
    /// take-out with nothing kept between them is one edit with it.
    pub fn to_edits(&self) -> Vec<TextEdit> {
        let mut edits = Vec::new();
        let mut open: Option<TextEdit> = None;
        let mut pos = 0u64;
        for step in &self.steps {
            match step {
                Step::Keep(n) => {
                    edits.extend(open.take());
                    pos += *n as u64;
                }
                Step::Del(n) => {
                    open.get_or_insert_with(|| TextEdit {
                        at: pos,
                        del: 0,
                        ins: String::new(),
                    })
                    .del += *n as u64;
                    pos += *n as u64;
                }
                Step::Ins(ins) => {
                    open.get_or_insert_with(|| TextEdit {
                        at: pos,
                        del: 0,
                        ins: String::new(),
                    })
                    .ins
                    .push_str(&ins.text);
                }
            }
        }
        edits.extend(open);
        edits
    }
}

/// The unread rest of a walk: the step in hand, possibly part of one.
struct Feed<'a> {
    rest: std::iter::Cloned<std::slice::Iter<'a, Step>>,
    head: Option<Step>,
}

impl<'a> Feed<'a> {
    fn new(steps: &'a [Step]) -> Self {
        let mut rest = steps.iter().cloned();
        let head = rest.next();
        Self { rest, head }
    }

    /// The put-in in hand, if the step in hand is one.
    fn ins(&self) -> Option<&Ins> {
        match &self.head {
            Some(Step::Ins(ins)) => Some(ins),
            _ => None,
        }
    }

    fn next(&mut self) {
        self.head = self.rest.next();
    }

    /// How many units the step in hand keeps or takes out.
    fn span(&self) -> Option<usize> {
        match &self.head {
            Some(Step::Keep(n) | Step::Del(n)) => Some(*n),
            _ => None,
        }
    }

    fn is_keep(&self) -> bool {
        matches!(self.head, Some(Step::Keep(_)))
    }

    /// Use up `n` units of the step in hand (never more than it has).
    fn advance(&mut self, n: usize) {
        match &mut self.head {
            Some(Step::Keep(have) | Step::Del(have)) if *have > n => *have -= n,
            _ => self.next(),
        }
    }
}

/// Move two ops made on the same text through each other. `first` is the
/// one that was applied first: the answer is `(first_moved, second_moved)`,
/// `first` as a client that holds `second` applies it and `second` as the
/// server applies it after `first`. Where both put text in at the same place
/// `first`'s comes first.
pub fn transform(first: &Walk, second: &Walk) -> (Walk, Walk) {
    debug_assert_eq!(first.before, second.before);
    let (mut b, mut a) = (Feed::new(&first.steps), Feed::new(&second.steps));
    let (mut b_out, mut a_out) = (Out::default(), Out::default());
    loop {
        if let Some(ins) = b.ins() {
            // What `first` put in is there for `second` to walk past.
            a_out.keep(ins.units);
            b_out.put(ins.clone());
            b.next();
        } else if let Some(ins) = a.ins() {
            b_out.keep(ins.units);
            a_out.put(ins.clone());
            a.next();
        } else if let (Some(x), Some(y)) = (a.span(), b.span()) {
            let n = x.min(y);
            match (a.is_keep(), b.is_keep()) {
                (true, true) => {
                    a_out.keep(n);
                    b_out.keep(n);
                }
                (false, true) => a_out.del(n),
                (true, false) => b_out.del(n),
                (false, false) => {}
            }
            a.advance(n);
            b.advance(n);
        } else {
            break;
        }
    }
    (
        Walk {
            steps: b_out.0,
            before: second.after(),
        },
        Walk {
            steps: a_out.0,
            before: first.after(),
        },
    )
}

/// The one op that does `first` and then `second` (which is made on the
/// text `first` leaves).
pub fn compose(first: &Walk, second: &Walk) -> Result<Walk, TextError> {
    if first.after() != second.before {
        return Err(TextError::BadEdits);
    }
    let (mut a, mut b) = (Feed::new(&first.steps), Feed::new(&second.steps));
    let mut out = Out::default();
    // What is left of a put-in of `first` that `second` has not used up.
    let mut pending: Option<Ins> = None;
    loop {
        if pending.is_none()
            && let Some(ins) = a.ins()
        {
            pending = Some(ins.clone());
            a.next();
        }
        if pending.is_none() && matches!(a.head, Some(Step::Del(_))) {
            // Taken out before `second` sees the text.
            let n = a.span().unwrap_or(0);
            out.del(n);
            a.advance(n);
            continue;
        }
        if let Some(ins) = b.ins() {
            out.put(ins.clone());
            b.next();
            continue;
        }
        let Some(y) = b.span() else {
            break;
        };
        if let Some(have) = pending.take() {
            // `first` put this text in; `second` keeps or takes out some.
            let n = y.min(have.units);
            let (head, tail) = split_ins(&have, n)?;
            if b.is_keep() {
                out.put(head);
            }
            b.advance(n);
            if tail.units > 0 {
                pending = Some(tail);
            }
        } else if let Some(x) = a.span() {
            // `first` kept this text.
            let n = x.min(y);
            if b.is_keep() {
                out.keep(n);
            } else {
                out.del(n);
            }
            a.advance(n);
            b.advance(n);
        } else {
            break;
        }
    }
    Ok(Walk {
        steps: out.0,
        before: first.before,
    })
}

/// `ins` cut after `n` units, `Err` when that is inside a surrogate pair.
fn split_ins(ins: &Ins, n: usize) -> Result<(Ins, Ins), TextError> {
    if n >= ins.units {
        return Ok((
            ins.clone(),
            Ins {
                text: Arc::from(""),
                units: 0,
            },
        ));
    }
    let (head, tail) = super::units::split_units(&ins.text, n).ok_or(TextError::OutOfRange)?;
    Ok((
        Ins {
            text: Arc::from(head),
            units: n,
        },
        Ins {
            text: Arc::from(tail),
            units: ins.units - n,
        },
    ))
}

/// The op that takes `walk` back, made on the text the walk leaves.
/// `before` is the text the walk was made on.
pub fn invert(walk: &Walk, before: &str) -> Result<Walk, TextError> {
    if utf16_len(before) != walk.before {
        return Err(TextError::OutOfRange);
    }
    // The text each take-out removes, found with one pass over `before`.
    let mut bounds = Vec::new();
    let mut pos = 0usize;
    for step in &walk.steps {
        match step {
            Step::Keep(n) => pos += n,
            Step::Del(n) => {
                bounds.push(pos);
                bounds.push(pos + n);
                pos += n;
            }
            Step::Ins(_) => {}
        }
    }
    let bytes = byte_offsets(before, &bounds).map_err(|_| TextError::OutOfRange)?;
    let mut cuts = bytes.chunks(2);
    let mut out = Out::default();
    for step in &walk.steps {
        match step {
            Step::Keep(n) => out.keep(*n),
            Step::Ins(ins) => out.del(ins.units),
            Step::Del(_) => {
                let cut = cuts.next().ok_or(TextError::OutOfRange)?;
                out.put(Ins::new(&before[cut[0]..cut[1]]));
            }
        }
    }
    Ok(Walk {
        steps: out.0,
        before: walk.after(),
    })
}

/// Do `edits` to `text`. One pass over the text; an edit that reaches past
/// the end or cuts a surrogate pair is `OutOfRange`.
pub fn apply(text: &str, edits: &[TextEdit]) -> Result<String, TextError> {
    let mut bounds = Vec::with_capacity(edits.len() * 2);
    for edit in edits {
        let at = usize::try_from(edit.at).map_err(|_| TextError::OutOfRange)?;
        let del = usize::try_from(edit.del).map_err(|_| TextError::OutOfRange)?;
        bounds.push(at);
        bounds.push(at.checked_add(del).ok_or(TextError::OutOfRange)?);
    }
    if bounds.windows(2).any(|pair| pair[0] > pair[1]) {
        return Err(TextError::BadEdits);
    }
    let bytes = byte_offsets(text, &bounds).map_err(|_| TextError::OutOfRange)?;
    let added: usize = edits.iter().map(|e| e.ins.len()).sum();
    let mut out = String::with_capacity(text.len() + added);
    let mut last = 0usize;
    for (edit, cut) in edits.iter().zip(bytes.chunks(2)) {
        out.push_str(&text[last..cut[0]]);
        out.push_str(&edit.ins);
        last = cut[1];
    }
    out.push_str(&text[last..]);
    Ok(out)
}
