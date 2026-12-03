//! Saving the options of headers and footers, the numbering of pages and
//! the mirror margins: what changes in the package and what stays as it was.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::*;
use aster_writer::{Document, MarginalKind, MarginalSlot, NumberFormat, Path, Pos, StoryId};
use docx_doc::{doc, p};

const H: MarginalKind = MarginalKind::Header;
const F: MarginalKind = MarginalKind::Footer;
const DEF: MarginalSlot = MarginalSlot::Default;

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

fn has_part(bytes: &[u8], name: &str) -> bool {
    parts(bytes).contains_key(name)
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

fn assert_well_formed(bytes: &[u8]) {
    for (name, data) in parts(bytes) {
        if !(name.ends_with(".xml") || name.ends_with(".rels")) {
            continue;
        }
        let mut reader = quick_xml::Reader::from_reader(data.as_slice());
        let (mut depth, mut roots) = (0i32, 0);
        loop {
            match reader.read_event() {
                Ok(quick_xml::events::Event::Start(_)) => {
                    if depth == 0 {
                        roots += 1;
                    }
                    depth += 1;
                }
                Ok(quick_xml::events::Event::Empty(_)) => {
                    if depth == 0 {
                        roots += 1;
                    }
                }
                Ok(quick_xml::events::Event::End(_)) => depth -= 1,
                Ok(quick_xml::events::Event::Eof) => break,
                Ok(_) => {}
                Err(err) => panic!("{name} is not well-formed: {err}"),
            }
        }
        assert_eq!((depth, roots), (0, 1), "{name}");
    }
}

fn saved(source: &[u8], edited: &Document) -> (Vec<u8>, Document) {
    let out = save(source.to_vec(), edited).expect("saves");
    assert_well_formed(&out);
    let back = read(&out);
    (out, back)
}

fn sect(refs: &str, extra: &str) -> String {
    format!(
        r#"<w:sectPr w:rsidR="00A1">{refs}<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1800" w:bottom="1440" w:left="1800" w:header="851" w:footer="992" w:gutter="0"/>{extra}<w:cols w:space="425"/></w:sectPr>"#
    )
}

fn paragraph(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"#)
}

/// Three sections. The first names a header and a footer, the second names
/// the same header again and a header of its own for the first page, the
/// third names nothing.
fn three() -> Vec<u8> {
    let first = format!(
        "<w:p><w:pPr>{}</w:pPr><w:r><w:t>a</w:t></w:r></w:p>",
        sect(
            r#"<w:headerReference w:type="default" r:id="rIdH"/><w:footerReference w:type="default" r:id="rIdF"/>"#,
            ""
        )
    );
    let second = format!(
        "<w:p><w:pPr>{}</w:pPr><w:r><w:t>b</w:t></w:r></w:p>",
        sect(
            r#"<w:headerReference w:type="default" r:id="rIdH"/><w:headerReference w:type="first" r:id="rIdH2"/>"#,
            ""
        )
    );
    doc(&format!(
        "{first}{second}{}{}",
        paragraph("c"),
        sect("", "")
    ))
    .settings("<w:zoom w:percent=\"100\"/><w:defaultTabStop w:val=\"720\"/><w:compat/>")
    .marginal(
        "rIdH",
        "header",
        "header1.xml",
        "<w:p><w:r><w:t>head</w:t></w:r></w:p>",
    )
    .marginal(
        "rIdF",
        "footer",
        "footer1.xml",
        "<w:p><w:r><w:t>foot</w:t></w:r></w:p>",
    )
    .marginal(
        "rIdH2",
        "header",
        "header2.xml",
        "<w:p><w:r><w:t>first page</w:t></w:r></w:p>",
    )
    .bytes()
}

fn story_text(
    d: &Document,
    section: usize,
    kind: MarginalKind,
    slot: MarginalSlot,
) -> Option<String> {
    let id = existing_marginal(d, section, kind, slot)?;
    Some(
        d.story_blocks(id)?
            .iter()
            .filter_map(|b| b.as_paragraph())
            .map(|p| p.text())
            .collect::<Vec<_>>()
            .join("|"),
    )
}

fn type_into(d: &mut Document, section: usize, kind: MarginalKind, slot: MarginalSlot, text: &str) {
    let story = ensure_marginal(d, section, kind, slot).unwrap();
    let at = d.story_start(story).unwrap();
    insert_text(d, &at, text, None);
}

#[test]
fn an_edit_elsewhere_leaves_the_settings_and_every_section_as_they_were() {
    let source = three();
    let mut d = read(&source);
    // The second section's explicit reference to the first one's header
    // makes it linked in the model; it is not touched.
    assert!(is_linked(&d, 1, H, DEF));
    insert_text(&mut d, &Pos::new(Path::body(2), 0), "x", None);
    let (out, _) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    let (was, now) = (
        part(&source, "word/document.xml"),
        part(&out, "word/document.xml"),
    );
    let sects = |s: &str| s.matches("<w:sectPr").count();
    assert_eq!(sects(&was), 3);
    let cut = |s: &str, i: usize| {
        let a = s.match_indices("<w:sectPr").nth(i).unwrap().0;
        let b = a + s[a..].find("</w:sectPr>").unwrap();
        s[a..b].to_owned()
    };
    for i in 0..3 {
        assert_eq!(cut(&was, i), cut(&now, i));
    }
}

#[test]
fn different_odd_and_even_pages_is_one_element_of_the_settings() {
    let source = three();
    let mut d = read(&source);
    assert!(set_different_odd_even(&mut d, true));
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/settings.xml"]);
    let settings = part(&out, "word/settings.xml");
    assert!(
        settings.contains("<w:defaultTabStop w:val=\"720\"/><w:evenAndOddHeaders/><w:compat/>"),
        "{settings}"
    );
    assert!(different_odd_even(&back));
    // And off again: the settings are what they were.
    let mut d = back;
    assert!(set_different_odd_even(&mut d, false));
    let (again, _) = saved(&out, &d);
    assert_eq!(
        part(&again, "word/settings.xml"),
        part(&source, "word/settings.xml")
    );
}

#[test]
fn mirror_margins_and_the_gutter_position_are_written_to_the_settings() {
    let source = three();
    let mut d = read(&source);
    let mut setup = page_setup(&d, 0).unwrap();
    setup.mirror = true;
    setup.gutter_at_top = true;
    assert_eq!(
        set_page_setup(&mut d, PageScope::Document, &setup),
        Ok(true)
    );
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/settings.xml"]);
    let settings = part(&out, "word/settings.xml");
    assert!(
        settings.contains(
            "<w:zoom w:percent=\"100\"/><w:mirrorMargins/><w:gutterAtTop/><w:defaultTabStop"
        ),
        "{settings}"
    );
    assert!(page_setup(&back, 2).unwrap().mirror);
    assert!(page_setup(&back, 2).unwrap().gutter_at_top);
}

#[test]
fn a_file_with_no_settings_part_gets_one_for_a_switch() {
    let source = doc(&format!("{}{}", paragraph("a"), sect("", ""))).bytes();
    let mut d = read(&source);
    assert!(set_different_odd_even(&mut d, true));
    let (out, back) = saved(&source, &d);
    assert!(different_odd_even(&back));
    assert!(part(&out, "word/settings.xml").contains("<w:evenAndOddHeaders/>"));
    assert!(part(&out, "[Content_Types].xml").contains("/word/settings.xml"));
    // The same save with change tracking on makes one part, not two.
    let mut d = read(&source);
    d.settings.track_changes = true;
    assert!(set_different_odd_even(&mut d, true));
    let (out, back) = saved(&source, &d);
    assert!(back.settings.track_changes && back.settings.even_and_odd_headers);
    let n = parts(&out)
        .keys()
        .filter(|k| k.starts_with("word/settings"))
        .count();
    assert_eq!(n, 1);
}

#[test]
fn the_title_page_and_the_numbering_are_written_into_the_section() {
    let source = three();
    let mut d = read(&source);
    assert!(set_title_page(&mut d, 2, true));
    let numbering = PageNumbering {
        format: NumberFormat::UpperRoman,
        start: Some(3),
    };
    assert_eq!(set_page_numbering(&mut d, 2, &numbering), Ok(true));
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    let xml = part(&out, "word/document.xml");
    assert!(
        xml.contains(
            r#"<w:pgNumType w:start="3" w:fmt="upperRoman"/><w:cols w:space="425"/><w:titlePg/>"#
        ),
        "{xml}"
    );
    assert_eq!(title_page(&back, 2), Some(true));
    assert_eq!(page_numbering(&back, 2), Some(numbering));
    assert_eq!(title_page(&back, 1), Some(false));
}

#[test]
fn an_unlinked_header_is_a_copy_in_a_part_of_its_own() {
    let source = three();
    let mut d = read(&source);
    assert!(unlink(&mut d, 2, H, DEF));
    type_into(&mut d, 2, H, DEF, "!");
    let (out, back) = saved(&source, &d);
    assert!(has_part(&out, "word/header3.xml"));
    assert_eq!(story_text(&back, 0, H, DEF).as_deref(), Some("head"));
    assert_eq!(story_text(&back, 1, H, DEF).as_deref(), Some("head"));
    assert_eq!(story_text(&back, 2, H, DEF).as_deref(), Some("!head"));
    assert!(!is_linked(&back, 2, H, DEF));
    assert!(is_linked(&back, 1, H, DEF));
    // The first section's header part is as it was.
    assert_eq!(
        parts(&source)["word/header1.xml"],
        parts(&out)["word/header1.xml"]
    );
    let xml = part(&out, "word/document.xml");
    assert_eq!(xml.matches("<w:headerReference").count(), 4, "{xml}");
    let types = part(&out, "[Content_Types].xml");
    assert!(types.contains("/word/header3.xml"));
    assert!(part(&out, "word/_rels/document.xml.rels").contains("header3.xml"));
}

#[test]
fn linking_a_section_back_takes_its_part_its_relationship_and_its_override_with_it() {
    // First a save makes the header of the third section.
    let source = three();
    let mut d = read(&source);
    assert!(unlink(&mut d, 2, H, DEF));
    type_into(&mut d, 2, H, DEF, "own");
    let (made, back) = saved(&source, &d);
    assert!(has_part(&made, "word/header3.xml"));
    assert!(part(&made, "[Content_Types].xml").contains("/word/header3.xml"));
    // Then it is linked again.
    let mut d = back;
    assert!(link_to_previous(&mut d, 2, H, DEF));
    let (out, back) = saved(&made, &d);
    assert!(!has_part(&out, "word/header3.xml"));
    assert!(!part(&out, "[Content_Types].xml").contains("header3"));
    assert!(!part(&out, "word/_rels/document.xml.rels").contains("header3"));
    assert!(is_linked(&back, 2, H, DEF));
    assert_eq!(story_text(&back, 2, H, DEF).as_deref(), Some("head"));
    // The package is what the file was before the first save: every part, as
    // far as the bytes go (the relationships and the content types too).
    assert_eq!(changed(&source, &out), Vec::<String>::new());
}

#[test]
fn linking_a_section_that_named_its_own_header_takes_the_reference_out() {
    let source = three();
    let mut d = read(&source);
    // The first-page header of the second section is its own.
    assert!(!is_linked(&d, 1, H, MarginalSlot::First));
    // Link the second section's first-page slot: the section before shows
    // none, so it shows none now and the part has no user.
    assert!(link_to_previous(&mut d, 1, H, MarginalSlot::First));
    let (out, back) = saved(&source, &d);
    assert!(!has_part(&out, "word/header2.xml"));
    let xml = part(&out, "word/document.xml");
    assert!(!xml.contains("rIdH2"), "{xml}");
    assert!(!part(&out, "word/_rels/document.xml.rels").contains("header2.xml"));
    assert_eq!(story_text(&back, 1, H, MarginalSlot::First), None);
    assert_eq!(story_text(&back, 1, H, DEF).as_deref(), Some("head"));
    // The other references stay as they were.
    assert!(xml.contains(r#"<w:headerReference w:type="default" r:id="rIdH"/>"#));
}

#[test]
fn removing_the_header_of_the_first_section_leaves_no_reference_and_no_part() {
    let source = three();
    let mut d = read(&source);
    assert!(remove_marginal(&mut d, 0, H, DEF));
    let (out, back) = saved(&source, &d);
    // The second section named the header itself and goes on doing so? No:
    // it follows the first, which shows none now, so its reference goes too.
    for s in 0..3 {
        assert!(story_text(&back, s, H, DEF).is_none(), "section {s}");
    }
    assert!(!has_part(&out, "word/header1.xml"));
    let xml = part(&out, "word/document.xml");
    assert!(!xml.contains("rIdH\""), "{xml}");
    // The footer stays, and so does the first-page header of section 1.
    assert_eq!(story_text(&back, 2, F, DEF).as_deref(), Some("foot"));
    assert_eq!(
        story_text(&back, 1, H, MarginalSlot::First).as_deref(),
        Some("first page")
    );
}

#[test]
fn removing_the_header_of_a_later_section_writes_an_empty_header_of_its_own() {
    let source = three();
    let mut d = read(&source);
    assert!(remove_marginal(&mut d, 1, H, DEF));
    let (out, back) = saved(&source, &d);
    assert_eq!(story_text(&back, 0, H, DEF).as_deref(), Some("head"));
    assert_eq!(story_text(&back, 1, H, DEF).as_deref(), Some(""));
    assert_eq!(story_text(&back, 2, H, DEF).as_deref(), Some(""));
    assert!(has_part(&out, "word/header3.xml"));
    assert!(has_part(&out, "word/header1.xml"));
    // The reference of the section that named the first header again now
    // names the new one.
    let xml = part(&out, "word/document.xml");
    assert_eq!(xml.matches(r#"r:id="rIdH""#).count(), 1, "{xml}");
}

#[test]
fn undo_is_a_matter_of_the_whole_document() {
    // The operations work on a copy: the one before is untouched.
    let source = three();
    let before = read(&source);
    let mut after = before.clone();
    assert!(unlink(&mut after, 1, H, DEF));
    assert!(before != after);
    assert!(is_linked(&before, 1, H, DEF));
    let (out, _) = saved(&source, &before);
    assert_eq!(out, source);
}

#[test]
fn a_header_story_id_stays_valid_after_a_story_before_it_goes() {
    // Dropping the first story renumbers the second.
    let source = three();
    let mut d = read(&source);
    assert!(remove_marginal(&mut d, 0, H, DEF));
    let id = existing_marginal(&d, 0, F, DEF).unwrap();
    assert!(matches!(id, StoryId::Marginal(_)));
    assert!(p(&d, 0).section.is_some());
    let (_, back) = saved(&source, &d);
    assert_eq!(story_text(&back, 0, F, DEF).as_deref(), Some("foot"));
}

/// The header with a bookmark around a word and a page-number field.
fn bookmarked_header() -> Vec<u8> {
    let first = format!(
        "<w:p><w:pPr>{}</w:pPr><w:r><w:t>a</w:t></w:r></w:p>",
        sect(r#"<w:headerReference w:type="default" r:id="rIdH"/>"#, "")
    );
    doc(&format!("{first}{}{}", paragraph("b"), sect("", "")))
        .marginal(
            "rIdH",
            "header",
            "header1.xml",
            r#"<w:p><w:bookmarkStart w:id="3" w:name="Spot"/><w:r><w:t>word</w:t></w:r><w:bookmarkEnd w:id="3"/><w:r><w:t xml:space="preserve"> page </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
        )
        .bytes()
}

fn has_page_number(d: &Document, section: usize) -> bool {
    let id = existing_marginal(d, section, H, DEF).unwrap();
    d.paragraphs_in(id).iter().any(|(_, p)| {
        p.runs
            .iter()
            .any(|r| matches!(r.kind, aster_writer::Inline::PageNumber(_)))
    })
}

#[test]
fn an_unlinked_copy_of_a_header_has_no_second_bookmark_and_keeps_its_page_number() {
    let source = bookmarked_header();
    let mut d = read(&source);
    assert_eq!(d.bookmarks().len(), 1);
    assert!(has_page_number(&d, 0));
    assert!(unlink(&mut d, 1, H, DEF));
    let (out, back) = saved(&source, &d);
    let named: Vec<_> = back
        .bookmarks()
        .into_iter()
        .filter(|b| b.name == "Spot")
        .collect();
    assert_eq!(named.len(), 1, "one bookmark of that name");
    assert_eq!(named[0].story, StoryId::Marginal(0));
    assert!(!part(&out, "word/header2.xml").contains("bookmark"));
    assert!(has_page_number(&back, 0) && has_page_number(&back, 1));
    assert!(!is_linked(&back, 1, H, DEF));
    // What was read back is what the model was: a second save is the same.
    let again = save(out.clone(), &back).unwrap();
    assert_eq!(again, out);
    assert_eq!(story_text(&back, 1, H, DEF), story_text(&d, 1, H, DEF));
}

const PNG: [u8; 70] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64, 0x60, 0xf8, 0x5f,
    0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn header_picture(rid: &str) -> String {
    format!(
        r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="100000" cy="100000"/><wp:docPr id="1" name="P"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="{rid}"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
    )
}

fn header_rels(targets: &[(&str, &str)]) -> Vec<u8> {
    let items: String = targets
        .iter()
        .map(|(id, target)| {
            format!(
                r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{target}"/>"#
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{items}</Relationships>"#
    )
    .into_bytes()
}

#[test]
fn removing_a_header_takes_the_images_only_it_used_and_keeps_the_shared_one() {
    let first = format!(
        "<w:p><w:pPr>{}</w:pPr><w:r><w:t>a</w:t></w:r></w:p>",
        sect(r#"<w:headerReference w:type="default" r:id="rIdH"/>"#, "")
    );
    let second = format!(
        "<w:p><w:pPr>{}</w:pPr><w:r><w:t>b</w:t></w:r></w:p>",
        sect(r#"<w:headerReference w:type="default" r:id="rIdH2"/>"#, "")
    );
    let mut d = doc(&format!(
        "{first}{second}{}{}",
        paragraph("c"),
        sect("", "")
    ))
    .marginal("rIdH", "header", "header1.xml", &header_picture("rIdI1"))
    .marginal("rIdH2", "header", "header2.xml", &header_picture("rIdI2"));
    d.binary.push((
        "word/_rels/header1.xml.rels".into(),
        header_rels(&[("rIdI1", "own.png"), ("rIdI3", "shared.png")]),
    ));
    d.binary.push((
        "word/_rels/header2.xml.rels".into(),
        header_rels(&[("rIdI2", "shared.png")]),
    ));
    d.binary.push(("word/media/own.png".into(), PNG.to_vec()));
    d.binary
        .push(("word/media/shared.png".into(), PNG.to_vec()));
    let source = d.bytes();
    assert!(has_part(&source, "word/media/own.png"));
    let mut edited = read(&source);
    assert!(can_remove_marginal(&edited, 0, H, DEF));
    assert!(remove_marginal(&mut edited, 0, H, DEF));
    let (out, back) = saved(&source, &edited);
    assert!(!has_part(&out, "word/header1.xml"));
    assert!(!has_part(&out, "word/_rels/header1.xml.rels"));
    assert!(
        !has_part(&out, "word/media/own.png"),
        "the image only it used"
    );
    // The second section's header and its image are as they were.
    assert!(has_part(&out, "word/header2.xml"));
    assert!(has_part(&out, "word/media/shared.png"));
    assert_eq!(
        parts(&source)["word/header2.xml"],
        parts(&out)["word/header2.xml"]
    );
    assert!(story_text(&back, 1, H, DEF).is_some());
}

#[test]
fn a_tracked_section_change_with_a_removed_header_saves_without_a_dangling_reference() {
    let source = three();
    let mut d = read(&source);
    let who = aster_writer::Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    record::tracked(&mut d, Some(&who), |d| {
        assert!(set_title_page(d, 2, true));
        let numbering = PageNumbering {
            format: NumberFormat::UpperRoman,
            start: Some(3),
        };
        assert_eq!(set_page_numbering(d, 2, &numbering), Ok(true));
    });
    // Not tracked: the header of the first section goes.
    assert!(remove_marginal(&mut d, 0, H, DEF));
    let (out, back) = saved(&source, &d);
    let xml = part(&out, "word/document.xml");
    assert_eq!(xml.matches("<w:sectPrChange").count(), 1, "{xml}");
    let rels = part(&out, "word/_rels/document.xml.rels");
    for piece in xml.split("headerReference").skip(1) {
        let id = piece
            .split("r:id=\"")
            .nth(1)
            .and_then(|s| s.split('"').next());
        let id = id.expect("a relationship id");
        assert!(
            rels.contains(&format!("Id=\"{id}\"")),
            "{id} is not in {rels}"
        );
    }
    assert_eq!(back.changes().len(), 1);
    // Rejecting what was read back leaves the old section values and a
    // file that saves again.
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    assert_eq!(title_page(&rejected, 2), Some(false));
    assert_eq!(page_numbering(&rejected, 2).unwrap().start, None);
    let again = save(out, &rejected).unwrap();
    assert_well_formed(&again);
    assert!(!read(&again).has_changes());
}
