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
//! - *More recorded edits.* On a copy of the document with the file's own
//!   changes accepted, bold is put on the first words of a paragraph, another
//!   paragraph is aligned to the right, a row is inserted into and one
//!   deleted from the first table that has two rows, the first comment (one
//!   is added when the file has none) is answered and its thread resolved.
//!   Tracked, saved and read back, the document must equal what was saved;
//!   accepting everything must equal the same edits made untracked, and
//!   rejecting everything the copy it started from (also after saving).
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
//! file has no paragraph to edit), which of the more recorded edits were made
//! (`char`, `para`, `row`, `reply`, joined with `+`, `-` for none), what was done to a comment (`added`,
//! `added+edited`, or `no-text` when the file has no paragraph to comment on)
//! and where the switch went (`part` of the file, or `new` part).

use aster_ooxml::docx::read;
use aster_ooxml::docx_save::save;
use aster_writer::edit::{
    PageScope, accept_all, add_comment, apply_run_patch, delete_comment, insert_text, page_setup,
    record, reject_all, reply_comment, same_content, set_align, set_cell_shading,
    set_comment_resolved, set_comment_text, set_page_setup, set_table_align,
};
use aster_writer::track::{ChangeInfo, ChangeKind};
use aster_writer::{Align, Annotation, Block, Document, Inline, Path, Pos, Reviewer, RunPatch};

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
    let elements = describe_elements(&table_elements(&bytes));
    if changes.is_empty() && doc.comment_anchors().is_empty() {
        return Ok(format!("0\t{comments}\t-\t{elements}"));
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
        let saved_bytes = saved.clone();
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
        let leftover = table_elements(&saved_bytes);
        if !leftover.is_empty() {
            return Err(format!(
                "{} left in the file after {name}",
                describe_elements(&leftover)
            ));
        }
        if ranges(&back) != ranges(&doc) {
            return Err(format!("comment ranges differ after {name}"));
        }
        did.push(name);
    }
    Ok(format!(
        "{}\t{comments}\t{}\t{elements}",
        changes.len(),
        did.join(",")
    ))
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
                let inside = match &r.annotation {
                    Some(Annotation::Deleted(d)) => format!("{:?}", d.runs),
                    _ => String::new(),
                };
                format!("{:?}{mark}{:?}{inside}", r.kind, r.text)
            })
            .collect();
        format!(
            "{} {:?} props={:?} mark={:?} base={:?}",
            runs.join(" "),
            p.changes,
            p.props,
            p.mark,
            p.base
        )
    };
    for ((pa, a), (pb, b)) in a.paragraphs().into_iter().zip(b.paragraphs()) {
        if !aster_writer::edit::same_blocks(
            &[aster_writer::Block::Paragraph(a.clone())],
            &[aster_writer::Block::Paragraph(b.clone())],
        ) {
            let (x, y) = (describe(a), describe(b));
            // Where the descriptions differ, with the start of the first.
            return format!(
                "{:?} / {:?}: {} (the first starts {:?})",
                pa.steps,
                pb.steps,
                where_texts_differ(&x, &y),
                x.chars().take(60).collect::<String>()
            );
        }
    }
    if a.last_section.page != b.last_section.page
        || a.last_section.margins != b.last_section.margins
        || a.last_section.was.as_ref().filter(|w| !w.rejected)
            != b.last_section.was.as_ref().filter(|w| !w.rejected)
    {
        return format!(
            "the last section: {:?} / {:?}",
            (&a.last_section.margins, &a.last_section.was),
            (&b.last_section.margins, &b.last_section.was)
        );
    }
    for (i, (x, y)) in a.body.blocks.iter().zip(&b.body.blocks).enumerate() {
        let (Some(x), Some(y)) = (x.as_table(), y.as_table()) else {
            if let (Block::Paragraph(x), Block::Paragraph(y)) = (x, y)
                && (x.section != y.section)
            {
                return format!("block {i} section: {:?} / {:?}", x.section, y.section);
            }
            continue;
        };
        if x.columns != y.columns || x.props != y.props || !x.track.same_open(&y.track) {
            return format!(
                "table {i}: {:?} {:?} {:?} / {:?} {:?} {:?}",
                x.columns, x.props, x.track, y.columns, y.props, y.track
            );
        }
        for (r, (p, q)) in x.rows.iter().zip(&y.rows).enumerate() {
            if !p.track.same_open(&q.track) || p.height != q.height {
                return format!("table {i} row {r}: {:?} / {:?}", p.track, q.track);
            }
            for (c, (m, n)) in p.cells.iter().zip(&q.cells).enumerate() {
                if !m.track.same_open(&n.track)
                    || m.shading != n.shading
                    || m.borders != n.borders
                    || m.span != n.span
                    || m.margins != n.margins
                    || m.align != n.align
                {
                    return format!(
                        "table {i} row {r} cell {c}: {:?} {:?} {:?} {:?} {:?} {:?} / {:?} {:?} {:?} {:?} {:?} {:?}",
                        m.borders,
                        m.shading,
                        m.span,
                        m.margins,
                        m.align,
                        m.track,
                        n.borders,
                        n.shading,
                        n.span,
                        n.margins,
                        n.align,
                        n.track
                    );
                }
            }
        }
    }
    let tables = |d: &Document| -> Vec<Vec<(usize, bool, bool)>> {
        d.body
            .blocks
            .iter()
            .filter_map(|b| b.as_table())
            .map(|t| {
                t.rows
                    .iter()
                    .map(|r| (r.cells.len(), r.inserted.is_some(), r.deleted.is_some()))
                    .collect()
            })
            .collect()
    };
    format!(
        "outside the paragraphs ({} / {} of them, {} / {} blocks): tables {:?} / {:?}; threads {:?} / {:?}; notes {}+{} / {}+{}",
        a.paragraphs().len(),
        b.paragraphs().len(),
        a.body.blocks.len(),
        b.body.blocks.len(),
        tables(a),
        tables(b),
        a.threads,
        b.threads,
        a.footnotes.notes.len(),
        a.endnotes.notes.len(),
        b.footnotes.notes.len(),
        b.endnotes.notes.len()
    )
}

/// The first place two texts differ, a few characters each side.
fn where_texts_differ(a: &str, b: &str) -> String {
    let at = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let cut = |s: &str| -> String {
        s.chars()
            .skip(at.saturating_sub(10))
            .take(240)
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

const REPLY_DATE: &str = "2024-07-02T08:00:00Z";

/// The reply and the resolved mark of [`apply_more`], which no rejection
/// takes back. Returns whether there was a comment to answer.
fn reply_and_resolve(doc: &mut Document) -> bool {
    let Some(first) = doc.comments.first().map(|c| c.id) else {
        return false;
    };
    if reply_comment(
        doc,
        first,
        "Check Replier",
        "CR",
        Some(REPLY_DATE),
        "reply & more",
    )
    .is_none()
    {
        return false;
    }
    set_comment_resolved(doc, first, true);
    true
}

/// The edits of the second kind, made the same way tracked (`who`) or not:
/// character formatting, paragraph formatting, a row inserted and one
/// deleted, a reply to the first comment and the thread resolved. Returns
/// which were made.
fn apply_more(doc: &mut Document, who: Option<&Reviewer>, rows: bool) -> Vec<&'static str> {
    let mut done = Vec::new();
    let cands = candidates(doc);
    if let Some((path, text)) = cands.first() {
        let from = Pos::new(path.clone(), 0);
        let to = Pos::new(path.clone(), char_offset(text, 4.min(text.chars().count())));
        let patch = RunPatch {
            bold: Some(true),
            ..RunPatch::default()
        };
        record::format(doc, who, &from, &to, |d| {
            apply_run_patch(d, &from, &to, &patch)
        });
        done.push("char");
    }
    if let Some((path, _)) = cands.get(1) {
        let at = Pos::new(path.clone(), 0);
        record::format(doc, who, &at, &at, |d| set_align(d, &at, &at, Align::Right));
        done.push("para");
    }
    let table = doc.body.blocks.iter().position(|b| {
        rows && b
            .as_table()
            .is_some_and(|t| t.rows.len() >= 2 && t.rows.iter().all(|r| !r.cells.is_empty()))
    });
    if let Some(t) = table {
        let cell = |r: usize| Pos::new(Path::body(t).cell_block(r, 0, 0), 0);
        if doc.paragraph(&cell(0).path).is_some() {
            record::insert_rows(doc, who, &cell(0), &cell(0), false);
            let last = doc.body.blocks[t]
                .as_table()
                .map_or(0, |x| x.rows.len() - 1);
            // A row with a note reference is left: deleting rows without
            // tracking leaves the note behind (not about tracking).
            let has_note = doc.body.blocks[t].as_table().is_some_and(|x| {
                x.rows[last].cells.iter().any(|c| {
                    aster_writer::paragraphs_of(&c.blocks).iter().any(|(_, p)| {
                        p.runs
                            .iter()
                            .any(|r| matches!(r.kind, Inline::Footnote(_) | Inline::Endnote(_)))
                    })
                })
            });
            if !has_note && doc.paragraph(&cell(last).path).is_some() {
                record::delete_rows(doc, who, &cell(last), &cell(last));
                done.push("row");
            }
        }
    }
    if reply_and_resolve(doc) {
        done.push("reply");
    }
    done
}

fn check_more(bytes: &[u8], doc: &Document, keep: Option<&str>) -> Result<String, String> {
    let who = reviewer();
    let mut base = doc.clone();
    accept_all(&mut base);
    // A comment to answer: the file's first, or one made here.
    if base.comments.is_empty()
        && let Some((path, text)) = candidates(&base).into_iter().next()
    {
        let from = Pos::new(path.clone(), 0);
        let to = Pos::new(path, char_offset(&text, 3.min(text.chars().count())));
        add_comment(&mut base, &from, &to, "Check", "CK", None, "to answer");
    }
    // The file the edits are made in is the one with its own changes
    // accepted, saved.
    let prepared = save(bytes.to_vec(), &base).map_err(|e| format!("save prepared: {e}"))?;
    let base = read(prepared.clone()).map_err(|e| format!("reread prepared: {e}"))?;
    // Rows are made as the editing commands make them (a copy of a row,
    // which in a table with conditional formatting is not what a file gives
    // back for the same row). Where the same edits without tracking do not
    // survive saving, the rows are left out: that is not about tracking.
    let mut rows = true;
    let mut plain = base.clone();
    apply_more(&mut plain, None, true);
    let plain_saved = match save(prepared.clone(), &plain) {
        Ok(saved) => saved,
        // A file whose own parts are damaged (a bad checksum) cannot be
        // saved with any edit: refused cleanly, not about this check.
        Err(e) if e.to_string().starts_with("damaged") => return Ok("damaged".into()),
        Err(e) => return Err(format!("save plain: {e}")),
    };
    let plain_back = read(plain_saved).map_err(|e| format!("reread plain: {e}"))?;
    if !same_content(&plain, &plain_back) {
        rows = false;
        plain = base.clone();
        apply_more(&mut plain, None, false);
    }
    let mut tracked = base.clone();
    let mut done = apply_more(&mut tracked, Some(&who), rows);
    if !rows {
        done.push("norow");
    }
    if done.is_empty() {
        return Ok("-".into());
    }
    let saved = save(prepared.clone(), &tracked).map_err(|e| format!("save tracked: {e}"))?;
    if let Some(dir) = keep {
        let _ = std::fs::write(format!("{dir}/recorded-more.docx"), &saved);
    }
    let back = read(saved.clone()).map_err(|e| format!("reread tracked: {e}"))?;
    if !same_content(&tracked, &back) {
        return Err(format!(
            "the tracked document reads back differently: {}",
            first_difference(&tracked, &back)
        ));
    }
    let mut accepted = back.clone();
    accept_all(&mut accepted);
    if !same_content(&accepted, &plain) {
        return Err(format!(
            "accept all differs from the untracked edits: {}",
            first_difference(&accepted, &plain)
        ));
    }
    // Rejecting gives the copy the edits started from, but for the reply and
    // the resolved mark, which are not changes.
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    let mut expected = base.clone();
    reply_and_resolve(&mut expected);
    if !same_content(&rejected, &expected) {
        return Err(format!(
            "reject all differs from the original: {}",
            first_difference(&rejected, &expected)
        ));
    }
    // Saved after resolving: the same documents read back.
    for (copy, name) in [(&accepted, "accepted"), (&rejected, "rejected")] {
        let out = save(saved.clone(), copy).map_err(|e| format!("save {name}: {e}"))?;
        let again = read(out).map_err(|e| format!("reread {name}: {e}"))?;
        if !same_content(&again, copy) {
            return Err(format!(
                "the {name} file reads back differently: {}",
                first_difference(&again, copy)
            ));
        }
    }
    Ok(done.join("+"))
}

/// The elements of tracked changes of tables and sections.
const TABLE_ELEMENTS: [&str; 9] = [
    "cellIns",
    "cellDel",
    "cellMerge",
    "tcPrChange",
    "trPrChange",
    "tblPrChange",
    "tblPrExChange",
    "tblGridChange",
    "sectPrChange",
];

/// How many of each of [`TABLE_ELEMENTS`] the parts of a file have.
fn table_elements(bytes: &[u8]) -> Vec<(&'static str, usize)> {
    let mut counts = vec![0usize; TABLE_ELEMENTS.len()];
    if let Ok(mut package) = aster_ooxml::Package::open(bytes.to_vec()) {
        for name in package.part_names() {
            if !name.ends_with(".xml") {
                continue;
            }
            if let Ok(part) = package.read(&name) {
                let text = String::from_utf8_lossy(&part);
                for (i, element) in TABLE_ELEMENTS.iter().enumerate() {
                    let open = format!("<w:{element}");
                    // The element's name ends at a space, `/` or `>`.
                    counts[i] += text
                        .match_indices(&open)
                        .filter(|(at, _)| {
                            text[at + open.len()..]
                                .chars()
                                .next()
                                .is_some_and(|c| c == ' ' || c == '/' || c == '>')
                        })
                        .count();
                }
            }
        }
    }
    TABLE_ELEMENTS
        .iter()
        .copied()
        .zip(counts)
        .filter(|(_, n)| *n > 0)
        .collect()
}

fn describe_elements(found: &[(&'static str, usize)]) -> String {
    if found.is_empty() {
        return "-".into();
    }
    found
        .iter()
        .map(|(name, n)| format!("{name}={n}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// The edits of the table kind, made the same way tracked or not: a cell
/// shaded and the table centred, the last column taken out of and one put in
/// at the front of the first table with at least two columns, the left margin
/// of the first section widened. Returns which were made.
fn apply_tables(doc: &mut Document, who: Option<&Reviewer>) -> Vec<&'static str> {
    let mut done = Vec::new();
    let table = doc.body.blocks.iter().position(|b| {
        b.as_table().is_some_and(|t| {
            t.columns.len() >= 2 && t.rows.iter().all(|r| r.cells.len() == t.columns.len())
        })
    });
    if let Some(t) = table {
        let cell = |r: usize, c: usize| Pos::new(Path::body(t).cell_block(r, c, 0), 0);
        let columns = doc.body.blocks[t].as_table().map_or(0, |x| x.columns.len());
        if doc.paragraph(&cell(0, 0).path).is_some() {
            record::tracked(doc, who, |d| {
                set_cell_shading(d, &cell(0, 0), &cell(0, 0), Some([255, 0, 0, 255]))
            });
            record::tracked(doc, who, |d| set_table_align(d, &cell(0, 0), Align::Center));
            done.push("shade");
            record::insert_columns(doc, who, &cell(0, 0), &cell(0, 0), true);
            done.push("inscol");
            // The last of the original columns, now one further.
            if columns >= 3 && doc.paragraph(&cell(0, columns).path).is_some() {
                record::delete_columns(doc, who, &cell(0, columns), &cell(0, columns));
                done.push("delcol");
            }
        }
    }
    if let Some(mut setup) = page_setup(doc, 0) {
        setup.margins.left += 120;
        let changed = record::tracked(doc, who, |d| {
            matches!(set_page_setup(d, PageScope::Section(0), &setup), Ok(true))
        });
        if changed {
            done.push("page");
        }
    }
    done
}

/// Edits made the same way tracked (`Some`) or not (`None`); which were made.
type Apply = fn(&mut Document, Option<&Reviewer>) -> Vec<&'static str>;

fn check_tables(bytes: &[u8], doc: &Document, keep: Option<&str>) -> Result<String, String> {
    check_edits(bytes, doc, keep, apply_tables, "tables", false)
}

/// Edits recorded, saved, read back, accepted and rejected: accepting is the
/// untracked edits, rejecting the original; after resolving no record is
/// left (with `revisions`, no `w:ins` or `w:del` more than the file had).
fn check_edits(
    bytes: &[u8],
    doc: &Document,
    keep: Option<&str>,
    apply: Apply,
    file: &str,
    revisions: bool,
) -> Result<String, String> {
    let who = reviewer();
    let mut base = doc.clone();
    accept_all(&mut base);
    let prepared = save(bytes.to_vec(), &base).map_err(|e| format!("save prepared: {e}"))?;
    let base = read(prepared.clone()).map_err(|e| format!("reread prepared: {e}"))?;
    let mut plain = base.clone();
    apply(&mut plain, None);
    let plain_saved = match save(prepared.clone(), &plain) {
        Ok(saved) => saved,
        Err(e) if e.to_string().starts_with("damaged") => return Ok("damaged".into()),
        Err(e) => return Err(format!("save plain: {e}")),
    };
    let plain_back = read(plain_saved).map_err(|e| format!("reread plain: {e}"))?;
    if !same_content(&plain, &plain_back) {
        // The same edits without tracking do not survive saving: not about
        // tracking.
        return Ok("plain-unsaved".into());
    }
    let mut tracked = base.clone();
    let done = apply(&mut tracked, Some(&who));
    if done.is_empty() {
        return Ok("-".into());
    }
    let saved = save(prepared.clone(), &tracked).map_err(|e| format!("save tracked: {e}"))?;
    if let Some(dir) = keep {
        let _ = std::fs::write(format!("{dir}/recorded-{file}.docx"), &saved);
    }
    let back = read(saved.clone()).map_err(|e| format!("reread tracked: {e}"))?;
    if !same_content(&tracked, &back) {
        return Err(format!(
            "the tracked document reads back differently: {}",
            first_difference(&tracked, &back)
        ));
    }
    let mut accepted = back.clone();
    accept_all(&mut accepted);
    if !same_content(&accepted, &plain) {
        return Err(format!(
            "accept all differs from the untracked edits: {}",
            first_difference(&accepted, &plain)
        ));
    }
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    if !same_content(&rejected, &base) {
        return Err(format!(
            "reject all differs from the original: {}",
            first_difference(&rejected, &base)
        ));
    }
    for (copy, name) in [(&accepted, "accepted"), (&rejected, "rejected")] {
        let out = save(saved.clone(), copy).map_err(|e| format!("save {name}: {e}"))?;
        let left = table_elements(&out);
        if !left.is_empty() {
            return Err(format!("{} left after {name}", describe_elements(&left)));
        }
        if revisions && revision_marks(&out) > revision_marks(&prepared) {
            return Err(format!("w:ins or w:del left after {name}"));
        }
        let again = read(out.clone()).map_err(|e| format!("reread {name}: {e}"))?;
        if !same_content(&again, copy) {
            return Err(format!(
                "the {name} file reads back differently: {}",
                first_difference(&again, copy)
            ));
        }
        // Saved over itself: nothing changes.
        let twice = save(out.clone(), &again).map_err(|e| format!("save {name} again: {e}"))?;
        if main_part(&twice) != main_part(&out) {
            return Err(format!("saving the {name} file again changed it"));
        }
    }
    Ok(done.join("+"))
}

/// How many insertion and deletion records the main part has.
fn revision_marks(bytes: &[u8]) -> usize {
    let Some(part) = main_part(bytes) else {
        return 0;
    };
    let text = String::from_utf8_lossy(&part);
    [
        "<w:ins ",
        "<w:ins>",
        "<w:ins/",
        "<w:del ",
        "<w:del>",
        "<w:del/",
        "<w:delText",
    ]
    .iter()
    .map(|m| text.matches(m).count())
    .sum()
}

/// The edits of the structure kind, made the same way tracked or not: the
/// first two cells of the first row of the first plain table merged and the
/// last cell of its last row split in two, the first floating object taken
/// out, a section break and a table put in. Whether an edit that tracking
/// would refuse is made is decided with a reviewer in both runs, so that the
/// tracked and the untracked run make the same edits.
fn apply_structure(doc: &mut Document, who: Option<&Reviewer>) -> Vec<&'static str> {
    let guard = reviewer();
    let guard = Some(&guard);
    let mut done = Vec::new();
    let table = doc.body.blocks.iter().position(|b| {
        b.as_table().is_some_and(|t| {
            t.columns.len() >= 2
                && t.rows.iter().all(|r| {
                    r.cells.len() == t.columns.len() && r.cells.iter().all(|c| c.span == 1)
                })
        })
    });
    if let Some(t) = table {
        let cell = |r: usize, c: usize| Pos::new(Path::body(t).cell_block(r, c, 0), 0);
        let (rows, columns) = doc.body.blocks[t]
            .as_table()
            .map_or((0, 0), |x| (x.rows.len(), x.columns.len()));
        if doc.paragraph(&cell(0, 0).path).is_some()
            && doc.paragraph(&cell(0, 1).path).is_some()
            && record::can_merge_cells(doc, guard, &cell(0, 0), &cell(0, 1))
        {
            record::merge_cells(doc, who, &cell(0, 0), &cell(0, 1));
            done.push("merge");
        }
        let last = cell(rows - 1, columns - 1);
        if rows >= 2
            && doc.paragraph(&last.path).is_some()
            && record::can_split_cell(doc, guard, &last, 2, 1)
        {
            record::split_cell(doc, who, &last, 2, 1);
            done.push("split");
        }
    }
    // The first floating object in a paragraph of the body.
    let object = doc.paragraphs().into_iter().find_map(|(path, p)| {
        if !path.story.is_body() || path.steps.len() != 1 {
            return None;
        }
        let mut at = 0;
        for run in &p.runs {
            if let Inline::Drawing(d) = &run.kind
                && d.float.is_some()
            {
                return Some((path, at, at + run.text.len()));
            }
            at += run.text.len();
        }
        None
    });
    if let Some((path, a, b)) = object
        && b > a
    {
        record::delete(doc, who, &Pos::new(path.clone(), a), &Pos::new(path, b));
        done.push("object");
    }
    let section = candidates(doc)
        .into_iter()
        .find(|(_, text)| text.chars().count() >= 2);
    if let Some((path, text)) = section {
        let at = Pos::new(path, char_offset(&text, 1));
        if record::can_insert_section_break(doc, &at)
            && record::insert_section_break(doc, who, &at, aster_writer::SectionStart::Continuous)
                .is_some()
        {
            done.push("section");
        }
    }
    let paragraph = candidates(doc).into_iter().next_back();
    if let Some((path, text)) = paragraph {
        let at = Pos::new(path, char_offset(&text, text.chars().count() / 2));
        let caret = record::insert_table(doc, who, &at, 2, 2, 6000);
        if caret != at {
            done.push("table");
        }
    }
    done
}

fn check_structure(bytes: &[u8], doc: &Document, keep: Option<&str>) -> Result<String, String> {
    check_edits(bytes, doc, keep, apply_structure, "structure", true)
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
    let more = check_more(&bytes, &doc, keep).map_err(|e| format!("more: {e}"))?;
    let tables = check_tables(&bytes, &doc, keep).map_err(|e| format!("tables: {e}"))?;
    let structure = check_structure(&bytes, &doc, keep).map_err(|e| format!("structure: {e}"))?;
    let comments = check_comments(&bytes, &doc, keep).map_err(|e| format!("comment: {e}"))?;
    let switch = check_switch(&bytes, &doc).map_err(|e| format!("switch: {e}"))?;
    Ok(format!(
        "{recorded}\t{more}\t{tables}\t{structure}\t{comments}\t{switch}"
    ))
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
