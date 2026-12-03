//! Bookmarks, links inside the document and tables of contents, read and
//! saved.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::*;
use aster_writer::{Document, Link, Path, Pos};

const STYLES: &str = concat!(
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="TOC1"><w:name w:val="toc 1"/><w:basedOn w:val="Normal"/></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="TOC2"><w:name w:val="toc 2"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="220"/></w:pPr></w:style>"#,
);

fn entry(style: &str, first: bool, anchor: &str, text: &str, page: &str) -> String {
    let head = if first {
        concat!(
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
            r#"<w:r><w:instrText xml:space="preserve"> TOC \o "1-3" \h \z \u </w:instrText></w:r>"#,
            r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
        )
    } else {
        ""
    };
    format!(
        concat!(
            r#"<w:p><w:pPr><w:pStyle w:val="{style}"/><w:tabs><w:tab w:val="right" w:leader="dot" w:pos="9350"/></w:tabs></w:pPr>{head}"#,
            r#"<w:hyperlink w:anchor="{anchor}" w:history="1"><w:r><w:t>{text}</w:t></w:r><w:r><w:tab/></w:r>"#,
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
            r#"<w:r><w:instrText xml:space="preserve"> PAGEREF {anchor} \h </w:instrText></w:r>"#,
            r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>{page}</w:t></w:r>"#,
            r#"<w:r><w:fldChar w:fldCharType="end"/></w:r></w:hyperlink></w:p>"#,
        ),
        style = style,
        head = head,
        anchor = anchor,
        text = text,
        page = page
    )
}

/// A body as Word writes one with a table of contents in a content control,
/// two headings with hidden bookmarks, and a bookmark between paragraphs.
fn body() -> String {
    format!(
        concat!(
            r#"<w:bookmarkStart w:id="0" w:name="_GoBack"/><w:bookmarkEnd w:id="0"/>"#,
            r#"<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val="Table of Contents"/></w:docPartObj></w:sdtPr><w:sdtContent>"#,
            r#"<w:p><w:r><w:t>Contents</w:t></w:r></w:p>{a}{b}"#,
            r#"<w:p><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:sdtContent></w:sdt>"#,
            r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:bookmarkStart w:id="1" w:name="_Toc100000001"/><w:r><w:t>Alpha</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>"#,
            r#"<w:p><w:r><w:t>some text</w:t></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:bookmarkStart w:id="2" w:name="_Toc100000002"/><w:r><w:t>Beta</w:t></w:r><w:bookmarkEnd w:id="2"/></w:p>"#,
            r#"<w:p><w:r><w:t xml:space="preserve">a </w:t></w:r><w:bookmarkStart w:id="3" w:name="Spot"/><w:r><w:t>spot</w:t></w:r><w:bookmarkEnd w:id="3"/></w:p>"#,
        ),
        a = entry("TOC1", true, "_Toc100000001", "Alpha", "1"),
        b = entry("TOC2", false, "_Toc100000002", "Beta", "1"),
    )
}

fn file() -> Vec<u8> {
    docx_doc::doc(&body()).styles(STYLES).bytes()
}

fn read(bytes: &[u8]) -> Document {
    Docx.read(bytes.to_vec()).unwrap()
}

fn main_xml(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn texts(doc: &Document) -> Vec<String> {
    doc.paragraphs().iter().map(|(_, p)| p.text()).collect()
}

fn find(doc: &Document, text: &str) -> Path {
    doc.paragraphs()
        .into_iter()
        .find(|(_, p)| p.text() == text)
        .map(|(path, _)| path)
        .unwrap()
}

fn entries(doc: &Document, levels: std::ops::RangeInclusive<u8>) -> Vec<TocEntry> {
    let mut list = toc_entries(doc, levels);
    for (i, entry) in list.iter_mut().enumerate() {
        entry.page = (i + 1).to_string();
    }
    list
}

#[test]
fn a_file_with_bookmarks_and_a_toc_is_read_and_saved_unchanged() {
    let bytes = file();
    let doc = read(&bytes);
    let names: Vec<String> = doc.bookmarks().into_iter().map(|b| b.name).collect();
    assert!(names.contains(&"Spot".to_owned()), "{names:?}");
    assert!(names.contains(&"_Toc100000001".to_owned()));
    // A bookmark between paragraphs is in the model too, as one that cannot
    // be changed from a selection.
    let go_back = doc.bookmark("_GoBack").unwrap();
    assert!(go_back.between_blocks && go_back.hidden);
    let spot = doc.bookmark("spot").unwrap();
    assert_eq!(doc.paragraph(&spot.start.path).unwrap().text(), "a spot");
    assert_eq!((spot.start.offset, spot.end.offset), (2, 6));
    let tocs = doc.tocs();
    assert_eq!(tocs.len(), 1);
    assert_eq!(tocs[0].levels, 1..=3);
    assert!(tocs[0].hyperlinks);
    assert_eq!(save(bytes.clone(), &doc).unwrap(), bytes);
}

#[test]
fn a_toc_of_a_file_is_updated_after_headings_changed() {
    let bytes = file();
    let mut doc = read(&bytes);
    // Rename Alpha, add a heading.
    let alpha = find(&doc, "Alpha");
    delete(
        &mut doc,
        &Pos::new(alpha.clone(), 0),
        &Pos::new(alpha.clone(), 5),
    );
    insert_text(&mut doc, &Pos::new(alpha, 0), "Renamed", None);
    let spot = find(&doc, "a spot");
    split_paragraph(&mut doc, &Pos::new(spot.clone(), 6));
    let after = Path::body(spot.top() + 1);
    insert_text(&mut doc, &Pos::new(after.clone(), 0), "Gamma", None);
    set_style(
        &mut doc,
        &Pos::new(after.clone(), 0),
        &Pos::new(after, 5),
        "Heading1",
    );
    let toc = doc.tocs().remove(0);
    let list = entries(&doc, toc.levels.clone());
    update_toc(&mut doc, &toc, &list).unwrap();
    assert_eq!(
        texts(&doc)[..6],
        [
            "Contents",
            "Renamed\t1",
            "Beta\t2",
            "Gamma\t3",
            "",
            "Renamed"
        ]
    );
    let saved = save(bytes.clone(), &doc).unwrap();
    let back = read(&saved);
    assert!(same_content(&doc, &back), "{}", main_xml(&saved));
    let xml = main_xml(&saved);
    // The content control is still there, the field is whole and the new
    // heading has a hidden bookmark that its entry points to.
    assert!(xml.contains("w:docPartGallery"));
    assert_eq!(xml.matches("TOC \\o").count(), 1);
    assert_eq!(xml.matches("PAGEREF").count(), 3);
    let gamma = back.bookmarks().into_iter().find(|b| {
        b.name.starts_with("_Toc") && back.paragraph(&b.start.path).unwrap().text() == "Gamma"
    });
    let gamma = gamma.expect("Gamma has a bookmark");
    assert!(xml.contains(&format!("w:anchor=\"{}\"", gamma.name)));
    // Bookmark ids are unique.
    let mut ids: Vec<i64> = back.bookmarks().iter().map(|b| b.id).collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count);
    // Saving the saved file again changes nothing.
    assert_eq!(save(saved.clone(), &back).unwrap(), saved);
}

#[test]
fn a_toc_is_inserted_saved_and_read_back() {
    let bytes = docx_doc::doc(concat!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>First</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>text</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Second &amp; third</w:t></w:r></w:p>"#,
    ))
    .styles(STYLES)
    .bytes();
    let mut doc = read(&bytes);
    let list = entries(&doc, 1..=3);
    let start = doc.start().unwrap();
    insert_toc(&mut doc, &start, 1..=3, &list).unwrap();
    let saved = save(bytes.clone(), &doc).unwrap();
    let back = read(&saved);
    assert!(same_content(&doc, &back), "{}", main_xml(&saved));
    let xml = main_xml(&saved);
    assert!(
        xml.contains(r#"<w:instrText xml:space="preserve"> TOC \o "1-3" \h \z \u </w:instrText>"#)
    );
    assert!(xml.contains(r#"w:fldCharType="separate""#));
    assert!(xml.contains("PAGEREF _Toc"));
    assert!(xml.contains(r#"<w:hyperlink w:anchor="_Toc"#));
    assert!(xml.contains(r#"<w:pStyle w:val="TOC1"/>"#));
    assert!(xml.contains(r#"<w:pStyle w:val="TOC2"/>"#));
    assert!(xml.contains("w:leader=\"dot\""));
    assert!(xml.contains("Second &amp; third"));
    // No relationship for a link inside the document.
    let mut archive = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
    let mut rels = String::new();
    archive
        .by_name("word/_rels/document.xml.rels")
        .unwrap()
        .read_to_string(&mut rels)
        .unwrap();
    assert!(!rels.contains("_Toc"), "{rels}");
    assert_eq!(back.tocs().len(), 1);
    assert_eq!(texts(&back)[..3], ["First\t1", "Second & third\t2", ""]);
    // Updating the one that was read back rebuilds the same thing.
    let mut again = back.clone();
    let toc = again.tocs().remove(0);
    let list = entries(&again, toc.levels.clone());
    update_toc(&mut again, &toc, &list).unwrap();
    assert!(same_content(&back, &again));
}

#[test]
fn a_bookmark_made_here_is_written_with_a_new_id() {
    let bytes = file();
    let mut doc = read(&bytes);
    let spot = find(&doc, "some text");
    add_bookmark(
        &mut doc,
        "Fresh",
        &Pos::new(spot.clone(), 0),
        &Pos::new(spot, 4),
    )
    .unwrap();
    let saved = save(bytes.clone(), &doc).unwrap();
    let xml = main_xml(&saved);
    assert!(xml.contains(r#"w:name="Fresh""#), "{xml}");
    let back = read(&saved);
    assert!(same_content(&doc, &back));
    let fresh = back.bookmark("Fresh").unwrap();
    assert_eq!(
        (fresh.start.offset, fresh.end.offset),
        (0, 4),
        "{}",
        main_xml(&saved)
    );
    // The id is not any the file has (0 is the one between paragraphs).
    assert!(![0, 1, 2, 3].contains(&fresh.id), "{}", fresh.id);
    // Moving a bookmark the file has, and removing one.
    let mut doc = read(&bytes);
    let alpha = find(&doc, "Alpha");
    add_bookmark(
        &mut doc,
        "spot",
        &Pos::new(alpha.clone(), 0),
        &Pos::new(alpha, 5),
    )
    .unwrap();
    assert!(remove_bookmark(&mut doc, "_Toc100000002"));
    let saved = save(bytes.clone(), &doc).unwrap();
    let back = read(&saved);
    assert!(same_content(&doc, &back), "{}", main_xml(&saved));
    assert!(back.bookmark("_Toc100000002").is_none());
    assert_eq!(back.bookmark("spot").unwrap().start.offset, 0);
}

#[test]
fn a_link_to_a_bookmark_is_an_anchor_and_no_relationship() {
    let bytes = file();
    let mut doc = read(&bytes);
    let text = find(&doc, "some text");
    set_link(
        &mut doc,
        &Pos::new(text.clone(), 0),
        &Pos::new(text, 4),
        Some(Link {
            target: "#Spot".to_owned(),
            tooltip: None,
        }),
    );
    let saved = save(bytes.clone(), &doc).unwrap();
    let xml = main_xml(&saved);
    assert!(xml.contains(r#"<w:hyperlink w:anchor="Spot""#), "{xml}");
    let mut archive = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
    let mut rels = String::new();
    archive
        .by_name("word/_rels/document.xml.rels")
        .unwrap()
        .read_to_string(&mut rels)
        .unwrap();
    assert!(!rels.contains("Spot"), "{rels}");
    let back = read(&saved);
    let linked = back
        .paragraph(&find(&back, "some text"))
        .unwrap()
        .runs
        .iter()
        .find_map(|r| r.link.clone())
        .unwrap();
    assert_eq!(linked.target, "#Spot");
}

#[test]
fn bookmarks_over_a_column_that_goes_are_paired_after_a_save_and_a_read() {
    let cell = |inner: &str| format!("<w:tc><w:p>{inner}</w:p></w:tc>");
    let run = |t: &str| format!("<w:r><w:t>{t}</w:t></w:r>");
    let row0 = format!(
        "<w:tr>{}{}{}</w:tr>",
        cell(&run("a")),
        cell(&run("b")),
        cell(&format!(
            "{}<w:bookmarkStart w:id=\"7\" w:name=\"Span\"/>{}",
            run("c"),
            run("d")
        ))
    );
    let row1 = format!(
        "<w:tr>{}{}{}</w:tr>",
        cell(&run("e")),
        cell(&format!("{}<w:bookmarkEnd w:id=\"7\"/>", run("f"))),
        cell(&run("g"))
    );
    let body = format!(
        "<w:p>{}</w:p><w:tbl><w:tblGrid><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"1000\"/></w:tblGrid>{row0}{row1}</w:tbl><w:p>{}</w:p>",
        run("before"),
        run("after")
    );
    let source = docx_doc::doc(&body).styles(STYLES).bytes();
    let mut d = read(&source);
    assert_eq!(d.bookmarks().len(), 1);
    let at = Pos::new(Path::body(1).cell_block(0, 1, 0), 0);
    let who = aster_writer::Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    record::delete_columns(&mut d, Some(&who), &at, &at);
    accept_all(&mut d);
    let out = save(source, &d).expect("saves");
    let back = read(&out);
    let all = back.bookmarks();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "Span");
    // The end is not before the start.
    assert!(all[0].end >= all[0].start, "{all:?}");
    let xml = String::from_utf8(
        zip::ZipArchive::new(Cursor::new(&out))
            .unwrap()
            .by_name("word/document.xml")
            .map(|mut f| {
                let mut v = Vec::new();
                f.read_to_end(&mut v).unwrap();
                v
            })
            .unwrap(),
    )
    .unwrap();
    assert_eq!(xml.matches("<w:bookmarkStart").count(), 1, "{xml}");
    assert_eq!(xml.matches("<w:bookmarkEnd").count(), 1, "{xml}");
    assert!(
        xml.find("<w:bookmarkStart").unwrap() < xml.find("<w:bookmarkEnd").unwrap(),
        "{xml}"
    );
}

/// Every field of the document is whole: begin, separate (at most once) and
/// end in order, nothing left open or closed twice.
fn assert_fields_whole(doc: &Document) {
    use aster_writer::Annotation;
    let mut depth = 0i32;
    let mut separated: Vec<bool> = Vec::new();
    for (_, p) in doc.paragraphs() {
        for run in &p.runs {
            match &run.annotation {
                Some(Annotation::FieldBegin) => {
                    depth += 1;
                    separated.push(false);
                }
                Some(Annotation::FieldSeparate) => {
                    let last = separated.last_mut().expect("a separate inside a field");
                    assert!(!*last, "separated twice");
                    *last = true;
                }
                Some(Annotation::FieldEnd) => {
                    depth -= 1;
                    assert!(depth >= 0, "an end without a begin");
                    separated.pop();
                }
                _ => {}
            }
        }
    }
    assert_eq!(depth, 0, "a field left open");
}

#[test]
fn a_toc_updated_over_tracked_heading_edits_stays_whole_for_accept_and_reject_and_saves() {
    let bytes = file();
    let mut doc = read(&bytes);
    let who = aster_writer::Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    // A tracked rename of "Alpha".
    let alpha = find(&doc, "Alpha");
    record::delete(
        &mut doc,
        Some(&who),
        &Pos::new(alpha.clone(), 0),
        &Pos::new(alpha.clone(), 5),
    );
    record::insert_text(&mut doc, Some(&who), &Pos::new(alpha, 0), "Renamed", None);
    // The table is brought up to date (a change that is not tracked).
    let toc = doc.tocs().remove(0);
    let list = entries(&doc, toc.levels.clone());
    update_toc(&mut doc, &toc, &list).unwrap();
    assert_fields_whole(&doc);
    assert!(doc.has_changes());
    for resolve in [accept_all as fn(&mut Document) -> usize, reject_all] {
        let mut resolved = doc.clone();
        resolve(&mut resolved);
        assert!(!resolved.has_changes());
        assert_fields_whole(&resolved);
        assert_eq!(resolved.tocs().len(), 1);
        let out = save(bytes.clone(), &resolved).expect("saves");
        let back = read(&out);
        assert_fields_whole(&back);
        assert!(same_content(&back, &resolved));
        // A table of contents that was not rebuilt after the resolving
        // still updates.
        let mut again = back.clone();
        let toc = again.tocs().remove(0);
        let list = entries(&again, toc.levels.clone());
        update_toc(&mut again, &toc, &list).unwrap();
        assert_fields_whole(&again);
    }
}
