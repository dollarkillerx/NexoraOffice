//! Writing recorded formatting changes, table rows and pictures, replies and
//! resolved threads of comments, and comments in notes and text boxes.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::io::{Cursor, Read};

use aster_ooxml::Docx;
use aster_ooxml::FormatCodec;
use aster_ooxml::docx_save::save;
use aster_writer::edit::{self, *};
use aster_writer::{Align, Document, Path, Pos, Reviewer, RunPatch};

const BODY: &str = concat!(
    "<w:p><w:r><w:t xml:space=\"preserve\">one two three</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>second paragraph</w:t></w:r></w:p>",
    "<w:p><w:r><w:t>last</w:t></w:r></w:p>",
);

fn read(bytes: &[u8]) -> Document {
    Docx.read(bytes.to_vec()).unwrap()
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn main_xml(bytes: &[u8]) -> String {
    part(bytes, "word/document.xml")
}

fn at(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn ann() -> Reviewer {
    Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"))
}

fn bob() -> Reviewer {
    Reviewer::new("Bob", Some("2024-05-02T10:00:00Z"))
}

fn round_trip(bytes: &[u8], doc: &Document) -> (Vec<u8>, Document) {
    let saved = save(bytes.to_vec(), doc).unwrap();
    let back = read(&saved);
    assert!(
        same_content(doc, &back),
        "the saved file reads back differently:\n{}",
        main_xml(&saved)
    );
    (saved, back)
}

fn bold() -> RunPatch {
    RunPatch {
        bold: Some(true),
        ..RunPatch::default()
    }
}

fn italic() -> RunPatch {
    RunPatch {
        italic: Some(true),
        ..RunPatch::default()
    }
}

fn format_runs(d: &mut Document, who: &Reviewer, from: &Pos, to: &Pos, patch: &RunPatch) {
    record::format(d, Some(who), from, to, |d| {
        apply_run_patch(d, from, to, patch)
    });
}

fn file() -> Vec<u8> {
    docx_doc::doc(BODY).bytes()
}

// ---------------------------------------------------------------------------
// Formatting changes
// ---------------------------------------------------------------------------

#[test]
fn recorded_character_and_paragraph_formatting_is_written_and_read_back() {
    let bytes = file();
    let original = read(&bytes);
    let mut doc = original.clone();
    let who = ann();
    format_runs(&mut doc, &who, &at(0, 0), &at(0, 3), &bold());
    record::format(&mut doc, Some(&who), &at(2, 0), &at(2, 0), |d| {
        set_align(d, &at(2, 0), &at(2, 0), Align::Right);
    });
    let (saved, back) = round_trip(&bytes, &doc);
    let xml = main_xml(&saved);
    assert!(
        xml.contains("<w:rPr><w:b/><w:rPrChange w:id=\"1\" w:author=\"Ann\" w:date=\"2024-05-01T09:30:00Z\"><w:rPr/></w:rPrChange></w:rPr>"),
        "{xml}"
    );
    assert!(
        xml.contains("<w:pPrChange w:id=\"2\" w:author=\"Ann\" w:date=\"2024-05-01T09:30:00Z\"><w:pPr/></w:pPrChange>"),
        "{xml}"
    );
    assert!(xml.contains("<w:jc w:val=\"right\"/>"), "{xml}");
    assert_eq!(back.changes().len(), 2);
    // The changes are Ann's, with her date.
    assert!(
        back.changes()
            .iter()
            .all(|c| c.author.as_deref() == Some("Ann"))
    );

    // Accepting gives what the same edits give untracked; rejecting
    // gives the original, also after saving.
    let mut plain = original.clone();
    apply_run_patch(&mut plain, &at(0, 0), &at(0, 3), &bold());
    set_align(&mut plain, &at(2, 0), &at(2, 0), Align::Right);
    let mut accepted = back.clone();
    assert_eq!(accept_all(&mut accepted), 2);
    assert!(same_content(&accepted, &plain));
    let resaved = save(saved.clone(), &accepted).unwrap();
    assert!(
        !main_xml(&resaved).contains("Change"),
        "{}",
        main_xml(&resaved)
    );
    assert!(same_content(&read(&resaved), &plain));
    let mut rejected = back.clone();
    assert_eq!(reject_all(&mut rejected), 2);
    assert!(same_content(&rejected, &original));
    let resaved = save(saved.clone(), &rejected).unwrap();
    assert!(
        !main_xml(&resaved).contains("Change"),
        "{}",
        main_xml(&resaved)
    );
    assert!(same_content(&read(&resaved), &original));
    // Saving what was read gives the same bytes again.
    assert_eq!(main_xml(&save(saved.clone(), &back).unwrap()), xml);
}

#[test]
fn a_second_change_by_the_same_reviewer_keeps_the_first_record() {
    let bytes = file();
    let original = read(&bytes);
    let mut doc = original.clone();
    let who = ann();
    format_runs(&mut doc, &who, &at(0, 0), &at(0, 3), &bold());
    let (saved, back) = round_trip(&bytes, &doc);
    // Italic on top of the bold, in the file just read.
    let mut doc = back.clone();
    format_runs(&mut doc, &who, &at(0, 0), &at(0, 3), &italic());
    let (saved, back) = round_trip(&saved, &doc);
    let xml = main_xml(&saved);
    assert_eq!(xml.matches("<w:rPrChange").count(), 1, "{xml}");
    assert!(xml.contains("<w:rPrChange w:id=\"1\""), "{xml}");
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    // Another reviewer replaces the record.
    let mut doc = back.clone();
    format_runs(&mut doc, &bob(), &at(0, 0), &at(0, 3), &bold());
    let _ = doc;
    let mut doc = back;
    format_runs(
        &mut doc,
        &bob(),
        &at(0, 0),
        &at(0, 3),
        &RunPatch {
            size: Some(20.0),
            ..RunPatch::default()
        },
    );
    let (saved, _) = round_trip(&saved, &doc);
    let xml = main_xml(&saved);
    assert_eq!(xml.matches("<w:rPrChange").count(), 1, "{xml}");
    assert!(xml.contains("w:author=\"Bob\""), "{xml}");
    assert!(!xml.contains("w:author=\"Ann\""), "{xml}");
}

#[test]
fn formatting_text_inserted_while_tracking_is_not_written_as_a_change() {
    let bytes = file();
    let mut doc = read(&bytes);
    let who = ann();
    let end = record::insert_text(&mut doc, Some(&who), &at(2, 4), " more", None);
    format_runs(&mut doc, &who, &at(2, 4), &end, &bold());
    let (saved, _) = round_trip(&bytes, &doc);
    assert!(!main_xml(&saved).contains("Change"), "{}", main_xml(&saved));
}

#[test]
fn untouched_bytes_stay_when_formatting_is_recorded_elsewhere() {
    let bytes = file();
    let mut doc = read(&bytes);
    format_runs(&mut doc, &ann(), &at(2, 0), &at(2, 4), &bold());
    let saved = save(bytes.clone(), &doc).unwrap();
    let xml = main_xml(&saved);
    let before = main_xml(&bytes);
    // The first two paragraphs are as they were.
    let n = before.find("<w:p><w:r><w:t>last").unwrap();
    assert_eq!(xml[..n], before[..n]);
    let _ = edit::same_content;
}
