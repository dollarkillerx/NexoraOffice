//! Saving edits made inside text boxes: the DrawingML copy of the text and
//! the VML fallback copy stay in step, and a box nobody touched keeps its
//! bytes.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::*;
use aster_writer::{Document, Path, Pos, Reviewer, StoryId};

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        out.insert(entry.name().to_owned(), data);
    }
    out
}

fn part(bytes: &[u8], name: &str) -> String {
    String::from_utf8(parts(bytes)[name].clone()).unwrap()
}

fn read(bytes: &[u8]) -> Document {
    Docx.read(bytes.to_vec()).unwrap()
}

fn changed(before: &[u8], after: &[u8]) -> Vec<String> {
    let (a, b) = (parts(before), parts(after));
    let mut out: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|name| a.get(*name) != b.get(*name))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Save, then check: the file reads back as the document edited, exactly
/// `expected` parts differ, and saving what was read back again gives the
/// same bytes.
fn check(source: &[u8], edited: &Document, expected: &[&str]) -> (Vec<u8>, Document) {
    let saved = save(source.to_vec(), edited).expect("the document saves");
    let back = read(&saved);
    assert!(
        same_content(edited, &back),
        "different content after saving: {:?} / {:?}",
        edited.text_box_texts(StoryId::Body),
        back.text_box_texts(StoryId::Body)
    );
    assert_eq!(changed(source, &saved), expected, "the parts that changed");
    let again = save(saved.clone(), &back).expect("saves again");
    assert_eq!(again, saved, "a second save without edits changes bytes");
    (saved, back)
}

fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// A run with a text box in both forms; `fallback` is the VML copy's
/// content.
fn boxed(name: &str, inner: &str, fallback: &str) -> String {
    format!(
        r##"<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="251659264" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>1200000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>50000</wp:posOffset></wp:positionV><wp:extent cx="2400000" cy="900000"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapTopAndBottom/><wp:docPr id="3" name="{name}"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2400000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>{inner}</w:txbxContent></wps:txbx><wps:bodyPr rot="0" vert="horz" wrap="square" lIns="91440" tIns="45720" rIns="91440" bIns="45720" anchor="t" anchorCtr="0"><a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape id="{name}" type="#_x0000_t202" style="position:absolute;margin-left:94.5pt;margin-top:3.9pt;width:189pt;height:70.9pt"><v:textbox><w:txbxContent>{fallback}</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r>"##
    )
}

/// An old file's box: VML only.
fn vml_only(inner: &str) -> String {
    format!(
        r##"<w:r><w:pict><v:shape id="Old" type="#_x0000_t202" style="position:absolute;margin-left:10pt;margin-top:4pt;width:150pt;height:60pt"><v:textbox><w:txbxContent>{inner}</w:txbxContent></v:textbox></v:shape></w:pict></w:r>"##
    )
}

fn host(text: &str, drawing: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r>{drawing}</w:p>")
}

fn box_id(doc: &Document, nth: usize) -> StoryId {
    doc.text_box_sites()[nth].id
}

fn end_of(doc: &Document, story: StoryId, block: usize) -> Pos {
    let path = Path::in_story(story, block);
    let len = doc.paragraph(&path).unwrap().len();
    Pos::new(path, len)
}

fn type_at_end(doc: &mut Document, story: StoryId, block: usize, text: &str) {
    let at = end_of(doc, story, block);
    insert_text(doc, &at, text, None);
}

fn two_boxes() -> Vec<u8> {
    let a_inner = format!("{}{}", paragraph("Alpha one"), paragraph("Alpha two"));
    let a_fallback = format!("{}{}", paragraph("Alpha one"), paragraph("Alpha two"));
    let b = boxed("B", &paragraph("Beta"), &paragraph("Beta"));
    let body = format!(
        "{}{}{}",
        host("first ", &boxed("A", &a_inner, &a_fallback)),
        host("second ", &b),
        paragraph("last")
    );
    docx_doc::doc(&body).bytes()
}

#[test]
fn editing_one_of_two_boxes_changes_both_of_its_copies_and_nothing_else() {
    let source = two_boxes();
    let mut doc = read(&source);
    assert_eq!(doc.text_box_sites().len(), 2);
    let a = box_id(&doc, 0);
    type_at_end(&mut doc, a, 0, " edited");
    let (saved, back) = check(&source, &doc, &["word/document.xml"]);
    let xml = part(&saved, "word/document.xml");
    // Both copies of the first box have the new text; the second paragraph
    // of each stays as it was.
    assert_eq!(xml.matches("Alpha one edited").count(), 2, "{xml}");
    assert_eq!(xml.matches("Alpha two").count(), 2);
    assert!(!xml.contains("<w:t>Alpha one</w:t>"));
    // The other box, in both of its forms, keeps its bytes.
    let before = part(&source, "word/document.xml");
    let tail = |x: &str| x[x.find("second").unwrap()..].to_owned();
    assert_eq!(tail(&xml), tail(&before));
    assert_eq!(
        back.text_box_texts(StoryId::Body)
            .iter()
            .map(|t| t.text.clone())
            .collect::<Vec<_>>(),
        vec!["Alpha one edited\nAlpha two", "Beta"]
    );
}

#[test]
fn a_fallback_with_other_blocks_is_replaced_whole() {
    let inner = format!("{}{}", paragraph("One"), paragraph("Two"));
    let body = host("x ", &boxed("A", &inner, &paragraph("One")));
    let source = docx_doc::doc(&body).bytes();
    let mut doc = read(&source);
    let a = box_id(&doc, 0);
    type_at_end(&mut doc, a, 1, "!");
    let (saved, _) = check(&source, &doc, &["word/document.xml"]);
    let xml = part(&saved, "word/document.xml");
    assert_eq!(xml.matches("Two!").count(), 2, "{xml}");
}

#[test]
fn a_box_with_only_the_vml_form_is_edited_in_place() {
    let inner = format!("{}{}", paragraph("Old one"), paragraph("Old two"));
    let source = docx_doc::doc(&host("x ", &vml_only(&inner))).bytes();
    let mut doc = read(&source);
    let a = box_id(&doc, 0);
    type_at_end(&mut doc, a, 0, "!");
    let (saved, _) = check(&source, &doc, &["word/document.xml"]);
    let xml = part(&saved, "word/document.xml");
    assert!(xml.contains("Old one!") && xml.contains("<w:t>Old two</w:t>"));
}

#[test]
fn splitting_deleting_and_adding_paragraphs_in_a_box() {
    let inner = format!("{}{}", paragraph("Alpha"), paragraph("Beta"));
    let source = docx_doc::doc(&host("x ", &boxed("A", &inner, &inner))).bytes();
    let mut doc = read(&source);
    let a = box_id(&doc, 0);
    let at = Pos::new(Path::in_story(a, 0), 2);
    let second = split_paragraph(&mut doc, &at);
    insert_text(&mut doc, &second, "NEW", None);
    delete(
        &mut doc,
        &Pos::new(Path::in_story(a, 2), 0),
        &Pos::new(Path::in_story(a, 2), 2),
    );
    let (saved, back) = check(&source, &doc, &["word/document.xml"]);
    let texts = back.text_box_texts(StoryId::Body);
    assert_eq!(texts[0].text, "Al\nNEWpha\nta");
    let xml = part(&saved, "word/document.xml");
    assert_eq!(xml.matches("NEWpha").count(), 2);
}

#[test]
fn a_box_in_a_table_cell_is_edited() {
    let cell = format!(
        "<w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{}</w:tc>",
        host(
            "cell ",
            &boxed("C", &paragraph("In cell"), &paragraph("In cell"))
        )
    );
    let table = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr>{cell}</w:tr></w:tbl>{}",
        paragraph("after")
    );
    let source = docx_doc::doc(&table).bytes();
    let mut doc = read(&source);
    let sites = doc.text_box_sites();
    assert_eq!(sites.len(), 1);
    assert_eq!(sites[0].host.steps, vec![0, 0, 0, 0]);
    type_at_end(&mut doc, sites[0].id, 0, "!");
    let (saved, _) = check(&source, &doc, &["word/document.xml"]);
    assert_eq!(
        part(&saved, "word/document.xml")
            .matches("In cell!")
            .count(),
        2
    );
}

#[test]
fn a_box_in_a_header_changes_only_the_header() {
    let header = host(
        "head ",
        &boxed("H", &paragraph("Header box"), &paragraph("Header box")),
    );
    let body = format!(
        "{}<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rIdH\"/></w:sectPr>",
        paragraph("body")
    );
    let source = docx_doc::doc(&body)
        .marginal("rIdH", "header", "header1.xml", &header)
        .bytes();
    let mut doc = read(&source);
    let sites = doc.text_box_sites();
    assert_eq!(sites.len(), 1);
    assert_eq!(sites[0].id, box_id(&doc, 0));
    type_at_end(&mut doc, sites[0].id, 0, " 2");
    let (saved, _) = check(&source, &doc, &["word/header1.xml"]);
    assert_eq!(
        part(&saved, "word/header1.xml")
            .matches("Header box 2")
            .count(),
        2
    );
}

#[test]
fn undo_brings_the_bytes_back_and_the_host_can_be_split_after_an_edit() {
    let source = two_boxes();
    let before = read(&source);
    let mut doc = before.clone();
    let a = box_id(&doc, 0);
    let caret = end_of(&doc, a, 0);
    let mut history = History::new(10);
    let sel_before = Selection::caret(caret.clone());
    let at = insert_text(&mut doc, &caret, " x", None);
    history.record(&before, &sel_before, &Selection::caret(at), None);
    let (undone, sel) = history.undo(&doc).unwrap();
    assert_eq!(sel.focus, caret);
    assert!(same_content(&undone, &before));
    assert_eq!(save(source.clone(), &undone).unwrap(), source);

    // Edit the box, then split the paragraph that anchors it: the drawing
    // comes out of the file once with the new text.
    let mut doc = read(&source);
    let a = box_id(&doc, 0);
    type_at_end(&mut doc, a, 0, "!");
    let host_at = Pos::new(Path::body(0), 2);
    split_paragraph(&mut doc, &host_at);
    let (saved, back) = check(&source, &doc, &["word/document.xml"]);
    assert_eq!(back.text_box_sites().len(), 2);
    assert_eq!(
        part(&saved, "word/document.xml")
            .matches("Alpha one!")
            .count(),
        2
    );
}

#[test]
fn tracked_edits_in_a_box_are_written_to_both_copies_and_resolve() {
    let inner = format!("{}{}", paragraph("Alpha beta"), paragraph("Gamma"));
    let source = docx_doc::doc(&host("x ", &boxed("A", &inner, &inner))).bytes();
    let original = read(&source);
    let mut doc = original.clone();
    let a = box_id(&doc, 0);
    let who = Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    let at = |block: usize, offset: usize| Pos::new(Path::in_story(a, block), offset);
    record::insert_text(&mut doc, Some(&who), &at(0, 5), " NEW", None);
    record::delete(&mut doc, Some(&who), &at(0, 9), &at(0, 12));
    record::split_paragraph(&mut doc, Some(&who), &at(1, 2));
    let (saved, back) = check(&source, &doc, &["word/document.xml"]);
    let xml = part(&saved, "word/document.xml");
    // Each copy of the box has the insertion and the deletion.
    assert_eq!(xml.matches("<w:ins ").count(), 2 * 2, "{xml}");
    assert_eq!(xml.matches("<w:delText").count(), 2, "{xml}");
    assert_eq!(back.changes().len(), doc.changes().len());
    assert!(back.has_changes());
    // Accepting gives the untracked edits, rejecting the original.
    let texts = |d: &Document| -> Vec<String> {
        d.text_box_texts(StoryId::Body)
            .iter()
            .map(|t| t.text.clone())
            .collect()
    };
    let mut plain = original.clone();
    insert_text(&mut plain, &at(0, 5), " NEW", None);
    delete(&mut plain, &at(0, 9), &at(0, 12));
    split_paragraph(&mut plain, &at(1, 2));
    let mut accepted = back.clone();
    accept_all(&mut accepted);
    assert_eq!(texts(&accepted), texts(&plain));
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    assert_eq!(texts(&rejected), texts(&original));
    // And the resolved box saves and reads back clean.
    let out = save(saved, &rejected).unwrap();
    assert!(!read(&out).has_changes());
}

#[test]
fn a_box_deleted_while_tracking_stays_in_the_deletion_and_saves_and_reads_back() {
    let source = two_boxes();
    let mut doc = read(&source);
    let original = doc.clone();
    let b = box_id(&doc, 1);
    let site = doc.text_box_site(b).unwrap();
    let who = Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    let from = Pos::new(site.host.clone(), site.offset);
    let to = Pos::new(site.host, site.offset + aster_writer::OBJECT.len());
    record::delete(&mut doc, Some(&who), &from, &to);
    // The box is part of the deletion: not a live box, one change.
    assert_eq!(doc.text_box_sites().len(), 1);
    assert_eq!(doc.changes().len(), 1);
    let (saved, back) = check(&source, &doc, &["word/document.xml"]);
    assert_eq!(back.text_box_sites().len(), 1);
    assert_eq!(back.changes().len(), 1);
    let xml = part(&saved, "word/document.xml");
    assert!(xml.contains("<w:del "), "{xml}");
    assert!(xml.contains("Beta"), "{xml}");
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    assert_eq!(rejected.text_box_sites().len(), 2);
    assert!(same_content(&rejected, &original));
    let mut accepted = back.clone();
    accept_all(&mut accepted);
    assert_eq!(accepted.text_box_sites().len(), 1);
    let out = save(saved, &accepted).unwrap();
    assert!(!read(&out).has_changes());
    assert!(!part(&out, "word/document.xml").contains("Beta"));
}

/// A box A that holds a box I of its own, in both copies of A.
fn box_in_box() -> Vec<u8> {
    let inner = || boxed("I", &paragraph("Inner"), &paragraph("Inner"));
    let a_content = || format!("{}{}", paragraph("Outer"), host("holds ", &inner()));
    let a = boxed("A", &a_content(), &a_content());
    let body = format!("{}{}", host("first ", &a), paragraph("last"));
    docx_doc::doc(&body).bytes()
}

#[test]
fn a_box_in_a_box_is_a_story_and_an_edit_in_it_reaches_every_copy() {
    let source = box_in_box();
    let mut doc = read(&source);
    let sites = doc.text_box_sites();
    assert_eq!(sites.len(), 2, "{sites:?}");
    let inner = sites[1].id;
    assert_eq!(sites[1].host.story, sites[0].id);
    type_at_end(&mut doc, inner, 0, " edited");
    let (saved, back) = check(&source, &doc, &["word/document.xml"]);
    let xml = part(&saved, "word/document.xml");
    // The inner box is in both copies of the outer one, in two forms each.
    assert_eq!(xml.matches("Inner edited").count(), 4, "{xml}");
    assert_eq!(xml.matches("Outer").count(), 2);
    let path = Path::in_story(box_id(&back, 1), 0);
    assert_eq!(back.paragraph(&path).unwrap().text(), "Inner edited");
}
