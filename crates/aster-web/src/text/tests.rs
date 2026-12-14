//! Tests of the text rules: the vectors of the contract, a randomised
//! convergence run, and the checks and limits of a document.

use serde::Deserialize;

use super::units::utf16_len;
use super::walk::{Walk, apply, compose, invert, transform};
use super::{MAX_UNITS, TextDoc, TextError};
use crate::protocol::{TextEdit, User, UserKind};

const VECTORS: &str = include_str!("../../api/text-vectors.json");

#[derive(Deserialize)]
struct Vectors {
    transform: Vec<TransformCase>,
    compose: Vec<ComposeCase>,
    invert: Vec<InvertCase>,
}

#[derive(Deserialize)]
struct TransformCase {
    text: String,
    first: Vec<TextEdit>,
    second: Vec<TextEdit>,
    first_moved: Vec<TextEdit>,
    second_moved: Vec<TextEdit>,
    result: String,
}

#[derive(Deserialize)]
struct ComposeCase {
    text: String,
    a: Vec<TextEdit>,
    b: Vec<TextEdit>,
    joined: Vec<TextEdit>,
    result: String,
}

#[derive(Deserialize)]
struct InvertCase {
    text: String,
    op: Vec<TextEdit>,
    inverse: Vec<TextEdit>,
    result: String,
}

fn vectors() -> Vectors {
    serde_json::from_str(VECTORS).expect("the vector file parses")
}

fn walk(edits: &[TextEdit], text: &str) -> Walk {
    Walk::from_edits(edits, utf16_len(text)).expect("edits fit the text")
}

fn edit(at: u64, del: u64, ins: &str) -> TextEdit {
    TextEdit {
        at,
        del,
        ins: ins.to_owned(),
    }
}

fn user(name: &str) -> User {
    User {
        id: name.to_owned(),
        name: name.to_owned(),
        color: "#000000".to_owned(),
        kind: UserKind::Person,
        guest: false,
    }
}

#[test]
fn transform_vectors() {
    let cases = vectors().transform;
    assert!(cases.len() >= 300);
    for (n, case) in cases.iter().enumerate() {
        let first = walk(&case.first, &case.text);
        let second = walk(&case.second, &case.text);
        let (first_moved, second_moved) = transform(&first, &second);
        assert_eq!(
            first_moved.to_edits(),
            case.first_moved,
            "case {n}: first_moved"
        );
        assert_eq!(
            second_moved.to_edits(),
            case.second_moved,
            "case {n}: second_moved"
        );
        // Both orders end in the same text.
        let one = apply(&apply(&case.text, &case.first).unwrap(), &case.second_moved).unwrap();
        let two = apply(&apply(&case.text, &case.second).unwrap(), &case.first_moved).unwrap();
        assert_eq!(one, case.result, "case {n}: first then second_moved");
        assert_eq!(two, case.result, "case {n}: second then first_moved");
    }
}

#[test]
fn compose_vectors() {
    let cases = vectors().compose;
    assert!(cases.len() >= 100);
    for (n, case) in cases.iter().enumerate() {
        let a = walk(&case.a, &case.text);
        let mid = apply(&case.text, &case.a).unwrap();
        let b = walk(&case.b, &mid);
        let joined = compose(&a, &b).unwrap();
        assert_eq!(joined.to_edits(), case.joined, "case {n}");
        assert_eq!(
            apply(&case.text, &case.joined).unwrap(),
            case.result,
            "case {n}: result"
        );
        assert_eq!(
            apply(&mid, &case.b).unwrap(),
            case.result,
            "case {n}: two steps"
        );
    }
}

#[test]
fn invert_vectors() {
    let cases = vectors().invert;
    assert!(cases.len() >= 50);
    for (n, case) in cases.iter().enumerate() {
        let op = walk(&case.op, &case.text);
        let inverse = invert(&op, &case.text).unwrap();
        assert_eq!(inverse.to_edits(), case.inverse, "case {n}");
        assert_eq!(
            apply(&case.text, &case.op).unwrap(),
            case.result,
            "case {n}: forward"
        );
        assert_eq!(
            apply(&case.result, &case.inverse).unwrap(),
            case.text,
            "case {n}: back"
        );
    }
}

// --- Randomised convergence ---

/// A small deterministic generator, so that a failure can be run again.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const PIECES: &[&str] = &[
    "a",
    "b",
    "\n",
    " ",
    "\u{4E2D}",
    "\u{1F600}",
    "e\u{301}",
    "xy",
];

fn piece_text(rng: &mut Rng, most: usize) -> String {
    (0..rng.below(most + 1))
        .map(|_| PIECES[rng.below(PIECES.len())])
        .collect()
}

/// A random edit list in normal form on `text`, never cutting a pair.
fn random_edits(rng: &mut Rng, text: &str) -> Vec<TextEdit> {
    let mut offsets = vec![0u64];
    for c in text.chars() {
        let last = offsets[offsets.len() - 1];
        offsets.push(last + c.len_utf16() as u64);
    }
    let boundaries = offsets.len();
    let wanted = 1 + rng.below(3);
    let mut starts: Vec<usize> = (0..wanted).map(|_| rng.below(boundaries)).collect();
    starts.sort_unstable();
    starts.dedup();
    let mut edits = Vec::new();
    for (i, start) in starts.iter().enumerate() {
        let room = starts.get(i + 1).map_or(boundaries - 1, |next| next - 1);
        let end = start + rng.below(room - start + 1);
        let mut ins = piece_text(rng, 3);
        let del = offsets[end] - offsets[*start];
        if del == 0 && ins.is_empty() {
            ins.push('x');
        }
        edits.push(TextEdit {
            at: offsets[*start],
            del,
            ins,
        });
    }
    edits
}

/// One simulated client, following the text steps of protocol section 6.
struct Client {
    /// The server's text as of `seq`.
    confirmed: String,
    seq: u64,
    inflight: Option<(String, Vec<TextEdit>)>,
    waiting: Option<Vec<TextEdit>>,
    screen: String,
    /// What the server has told this client and it has not read yet.
    inbox: Vec<(u64, String, Vec<TextEdit>)>,
}

impl Client {
    fn type_something(&mut self, rng: &mut Rng) {
        let edits = random_edits(rng, &self.screen.clone());
        let before = self.screen.clone();
        self.screen = apply(&before, &edits).unwrap();
        let joined = match self.waiting.take() {
            None => edits,
            Some(old) => {
                // The waiting op was made on the text after the unanswered
                // op; the new edits on the text after the waiting op.
                let base = match &self.inflight {
                    Some((_, sent)) => apply(&self.confirmed, sent).unwrap(),
                    None => self.confirmed.clone(),
                };
                let a = walk(&old, &base);
                let mid = apply(&base, &old).unwrap();
                let b = walk(&edits, &mid);
                compose(&a, &b).unwrap().to_edits()
            }
        };
        // Typing that undid itself leaves nothing to send.
        self.waiting = (!joined.is_empty()).then_some(joined);
    }

    /// Send the waiting op if nothing is unanswered.
    fn send(&mut self, name: usize, n: &mut u64) -> Option<(String, u64, Vec<TextEdit>)> {
        if self.inflight.is_some() {
            return None;
        }
        let edits = self.waiting.take()?;
        *n += 1;
        let op_id = format!("{name}-{n}");
        self.inflight = Some((op_id.clone(), edits.clone()));
        Some((op_id, self.seq, edits))
    }

    fn read(&mut self) {
        for (seq, op_id, edits) in std::mem::take(&mut self.inbox) {
            assert_eq!(seq, self.seq + 1, "changes arrive in order");
            let theirs = walk(&edits, &self.confirmed);
            let own = self.inflight.as_ref().is_some_and(|(id, _)| *id == op_id);
            let confirmed = apply(&self.confirmed, &edits).unwrap();
            if own {
                self.inflight = None;
            } else {
                let mut moved = theirs;
                if let Some((id, sent)) = self.inflight.take() {
                    let mine = walk(&sent, &self.confirmed);
                    let (theirs_moved, mine_moved) = transform(&moved, &mine);
                    moved = theirs_moved;
                    self.inflight = Some((id, mine_moved.to_edits()));
                }
                if let Some(waiting) = self.waiting.take() {
                    // The waiting op was made on the text after the
                    // unanswered one, which is where `moved` applies.
                    let mine = Walk::from_edits(&waiting, moved.before).unwrap();
                    let (theirs_moved, mine_moved) = transform(&moved, &mine);
                    moved = theirs_moved;
                    // An op that nothing is left of is not sent.
                    let left = mine_moved.to_edits();
                    self.waiting = (!left.is_empty()).then_some(left);
                }
                self.screen = apply(&self.screen, &moved.to_edits()).unwrap();
            }
            self.confirmed = confirmed;
            self.seq = seq;
        }
    }
}

fn run_convergence(seed: u64, clients: usize, steps: usize) {
    let mut rng = Rng(seed);
    let start = piece_text(&mut rng, 8);
    let mut server = TextDoc::open(start.clone(), 0).unwrap();
    let mut crowd: Vec<Client> = (0..clients)
        .map(|_| Client {
            confirmed: start.clone(),
            seq: 0,
            inflight: None,
            waiting: None,
            screen: start.clone(),
            inbox: Vec::new(),
        })
        .collect();
    // Messages to the server, in the order they arrive.
    let mut to_server: Vec<(usize, String, u64, Vec<TextEdit>)> = Vec::new();
    let mut counter = 0u64;
    for _ in 0..steps {
        let who = rng.below(clients);
        match rng.below(4) {
            0 | 1 => crowd[who].type_something(&mut rng),
            2 => {
                if let Some((op_id, base, edits)) = crowd[who].send(who, &mut counter) {
                    to_server.push((who, op_id, base, edits));
                }
            }
            _ => crowd[who].read(),
        }
        // The server answers the oldest message now and then.
        if !to_server.is_empty() && rng.below(2) == 0 {
            let (who, op_id, base, edits) = to_server.remove(0);
            let resolved = server.resolve(base, &edits, &[]).unwrap();
            let applied = resolved.edits.clone();
            let seq = server.commit(resolved, op_id.clone(), user(&who.to_string()));
            for client in &mut crowd {
                client.inbox.push((seq, op_id.clone(), applied.clone()));
            }
        }
    }
    // Everything settles: send, answer and read until nothing is left.
    loop {
        let mut busy = false;
        for (who, client) in crowd.iter_mut().enumerate() {
            client.read();
            if let Some((op_id, base, edits)) = client.send(who, &mut counter) {
                to_server.push((who, op_id, base, edits));
            }
        }
        while !to_server.is_empty() {
            busy = true;
            let (who, op_id, base, edits) = to_server.remove(0);
            let resolved = server.resolve(base, &edits, &[]).unwrap();
            let applied = resolved.edits.clone();
            let seq = server.commit(resolved, op_id.clone(), user(&who.to_string()));
            for client in &mut crowd {
                client.inbox.push((seq, op_id.clone(), applied.clone()));
            }
        }
        if !busy
            && crowd
                .iter()
                .all(|c| c.inbox.is_empty() && c.inflight.is_none() && c.waiting.is_none())
        {
            break;
        }
    }
    for (n, client) in crowd.iter().enumerate() {
        assert_eq!(
            client.screen,
            server.text(),
            "seed {seed}: client {n} screen"
        );
        assert_eq!(
            client.confirmed,
            server.text(),
            "seed {seed}: client {n} confirmed"
        );
    }
}

#[test]
fn clients_and_server_end_with_the_same_text() {
    for seed in 1..=300u64 {
        run_convergence(seed * 7919 + 13, 2 + (seed as usize % 3), 60);
    }
}

// --- Checks and limits ---

fn doc(text: &str) -> TextDoc {
    TextDoc::open(text.to_owned(), 0).unwrap()
}

fn resolve(doc: &TextDoc, base: u64, edits: &[TextEdit]) -> Result<Vec<TextEdit>, TextError> {
    doc.resolve(base, edits, &[]).map(|r| r.edits)
}

#[test]
fn an_edit_may_not_cut_a_surrogate_pair() {
    let d = doc("\u{1F600}a");
    assert_eq!(
        resolve(&d, 0, &[edit(1, 0, "x")]),
        Err(TextError::OutOfRange)
    );
    assert_eq!(
        resolve(&d, 0, &[edit(0, 1, "")]),
        Err(TextError::OutOfRange)
    );
    assert_eq!(
        resolve(&d, 0, &[edit(2, 0, "x")]),
        Ok(vec![edit(2, 0, "x")])
    );
    assert_eq!(resolve(&d, 0, &[edit(0, 2, "")]), Ok(vec![edit(0, 2, "")]));
}

#[test]
fn an_edit_may_not_pass_the_text() {
    let d = doc("\u{4E2D}\u{6587}");
    assert_eq!(
        resolve(&d, 0, &[edit(3, 0, "x")]),
        Err(TextError::OutOfRange)
    );
    assert_eq!(
        resolve(&d, 0, &[edit(1, 2, "")]),
        Err(TextError::OutOfRange)
    );
    assert_eq!(
        resolve(&d, 0, &[edit(2, 0, "x")]),
        Ok(vec![edit(2, 0, "x")])
    );
}

#[test]
fn edits_are_in_normal_form() {
    let d = doc("abcdef");
    assert_eq!(resolve(&d, 0, &[]), Err(TextError::BadEdits));
    assert_eq!(resolve(&d, 0, &[edit(1, 0, "")]), Err(TextError::BadEdits));
    // Touching edits are one edit.
    assert_eq!(
        resolve(&d, 0, &[edit(1, 1, "x"), edit(2, 0, "y")]),
        Err(TextError::BadEdits)
    );
    assert_eq!(
        resolve(&d, 0, &[edit(3, 0, "x"), edit(1, 0, "y")]),
        Err(TextError::BadEdits)
    );
    let many: Vec<TextEdit> = (0..1_001).map(|i| edit(i, 0, "x")).collect();
    assert_eq!(resolve(&d, 0, &many), Err(TextError::BadEdits));
}

#[test]
fn inserted_text_has_no_carriage_return_or_nul() {
    let d = doc("abc");
    assert_eq!(
        resolve(&d, 0, &[edit(0, 0, "a\r\nb")]),
        Err(TextError::BadText)
    );
    assert_eq!(
        resolve(&d, 0, &[edit(0, 0, "\u{0}")]),
        Err(TextError::BadText)
    );
    assert_eq!(
        resolve(&d, 0, &[edit(0, 0, "\u{1F600}\n")]),
        Ok(vec![edit(0, 0, "\u{1F600}\n")])
    );
}

#[test]
fn the_text_is_at_most_two_million_units() {
    let d = doc(&"\u{4E2D}".repeat(MAX_UNITS));
    assert_eq!(resolve(&d, 0, &[edit(0, 0, "x")]), Err(TextError::TooLarge));
    assert!(resolve(&d, 0, &[edit(0, 1, "x")]).is_ok());
    // An emoji is two units.
    let d = doc(&"a".repeat(MAX_UNITS - 1));
    assert_eq!(
        resolve(&d, 0, &[edit(0, 0, "\u{1F600}")]),
        Err(TextError::TooLarge)
    );
    assert!(TextDoc::open("a".repeat(MAX_UNITS + 1), 0).is_err());
}

#[test]
fn a_base_seq_the_document_has_not_reached_is_out_of_range() {
    let d = doc("abc");
    assert_eq!(
        resolve(&d, 1, &[edit(0, 0, "x")]),
        Err(TextError::OutOfRange)
    );
}

#[test]
fn a_change_made_before_a_restore_is_a_conflict() {
    let mut d = doc("abc");
    let r = d.resolve(0, &[edit(0, 0, "x")], &[]).unwrap();
    d.commit(r, "one".into(), user("a"));
    d.reset("zzz".to_owned(), 2).unwrap();
    assert_eq!(resolve(&d, 1, &[edit(0, 0, "x")]), Err(TextError::Conflict));
    assert_eq!(resolve(&d, 0, &[edit(0, 0, "x")]), Err(TextError::Conflict));
    assert_eq!(
        resolve(&d, 2, &[edit(0, 0, "x")]),
        Ok(vec![edit(0, 0, "x")])
    );
}

#[test]
fn an_old_change_moves_through_what_it_has_not_seen() {
    let mut d = doc("\u{4E2D}\u{1F600}b");
    let r = d.resolve(0, &[edit(0, 0, "AB")], &[]).unwrap();
    assert_eq!(d.commit(r, "one".into(), user("a")), 1);
    // Made on the text before "AB" went in, at the end.
    let moved = resolve(&d, 0, &[edit(3, 0, "!")]).unwrap();
    assert_eq!(moved, vec![edit(5, 0, "!")]);
    let r = d.resolve(0, &[edit(3, 0, "!")], &[]).unwrap();
    d.commit(r, "two".into(), user("b"));
    assert_eq!(d.text(), "AB\u{4E2D}\u{1F600}!b");
}

#[test]
fn changes_older_than_the_window_come_from_the_caller() {
    let mut d = doc("");
    for n in 0..1_200u64 {
        let at = n;
        let r = d.resolve(n, &[edit(at, 0, "x")], &[]).unwrap();
        d.commit(r, format!("op{n}"), user("a"));
    }
    assert!(d.floor() > 0);
    assert_eq!(resolve(&d, 0, &[edit(0, 0, "y")]), Err(TextError::Conflict));
    // The caller hands over the changes the window no longer holds.
    let older: Vec<crate::protocol::TextChange> = (1..=d.floor())
        .map(|seq| crate::protocol::TextChange {
            seq,
            op_id: format!("op{}", seq - 1),
            by: user("a"),
            op: crate::protocol::TextOp::Edit {
                edits: vec![edit(seq - 1, 0, "x")],
            },
        })
        .collect();
    // The changes it has not seen put text in first, so it lands after them.
    let moved = d.resolve(0, &[edit(0, 0, "y")], &older).unwrap();
    assert_eq!(moved.edits, vec![edit(1_200, 0, "y")]);
    assert!(d.changes_after(0, 10).is_none());
    let (some, more) = d.changes_after(d.floor(), 10).unwrap();
    assert_eq!(some.len(), 10);
    assert!(more);
}

#[test]
fn an_edit_far_behind_is_not_moved() {
    use super::doc::MAX_BEHIND;
    let doc = TextDoc::open("abc".to_owned(), MAX_BEHIND + 5).unwrap();
    assert!(doc.too_far_behind(4));
    assert!(!doc.too_far_behind(5));
    assert!(!doc.too_far_behind(MAX_BEHIND + 5));
    // Above `seq` is another error (`out_of_range`), not this one.
    assert!(!doc.too_far_behind(MAX_BEHIND + 6));
}
