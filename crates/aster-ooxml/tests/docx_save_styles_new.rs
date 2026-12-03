//! A style made in this session and changed afterwards: the saved file has
//! everything the style sets itself, and reads back the same.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::char_style::{
    CharPatch, add_character_style, apply_character_style, modify_character_style,
};
use aster_writer::edit::style::{StylePatch, add_style, modify_style};
use aster_writer::{Document, Path, Pos};
use docx_doc::doc;

fn part(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut entry = archive.by_name(name).unwrap();
    let mut text = String::new();
    entry.read_to_string(&mut text).unwrap();
    text
}

fn read(bytes: &[u8]) -> Document {
    Docx.read(bytes.to_vec()).unwrap()
}

fn element(text: &str, id: &str) -> String {
    let start = text.find(&format!("w:styleId=\"{id}\"")).unwrap();
    let end = text[start..].find("</w:style>").unwrap() + start;
    text[start..end].to_owned()
}

const STYLES: &str = concat!(
    r#"<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="20"/></w:rPr></w:rPrDefault></w:docDefaults>"#,
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body Text"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="100"/></w:pPr><w:rPr><w:sz w:val="22"/></w:rPr></w:style>"#,
);

const BODY: &str = r#"<w:p><w:r><w:t>Hello world</w:t></w:r></w:p>"#;

#[test]
fn a_character_style_made_here_and_changed_afterwards_is_saved_with_the_changes() {
    let source = doc(BODY).styles(STYLES).bytes();
    let mut d = read(&source);
    let id = add_character_style(&mut d, "AR", None, None).unwrap();
    let patch = CharPatch {
        bold: Some(true),
        strike: Some(true),
        highlight: Some(Some([255, 255, 0, 255])),
        color: Some(Some([0, 0, 255, 255])),
        ..CharPatch::default()
    };
    assert_eq!(modify_character_style(&mut d, &id, &patch), Ok(true));
    // A second change on top of the first.
    let more = CharPatch {
        italic: Some(true),
        ..CharPatch::default()
    };
    assert_eq!(modify_character_style(&mut d, &id, &more), Ok(true));
    let from = Pos::new(Path::body(0), 0);
    let to = Pos::new(Path::body(0), 5);
    assert_eq!(
        apply_character_style(&mut d, &from, &to, Some(&id)),
        Ok(true)
    );
    let out = save(source.clone(), &d).expect("saves");
    let back = read(&out);
    let made = element(&part(&out, "word/styles.xml"), &id);
    for want in [
        "<w:b/>",
        "<w:strike/>",
        "<w:i/>",
        r#"<w:highlight w:val="yellow"/>"#,
        r#"<w:color w:val="0000FF"/>"#,
    ] {
        assert!(made.contains(want), "{want} in {made}");
    }
    // Only what it sets itself: no size, no font.
    assert!(!made.contains("<w:sz "), "{made}");
    let (a, b) = (d.styles.get(&id).unwrap(), back.styles.get(&id).unwrap());
    assert_eq!(a.run, b.run);
    assert_eq!(a.own_run, b.own_run);
    let (pa, pb) = (&d.paragraphs()[0].1, &back.paragraphs()[0].1);
    let looks = |p: &aster_writer::Paragraph| {
        p.runs
            .iter()
            .map(|r| (r.text.clone(), r.look.clone(), r.style.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(looks(pa), looks(pb));
}

#[test]
fn a_paragraph_style_made_here_and_changed_afterwards_is_saved_with_the_changes() {
    let source = doc(BODY).styles(STYLES).bytes();
    let mut d = read(&source);
    let id = add_style(&mut d, "Mine", Some("Body"), None).unwrap();
    let patch = StylePatch {
        bold: Some(true),
        size: Some(18.0),
        space_after: Some(400),
        align: Some(aster_writer::Align::Center),
        ..StylePatch::default()
    };
    assert_eq!(modify_style(&mut d, &id, &patch), Ok(true));
    let out = save(source, &d).expect("saves");
    let back = read(&out);
    let made = element(&part(&out, "word/styles.xml"), &id);
    for want in [
        "<w:b/>",
        r#"w:val="36""#,
        r#"w:after="400""#,
        r#"<w:jc w:val="center"/>"#,
    ] {
        assert!(made.contains(want), "{want} in {made}");
    }
    let (a, b) = (d.styles.get(&id).unwrap(), back.styles.get(&id).unwrap());
    assert_eq!((&a.para, &a.run), (&b.para, &b.run));
}
