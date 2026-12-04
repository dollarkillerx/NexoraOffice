//! Links on text and on shapes: reading `a:hlinkClick`, and saving links that
//! were made, changed or taken off. Each test reads what was saved back and
//! checks that what was not edited kept its bytes.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::edit::TextPos;
use aster_slides::{Link, LinkKind, Presentation};

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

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

fn text(bytes: &[u8], part: &str) -> String {
    String::from_utf8(parts(bytes)[part].clone()).unwrap()
}

fn read(bytes: &[u8]) -> Presentation {
    Pptx.read(bytes.to_vec()).unwrap()
}

fn with_part(bytes: &[u8], part: &str, edit: impl Fn(String) -> String) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts(bytes) {
        let data = if name == part {
            edit(String::from_utf8(data).unwrap()).into_bytes()
        } else {
            data
        };
        writer.start_file(name, options).unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A blank deck with two slides. The first has a text box of two
/// paragraphs: the first has a linked run (an address, with a tooltip) and a
/// plain one, the second a run that jumps to the next slide and one linked
/// to slide 2; and a rectangle that links to the web. The second slide is
/// empty.
fn deck() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let slide = presentation.layouts[4].slide.clone();
    presentation.slides.push(slide);
    let source = save(source, &presentation).unwrap();
    let source = with_part(&source, "ppt/slides/slide1.xml", |_| {
        format!(
            r#"<p:sld {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Box"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="100000" y="100000"/><a:ext cx="5000000" cy="3000000"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"><a:latin typeface="Arial"/><a:hlinkClick r:id="rId10" tooltip="the site &amp; more"/></a:rPr><a:t>Site</a:t></a:r><a:r><a:rPr lang="en-US"/><a:t> plain</a:t></a:r></a:p><a:p><a:r><a:rPr lang="en-US"><a:hlinkClick r:id="" action="ppaction://hlinkshowjump?jump=nextslide"/></a:rPr><a:t>Next</a:t></a:r><a:r><a:rPr lang="en-US"><a:hlinkClick r:id="rId11" action="ppaction://hlinksldjump"/><a:hlinkMouseOver r:id="rId10"/></a:rPr><a:t>Two</a:t></a:r></a:p></p:txBody></p:sp><p:sp><p:nvSpPr><p:cNvPr id="3" name="Rect"><a:hlinkClick r:id="rId12"/></p:cNvPr><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="100000" y="3500000"/><a:ext cx="1000000" cy="1000000"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr></p:sp></p:spTree></p:cSld></p:sld>"#
        )
    });
    with_part(&source, "ppt/slides/_rels/slide1.xml.rels", |rels| {
        rels.replace(
            "</Relationships>",
            &format!(
                r#"<Relationship Id="rId10" Type="{REL}/hyperlink" Target="https://example.com/a?b=1&amp;c=2" TargetMode="External"/><Relationship Id="rId11" Type="{REL}/slide" Target="slide2.xml"/><Relationship Id="rId12" Type="{REL}/hyperlink" Target="mailto:a@b.cn" TargetMode="External"/></Relationships>"#
            ),
        )
    })
}

fn slide_xml(bytes: &[u8]) -> String {
    text(bytes, "ppt/slides/slide1.xml")
}

fn rels_xml(bytes: &[u8]) -> String {
    text(bytes, "ppt/slides/_rels/slide1.xml.rels")
}

fn address(url: &str) -> Link {
    Link::new(LinkKind::Address(url.to_owned()))
}

#[test]
fn links_are_read_and_saving_without_edits_changes_nothing() {
    let source = deck();
    let presentation = read(&source);
    assert!(presentation.has_slide_ids());
    let slide = &presentation.slides[0];
    let body = slide.shapes[0].text.as_ref().unwrap();
    let first = body.paragraphs[0].runs[0].link.as_ref().unwrap();
    assert_eq!(
        first.kind,
        LinkKind::Address("https://example.com/a?b=1&c=2".to_owned())
    );
    assert_eq!(first.tooltip.as_deref(), Some("the site & more"));
    assert_eq!(body.paragraphs[0].runs[1].link, None);
    assert_eq!(
        body.paragraphs[1].runs[0].link.as_ref().unwrap().kind,
        LinkKind::Next
    );
    assert_eq!(
        body.paragraphs[1].runs[1].link.as_ref().unwrap().kind,
        LinkKind::Slide(presentation.slides[1].id)
    );
    assert_eq!(
        slide.shapes[1].link.as_ref().unwrap().kind,
        LinkKind::Address("mailto:a@b.cn".to_owned())
    );
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_link_that_is_a_file_or_another_scheme_is_kept_but_never_followed() {
    let source = with_part(&deck(), "ppt/slides/_rels/slide1.xml.rels", |rels| {
        rels.replace("https://example.com/a?b=1&amp;c=2", "file:///etc/passwd")
    });
    let presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_ref().unwrap();
    let link = body.paragraphs[0].runs[0].link.as_ref().unwrap();
    assert!(matches!(&link.kind, LinkKind::Other(t) if t == "file:///etc/passwd"));
    assert_eq!(link.kind.openable(), None);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_new_address_is_a_relationship_and_an_element_in_schema_order() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    // " plain" in the first paragraph.
    body.set_link(
        TextPos::new(0, 4),
        TextPos::new(0, 10),
        Some(address("https://new.example.org/x?a=1&b=<2>").with_tooltip(Some("hi".into()))),
    );
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(
        changed(&source, &saved),
        ["ppt/slides/_rels/slide1.xml.rels", "ppt/slides/slide1.xml"]
    );
    let rels = rels_xml(&saved);
    assert!(
        rels.contains(&format!(
            r#"<Relationship Id="rId13" Type="{REL}/hyperlink" Target="https://new.example.org/x?a=1&amp;b=&lt;2&gt;" TargetMode="External"/>"#
        )),
        "{rels}"
    );
    let xml = slide_xml(&saved);
    assert!(
        xml.contains(r#"<a:rPr lang="en-US"><a:hlinkClick r:id="rId13" tooltip="hi"/></a:rPr><a:t> plain</a:t>"#),
        "{xml}"
    );
    // The first run (with its font before the link) is as it was.
    assert!(xml.contains(
        r#"<a:latin typeface="Arial"/><a:hlinkClick r:id="rId10" tooltip="the site &amp; more"/>"#
    ));
    let again = read(&saved);
    let body = again.slides[0].shapes[0].text.as_ref().unwrap();
    assert_eq!(
        body.paragraphs[0].runs[1].link,
        Some(address("https://new.example.org/x?a=1&b=<2>").with_tooltip(Some("hi".into())))
    );
}

#[test]
fn an_address_on_two_runs_is_one_relationship_and_an_existing_one_is_reused() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    // The same address as the first run, on " plain": reused (rId10).
    body.set_link(
        TextPos::new(0, 4),
        TextPos::new(0, 10),
        Some(address("https://example.com/a?b=1&c=2")),
    );
    // Two new runs with one new address: one relationship.
    for para in [0, 1] {
        let end = body.paragraphs[para].len();
        body.set_link(
            TextPos::new(para, end - 1),
            TextPos::new(para, end),
            Some(address("https://z.example.org/")),
        );
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let rels = rels_xml(&saved);
    assert_eq!(rels.matches("https://z.example.org/").count(), 1, "{rels}");
    assert_eq!(rels.matches("example.com").count(), 1, "{rels}");
    let xml = slide_xml(&saved);
    assert_eq!(xml.matches(r#"r:id="rId13""#).count(), 2, "{xml}");
    let again = read(&saved);
    let body = again.slides[0].shapes[0].text.as_ref().unwrap();
    assert!(body.paragraphs[0].runs.iter().all(|r| r.link.is_some()));
}

#[test]
fn taking_a_link_off_removes_the_element_and_the_relationship_nothing_uses() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    body.set_link(TextPos::new(0, 0), TextPos::new(0, 4), None);
    // The shape's link too.
    presentation.slides[0].shapes[1].link = None;
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = slide_xml(&saved);
    // rId10 is still named by `hlinkMouseOver` (kept as it is): its
    // relationship stays; rId12 was only the shape's.
    assert!(!xml.contains(r#"tooltip="the site"#), "{xml}");
    assert!(!xml.contains(r#"r:id="rId12""#), "{xml}");
    let rels = rels_xml(&saved);
    assert!(!rels.contains("rId12"), "{rels}");
    assert!(rels.contains("rId10"), "{rels}");
    assert!(rels.contains("rId11"), "{rels}");
    let again = read(&saved);
    let slide = &again.slides[0];
    assert!(
        slide.shapes[0].text.as_ref().unwrap().paragraphs[0]
            .runs
            .iter()
            .all(|r| r.link.is_none())
    );
    assert_eq!(slide.shapes[1].link, None);
    // Only the first paragraph and the shape were rewritten: the second
    // paragraph keeps its bytes.
    assert!(xml.contains(r#"<a:r><a:rPr lang="en-US"><a:hlinkClick r:id="" action="ppaction://hlinkshowjump?jump=nextslide"/></a:rPr><a:t>Next</a:t></a:r>"#), "{xml}");
}

#[test]
fn links_to_slides_and_jumps_are_written_with_their_actions() {
    let source = deck();
    let mut presentation = read(&source);
    // A third slide made here, and a link to it from the second.
    let slide = presentation.layouts[4].slide.clone();
    presentation.slides.push(slide);
    presentation.assign_slide_ids();
    let third = presentation.slides[2].id;
    let first = presentation.slides[0].id;
    let shape = &mut presentation.slides[0].shapes[1];
    shape.link = Some(Link::new(LinkKind::Slide(third)));
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    body.set_link(
        TextPos::new(0, 4),
        TextPos::new(0, 10),
        Some(Link::new(LinkKind::EndShow)),
    );
    body.set_link(
        TextPos::new(1, 0),
        TextPos::new(1, 4),
        Some(Link::new(LinkKind::First)),
    );
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = slide_xml(&saved);
    let rels = rels_xml(&saved);
    // The new slide is the third part, `slide3.xml`.
    assert!(
        rels.contains(&format!(r#"Type="{REL}/slide" Target="slide3.xml""#)),
        "{rels}"
    );
    assert!(
        xml.contains(r#"<a:hlinkClick r:id="" action="ppaction://hlinkshowjump?jump=endshow"/>"#),
        "{xml}"
    );
    assert!(
        xml.contains(
            r#"<a:hlinkClick r:id="" action="ppaction://hlinkshowjump?jump=firstslide"/>"#
        ),
        "{xml}"
    );
    assert!(
        xml.contains(r#"action="ppaction://hlinksldjump"/></p:cNvPr>"#),
        "{xml}"
    );
    let again = read(&saved);
    assert_eq!(again.slides.len(), 3);
    let slide = &again.slides[0];
    assert_eq!(
        slide.shapes[1].link.as_ref().unwrap().kind,
        LinkKind::Slide(again.slides[2].id)
    );
    let body = slide.shapes[0].text.as_ref().unwrap();
    assert_eq!(
        body.paragraphs[0].runs[1].link.as_ref().unwrap().kind,
        LinkKind::EndShow
    );
    assert_eq!(
        body.paragraphs[1].runs[0].link.as_ref().unwrap().kind,
        LinkKind::First
    );
    // The link to the second slide is still one, and the ids follow the
    // slides in the list.
    assert_eq!(
        body.paragraphs[1].runs[1].link.as_ref().unwrap().kind,
        LinkKind::Slide(again.slides[1].id)
    );
    let _ = first;
}

#[test]
fn a_deleted_slide_leaves_no_link_to_it_in_the_file() {
    let source = deck();
    let mut presentation = read(&source);
    let gone = presentation.slides.remove(1);
    aster_slides::link::drop_links_to(
        &mut presentation.slides,
        &std::collections::HashSet::from([gone.id]),
    );
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = slide_xml(&saved);
    let rels = rels_xml(&saved);
    assert!(!xml.contains("hlinksldjump"), "{xml}");
    assert!(!rels.contains("slide2.xml"), "{rels}");
    assert!(!parts(&saved).contains_key("ppt/slides/slide2.xml"));
    let again = read(&saved);
    assert_eq!(again.slides.len(), 1);
    assert!(
        again.slides[0].shapes[0].text.as_ref().unwrap().paragraphs[1].runs[1]
            .link
            .is_none()
    );
    // The jump to the next slide is not a link to a slide, and stays.
    assert_eq!(
        again.slides[0].shapes[0].text.as_ref().unwrap().paragraphs[1].runs[0]
            .link
            .as_ref()
            .unwrap()
            .kind,
        LinkKind::Next
    );
}

#[test]
fn a_link_on_a_new_shape_and_on_new_text_is_written() {
    use aster_slides::{Frame, Geometry, Paragraph, Role, Run, Shape, TextBody};
    let source = deck();
    let mut presentation = read(&source);
    let mut shape = Shape::new(
        Frame::new(1_000_000, 1_000_000, 2_000_000, 500_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.link = Some(address("https://shape.example.org/"));
    let mut body = TextBody::default();
    let mut paragraph = Paragraph::default();
    let mut run = Run::new("go", 18.0);
    run.link = Some(Link::new(LinkKind::Next));
    paragraph.runs.push(run);
    let mut run = Run::new(" or here", 18.0);
    run.link = Some(address("https://text.example.org/"));
    paragraph.runs.push(run);
    body.paragraphs.push(paragraph);
    shape.text = Some(body);
    presentation.slides[1].shapes.push(shape);
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, "ppt/slides/slide2.xml");
    let rels = text(&saved, "ppt/slides/_rels/slide2.xml.rels");
    assert!(rels.contains("https://shape.example.org/"), "{rels}");
    assert!(rels.contains("https://text.example.org/"), "{rels}");
    assert!(xml.contains("<p:cNvPr id="), "{xml}");
    assert!(xml.contains("jump=nextslide"), "{xml}");
    let again = read(&saved);
    let shape = again.slides[1].shapes.last().unwrap();
    assert_eq!(
        shape.link.as_ref().unwrap().kind,
        LinkKind::Address("https://shape.example.org/".to_owned())
    );
    let runs = &shape.text.as_ref().unwrap().paragraphs[0].runs;
    assert_eq!(runs[0].link.as_ref().unwrap().kind, LinkKind::Next);
    assert_eq!(
        runs[1].link.as_ref().unwrap().kind,
        LinkKind::Address("https://text.example.org/".to_owned())
    );
}

#[test]
fn a_link_that_cannot_be_written_is_left_out_and_never_breaks_the_file() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    body.set_link(
        TextPos::new(0, 4),
        TextPos::new(0, 10),
        Some(Link::new(LinkKind::Other("C:\\x.xlsx".into()))),
    );
    body.set_link(
        TextPos::new(1, 0),
        TextPos::new(1, 4),
        Some(Link::new(LinkKind::Address("https://a.cn/\u{1}".into()))),
    );
    // A link to a slide that is not there.
    body.set_link(
        TextPos::new(1, 4),
        TextPos::new(1, 7),
        Some(Link::new(LinkKind::Slide(9999))),
    );
    let saved = save(source.clone(), &presentation).unwrap();
    let again = read(&saved);
    let body = again.slides[0].shapes[0].text.as_ref().unwrap();
    assert!(body.paragraphs[0].runs[1].link.is_none());
    let xml = slide_xml(&saved);
    assert!(!xml.contains("x.xlsx"), "{xml}");
    assert!(!xml.contains("a.cn"), "{xml}");
    assert!(!xml.contains("rId14"), "{xml}");
}
