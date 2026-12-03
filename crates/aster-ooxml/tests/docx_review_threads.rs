//! Writing replies and resolved threads of comments, and comments in notes.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::io::{Cursor, Read};

use aster_ooxml::Docx;
use aster_ooxml::FormatCodec;
use aster_ooxml::docx_save::save;
use aster_writer::edit::*;
use aster_writer::{Document, Path, Pos, StoryId};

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

fn names(bytes: &[u8]) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| archive.by_index(i).unwrap().name().to_owned())
        .collect()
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

const THREAD_BODY: &str = "<w:p><w:commentRangeStart w:id=\"7\"/><w:r><w:t>one two</w:t></w:r><w:commentRangeEnd w:id=\"7\"/><w:r><w:commentReference w:id=\"7\"/></w:r><w:r><w:t> tail</w:t></w:r></w:p>";

#[test]
fn a_reply_makes_the_extension_part_with_its_relationship_and_type() {
    let comments = "<w:comment w:id=\"7\" w:author=\"Dee\" w:initials=\"D\"><w:p><w:r><w:t>root</w:t></w:r></w:p></w:comment>";
    let bytes = docx_doc::doc(THREAD_BODY).comments(comments).bytes();
    let original = read(&bytes);
    let mut doc = original.clone();
    let reply = reply_comment(
        &mut doc,
        7,
        "Eve",
        "E",
        Some("2024-05-02T10:00:00Z"),
        "answer",
    )
    .unwrap();
    let (saved, back) = round_trip(&bytes, &doc);
    assert_eq!(back.comment_parent(reply), Some(7));
    assert!(names(&saved).contains(&"word/commentsExtended.xml".to_owned()));
    let ext = part(&saved, "word/commentsExtended.xml");
    let comments_xml = part(&saved, "word/comments.xml");
    // Only the reply needs an entry (the part says whom it answers); the
    // first comment has a paragraph id for it to name.
    assert_eq!(ext.matches("<w15:commentEx ").count(), 1, "{ext}");
    assert!(ext.contains("w15:paraIdParent=\""), "{ext}");
    assert_eq!(
        comments_xml.matches("w14:paraId=\"").count(),
        2,
        "{comments_xml}"
    );
    assert!(
        comments_xml.contains("xmlns:w14=") && comments_xml.contains("Ignorable"),
        "{comments_xml}"
    );
    assert!(
        part(&saved, "[Content_Types].xml").contains("wordprocessingml.commentsExtended+xml")
    );
    assert!(
        part(&saved, "word/_rels/document.xml.rels")
            .contains("2011/relationships/commentsExtended")
    );
    // Saved again as read: the same bytes.
    assert_eq!(save(saved.clone(), &back).unwrap(), saved);
    let xml = main_xml(&saved);
    assert_eq!(xml.matches("commentRangeStart").count(), 2, "{xml}");
}

#[test]
fn resolving_a_thread_edits_only_the_done_attribute() {
    let comments = "<w:comment w:id=\"7\" w:author=\"Dee\" w:initials=\"D\"><w:p w14:paraId=\"0A0A0A0A\"><w:r><w:t>root</w:t></w:r></w:p></w:comment><w:comment w:id=\"8\" w:author=\"Eve\" w:initials=\"E\"><w:p w14:paraId=\"0B0B0B0B\"><w:r><w:t>reply</w:t></w:r></w:p></w:comment>";
    let ext = "<w15:commentsEx xmlns:w15=\"x\"><w15:commentEx w15:paraId=\"0A0A0A0A\" w15:done=\"0\"/><w15:commentEx w15:paraId=\"0B0B0B0B\" w15:paraIdParent=\"0A0A0A0A\" w15:done=\"0\"/></w15:commentsEx>";
    let mut d = docx_doc::doc(THREAD_BODY).comments(comments);
    d.parts
        .push(("word/commentsExtended.xml".into(), ext.into()));
    d.rels.push((
        "rIdX1".into(),
        "commentsExtended".into(),
        "commentsExtended.xml".into(),
    ));
    let bytes = d.bytes();
    let original = read(&bytes);
    assert_eq!(original.comment_parent(8), Some(7));
    let mut doc = original.clone();
    assert!(set_comment_resolved(&mut doc, 8, true));
    let (saved, back) = round_trip(&bytes, &doc);
    assert!(back.comment_resolved(7) && back.comment_resolved(8));
    let now = part(&saved, "word/commentsExtended.xml");
    assert_eq!(now.matches("w15:done=\"1\"").count(), 2, "{now}");
    assert!(now.contains("w15:paraIdParent=\"0A0A0A0A\""), "{now}");
    // Comments and body stay byte for byte.
    assert_eq!(
        part(&saved, "word/comments.xml"),
        part(&bytes, "word/comments.xml")
    );
    assert_eq!(main_xml(&saved), main_xml(&bytes));
    // And open again.
    let mut doc = back.clone();
    assert!(set_comment_resolved(&mut doc, 7, false));
    let (saved2, _) = round_trip(&saved, &doc);
    let again = part(&saved2, "word/commentsExtended.xml");
    assert_eq!(again.matches("w15:done=\"0\"").count(), 2, "{again}");
}

#[test]
fn deleting_a_reply_made_here_leaves_the_file_as_it_was() {
    let comments = "<w:comment w:id=\"7\" w:author=\"Dee\" w:initials=\"D\"><w:p><w:r><w:t>root</w:t></w:r></w:p></w:comment>";
    let bytes = docx_doc::doc(THREAD_BODY).comments(comments).bytes();
    let mut doc = read(&bytes);
    let reply = reply_comment(&mut doc, 7, "Eve", "E", None, "x").unwrap();
    assert!(delete_comment(&mut doc, reply));
    let saved = save(bytes.clone(), &doc).unwrap();
    assert!(same_content(&read(&saved), &read(&bytes)));
}

#[test]
fn comments_in_a_footnote_are_written_and_read_back() {
    let note = "<w:footnote w:id=\"1\"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t>note text here</w:t></w:r></w:p></w:footnote>";
    let body = "<w:p><w:r><w:t>body</w:t></w:r><w:r><w:footnoteReference w:id=\"1\"/></w:r></w:p>";
    let bytes = docx_doc::doc(body).footnotes(note).bytes();
    let mut doc = read(&bytes);
    let story = StoryId::Footnote(1);
    let pos = |o| Pos::new(Path::in_story(story, 0), o);
    let start = doc
        .paragraph(&Path::in_story(story, 0))
        .unwrap()
        .text()
        .find("note")
        .unwrap();
    let id = add_comment(
        &mut doc,
        &pos(start),
        &pos(start + 4),
        "Dee",
        "D",
        None,
        "in note",
    )
    .unwrap();
    let reply = reply_comment(&mut doc, id, "Eve", "E", None, "re").unwrap();
    let (saved, back) = round_trip(&Vec::from(bytes.clone()), &doc);
    assert_eq!(back.comment_parent(reply), Some(id));
    let notes = part(&saved, "word/footnotes.xml");
    assert!(notes.contains("commentRangeStart"), "{notes}");
    assert!(notes.contains("commentReference"), "{notes}");
    let mut gone = back.clone();
    assert!(delete_comment(&mut gone, id));
    let (saved2, _) = round_trip(&saved, &gone);
    assert!(!part(&saved2, "word/footnotes.xml").contains("commentRange"));
}

#[test]
fn comments_in_a_text_box_are_written_and_read_back() {
    let inner = "<w:p><w:r><w:t>Alpha one</w:t></w:r></w:p>";
    let drawing = format!(
        r##"<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="251659264" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>1200000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>50000</wp:posOffset></wp:positionV><wp:extent cx="2400000" cy="900000"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapTopAndBottom/><wp:docPr id="3" name="A"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2400000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>{inner}</w:txbxContent></wps:txbx><wps:bodyPr rot="0" vert="horz" wrap="square" lIns="91440" tIns="45720" rIns="91440" bIns="45720" anchor="t" anchorCtr="0"><a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape id="A" type="#_x0000_t202" style="position:absolute;margin-left:94.5pt;margin-top:3.9pt;width:189pt;height:70.9pt"><v:textbox><w:txbxContent>{inner}</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r>"##
    );
    let body = format!("<w:p><w:r><w:t>host </w:t></w:r>{drawing}</w:p>");
    let bytes = docx_doc::doc(&body).bytes();
    let mut doc = read(&bytes);
    let story = doc.text_box_sites()[0].id;
    let pos = |o| Pos::new(Path::in_story(story, 0), o);
    let id = add_comment(&mut doc, &pos(0), &pos(5), "Dee", "D", None, "in box").unwrap();
    let reply = reply_comment(&mut doc, id, "Eve", "E", None, "re").unwrap();
    let (saved, back) = round_trip(&bytes, &doc);
    assert_eq!(back.comment_parent(reply), Some(id));
    assert!(part(&saved, "word/comments.xml").contains("in box"));
    let mut gone = back.clone();
    assert!(delete_comment(&mut gone, reply));
    let (_, back2) = round_trip(&saved, &gone);
    assert_eq!(back2.comments.len(), 1);
}
