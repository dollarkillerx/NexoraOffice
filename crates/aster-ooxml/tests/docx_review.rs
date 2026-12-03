//! Writing review data: recorded changes, the switch of change tracking,
//! comments made, changed and removed.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::{self, *};
use aster_writer::{Document, Path, Pos, Reviewer};

const BODY: &str = concat!(
    "<w:p><w:r><w:t xml:space=\"preserve\">one two three</w:t></w:r></w:p>",
    "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>second paragraph</w:t></w:r></w:p>",
    "<w:p><w:r><w:t>last</w:t></w:r></w:p>",
);

const COMMENTS: &str = concat!(
    "<w:comment w:id=\"7\" w:author=\"Dee\" w:date=\"2024-06-01T08:00:00Z\" w:initials=\"D\">",
    "<w:p w14:paraId=\"0A0A0A0A\"><w:pPr><w:pStyle w:val=\"CommentText\"/></w:pPr><w:r><w:annotationRef/></w:r><w:r><w:t>old</w:t></w:r></w:p></w:comment>",
    "<w:comment w:id=\"8\" w:author=\"Eve\" w:initials=\"E\"><w:p w14:paraId=\"0B0B0B0B\"><w:r><w:t>reply</w:t></w:r></w:p></w:comment>",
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

fn has_part(bytes: &[u8], name: &str) -> bool {
    zip::ZipArchive::new(Cursor::new(bytes))
        .unwrap()
        .by_name(name)
        .is_ok()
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

fn texts(d: &Document) -> Vec<String> {
    d.paragraphs().iter().map(|(_, p)| p.text()).collect()
}

fn file() -> Vec<u8> {
    docx_doc::doc(BODY).bytes()
}

#[test]
fn tracked_edits_are_written_and_read_back() {
    let bytes = file();
    let original = read(&bytes);
    let mut doc = original.clone();
    let who = ann();
    // Type, delete, split and join, over the three paragraphs.
    record::insert_text(&mut doc, Some(&who), &at(0, 3), " and", None);
    record::delete(&mut doc, Some(&who), &at(0, 8), &at(0, 12));
    record::split_paragraph(&mut doc, Some(&who), &at(1, 6));
    record::delete_backward(&mut doc, Some(&who), &at(3, 0));
    record::delete(&mut doc, Some(&who), &at(3, 2), &at(3, 3));
    let (saved, back) = round_trip(&bytes, &doc);
    let xml = main_xml(&saved);
    assert!(
        xml.contains("<w:ins w:id=\"1\" w:author=\"Ann\" w:date=\"2024-05-01T09:30:00Z\"><w:r><w:t xml:space=\"preserve\"> and</w:t></w:r></w:ins>"),
        "{xml}"
    );
    assert!(xml.contains("<w:del w:id="), "{xml}");
    assert!(xml.contains("<w:delText xml:space=\"preserve\">"), "{xml}");
    // The split paragraph's first half has an inserted mark, and the
    // deleted mark is written too.
    assert!(xml.contains("<w:rPr><w:ins w:id="), "{xml}");
    assert!(xml.contains("<w:rPr><w:del w:id="), "{xml}");
    assert_eq!(back.changes().len(), doc.changes().len());
    // Accepting everything gives what the same edits give untracked;
    // rejecting everything gives the original.
    let mut plain = original.clone();
    edit::insert_text(&mut plain, &at(0, 3), " and", None);
    edit::delete(&mut plain, &at(0, 8), &at(0, 12));
    edit::split_paragraph(&mut plain, &at(1, 6));
    edit::delete_backward(&mut plain, &at(3, 0));
    edit::delete(&mut plain, &at(2, 12), &at(2, 13));
    let mut accepted = back.clone();
    accept_all(&mut accepted);
    assert_eq!(texts(&accepted), texts(&plain));
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    assert_eq!(texts(&rejected), texts(&original));
    // And the same after the file went through our saver once more.
    let again = save(saved.clone(), &back).unwrap();
    assert_eq!(main_xml(&again), main_xml(&saved));
}

#[test]
fn rejecting_everything_saves_the_original_text_back() {
    let bytes = file();
    let original = read(&bytes);
    let mut doc = original.clone();
    let who = ann();
    record::insert_text(&mut doc, Some(&who), &at(1, 0), "NEW ", None);
    record::delete(&mut doc, Some(&who), &at(0, 4), &at(0, 8));
    let saved = save(bytes.clone(), &doc).unwrap();
    let mut back = read(&saved);
    reject_all(&mut back);
    let resaved = save(saved, &back).unwrap();
    assert_eq!(texts(&read(&resaved)), texts(&original));
    assert!(!main_xml(&resaved).contains("<w:ins "));
    assert!(!main_xml(&resaved).contains("<w:del "));
}

#[test]
fn the_switch_is_spliced_into_the_settings() {
    let settings =
        "<w:zoom w:percent=\"100\"/><w:defaultTabStop w:val=\"720\"/><w:compat><w:x/></w:compat>";
    let bytes = docx_doc::doc(BODY).settings(settings).bytes();
    let mut doc = read(&bytes);
    assert!(!doc.settings.track_changes);
    doc.settings.track_changes = true;
    let (saved, back) = round_trip(&bytes, &doc);
    assert!(back.settings.track_changes);
    let was = part(&bytes, "word/settings.xml");
    let now = part(&saved, "word/settings.xml");
    assert_eq!(
        now,
        was.replace("<w:defaultTabStop", "<w:trackRevisions/><w:defaultTabStop")
    );
    // The main part is untouched, byte for byte.
    assert_eq!(main_xml(&saved), main_xml(&bytes));
    // Off again: the part is as it was.
    let mut off = back;
    off.settings.track_changes = false;
    let saved2 = save(saved, &off).unwrap();
    assert_eq!(part(&saved2, "word/settings.xml"), was);
}

#[test]
fn a_document_without_settings_gets_a_part_when_tracking_is_turned_on() {
    let bytes = file();
    assert!(!has_part(&bytes, "word/settings.xml"));
    let mut doc = read(&bytes);
    doc.settings.track_changes = true;
    let (saved, back) = round_trip(&bytes, &doc);
    assert!(back.settings.track_changes);
    assert!(part(&saved, "word/settings.xml").contains("<w:trackRevisions/>"));
    assert!(part(&saved, "[Content_Types].xml").contains("settings+xml"));
    assert!(part(&saved, "word/_rels/document.xml.rels").contains("/settings\""));
    // Off with no part: nothing is added.
    let mut off = read(&bytes);
    off.settings.track_changes = false;
    assert_eq!(save(bytes.clone(), &off).unwrap(), bytes);
}

#[test]
fn a_comment_makes_a_part_when_there_is_none_and_goes_without_a_trace() {
    let bytes = file();
    let original = read(&bytes);
    let mut doc = original.clone();
    let id = add_comment(
        &mut doc,
        &at(0, 4),
        &at(0, 7),
        "Dee",
        "D",
        Some("2024-06-01T08:00:00Z"),
        "look & see\nsecond line",
    )
    .unwrap();
    let (saved, back) = round_trip(&bytes, &doc);
    let xml = main_xml(&saved);
    assert!(xml.contains(&format!("<w:commentRangeStart w:id=\"{id}\"/>")));
    assert!(xml.contains(&format!("<w:commentRangeEnd w:id=\"{id}\"/>")));
    assert!(xml.contains(&format!("<w:commentReference w:id=\"{id}\"/>")));
    let comments = part(&saved, "word/comments.xml");
    assert!(comments.contains("w:author=\"Dee\""), "{comments}");
    assert!(comments.contains("look &amp; see"), "{comments}");
    assert!(part(&saved, "[Content_Types].xml").contains("comments+xml"));
    assert!(part(&saved, "word/_rels/document.xml.rels").contains("/comments\""));
    let c = back.comment(id).unwrap();
    assert_eq!(c.paragraphs, ["look & see", "second line"]);
    assert_eq!(back.comment_anchors().len(), 1);
    assert_eq!(back.plain_text(), original.plain_text());

    // Deleted again before saving, the main part is what it was and there
    // is no comment.
    let mut gone = doc.clone();
    assert!(delete_comment(&mut gone, id));
    let saved2 = save(bytes.clone(), &gone).unwrap();
    assert_eq!(main_xml(&saved2), main_xml(&bytes));
    assert!(!has_part(&saved2, "word/comments.xml"));
    // Deleted after a save: the markers and the entry are gone from the file.
    let mut later = back.clone();
    assert!(delete_comment(&mut later, id));
    let saved3 = save(saved, &later).unwrap();
    assert!(!main_xml(&saved3).contains("comment"));
    assert!(read(&saved3).comments.is_empty());
    assert_eq!(read(&saved3).plain_text(), original.plain_text());
}

#[test]
fn comments_that_were_not_touched_stay_as_they_were() {
    let bytes = docx_doc::doc(BODY).comments(COMMENTS).bytes();
    // No markers for them in the body: the comments are still read.
    let original = read(&bytes);
    assert_eq!(original.comments.len(), 2);
    let mut doc = original.clone();
    let id = add_comment(&mut doc, &at(2, 0), &at(2, 4), "Fay", "F", None, "new").unwrap();
    assert_eq!(id, 9);
    let (saved, back) = round_trip(&bytes, &doc);
    let was = part(&bytes, "word/comments.xml");
    let now = part(&saved, "word/comments.xml");
    // The two old comments are there byte for byte; one is new at the end.
    let old_part = &was[was.find("<w:comment ").unwrap()..was.rfind("</w:comments>").unwrap()];
    assert!(now.contains(old_part), "{now}");
    assert!(now.ends_with("</w:comment></w:comments>"));
    assert_eq!(back.comments.len(), 3);
}

#[test]
fn a_comments_part_that_is_one_empty_element_gets_the_new_comment() {
    let whole =
        "<w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" />";
    let bytes = docx_doc::doc(BODY).comments_part(whole).bytes();
    let mut doc = read(&bytes);
    assert!(doc.comments.is_empty());
    let id = add_comment(&mut doc, &at(0, 0), &at(0, 3), "Fay", "F", None, "new").unwrap();
    let (saved, back) = round_trip(&bytes, &doc);
    let now = part(&saved, "word/comments.xml");
    assert!(now.contains("</w:comment></w:comments>"), "{now}");
    assert_eq!(back.comment(id).map(|c| c.text()), Some("new".to_owned()));
}

#[test]
fn a_changed_comment_is_written_again_and_a_deleted_one_is_cut_out() {
    let ext = "<w15:commentsEx xmlns:w15=\"x\"><w15:commentEx w15:paraId=\"0A0A0A0A\" w15:done=\"0\"/><w15:commentEx w15:paraId=\"0B0B0B0B\" w15:paraIdParent=\"0A0A0A0A\" w15:done=\"0\"/></w15:commentsEx>";
    let ids = "<w16cid:commentsIds xmlns:w16cid=\"y\"><w16cid:commentId w16cid:paraId=\"0A0A0A0A\" w16cid:durableId=\"11111111\"/><w16cid:commentId w16cid:paraId=\"0B0B0B0B\" w16cid:durableId=\"22222222\"/></w16cid:commentsIds>";
    let mut d = docx_doc::doc(BODY).comments(COMMENTS);
    d.parts
        .push(("word/commentsExtended.xml".into(), ext.into()));
    d.parts.push(("word/commentsIds.xml".into(), ids.into()));
    d.rels.push((
        "rIdX1".into(),
        "commentsExtended".into(),
        "commentsExtended.xml".into(),
    ));
    d.rels.push((
        "rIdX2".into(),
        "commentsIds".into(),
        "commentsIds.xml".into(),
    ));
    let bytes = d.bytes();
    let original = read(&bytes);
    // Change the text of the first.
    let mut doc = original.clone();
    assert!(set_comment_text(&mut doc, 7, "new <text>"));
    let (saved, back) = round_trip(&bytes, &doc);
    assert_eq!(back.comment(7).unwrap().paragraphs, ["new <text>"]);
    let comments = part(&saved, "word/comments.xml");
    // Its start tag, properties and reference mark stay; the paraId too.
    assert!(comments.contains(
        "<w:comment w:id=\"7\" w:author=\"Dee\" w:date=\"2024-06-01T08:00:00Z\" w:initials=\"D\"><w:p w14:paraId=\"0A0A0A0A\"><w:pPr><w:pStyle w:val=\"CommentText\"/></w:pPr><w:r><w:annotationRef/></w:r><w:r><w:t xml:space=\"preserve\">new &lt;text&gt;</w:t></w:r></w:p></w:comment>"
    ), "{comments}");
    // The other one is as it was.
    assert!(comments.contains("<w:comment w:id=\"8\" w:author=\"Eve\" w:initials=\"E\"><w:p w14:paraId=\"0B0B0B0B\"><w:r><w:t>reply</w:t></w:r></w:p></w:comment>"));
    assert_eq!(part(&saved, "word/commentsExtended.xml"), ext);

    // Delete the first: its reply goes with it, and the entries of both are
    // gone from the extension parts.
    let mut doc = original.clone();
    assert!(delete_comment(&mut doc, 7));
    let (saved, back) = round_trip(&bytes, &doc);
    assert_eq!(back.comments.len(), 0);
    let comments = part(&saved, "word/comments.xml");
    assert!(!comments.contains("w:id=\"7\"") && !comments.contains("w:id=\"8\""));
    let ext_now = part(&saved, "word/commentsExtended.xml");
    assert!(
        !ext_now.contains("0A0A0A0A") && !ext_now.contains("0B0B0B0B"),
        "{ext_now}"
    );
    let ids_now = part(&saved, "word/commentsIds.xml");
    assert!(!ids_now.contains("11111111") && !ids_now.contains("22222222"));

    // Delete only the reply: the first stays with its entries.
    let mut doc = original.clone();
    assert!(delete_comment(&mut doc, 8));
    let (saved, back) = round_trip(&bytes, &doc);
    assert_eq!(back.comments.len(), 1);
    let ext_now = part(&saved, "word/commentsExtended.xml");
    assert!(
        ext_now.contains("0A0A0A0A") && !ext_now.contains("0B0B0B0B"),
        "{ext_now}"
    );
    let ids_now = part(&saved, "word/commentsIds.xml");
    assert!(ids_now.contains("11111111") && !ids_now.contains("22222222"));
}
