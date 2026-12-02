//! Check tracked changes and comments through editing and saving, for a
//! folder of real files.
//!
//! `cargo run -p aster-ooxml --example track_check -- file.docx`
//!
//! Prints one tab-separated line: `ok` or `failed` and why, the changes the
//! file has, its comments, and what was checked. A file without changes and
//! comments prints `ok` with zeros and nothing else is done. For one with
//! some, a character is typed into a paragraph that has a change (or a
//! comment mark) and the file saved: it must read back with the same
//! changes and comment ranges, the comments part must be the file's own,
//! and the text must be the old text with the character in it. Then every
//! change is accepted, and in another copy rejected, and each is saved and
//! read back: nothing must be left, and the text must be what accepting or
//! rejecting gives.
//!
//! With a directory as the second argument the saved files are written
//! there (`typed.docx`, `accepted.docx`, `rejected.docx`).
//!
//! With `--record` as the second argument (and an optional directory as the
//! third) every file is checked for writing review data, whether it has any
//! or not:
//!
//! - *Recorded edits.* A character string is typed into a paragraph, text
//!   deleted from another, a third split and a fourth joined to the one
//!   before, with change tracking on. The file saved and read back must be
//!   the document that was saved; accepting everything must give the text
//!   the same edits make without tracking (and with the file's own changes
//!   accepted); rejecting everything must give the text of the original with
//!   the file's own changes rejected; saving the result again must leave the
//!   main part byte for byte; resolving everything and saving must read back
//!   as it was.
//! - *Comments.* A comment is added to the first words of a paragraph, saved
//!   and read back (text, range, the text of the document unchanged, the
//!   comments the file had still in the part byte for byte). Deleted again
//!   before saving, the main part must equal the file's own and the set of
//!   parts must be the same; deleted after a save, nothing of it may be left
//!   and the rest must be as it was. If the file has a plain comment, its text
//!   is changed and the others must be unchanged.
//! - *The switch.* Change tracking is flipped and saved: it must read back
//!   flipped with the main part byte for byte; flipped back, a settings part
//!   the file had must be byte for byte again.
//!
//! The line is `ok`, the changes recorded over the edits made (`-` when the
//! file has no paragraph to edit), what was done to a comment (`added`,
//! `added+edited`, or `no-text` when the file has no paragraph to comment on)
//! and where the switch went (`part` of the file, or `new` part).

use aster_ooxml::docx::read;
use aster_ooxml::docx_save::save;
use aster_writer::edit::{
    accept_all, add_comment, delete_comment, insert_text, record, reject_all, same_content,
    set_comment_text,
};
use aster_writer::track::{ChangeInfo, ChangeKind};
use aster_writer::{Annotation, Document, Inline, Path, Pos, Reviewer};

/// What identifies a change: its kind, who and when.
fn summary(changes: &[ChangeInfo]) -> Vec<String> {
    let mut out: Vec<String> = changes
        .iter()
        .map(|c| format!("{:?} {:?} {:?}", c.kind, c.author, c.date))
        .collect();
    out.sort();
    out
}

fn ranges(doc: &Document) -> Vec<(i64, bool)> {
    let mut out: Vec<(i64, bool)> = doc
        .comment_anchors()
        .iter()
        .map(|a| (a.id, a.start == a.end))
        .collect();
    out.sort();
    out
}

fn comments_part(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut package = aster_ooxml::Package::open(bytes.to_vec()).ok()?;
    package.read("word/comments.xml").ok()
}

/// A place in the paragraph of the first change (or comment mark) to type at:
/// at the start of its text, which is next to whatever else it has.
fn place(doc: &Document) -> Option<Pos> {
    for (path, p) in doc.paragraphs() {
        let marked = !p.changes.is_none()
            || p.runs.iter().any(|r| {
                matches!(
                    r.annotation,
                    Some(
                        Annotation::Inserted(_)
                            | Annotation::Deleted(_)
                            | Annotation::CommentStart(_)
                            | Annotation::CommentEnd(_)
                    )
                )
            });
        if marked && !p.is_empty() {
            let text = p.text();
            // After the first character, if there is one: inside whatever
            // run it is in.
            let at = text
                .chars()
                .next()
                .filter(|c| *c != '\u{FFFC}')
                .map_or(0, char::len_utf8);
            return Some(Pos::new(path, at));
        }
    }
    None
}

fn check(bytes: Vec<u8>, keep: Option<&str>) -> Result<String, String> {
    let write = |name: &str, bytes: &[u8]| {
        if let Some(dir) = keep {
            let _ = std::fs::write(format!("{dir}/{name}.docx"), bytes);
        }
    };
    let doc = read(bytes.clone()).map_err(|e| format!("unreadable: {e}"))?;
    let changes = doc.changes();
    let comments = doc.comments.len();
    if changes.is_empty() && doc.comment_anchors().is_empty() {
        return Ok(format!("0\t{comments}\t-"));
    }
    let mut did = Vec::new();
    // Type next to a change.
    if let Some(at) = place(&doc) {
        let mut edited = doc.clone();
        insert_text(&mut edited, &at, "#", None);
        let saved = save(bytes.clone(), &edited).map_err(|e| format!("save: {e}"))?;
        write("typed", &saved);
        let back = read(saved.clone()).map_err(|e| format!("reread: {e}"))?;
        if summary(&back.changes()) != summary(&changes) {
            return Err(format!(
                "changes differ after typing: {} then {}",
                changes.len(),
                back.changes().len()
            ));
        }
        if ranges(&back) != ranges(&doc) {
            return Err("comment ranges differ after typing".into());
        }
        if back.comments != doc.comments {
            return Err("comments differ after typing".into());
        }
        if comments_part(&saved) != comments_part(&bytes) {
            return Err("the comments part changed".into());
        }
        let mut expected = doc.plain_text();
        let mut offset = 0;
        for (path, p) in doc.paragraphs() {
            if path == at.path {
                break;
            }
            offset += p.text().len() + 1;
        }
        expected.insert(offset + at.offset, '#');
        if back.plain_text() != expected {
            return Err("the text differs after typing".into());
        }
        did.push("typed");
    }
    // Accept, and reject, everything.
    for (accept, name) in [(true, "accepted"), (false, "rejected")] {
        let mut edited = doc.clone();
        if accept {
            accept_all(&mut edited);
        } else {
            reject_all(&mut edited);
        }
        let saved = save(bytes.clone(), &edited).map_err(|e| format!("save {name}: {e}"))?;
        write(name, &saved);
        let back = read(saved).map_err(|e| format!("reread {name}: {e}"))?;
        // Formatting changes cannot be rejected and stay.
        let left: Vec<_> = back
            .changes()
            .into_iter()
            .filter(|c| accept || c.kind != ChangeKind::Formatting)
            .collect();
        if !left.is_empty() {
            return Err(format!(
                "{} changes left after {name}: {:?} at {:?}",
                left.len(),
                left[0].kind,
                left[0].start
            ));
        }
        if back.plain_text() != edited.plain_text() {
            return Err(format!("the text differs after {name}"));
        }
        if ranges(&back) != ranges(&doc) {
            return Err(format!("comment ranges differ after {name}"));
        }
        did.push(name);
    }
    Ok(format!("{}\t{comments}\t{}", changes.len(), did.join(",")))
}

// ---------------------------------------------------------------------------
// `--record`: recording changes, comments and the switch, on any file
// ---------------------------------------------------------------------------

fn reviewer() -> Reviewer {
    Reviewer::new("Check Reviewer", Some("2024-07-01T12:00:00Z"))
}

/// The paragraphs of the body (not in tables) that have only plain text:
/// their path and text.
fn candidates(doc: &Document) -> Vec<(Path, String)> {
    doc.paragraphs()
        .into_iter()
        .filter(|(path, p)| {
            path.story.is_body()
                && path.steps.len() == 1
                && p.props.list.is_none()
                && p.runs
                    .iter()
                    .all(|r| matches!(r.kind, Inline::Text | Inline::Tab | Inline::Marker))
                && !p.text().is_empty()
        })
        .map(|(path, p)| (path, p.text()))
        .collect()
}

/// The byte offset of the `n`th character (the end of the text if it has
/// fewer).
fn char_offset(text: &str, n: usize) -> usize {
    text.char_indices().nth(n).map_or(text.len(), |(i, _)| i)
}

/// The edits every file gets: the places in `doc`, found from the original,
/// as (kind, path, text of the paragraph).
fn plan(doc: &Document) -> Vec<(&'static str, Path, String)> {
    let cands = candidates(doc);
    let mut out = Vec::new();
    let mut last = None::<usize>;
    let mut pick = |gap: usize, previous_paragraph: bool| -> Option<(Path, String)> {
        cands
            .iter()
            .find(|(path, _)| {
                let top = path.top();
                last.is_none_or(|l| top > l + gap)
                    && (!previous_paragraph
                        || (top > 0 && doc.paragraph(&Path::body(top - 1)).is_some()))
            })
            .cloned()
            .inspect(|(path, _)| last = Some(path.top()))
    };
    for (kind, gap, prev) in [
        ("type", 0, false),
        ("delete", 1, false),
        ("split", 1, false),
        ("join", 2, true),
    ] {
        if let Some((path, text)) = pick(gap, prev) {
            out.push((kind, path, text));
        }
    }
    out
}

/// Make the planned edits, from the last to the first so that the places
/// stay good; `who` is the reviewer to record them for, or `None`.
fn apply_plan(doc: &mut Document, plan: &[(&'static str, Path, String)], who: Option<&Reviewer>) {
    for (kind, path, text) in plan.iter().rev() {
        let at = |n: usize| Pos::new(path.clone(), char_offset(text, n));
        let chars = text.chars().count();
        match *kind {
            "type" => {
                record::insert_text(doc, who, &at(3.min(chars)), "TRACKED edit", None);
            }
            "delete" => {
                record::delete(doc, who, &at(1.min(chars - 1)), &at(5.min(chars)));
            }
            "split" => {
                record::split_paragraph(doc, who, &at(chars / 2));
            }
            "join" => {
                record::delete_backward(doc, who, &at(0));
            }
            _ => {}
        }
    }
}

/// Where two documents first differ, for the message of a failure.
fn first_difference(a: &Document, b: &Document) -> String {
    let describe = |p: &aster_writer::Paragraph| {
        let runs: Vec<String> = p
            .runs
            .iter()
            .map(|r| {
                let mark = match &r.annotation {
                    Some(Annotation::Inserted(_)) => "ins",
                    Some(Annotation::Deleted(_)) => "del",
                    Some(_) => "cmt",
                    None => "",
                };
                format!("{:?}{mark}{:?}", r.kind, r.text)
            })
            .collect();
        format!("{} {:?}", runs.join(" "), p.changes)
    };
    for ((pa, a), (pb, b)) in a.paragraphs().into_iter().zip(b.paragraphs()) {
        if !aster_writer::edit::same_blocks(
            &[aster_writer::Block::Paragraph(a.clone())],
            &[aster_writer::Block::Paragraph(b.clone())],
        ) {
            return format!(
                "{:?}: {} / {:?}: {}",
                pa.steps,
                describe(a),
                pb.steps,
                describe(b)
            );
        }
    }
    "outside the paragraphs".into()
}

/// The first place two texts differ, a few characters each side.
fn where_texts_differ(a: &str, b: &str) -> String {
    let at = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let cut = |s: &str| -> String {
        s.chars()
            .skip(at.saturating_sub(10))
            .take(30)
            .collect::<String>()
            .escape_debug()
            .to_string()
    };
    format!("at {at}: {:?} / {:?}", cut(a), cut(b))
}

fn text_of(doc: &Document, accept: bool) -> String {
    let mut copy = doc.clone();
    if accept {
        accept_all(&mut copy);
    } else {
        reject_all(&mut copy);
    }
    copy.plain_text()
}

fn main_part(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut package = aster_ooxml::Package::open(bytes.to_vec()).ok()?;
    let main = package.expect(aster_ooxml::package::Kind::Docx).ok()?;
    package.read(&main).ok()
}

fn part_names(bytes: &[u8]) -> Vec<String> {
    aster_ooxml::Package::open(bytes.to_vec())
        .map(|p| {
            let mut names = p.part_names();
            names.sort();
            names
        })
        .unwrap_or_default()
}

fn settings_part(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut package = aster_ooxml::Package::open(bytes.to_vec()).ok()?;
    package.read("word/settings.xml").ok()
}

/// Recorded edits: the same edits tracked and untracked, accepted and
/// rejected.
fn check_recorded(bytes: &[u8], doc: &Document, keep: Option<&str>) -> Result<String, String> {
    let steps = plan(doc);
    if steps.is_empty() {
        return Ok("-".into());
    }
    let who = reviewer();
    let mut tracked = doc.clone();
    apply_plan(&mut tracked, &steps, Some(&who));
    let mut plain = doc.clone();
    apply_plan(&mut plain, &steps, None);
    let saved = save(bytes.to_vec(), &tracked).map_err(|e| format!("save tracked: {e}"))?;
    if let Some(dir) = keep {
        let _ = std::fs::write(format!("{dir}/recorded.docx"), &saved);
    }
    let back = read(saved.clone()).map_err(|e| format!("reread tracked: {e}"))?;
    if !same_content(&tracked, &back) {
        return Err(format!(
            "the tracked document reads back differently: {}",
            first_difference(&tracked, &back)
        ));
    }
    // Accepting everything is what the same edits without tracking give,
    // with the file's own changes accepted.
    let accepted = text_of(&back, true);
    let expected = text_of(&plain, true);
    if accepted != expected {
        return Err(format!(
            "accept all differs from the untracked edits: {}",
            where_texts_differ(&accepted, &expected)
        ));
    }
    // Rejecting everything is the file with its own changes rejected.
    let (rejected, original) = (text_of(&back, false), text_of(doc, false));
    if rejected != original {
        return Err(format!(
            "reject all differs from the original: {}",
            where_texts_differ(&rejected, &original)
        ));
    }
    // Saved again with nothing changed: the same bytes.
    let again = save(saved.clone(), &back).map_err(|e| format!("save again: {e}"))?;
    if main_part(&again) != main_part(&saved) {
        return Err("a second save changed the main part".into());
    }
    // Accepting and rejecting in the saved file leaves clean files.
    for accept in [true, false] {
        let mut copy = back.clone();
        if accept {
            accept_all(&mut copy);
        } else {
            reject_all(&mut copy);
        }
        let out = save(saved.clone(), &copy).map_err(|e| format!("save resolved: {e}"))?;
        let again = read(out).map_err(|e| format!("reread resolved: {e}"))?;
        if again.plain_text() != copy.plain_text() {
            return Err("resolved file reads differently".into());
        }
    }
    Ok(format!(
        "{}c/{}",
        back.changes().len().saturating_sub(doc.changes().len()),
        steps.len()
    ))
}

/// A comment added and taken away again.
fn check_comments(bytes: &[u8], doc: &Document, keep: Option<&str>) -> Result<String, String> {
    let Some((path, text)) = candidates(doc).into_iter().next() else {
        return Ok("no-text".into());
    };
    let from = Pos::new(path.clone(), 0);
    let to = Pos::new(path, char_offset(&text, 5.min(text.chars().count())));
    let mut with = doc.clone();
    let id = add_comment(
        &mut with,
        &from,
        &to,
        "Check",
        "CK",
        Some("2024-07-01T12:00:00Z"),
        "a note & more",
    )
    .ok_or("no comment was made")?;
    let saved = save(bytes.to_vec(), &with).map_err(|e| format!("save comment: {e}"))?;
    if let Some(dir) = keep {
        let _ = std::fs::write(format!("{dir}/commented.docx"), &saved);
    }
    let back = read(saved.clone()).map_err(|e| format!("reread comment: {e}"))?;
    let found = back
        .comment(id)
        .ok_or("the comment is not in the saved file")?;
    if found.text() != "a note & more" {
        return Err("the comment's text came back different".into());
    }
    if !back
        .comment_anchors()
        .iter()
        .any(|a| a.id == id && a.start != a.end)
    {
        return Err("the comment's range came back different".into());
    }
    if back.plain_text() != doc.plain_text() {
        return Err("a comment changed the text".into());
    }
    // The comments the file had are still in the part byte for byte.
    if let Some(old) = comments_part(bytes) {
        let new = comments_part(&saved).ok_or("the comments part is gone")?;
        let old = String::from_utf8_lossy(&old).into_owned();
        let new = String::from_utf8_lossy(&new).into_owned();
        for span in aster_ooxml::xml_edit::find_all(&old, "comment") {
            let element = &old[span.start..span.end];
            if !new.contains(element) {
                return Err("a comment the file had was rewritten".into());
            }
        }
    }
    // Deleted again before saving: the main part is the file's own, and no
    // part is added.
    let mut gone = with.clone();
    if !delete_comment(&mut gone, id) {
        return Err("the comment could not be deleted".into());
    }
    let resaved = save(bytes.to_vec(), &gone).map_err(|e| format!("save deleted: {e}"))?;
    if main_part(&resaved) != main_part(bytes) {
        return Err("add then delete changed the main part".into());
    }
    if part_names(&resaved) != part_names(bytes) {
        return Err("add then delete changed the parts".into());
    }
    // Deleted after a save: no trace of it, the rest as it was.
    let mut later = back.clone();
    if !delete_comment(&mut later, id) {
        return Err("the saved comment could not be deleted".into());
    }
    let out = save(saved, &later).map_err(|e| format!("save deleted later: {e}"))?;
    let after = read(out).map_err(|e| format!("reread deleted later: {e}"))?;
    if after.comment(id).is_some() || after.comment_anchors().iter().any(|a| a.id == id) {
        return Err("the deleted comment is still there".into());
    }
    if after.plain_text() != doc.plain_text() || after.comments.len() != doc.comments.len() {
        return Err("deleting a comment changed something else".into());
    }
    // Changing the text of one the file had.
    let mut note = "added";
    if let Some(first) = doc.comments.iter().find(|c| !c.rich) {
        let mut changed = doc.clone();
        if !set_comment_text(&mut changed, first.id, "changed text") {
            return Err("an existing comment could not be changed".into());
        }
        let out = save(bytes.to_vec(), &changed).map_err(|e| format!("save changed: {e}"))?;
        let after = read(out).map_err(|e| format!("reread changed: {e}"))?;
        if after.comment(first.id).map(|c| c.text()) != Some("changed text".to_owned()) {
            return Err("the changed comment came back different".into());
        }
        for other in doc.comments.iter().filter(|c| c.id != first.id) {
            if after.comment(other.id) != Some(other) {
                return Err("changing one comment changed another".into());
            }
        }
        note = "added+edited";
    }
    Ok(note.into())
}

/// The switch of change tracking.
fn check_switch(bytes: &[u8], doc: &Document) -> Result<String, String> {
    let original = settings_part(bytes);
    let mut flipped = doc.clone();
    flipped.settings.track_changes = !doc.settings.track_changes;
    let saved = save(bytes.to_vec(), &flipped).map_err(|e| format!("save switch: {e}"))?;
    let back = read(saved.clone()).map_err(|e| format!("reread switch: {e}"))?;
    if back.settings.track_changes != flipped.settings.track_changes {
        return Err("the switch came back different".into());
    }
    if main_part(&saved) != main_part(bytes) {
        return Err("the switch changed the main part".into());
    }
    // Flipped back: the settings part is the file's own (when it had one).
    let mut again = back;
    again.settings.track_changes = doc.settings.track_changes;
    let restored = save(saved, &again).map_err(|e| format!("save switch back: {e}"))?;
    // The part is the file's own, except that the element may have moved to
    // its place in the schema's order.
    if let Some(original) = &original {
        let now = settings_part(&restored).unwrap_or_default();
        let plain = |bytes: &[u8]| {
            String::from_utf8_lossy(bytes)
                .replace("<w:trackRevisions/>", "")
                .replace("<w:trackRevisions w:val=\"1\"/>", "")
        };
        let had_it = String::from_utf8_lossy(original).contains("<w:trackRevisions");
        if plain(&now) != plain(original)
            || String::from_utf8_lossy(&now).contains("<w:trackRevisions") != had_it
        {
            return Err("switching back did not restore the settings part".into());
        }
    }
    Ok(if original.is_some() { "part" } else { "new" }.into())
}

fn check_review(bytes: Vec<u8>, keep: Option<&str>) -> Result<String, String> {
    let doc = read(bytes.clone()).map_err(|e| format!("unreadable: {e}"))?;
    let recorded = check_recorded(&bytes, &doc, keep).map_err(|e| format!("record: {e}"))?;
    let comments = check_comments(&bytes, &doc, keep).map_err(|e| format!("comment: {e}"))?;
    let switch = check_switch(&bytes, &doc).map_err(|e| format!("switch: {e}"))?;
    Ok(format!("{recorded}\t{comments}\t{switch}"))
}

fn main() {
    let file = std::env::args().nth(1).expect("a .docx file");
    let bytes = std::fs::read(&file).expect("read the file");
    if std::env::args().nth(2).as_deref() == Some("--record") {
        match check_review(bytes, std::env::args().nth(3).as_deref()) {
            Ok(line) => println!("ok\t{line}"),
            Err(why) => println!("failed\t{why}"),
        }
        return;
    }
    match check(bytes, std::env::args().nth(2).as_deref()) {
        Ok(line) => println!("ok\t{line}"),
        Err(why) => println!("failed\t{why}"),
    }
}
