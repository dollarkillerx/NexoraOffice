//! "Based on", character styles and linked styles: what the file looks like
//! after saving and that it reads back as edited.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::char_style::{
    CharPatch, add_character_style, apply_character_style, modify_character_style,
    update_character_style_from,
};
use aster_writer::edit::style::{StyleError, StylePatch, modify_style};
use aster_writer::{Document, Path, Pos};
use docx_doc::{doc, p};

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

fn pos(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn saved(source: &[u8], edited: &Document) -> (Vec<u8>, Document) {
    let out = save(source.to_vec(), edited).expect("saves");
    (out.clone(), read(&out))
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

fn element(text: &str, id: &str) -> String {
    let start = text.find(&format!("w:styleId=\"{id}\"")).unwrap();
    let end = text[start..].find("</w:style>").unwrap() + start;
    text[start..end].to_owned()
}

fn assert_same_look(a: &Document, b: &Document) {
    let (pa, pb) = (a.paragraphs(), b.paragraphs());
    assert_eq!(pa.len(), pb.len());
    for ((path, x), (_, y)) in pa.iter().zip(&pb) {
        assert_eq!(x.props, y.props, "props of {path:?}");
        assert_eq!(x.base, y.base, "base of {path:?}");
        let (rx, ry): (Vec<_>, Vec<_>) = (
            x.runs
                .iter()
                .map(|r| (&r.text, &r.look, &r.style))
                .collect(),
            y.runs
                .iter()
                .map(|r| (&r.text, &r.look, &r.style))
                .collect(),
        );
        assert_eq!(rx, ry, "runs of {path:?}");
    }
}

const STYLES: &str = concat!(
    r#"<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="20"/></w:rPr></w:rPrDefault></w:docDefaults>"#,
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body Text"/><w:basedOn w:val="Normal"/><w:unknownThing/><w:pPr><w:spacing w:after="100"/></w:pPr><w:rPr><w:sz w:val="22"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Child"><w:name w:val="Child"/><w:basedOn w:val="Body"/><w:rPr><w:b/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Big"><w:name w:val="Big"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="300"/></w:pPr><w:rPr><w:sz w:val="30"/></w:rPr></w:style>"#,
    r#"<w:style w:type="character" w:styleId="Strong"><w:name w:val="Strong"/><w:qFormat/><w:futureThing w:x="1"/><w:rPr><w:b/></w:rPr></w:style>"#,
    r#"<w:style w:type="character" w:styleId="Emph"><w:name w:val="Emphasis"/><w:rPr><w:i/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:link w:val="QuoteChar"/><w:rPr><w:i/></w:rPr></w:style>"#,
    r#"<w:style w:type="character" w:customStyle="1" w:styleId="QuoteChar"><w:name w:val="Quote Char"/><w:link w:val="Quote"/><w:rPr><w:i/></w:rPr></w:style>"#,
);

const BODY: &str = concat!(
    r#"<w:p><w:pPr><w:pStyle w:val="Child"/></w:pPr><w:r><w:t>child text</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:pStyle w:val="Body"/></w:pPr><w:r><w:t xml:space="preserve">Hello </w:t></w:r><w:r><w:rPr><w:rStyle w:val="Strong"/></w:rPr><w:t>strong</w:t></w:r><w:r><w:rPr><w:sz w:val="40"/></w:rPr><w:t xml:space="preserve"> large</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:pStyle w:val="Quote"/></w:pPr><w:r><w:t>quoted</w:t></w:r></w:p>"#,
    r#"<w:p><w:r><w:rPr><w:rStyle w:val="QuoteChar"/></w:rPr><w:t>linked</w:t></w:r></w:p>"#,
);

fn styled() -> Vec<u8> {
    doc(BODY).styles(STYLES).bytes()
}

fn based(parent: Option<&str>) -> StylePatch {
    StylePatch {
        based_on: Some(parent.map(Into::into)),
        ..StylePatch::default()
    }
}

#[test]
fn a_new_parent_is_saved_in_the_style_and_nothing_else_is_rewritten() {
    let source = styled();
    let mut d = read(&source);
    assert_eq!(p(&d, 0).runs[0].look.size, 11.0);
    assert_eq!(modify_style(&mut d, "Child", &based(Some("Big"))), Ok(true));
    // The child's size now comes from Big; the paragraph follows.
    assert_eq!(p(&d, 0).runs[0].look.size, 15.0);
    assert!(p(&d, 0).runs[0].look.bold);
    assert_eq!(p(&d, 0).props.space_after, 300);
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/styles.xml".to_owned()]);
    assert_same_look(&d, &back);
    let (old, new) = (
        part(&source, "word/styles.xml"),
        part(&out, "word/styles.xml"),
    );
    for id in [
        "Normal",
        "Body",
        "Big",
        "Strong",
        "Emph",
        "Quote",
        "QuoteChar",
    ] {
        assert_eq!(element(&old, id), element(&new, id), "{id}");
    }
    let child = element(&new, "Child");
    assert!(child.contains(r#"<w:basedOn w:val="Big"/>"#), "{child}");
    assert!(!child.contains(r#"w:val="Body""#), "{child}");
    assert!(child.contains("<w:b/>"), "{child}");
    // No parent at all: the basedOn element goes.
    let mut d = read(&source);
    assert_eq!(modify_style(&mut d, "Child", &based(None)), Ok(true));
    assert_eq!(p(&d, 0).runs[0].look.size, 10.0);
    let (out, back) = saved(&source, &d);
    assert!(!element(&part(&out, "word/styles.xml"), "Child").contains("basedOn"));
    assert_same_look(&d, &back);
    // Refused ones change the part not at all.
    let mut d = read(&source);
    assert_eq!(
        modify_style(&mut d, "Body", &based(Some("Child"))),
        Err(StyleError::BasedOnCycle)
    );
    assert_eq!(
        modify_style(&mut d, "Body", &based(Some("Strong"))),
        Err(StyleError::BasedOnWrongKind)
    );
    assert_eq!(parts(&save(source.clone(), &d).unwrap()), parts(&source));
}

#[test]
fn a_character_style_applied_and_edited_survives_save_and_reload() {
    let source = styled();
    let mut d = read(&source);
    // Hello world: "Hello " gets Emph.
    assert_eq!(
        apply_character_style(&mut d, &pos(1, 0), &pos(1, 5), Some("Emph")),
        Ok(true)
    );
    assert_eq!(p(&d, 1).runs[0].style.as_deref(), Some("Emph"));
    assert!(p(&d, 1).runs[0].look.italic);
    let (out, back) = saved(&source, &d);
    // Only the document part changes; styles.xml is as it was.
    assert_eq!(changed(&source, &out), vec!["word/document.xml".to_owned()]);
    assert_same_look(&d, &back);
    assert_eq!(p(&back, 1).runs[0].style.as_deref(), Some("Emph"));
    // Taking the style away again gives the file back as it was.
    let mut d2 = back.clone();
    assert_eq!(
        apply_character_style(&mut d2, &pos(1, 0), &pos(1, 5), None),
        Ok(true)
    );
    let (out2, back2) = saved(&out, &d2);
    assert_same_look(&d2, &back2);
    assert!(
        back2
            .paragraphs()
            .iter()
            .all(|(_, q)| q.runs.iter().all(|r| r.style.as_deref() != Some("Emph")))
    );
    assert!(!part(&out2, "word/document.xml").contains("Emph"));

    // Editing the style: the text that has it follows, the styles part is
    // rewritten inside the style only, the unknown child stays.
    let mut d = read(&source);
    let patch = CharPatch {
        color: Some(Some([0, 0, 255, 255])),
        size: Some(14.0),
        ..CharPatch::default()
    };
    assert_eq!(modify_character_style(&mut d, "Strong", &patch), Ok(true));
    assert_eq!(p(&d, 1).runs[1].look.color, Some([0, 0, 255, 255]));
    assert_eq!(p(&d, 1).runs[1].look.size, 14.0);
    assert_eq!(p(&d, 1).runs[2].look.size, 20.0, "direct size stays");
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/styles.xml".to_owned()]);
    assert_same_look(&d, &back);
    let (old, new) = (
        part(&source, "word/styles.xml"),
        part(&out, "word/styles.xml"),
    );
    for id in [
        "Normal",
        "Body",
        "Child",
        "Big",
        "Emph",
        "Quote",
        "QuoteChar",
    ] {
        assert_eq!(element(&old, id), element(&new, id), "{id}");
    }
    let strong = element(&new, "Strong");
    assert!(strong.contains(r#"<w:futureThing w:x="1"/>"#), "{strong}");
    assert!(
        strong.contains("<w:b/>") && strong.contains(r#"w:val="28""#),
        "{strong}"
    );
    assert!(strong.contains(r#"<w:color w:val="0000FF"/>"#), "{strong}");
}

#[test]
fn a_character_style_made_from_the_caret_is_written_whole_and_read_back() {
    let source = styled();
    let mut d = read(&source);
    // The large run sets its size itself.
    let id = add_character_style(&mut d, "Huge", None, Some(&pos(1, 15))).unwrap();
    assert_eq!(p(&d, 1).runs[2].style.as_deref(), Some(&*id));
    let (out, back) = saved(&source, &d);
    assert_same_look(&d, &back);
    let styles = part(&out, "word/styles.xml");
    let made = element(&styles, &id);
    assert!(
        styles.contains(&format!(
            r#"<w:style w:type="character" w:customStyle="1" w:styleId="{id}">"#
        )),
        "{styles}"
    );
    assert!(!made.contains("<w:pPr>"), "{made}");
    assert_eq!(
        back.styles.get(&id).map(|s| (s.kind, s.run.size)),
        Some((aster_writer::StyleKind::Character, 20.0))
    );
    assert_eq!(p(&back, 1).runs[2].style.as_deref(), Some(&*id));
    // Update it from the text next to it.
    let mut d = back.clone();
    assert_eq!(
        update_character_style_from(&mut d, &id, &pos(1, 2)),
        Ok(false)
    );
    let _ = out;
}

#[test]
fn linked_styles_are_saved_with_the_same_run_properties() {
    let source = styled();
    let mut d = read(&source);
    assert_eq!(d.styles.links.len(), 1);
    let patch = StylePatch {
        bold: Some(true),
        size: Some(12.0),
        ..StylePatch::default()
    };
    assert_eq!(modify_style(&mut d, "Quote", &patch), Ok(true));
    assert!(d.styles.get("QuoteChar").unwrap().run.bold);
    // The text with the linked character style follows.
    assert!(p(&d, 3).runs[0].look.bold);
    assert_eq!(p(&d, 3).runs[0].look.size, 12.0);
    let (out, back) = saved(&source, &d);
    assert_same_look(&d, &back);
    assert_eq!(changed(&source, &out), vec!["word/styles.xml".to_owned()]);
    let styles = part(&out, "word/styles.xml");
    for id in ["Quote", "QuoteChar"] {
        let e = element(&styles, id);
        assert!(
            e.contains("<w:b/>") && e.contains(r#"w:val="24""#),
            "{id}: {e}"
        );
        assert!(e.contains("<w:link "), "the link stays: {e}");
    }
    assert_eq!(back.styles.links.len(), 1);
}
