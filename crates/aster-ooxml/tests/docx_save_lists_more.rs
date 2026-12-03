//! Multilevel lists: editing a level of a list the file has, the presets, and
//! the chapter preset that links the heading styles; what the file looks like
//! after saving and that it reads back as edited.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::list_levels::{LevelPatch, MultilevelPreset, apply_preset, set_list_level};
use aster_writer::edit::{change_level, list_levels};
use aster_writer::{Document, NumberFormat, Path, Pos, Suffix};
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

fn label(d: &Document, i: usize) -> String {
    p(d, i)
        .label
        .as_ref()
        .map(|l| l.text.clone())
        .unwrap_or_default()
}

const STYLES: &str = concat!(
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>"#,
);

const NUMBERING: &str = concat!(
    r#"<w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="multilevel"/>"#,
    r#"<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>"#,
    r#"<w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%2)"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr><w:futureThing w:x="1"/></w:lvl>"#,
    r#"<w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="lowerRoman"/><w:lvlText w:val="%3."/><w:lvlJc w:val="right"/><w:pPr><w:ind w:left="2160" w:hanging="180"/></w:pPr></w:lvl>"#,
    r#"</w:abstractNum>"#,
    r#"<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#,
);

const BODY: &str = concat!(
    r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>first</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>sub</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>sub two</w:t></w:r></w:p>"#,
    r#"<w:p><w:r><w:t>plain</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Chapter</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Section</w:t></w:r></w:p>"#,
);

fn listed() -> Vec<u8> {
    doc(BODY).styles(STYLES).numbering(NUMBERING).bytes()
}

fn lvl_of(text: &str, index: usize) -> String {
    let start = text.find(&format!(r#"<w:lvl w:ilvl="{index}""#)).unwrap();
    let end = text[start..].find("</w:lvl>").unwrap() + start;
    text[start..end].to_owned()
}

#[test]
fn an_edited_level_is_patched_in_place_and_reads_back() {
    let source = listed();
    let mut d = read(&source);
    assert_eq!(labels(&d), ["1.", "a)", "b)", "", "", ""]);
    let patch = LevelPatch {
        format: Some(NumberFormat::UpperLetter),
        text: Some("%1.%2".to_owned()),
        start: Some(2),
        suffix: Some(Suffix::Space),
        number_position: Some(300),
        text_indent: Some(1000),
        restart_after_higher: Some(false),
        ..LevelPatch::default()
    };
    assert_eq!(set_list_level(&mut d, &pos(1, 0), 1, &patch), Ok(true));
    assert_eq!(label(&d, 1), "1.B");
    assert_eq!(label(&d, 2), "1.C");
    let (out, back) = saved(&source, &d);
    // The numbering part and the document part (the items' indents) change;
    // nothing else does.
    assert_eq!(
        changed(&source, &out),
        vec![
            "word/document.xml".to_owned(),
            "word/numbering.xml".to_owned()
        ]
    );
    let (old, new) = (
        part(&source, "word/numbering.xml"),
        part(&out, "word/numbering.xml"),
    );
    assert_eq!(lvl_of(&old, 0), lvl_of(&new, 0));
    assert_eq!(lvl_of(&old, 2), lvl_of(&new, 2));
    let level = lvl_of(&new, 1);
    assert!(level.contains(r#"<w:futureThing w:x="1"/>"#), "{level}");
    assert!(level.contains(r#"<w:start w:val="2"/>"#), "{level}");
    assert!(
        level.contains(r#"<w:numFmt w:val="upperLetter"/>"#),
        "{level}"
    );
    assert!(level.contains(r#"<w:lvlRestart w:val="0"/>"#), "{level}");
    assert!(level.contains(r#"<w:suff w:val="space"/>"#), "{level}");
    assert!(level.contains(r#"<w:lvlText w:val="%1.%2"/>"#), "{level}");
    assert!(
        level.contains(r#"w:left="1000""#) && level.contains(r#"w:hanging="700""#),
        "{level}"
    );
    // The order of the children is the schema's.
    let at = |name: &str| level.find(name).unwrap();
    assert!(at("<w:start") < at("<w:numFmt") && at("<w:numFmt") < at("<w:lvlRestart"));
    assert!(at("<w:lvlRestart") < at("<w:suff") && at("<w:suff") < at("<w:lvlText"));
    assert!(
        at("<w:lvlText") < at("<w:lvlJc") && at("<w:lvlJc") < at("<w:pPr"),
        "{level}"
    );
    // Read back, the list is what it was edited to, and so are the labels.
    assert_eq!(d.numbering.lists[0].levels, back.numbering.lists[0].levels);
    assert_eq!(labels(&back), labels(&d));
    assert_eq!(p(&back, 1).props.indent_left, 1000);
}

fn labels(d: &Document) -> Vec<String> {
    (0..d.body.blocks.len()).map(|i| label(d, i)).collect()
}

#[test]
fn a_preset_on_plain_paragraphs_makes_a_definition_and_a_list() {
    let source = listed();
    let mut d = read(&source);
    assert_eq!(
        apply_preset(&mut d, &pos(3, 0), &pos(3, 0), MultilevelPreset::Legal),
        Ok(true)
    );
    change_level(&mut d, &pos(3, 0), &pos(3, 0), 1);
    assert_eq!(label(&d, 3), "1.1");
    let (out, back) = saved(&source, &d);
    let numbering = part(&out, "word/numbering.xml");
    // The old definition is as it was; a new one with nine levels follows.
    assert!(numbering.contains(&part(&source, "word/numbering.xml")[..60]));
    assert_eq!(numbering.matches("<w:abstractNum ").count(), 2);
    assert!(numbering.contains(r#"<w:lvlText w:val="%1.%2.%3"/>"#));
    assert_eq!(back.numbering.lists.len(), 2);
    assert_eq!(back.numbering.lists[1].levels, d.numbering.lists[1].levels);
    assert_eq!(labels(&back), labels(&d));
    assert_eq!(p(&back, 3).props.list, p(&d, 3).props.list);
    // The first list is untouched.
    assert_eq!(back.numbering.lists[0], read(&source).numbering.lists[0]);
}

#[test]
fn the_chapter_preset_writes_the_link_in_the_levels_and_the_styles() {
    let source = listed();
    let mut d = read(&source);
    assert_eq!(
        apply_preset(&mut d, &pos(4, 0), &pos(4, 0), MultilevelPreset::Chapter),
        Ok(true)
    );
    assert_eq!(label(&d, 4), "1");
    assert_eq!(label(&d, 5), "1.1");
    let (out, back) = saved(&source, &d);
    assert_eq!(
        changed(&source, &out),
        vec![
            "word/document.xml".to_owned(),
            "word/numbering.xml".to_owned(),
            "word/styles.xml".to_owned()
        ]
    );
    let numbering = part(&out, "word/numbering.xml");
    assert!(
        numbering.contains(r#"<w:pStyle w:val="Heading1"/>"#),
        "{numbering}"
    );
    assert!(
        numbering.contains(r#"<w:pStyle w:val="Heading2"/>"#),
        "{numbering}"
    );
    let styles = part(&out, "word/styles.xml");
    assert!(styles.contains("<w:numPr>"), "{styles}");
    // Read back: the styles carry the list and the headings are numbered.
    assert!(back.styles.get("Heading1").unwrap().para.list.is_some());
    assert_eq!(
        back.styles
            .get("Heading2")
            .unwrap()
            .para
            .list
            .map(|r| r.level),
        Some(1)
    );
    assert_eq!(labels(&back), labels(&d));
    let levels = list_levels::list_levels(&back, &pos(4, 0)).unwrap();
    assert_eq!(levels[0].linked_style.as_deref(), Some("Heading1"));
    assert_eq!(levels[1].linked_style.as_deref(), Some("Heading2"));
    // Taking the preset again changes nothing in the model.
    let mut again = back.clone();
    assert_eq!(
        apply_preset(
            &mut again,
            &pos(4, 0),
            &pos(4, 0),
            MultilevelPreset::Chapter
        ),
        Ok(false)
    );
}

#[test]
fn nothing_is_written_for_a_level_change_that_was_undone() {
    let source = listed();
    let mut d = read(&source);
    let patch = LevelPatch {
        text: Some("%2.".to_owned()),
        ..LevelPatch::default()
    };
    set_list_level(&mut d, &pos(1, 0), 1, &patch).unwrap();
    let back_patch = LevelPatch {
        text: Some("%2)".to_owned()),
        ..LevelPatch::default()
    };
    set_list_level(&mut d, &pos(1, 0), 1, &back_patch).unwrap();
    let (out, _) = saved(&source, &d);
    assert_eq!(
        parts(&out)["word/numbering.xml"],
        parts(&source)["word/numbering.xml"]
    );
}
