//! Character properties a level gives its runs: capitals, spacing, the kind
//! of underline and strikethrough, and highlight come from the shape's
//! `a:lstStyle` and from the master's text styles, and are written to the
//! file only where a run differs.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{Caps, Presentation, UnderlineKind};

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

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

fn with_parts(bytes: &[u8], edit: impl Fn(&str, String) -> String) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts(bytes) {
        let data = if name.ends_with(".xml") {
            edit(&name, String::from_utf8(data).unwrap()).into_bytes()
        } else {
            data
        };
        writer.start_file(name, options).unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn read(bytes: &[u8]) -> Presentation {
    Pptx.read(bytes.to_vec()).unwrap()
}

/// Slide 1: a text box whose list style sets capitals, spacing, a double
/// underline, a double strike and a highlight, with a plain run, a run that
/// turns capitals and spacing off and a run with its own underline; and a
/// title whose looks come from the master's title style.
fn deck() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    with_parts(&source, |name, xml| {
        match name {
        "ppt/slides/slide1.xml" => format!(
            r#"<p:sld {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Box"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="100000" y="100000"/><a:ext cx="5000000" cy="3000000"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr><p:txBody><a:bodyPr/><a:lstStyle><a:lvl1pPr><a:defRPr cap="all" spc="300" u="dbl" strike="dblStrike"><a:highlight><a:srgbClr val="FFFF00"/></a:highlight></a:defRPr></a:lvl1pPr></a:lstStyle><a:p><a:r><a:rPr lang="en-US"/><a:t>plain</a:t></a:r></a:p><a:p><a:r><a:rPr lang="en-US" cap="none" spc="0"/><a:t>off</a:t></a:r></a:p><a:p><a:r><a:rPr lang="en-US" u="sng" b="1"/><a:t>own</a:t></a:r></a:p></p:txBody></p:sp><p:sp><p:nvSpPr><p:cNvPr id="3" name="Title"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>head</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#
        ),
        "ppt/slideMasters/slideMaster1.xml" => xml.replace(
            "</p:titleStyle>",
            r#"<a:lvl1pPr><a:defRPr sz="3000" cap="small" spc="-150" strike="sngStrike" u="heavy"/></a:lvl1pPr></p:titleStyle>"#,
        ),
        _ => xml,
    }
    })
}

fn runs(p: &Presentation) -> Vec<aster_slides::Run> {
    p.slides[0]
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .filter_map(|s| s.text.as_ref())
        .flat_map(|b| b.paragraphs.iter())
        .flat_map(|para| para.runs.iter().cloned())
        .collect()
}

fn run<'a>(runs: &'a [aster_slides::Run], text: &str) -> &'a aster_slides::Run {
    runs.iter().find(|r| r.text == text).expect(text)
}

fn box_body(p: &mut Presentation) -> &mut aster_slides::TextBody {
    p.slides[0]
        .shapes
        .iter_mut()
        .find(|s| {
            !s.inherited
                && s.text
                    .as_ref()
                    .is_some_and(|t| t.plain_text().starts_with("plain"))
        })
        .unwrap()
        .text
        .as_mut()
        .unwrap()
}

#[test]
fn runs_inherit_the_new_character_properties_from_the_list_style_and_the_master() {
    let source = deck();
    let p = read(&source);
    let all = runs(&p);
    let plain = run(&all, "plain");
    assert_eq!(plain.caps, Caps::All);
    assert_eq!(plain.spacing, 3.0);
    assert!(plain.underline && plain.underline_kind == UnderlineKind::Double);
    assert!(plain.strike && plain.strike_double);
    assert_eq!(plain.highlight, Some([255, 255, 0, 255]));
    // A run that sets its own wins, also where it sets "none" or zero.
    let off = run(&all, "off");
    assert_eq!(off.caps, Caps::None);
    assert_eq!(off.spacing, 0.0);
    let own = run(&all, "own");
    assert_eq!(own.underline_kind, UnderlineKind::Single);
    assert!(own.bold);
    // The title takes them from the master's title style.
    let head = run(&all, "head");
    assert_eq!(head.caps, Caps::Small);
    assert_eq!(head.spacing, -1.5);
    assert!(head.strike && !head.strike_double);
    assert!(head.underline && head.underline_kind == UnderlineKind::Thick);
    // Nothing edited: the bytes are the same.
    let saved = save(source.clone(), &p).unwrap();
    assert_eq!(parts(&saved), parts(&source));
}

#[test]
fn an_edit_writes_only_what_differs_from_the_level() {
    let source = deck();
    let mut p = read(&source);
    let body = box_body(&mut p);
    // "plain": bold on, everything else as the level gives.
    body.paragraphs[0].runs[0].bold = true;
    // "off": capitals turned on by hand, spacing 2.
    body.paragraphs[1].runs[0].caps = Caps::Small;
    body.paragraphs[1].runs[0].spacing = 2.0;
    // "own": underline taken off.
    body.paragraphs[2].runs[0].underline = false;
    let saved = save(source, &p).unwrap();
    let xml = String::from_utf8(parts(&saved)["ppt/slides/slide1.xml"].clone()).unwrap();
    // The plain run adds only b="1".
    assert!(xml.contains(r#"<a:rPr lang="en-US" b="1"/>"#), "{xml}");
    let back = read(&saved);
    let all = runs(&back);
    let plain = run(&all, "plain");
    assert!(plain.bold && plain.caps == Caps::All && plain.spacing == 3.0);
    assert!(plain.underline_kind == UnderlineKind::Double && plain.strike_double);
    let off = run(&all, "off");
    assert_eq!((off.caps, off.spacing), (Caps::Small, 2.0));
    assert!(!run(&all, "own").underline);
}

#[test]
fn text_made_in_the_box_inherits_and_can_turn_a_level_property_off() {
    let source = deck();
    let mut p = read(&source);
    let body = box_body(&mut p);
    let levels = body.levels.clone().expect("levels");
    let mut fresh = aster_slides::Paragraph::new_at(0, &levels);
    let mut r = fresh.end.clone();
    r.text = "new".into();
    // Made at the level it has the level's properties.
    assert_eq!(r.caps, Caps::All);
    assert_eq!(r.spacing, 3.0);
    r.caps = Caps::None;
    r.underline = false;
    fresh.runs.push(r);
    body.paragraphs.push(fresh);
    let saved = save(source, &p).unwrap();
    let back = read(&saved);
    let all = runs(&back);
    let new = run(&all, "new");
    assert_eq!(new.caps, Caps::None, "an explicit cap=none is written");
    assert!(!new.underline, "an explicit u=none is written");
    assert_eq!(new.spacing, 3.0);
}
