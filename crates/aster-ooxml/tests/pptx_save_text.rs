//! Saving text looks: line and paragraph spacing, fonts, superscript,
//! colours, the anchor, "shrink text on overflow", and notes that keep their
//! formatting. Each test reads what was saved back and checks that what was
//! not edited kept its bytes.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{Anchor, LineSpacing, ParaSpace, Presentation};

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

const FIRST: &str = r#"<a:p><a:pPr algn="ctr"><a:lnSpc><a:spcPct val="90000"/></a:lnSpc><a:buNone/></a:pPr><a:r><a:rPr lang="en-US" sz="2000" b="1"><a:solidFill><a:schemeClr val="accent1"/></a:solidFill><a:latin typeface="Arial"/></a:rPr><a:t>First</a:t></a:r></a:p>"#;
const SECOND: &str = r#"<a:p><a:pPr><a:spcBef><a:spcPts val="600"/></a:spcBef><a:spcAft><a:spcPct val="20000"/></a:spcAft></a:pPr><a:r><a:rPr lang="en-US"/><a:t>Second</a:t></a:r></a:p>"#;
const THIRD: &str =
    r#"<a:p><a:r><a:rPr lang="en-US" baseline="30000"/><a:t>Third</a:t></a:r></a:p>"#;

/// A blank deck whose first slide is one text box of three paragraphs.
fn deck() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    with_part(&source, "ppt/slides/slide1.xml", |_| {
        format!(
            r#"<p:sld {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Box"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="100000" y="100000"/><a:ext cx="5000000" cy="3000000"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr><p:txBody><a:bodyPr wrap="square" lIns="1000"><a:normAutofit/></a:bodyPr><a:lstStyle/>{FIRST}{SECOND}{THIRD}</p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#
        )
    })
}

fn xml_of(bytes: &[u8]) -> String {
    text(bytes, "ppt/slides/slide1.xml")
}

#[test]
fn spacing_is_read_and_saving_without_edits_changes_nothing() {
    let source = deck();
    let presentation = read(&source);
    let paragraphs = &presentation.slides[0].shapes[0]
        .text
        .as_ref()
        .unwrap()
        .paragraphs;
    assert_eq!(paragraphs[0].line_spacing, LineSpacing::Percent(0.9));
    assert_eq!(paragraphs[1].space_before, ParaSpace::Points(6.0));
    assert_eq!(paragraphs[1].space_after, ParaSpace::Percent(0.2));
    assert_eq!(paragraphs[2].line_spacing, LineSpacing::Percent(1.0));
    assert_eq!(paragraphs[2].runs[0].baseline, 30.0);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn changed_spacing_is_written_in_order_and_the_rest_kept() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    body.paragraphs[0].line_spacing = LineSpacing::Percent(1.5);
    body.paragraphs[2].space_before = ParaSpace::Points(12.0);
    body.paragraphs[2].line_spacing = LineSpacing::Points(30.0);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), ["ppt/slides/slide1.xml"]);
    let xml = xml_of(&saved);
    assert!(
        xml.contains(
            r#"<a:pPr algn="ctr"><a:lnSpc><a:spcPct val="150000"/></a:lnSpc><a:buNone/></a:pPr>"#
        ),
        "{xml}"
    );
    assert!(xml.contains(SECOND), "{xml}");
    assert!(
        xml.contains(r#"<a:pPr><a:lnSpc><a:spcPts val="3000"/></a:lnSpc><a:spcBef><a:spcPts val="1200"/></a:spcBef></a:pPr>"#),
        "{xml}"
    );
    let again = read(&saved);
    let paragraphs = &again.slides[0].shapes[0].text.as_ref().unwrap().paragraphs;
    assert_eq!(paragraphs[0].line_spacing, LineSpacing::Percent(1.5));
    assert_eq!(paragraphs[1].space_after, ParaSpace::Percent(0.2));
    assert_eq!(paragraphs[2].line_spacing, LineSpacing::Points(30.0));
    assert_eq!(paragraphs[2].space_before, ParaSpace::Points(12.0));
    // Back to what the level gives: the elements go.
    let mut presentation = again;
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    body.paragraphs[0].line_spacing = LineSpacing::Percent(1.0);
    let resaved = save(saved, &presentation).unwrap();
    assert!(
        xml_of(&resaved).contains(r#"<a:pPr algn="ctr"><a:buNone/></a:pPr>"#),
        "{}",
        xml_of(&resaved)
    );
}

#[test]
fn fonts_baseline_and_colour_go_in_the_run_properties() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    {
        let run = &mut body.paragraphs[0].runs[0];
        run.font = Some("Georgia".into());
        run.east_asian_font = Some("MS Mincho".into());
        run.color = Some([0x12, 0x34, 0x56, 0xFF]);
    }
    body.paragraphs[1].runs[0].baseline = -25.0;
    body.paragraphs[2].runs[0].baseline = 0.0;
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = xml_of(&saved);
    assert!(
        xml.contains(r#"<a:rPr lang="en-US" sz="2000" b="1"><a:solidFill><a:srgbClr val="123456"/></a:solidFill><a:latin typeface="Georgia"/><a:ea typeface="MS Mincho"/></a:rPr>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"baseline="-25000""#), "{xml}");
    assert!(!xml.contains(r#"baseline="30000""#), "{xml}");
    let again = read(&saved);
    let paragraphs = &again.slides[0].shapes[0].text.as_ref().unwrap().paragraphs;
    let run = &paragraphs[0].runs[0];
    assert_eq!(run.font.as_deref(), Some("Georgia"));
    assert_eq!(run.east_asian_font.as_deref(), Some("MS Mincho"));
    assert_eq!(run.color, Some([0x12, 0x34, 0x56, 0xFF]));
    assert_eq!(paragraphs[1].runs[0].baseline, -25.0);
    assert_eq!(paragraphs[2].runs[0].baseline, 0.0);
}

#[test]
fn the_anchor_and_the_shrink_scale_change_only_the_body_properties() {
    let source = deck();
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    body.anchor = Anchor::Middle;
    body.font_scale = 0.7;
    body.line_reduction = 0.2;
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = xml_of(&saved);
    assert!(
        xml.contains(r#"<a:bodyPr wrap="square" lIns="1000" anchor="ctr"><a:normAutofit fontScale="70000" lnSpcReduction="20000"/></a:bodyPr>"#),
        "{xml}"
    );
    for paragraph in [FIRST, SECOND, THIRD] {
        assert!(xml.contains(paragraph), "{xml}");
    }
    let again = read(&saved);
    let body = again.slides[0].shapes[0].text.as_ref().unwrap();
    assert_eq!(body.anchor, Anchor::Middle);
    assert_eq!((body.font_scale, body.line_reduction), (0.7, 0.2));
    assert!(body.shrink);
    let mut presentation = again;
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    body.font_scale = 1.0;
    body.line_reduction = 0.0;
    let resaved = save(saved, &presentation).unwrap();
    assert!(xml_of(&resaved).contains("<a:normAutofit/>"));
}

const NOTES_BODY: &str = r#"<a:p><a:r><a:rPr lang="en-US" b="1"/><a:t>Bold line</a:t></a:r></a:p><a:p><a:pPr lvl="1"><a:buChar char="-"/></a:pPr><a:r><a:rPr lang="en-US" i="1"/><a:t>Level line</a:t></a:r></a:p><a:p><a:r><a:rPr lang="en-US"/><a:t>Plain line</a:t></a:r></a:p>"#;

/// A deck with formatted notes and a slide number field on the notes page.
fn deck_with_notes() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    presentation.slides[0].notes = Some("x".into());
    let with_notes = save(source, &presentation).unwrap();
    with_part(&with_notes, "ppt/notesSlides/notesSlide1.xml", |xml| {
        let start = xml.find("<a:p>").unwrap();
        let end = xml.rfind("</a:p>").unwrap() + "</a:p>".len();
        let field = r#"<p:sp><p:nvSpPr><p:cNvPr id="9" name="Number"/><p:cNvSpPr/><p:nvPr><p:ph type="sldNum" idx="5"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="slidenum"><a:rPr lang="en-US"/><a:t>1</a:t></a:fld></a:p></p:txBody></p:sp>"#;
        let mut out = format!("{}{NOTES_BODY}{}", &xml[..start], &xml[end..]);
        let at = out.find("</p:spTree>").unwrap();
        out.insert_str(at, field);
        out
    })
}

#[test]
fn notes_keep_their_paragraphs_and_formatting_when_a_line_changes() {
    let source = deck_with_notes();
    let presentation = read(&source);
    assert_eq!(
        presentation.slides[0].notes.as_deref(),
        Some("Bold line\nLevel line\nPlain line")
    );
    // Nothing changed: nothing written.
    let same = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &same), Vec::<String>::new());

    let mut edited = presentation.clone();
    edited.slides[0].notes = Some("Bold line\nLevel LINE\nPlain line\nAdded line".into());
    let saved = save(source.clone(), &edited).unwrap();
    assert_eq!(
        changed(&source, &saved),
        ["ppt/notesSlides/notesSlide1.xml"]
    );
    let xml = text(&saved, "ppt/notesSlides/notesSlide1.xml");
    // The unchanged paragraphs are as written, the changed one keeps its
    // properties and its first run's, the added one takes the properties
    // of the paragraph before it.
    assert!(
        xml.contains(r#"<a:p><a:r><a:rPr lang="en-US" b="1"/><a:t>Bold line</a:t></a:r></a:p>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"<a:p><a:pPr lvl="1"><a:buChar char="-"/></a:pPr><a:r><a:rPr lang="en-US" i="1"/><a:t>Level LINE</a:t></a:r></a:p>"#), "{xml}");
    assert!(
        xml.contains(r#"<a:p><a:r><a:rPr lang="en-US"/><a:t>Plain line</a:t></a:r></a:p>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<a:rPr lang="en-US"/><a:t>Added line</a:t>"#),
        "{xml}"
    );
    // The field on the notes page survives.
    assert!(xml.contains(r#"type="slidenum""#), "{xml}");
    assert_eq!(
        read(&saved).slides[0].notes.as_deref(),
        Some("Bold line\nLevel LINE\nPlain line\nAdded line")
    );

    // A line taken out takes its paragraph with it.
    let mut edited = presentation;
    edited.slides[0].notes = Some("Bold line\nPlain line".into());
    let saved = save(source, &edited).unwrap();
    let xml = text(&saved, "ppt/notesSlides/notesSlide1.xml");
    assert!(!xml.contains("Level line"), "{xml}");
    assert!(
        xml.contains(r#"<a:rPr lang="en-US" b="1"/><a:t>Bold line"#),
        "{xml}"
    );
    assert_eq!(
        read(&saved).slides[0].notes.as_deref(),
        Some("Bold line\nPlain line")
    );
}

#[test]
fn spacing_is_inherited_from_the_list_style_and_the_reduction_is_read() {
    let source = with_part(&deck(), "ppt/slides/slide1.xml", |xml| {
        xml.replace(
            "<a:lstStyle/>",
            r#"<a:lstStyle><a:lvl1pPr><a:lnSpc><a:spcPct val="80000"/></a:lnSpc><a:spcBef><a:spcPct val="10000"/></a:spcBef></a:lvl1pPr></a:lstStyle>"#,
        )
        .replace(
            "<a:normAutofit/>",
            r#"<a:normAutofit fontScale="92500" lnSpcReduction="10000"/>"#,
        )
    });
    let presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_ref().unwrap();
    assert_eq!((body.font_scale, body.line_reduction), (0.925, 0.1));
    // Own spacing wins; the rest comes from the list style.
    assert_eq!(body.paragraphs[0].line_spacing, LineSpacing::Percent(0.9));
    assert_eq!(body.paragraphs[2].line_spacing, LineSpacing::Percent(0.8));
    assert_eq!(body.paragraphs[2].space_before, ParaSpace::Percent(0.1));
    assert_eq!(body.paragraphs[1].space_before, ParaSpace::Points(6.0));
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
    // A paragraph set to the spacing it inherits writes nothing.
    let mut edited = presentation;
    let body = edited.slides[0].shapes[0].text.as_mut().unwrap();
    body.paragraphs[2].line_spacing = LineSpacing::Percent(0.8);
    let saved = save(source.clone(), &edited).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}
