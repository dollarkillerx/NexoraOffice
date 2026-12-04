//! Saving the text formats of Slides batch 3: bullets and numbering,
//! indents, strikethrough, spacing, highlight, underline kinds, capitals and
//! the options of a text box. Each test reads what was saved back, checks
//! the order of the children the schema asks for, and that what was not
//! edited kept its bytes.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{AutoFit, BulletSize, Caps, List, Presentation, UnderlineKind};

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

fn xml_of(bytes: &[u8]) -> String {
    String::from_utf8(parts(bytes)["ppt/slides/slide1.xml"].clone()).unwrap()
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

const FIRST: &str = r#"<a:p><a:pPr marL="342900" indent="-342900"><a:buFont typeface="Arial"/><a:buChar char="&#8226;"/></a:pPr><a:r><a:rPr lang="en-US" sz="2000" b="1"><a:solidFill><a:schemeClr val="accent1"/></a:solidFill><a:latin typeface="Arial"/></a:rPr><a:t>First</a:t></a:r></a:p>"#;
const SECOND: &str = r#"<a:p><a:pPr algn="ctr"><a:spcBef><a:spcPts val="600"/></a:spcBef></a:pPr><a:r><a:rPr lang="en-US" u="sng"/><a:t>Second</a:t></a:r></a:p>"#;
const THIRD: &str = r#"<a:p><a:r><a:rPr lang="en-US"/><a:t>Third</a:t></a:r></a:p>"#;
const BODY: &str = r#"<a:bodyPr wrap="square" lIns="1000"><a:normAutofit/></a:bodyPr>"#;

/// A blank deck whose first slide is one text box of three paragraphs.
fn deck() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    with_part(&source, "ppt/slides/slide1.xml", |_| {
        format!(
            r#"<p:sld {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Box"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="100000" y="100000"/><a:ext cx="5000000" cy="3000000"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr><p:txBody>{BODY}<a:lstStyle/>{FIRST}{SECOND}{THIRD}</p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#
        )
    })
}

fn at(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("{needle} not in {haystack}"))
}

#[test]
fn saving_without_edits_changes_nothing() {
    let source = deck();
    let presentation = read(&source);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn bullet_colour_size_and_scheme_are_written_in_schema_order() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    body.paragraphs[0].bullet_look.color = Some([255, 0, 0, 255]);
    body.paragraphs[0].bullet_look.size = BulletSize::Percent(0.8);
    body.paragraphs[2].list = Some(List::Number("romanUcPeriod".into(), 3));
    body.renumber();
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), ["ppt/slides/slide1.xml"]);
    let xml = xml_of(&saved);
    // buClr, buSz, buFont, buChar: that order.
    let clr = at(&xml, r#"<a:buClr><a:srgbClr val="FF0000"/></a:buClr>"#);
    let size = at(&xml, r#"<a:buSzPct val="80000"/>"#);
    let font = at(&xml, r#"<a:buFont typeface="Arial"/>"#);
    let ch = at(&xml, "<a:buChar");
    assert!(clr < size && size < font && font < ch, "{xml}");
    assert!(
        xml.contains(r#"<a:buAutoNum type="romanUcPeriod" startAt="3"/>"#),
        "{xml}"
    );
    // The second paragraph kept its bytes.
    assert!(xml.contains(SECOND), "{xml}");
    let again = read(&saved);
    let paragraphs = &again.slides[0].shapes[0].text.as_ref().unwrap().paragraphs;
    assert_eq!(paragraphs[0].bullet_look.color, Some([255, 0, 0, 255]));
    assert_eq!(paragraphs[0].bullet_look.size, BulletSize::Percent(0.8));
    assert_eq!(
        paragraphs[2].list,
        Some(List::Number("romanUcPeriod".into(), 3))
    );
}

#[test]
fn indents_and_no_bullet_are_written() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    body.paragraphs[0].margin = 685_800;
    body.paragraphs[0].indent = -228_600;
    body.paragraphs[0].list = None;
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = xml_of(&saved);
    assert!(xml.contains(r#"marL="685800""#), "{xml}");
    assert!(xml.contains(r#"indent="-228600""#), "{xml}");
    // The level gives no bullet, so none needs to be said.
    assert!(!xml.contains("buChar"), "{xml}");
    assert!(xml.contains(SECOND) && xml.contains(THIRD), "{xml}");
    let again = read(&saved);
    let first = &again.slides[0].shapes[0].text.as_ref().unwrap().paragraphs[0];
    assert_eq!(
        (first.margin, first.indent, first.list.clone()),
        (685_800, -228_600, None)
    );
}

#[test]
fn character_formats_go_in_the_run_properties_in_order() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    {
        let run = &mut body.paragraphs[0].runs[0];
        run.strike = true;
        run.strike_double = true;
        run.spacing = 2.5;
        run.caps = Caps::Small;
        run.highlight = Some([255, 255, 0, 255]);
    }
    {
        let run = &mut body.paragraphs[1].runs[0];
        run.underline_kind = UnderlineKind::Wavy;
    }
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), ["ppt/slides/slide1.xml"]);
    let xml = xml_of(&saved);
    assert!(xml.contains(r#"strike="dblStrike""#), "{xml}");
    assert!(xml.contains(r#"spc="250""#), "{xml}");
    assert!(xml.contains(r#"cap="small""#), "{xml}");
    assert!(xml.contains(r#"u="wavy""#), "{xml}");
    // fill, highlight, latin: the schema order of the children.
    let fill = at(&xml, "<a:solidFill><a:schemeClr");
    let highlight = at(
        &xml,
        r#"<a:highlight><a:srgbClr val="FFFF00"/></a:highlight>"#,
    );
    let latin = at(&xml, r#"<a:latin typeface="Arial"/>"#);
    assert!(fill < highlight && highlight < latin, "{xml}");
    assert!(xml.contains(THIRD), "{xml}");
    let again = read(&saved);
    let paragraphs = &again.slides[0].shapes[0].text.as_ref().unwrap().paragraphs;
    let run = &paragraphs[0].runs[0];
    assert!(run.strike && run.strike_double);
    assert_eq!(run.spacing, 2.5);
    assert_eq!(run.caps, Caps::Small);
    assert_eq!(run.highlight, Some([255, 255, 0, 255]));
    assert_eq!(paragraphs[1].runs[0].underline_kind, UnderlineKind::Wavy);
    // Back to nothing: the attributes and the element go.
    let mut presentation = again;
    let run = &mut presentation.slides[0].shapes[0]
        .text
        .as_mut()
        .unwrap()
        .paragraphs[0]
        .runs[0];
    (
        run.strike,
        run.strike_double,
        run.spacing,
        run.caps,
        run.highlight,
    ) = (false, false, 0.0, Caps::None, None);
    let resaved = save(saved, &presentation).unwrap();
    let xml = xml_of(&resaved);
    // An attribute the file has says "none" and the element goes.
    assert!(
        xml.contains(r#"strike="noStrike""#) && xml.contains(r#"cap="none""#),
        "{xml}"
    );
    assert!(!xml.contains("spc=") && !xml.contains("highlight"), "{xml}");
}

#[test]
fn text_box_options_change_only_the_body_properties() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    assert_eq!(body.fit(), AutoFit::Shrink);
    body.set_fit(AutoFit::Grow);
    body.insets = [100_000, 50_000, 100_000, 50_000];
    body.wrap = false;
    body.columns = 2;
    body.column_spacing = 200_000;
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), ["ppt/slides/slide1.xml"]);
    let xml = xml_of(&saved);
    assert!(
        xml.contains("<a:spAutoFit/>") && !xml.contains("normAutofit"),
        "{xml}"
    );
    for needle in [
        r#"wrap="none""#,
        r#"lIns="100000""#,
        r#"tIns="50000""#,
        r#"rIns="100000""#,
        r#"bIns="50000""#,
        r#"numCol="2""#,
        r#"spcCol="200000""#,
    ] {
        assert!(xml.contains(needle), "{needle} in {xml}");
    }
    assert!(
        xml.contains(FIRST) && xml.contains(SECOND) && xml.contains(THIRD),
        "{xml}"
    );
    let again = read(&saved);
    let body = again.slides[0].shapes[0].text.as_ref().unwrap();
    assert_eq!(body.fit(), AutoFit::Grow);
    assert_eq!(body.insets, [100_000, 50_000, 100_000, 50_000]);
    assert!(!body.wrap);
    assert_eq!((body.columns, body.column_spacing), (2, 200_000));
    // No fit at all.
    let mut presentation = again;
    presentation.slides[0].shapes[0]
        .text
        .as_mut()
        .unwrap()
        .set_fit(AutoFit::None);
    let resaved = save(saved, &presentation).unwrap();
    assert!(xml_of(&resaved).contains("<a:noAutofit/>"));
}
