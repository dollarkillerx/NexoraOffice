//! Changing styles, list kinds and numbering, tab stops and clearing
//! formatting: what the file looks like after saving and that it reads back
//! as edited.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::list::{self, ListKind};
use aster_writer::edit::style::{
    StyleError, StylePatch, add_style, modify_style, style_format, update_style_from,
};
use aster_writer::edit::*;
use aster_writer::{Align, Document, LineSpacing, Path, Pos, TabAlign, TabLeader, TabStop};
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

fn pos(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn saved(source: &[u8], edited: &Document) -> (Vec<u8>, Document) {
    let out = save(source.to_vec(), edited).expect("saves");
    assert_well_formed(&out);
    let back = read(&out);
    (out, back)
}

/// The paragraphs of two documents look the same: properties, base look,
/// the look of every run and of the mark, and the labels.
fn assert_same_look(a: &Document, b: &Document) {
    let (pa, pb) = (a.paragraphs(), b.paragraphs());
    assert_eq!(pa.len(), pb.len());
    for ((path, x), (_, y)) in pa.iter().zip(&pb) {
        assert_eq!(x.props, y.props, "props of {path:?}");
        assert_eq!(x.base, y.base, "base of {path:?}");
        assert_eq!(x.mark, y.mark, "mark of {path:?}");
        assert_eq!(x.label, y.label, "label of {path:?}");
        let (rx, ry): (Vec<_>, Vec<_>) = (
            x.runs.iter().map(|r| (&r.text, &r.look)).collect(),
            y.runs.iter().map(|r| (&r.text, &r.look)).collect(),
        );
        assert_eq!(rx, ry, "runs of {path:?}");
    }
}

const STYLES: &str = concat!(
    r#"<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="20"/></w:rPr></w:rPrDefault></w:docDefaults>"#,
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body Text"/><w:basedOn w:val="Normal"/><w:unknownThing/><w:pPr><w:tabs><w:tab w:val="left" w:pos="1000"/><w:tab w:val="right" w:pos="5000"/></w:tabs><w:spacing w:after="100"/><w:jc w:val="left"/></w:pPr><w:rPr><w:sz w:val="22"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Child"><w:name w:val="Child"/><w:basedOn w:val="Body"/><w:rPr><w:b/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Big"><w:name w:val="Big"/><w:basedOn w:val="Body"/><w:pPr><w:spacing w:after="300"/></w:pPr><w:rPr><w:sz w:val="30"/></w:rPr></w:style>"#,
);

const BODY: &str = concat!(
    r#"<w:p><w:pPr><w:pStyle w:val="Body"/></w:pPr><w:r><w:t>plain</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:pStyle w:val="Body"/><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:sz w:val="40"/></w:rPr><w:t>direct</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:pStyle w:val="Child"/></w:pPr><w:r><w:t>child</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:pStyle w:val="Big"/></w:pPr><w:r><w:t>big</w:t></w:r></w:p>"#,
    r#"<w:p><w:r><w:t>normal</w:t></w:r></w:p>"#,
    r#"<w:p><w:pPr><w:pStyle w:val="Body"/><w:jc w:val="left"/></w:pPr><w:r><w:rPr><w:sz w:val="22"/></w:rPr><w:t>same as style</w:t></w:r></w:p>"#,
);

fn styled() -> Vec<u8> {
    doc(BODY)
        .styles(STYLES)
        .settings("<w:zoom w:percent=\"100\"/><w:compat/>")
        .bytes()
}

#[test]
fn a_style_change_resolves_everything_again_and_saves_only_the_style() {
    let source = styled();
    let mut d = read(&source);
    let before = style_format(&d, "Body").unwrap();
    assert_eq!(before.size, 11.0);
    assert_eq!(before.space_after, 100);
    let patch = StylePatch {
        size: Some(12.0),
        space_after: Some(120),
        align: Some(Align::Right),
        ..StylePatch::default()
    };
    assert_eq!(modify_style(&mut d, "Body", &patch), Ok(true));
    assert_eq!(modify_style(&mut d, "Body", &patch), Ok(false));

    // The style and the styles on it.
    assert_eq!(style_format(&d, "Body").unwrap().size, 12.0);
    assert_eq!(style_format(&d, "Child").unwrap().size, 12.0);
    assert_eq!(style_format(&d, "Child").unwrap().space_after, 120);
    // `Big` sets its own size and spacing: they stay.
    assert_eq!(style_format(&d, "Big").unwrap().size, 15.0);
    assert_eq!(style_format(&d, "Big").unwrap().space_after, 300);
    assert_eq!(style_format(&d, "Big").unwrap().align, Align::Right);

    // Paragraphs: direct formatting wins, the rest follows.
    assert_eq!(p(&d, 0).props.align, Align::Right);
    assert_eq!(p(&d, 0).props.space_after, 120);
    assert_eq!(p(&d, 0).base.size, 12.0);
    assert_eq!(p(&d, 0).runs[0].look.size, 12.0);
    assert_eq!(p(&d, 1).props.align, Align::Center);
    assert_eq!(p(&d, 1).runs[0].look.size, 20.0);
    assert_eq!(p(&d, 2).runs[0].look.size, 12.0);
    assert!(p(&d, 2).runs[0].look.bold);
    assert_eq!(p(&d, 3).runs[0].look.size, 15.0);
    assert_eq!(p(&d, 4).props.align, Align::Left);
    // Direct formatting that equals the old style's value still wins.
    assert_eq!(p(&d, 5).props.align, Align::Left);
    assert_eq!(p(&d, 5).runs[0].look.size, 11.0);

    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/styles.xml".to_owned()]);
    assert_same_look(&d, &back);
    // Only the style Body is rewritten; its unknown child stays.
    let (old, new) = (
        part(&source, "word/styles.xml"),
        part(&out, "word/styles.xml"),
    );
    let element = |text: &str, id: &str| {
        let start = text.find(&format!("w:styleId=\"{id}\"")).unwrap();
        let end = text[start..].find("</w:style>").unwrap() + start;
        text[start..end].to_owned()
    };
    for id in ["Normal", "Child", "Big"] {
        assert_eq!(element(&old, id), element(&new, id), "{id}");
    }
    let body = element(&new, "Body");
    assert!(body.contains("<w:unknownThing/>"), "{body}");
    assert!(body.contains(r#"w:val="24""#), "{body}");
    assert!(body.contains(r#"w:after="120""#), "{body}");
    assert!(body.contains(r#"w:val="right""#), "{body}");
    assert!(body.contains(r#"w:pos="1000""#), "{body}");
}

#[test]
fn a_style_change_with_a_bad_value_or_no_style_is_refused() {
    let mut d = read(&styled());
    let before = d.clone();
    let bad = StylePatch {
        size: Some(0.0),
        ..StylePatch::default()
    };
    assert!(modify_style(&mut d, "Body", &bad).is_err());
    assert!(modify_style(&mut d, "Nope", &StylePatch::default()).is_err());
    let line = StylePatch {
        line: Some(LineSpacing::Multiple(500.0)),
        ..StylePatch::default()
    };
    assert!(modify_style(&mut d, "Body", &line).is_err());
    assert_eq!(d, before);
}

#[test]
fn a_new_style_from_a_paragraph_takes_its_formatting() {
    let source = doc(concat!(
        r#"<w:p><w:pPr><w:jc w:val="center"/><w:spacing w:after="240"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val="28"/></w:rPr><w:t>Title</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>Other</w:t></w:r></w:p>"#
    ))
    .styles(STYLES)
    .bytes();
    let mut d = read(&source);
    assert_eq!(
        add_style(&mut d, "  ", None, None),
        Err(StyleError::EmptyName)
    );
    assert_eq!(
        add_style(&mut d, "normal", None, None),
        Err(StyleError::NameTaken)
    );
    let id = add_style(&mut d, "My Title", None, Some(&pos(0, 0))).unwrap();
    assert_eq!(&*id, "MyTitle");
    assert_eq!(p(&d, 0).props.style.as_deref(), Some("MyTitle"));
    let f = style_format(&d, "MyTitle").unwrap();
    assert_eq!(
        (f.align, f.space_after, f.size, f.bold),
        (Align::Center, 240, 14.0, true)
    );
    assert_eq!(f.based_on.as_deref(), Some("Normal"));
    assert_eq!(p(&d, 0).runs[0].look.size, 14.0);
    // A second one gets another id.
    let second = add_style(&mut d, "My Title 2", Some("MyTitle"), None).unwrap();
    assert_eq!(&*second, "MyTitle2");

    let (out, back) = saved(&source, &d);
    assert_eq!(
        changed(&source, &out),
        vec!["word/document.xml".to_owned(), "word/styles.xml".to_owned()]
    );
    assert_same_look(&d, &back);
    assert_eq!(
        style_format(&back, "MyTitle").unwrap(),
        style_format(&d, "MyTitle").unwrap()
    );
    let styles = part(&out, "word/styles.xml");
    assert!(styles.contains(r#"w:styleId="MyTitle""#));
    assert!(styles.contains(r#"w:customStyle="1""#));
    // The paragraph's own formatting is gone from its pPr.
    let document = part(&out, "word/document.xml");
    assert!(document.contains(r#"<w:pStyle w:val="MyTitle"/>"#));
    assert!(!document.contains("w:jc"), "{document}");
}

#[test]
fn a_style_is_updated_to_match_a_paragraph() {
    let source = doc(concat!(
        r#"<w:p><w:pPr><w:pStyle w:val="Body"/><w:jc w:val="right"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>one</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:pStyle w:val="Child"/></w:pPr><w:r><w:t>two</w:t></w:r></w:p>"#
    ))
    .styles(STYLES)
    .bytes();
    let mut d = read(&source);
    assert_eq!(update_style_from(&mut d, "Body", &pos(0, 0)), Ok(true));
    assert_eq!(update_style_from(&mut d, "Body", &pos(0, 0)), Ok(false));
    assert_eq!(style_format(&d, "Body").unwrap().align, Align::Right);
    assert!(style_format(&d, "Body").unwrap().italic);
    assert!(p(&d, 1).runs[0].look.italic);
    let (out, back) = saved(&source, &d);
    assert_same_look(&d, &back);
    assert_eq!(changed(&source, &out), vec!["word/styles.xml".to_owned()]);
}

#[test]
fn tab_stops_are_set_with_the_styles_dropped_ones_cleared() {
    let source = styled();
    let mut d = read(&source);
    let stop = |position, align, leader| TabStop {
        position,
        align,
        leader,
    };
    assert_eq!(tab_stops(&d, &pos(0, 0), &pos(0, 0)).unwrap().len(), 2);
    assert_eq!(tab_stops(&d, &pos(0, 0), &pos(4, 0)), None);
    // Keep the right stop, drop the left one, add a decimal one.
    let wanted = [
        stop(5000, TabAlign::Right, TabLeader::None),
        stop(2400, TabAlign::Decimal, TabLeader::Dots),
    ];
    assert_eq!(
        set_tab_stops(&mut d, &pos(0, 0), &pos(0, 0), &wanted),
        Ok(true)
    );
    assert_eq!(
        set_tab_stops(&mut d, &pos(0, 0), &pos(0, 0), &wanted),
        Ok(false)
    );
    let got = tab_stops(&d, &pos(0, 0), &pos(0, 0)).unwrap();
    assert_eq!(got[0].position, 2400);
    assert_eq!(
        set_tab_stops(&mut d, &pos(0, 0), &pos(0, 0), &[wanted[0], wanted[0]]),
        Err(TabError::TooClose)
    );
    assert_eq!(
        set_tab_stops(
            &mut d,
            &pos(0, 0),
            &pos(0, 0),
            &[stop(40_000, TabAlign::Left, TabLeader::None)]
        ),
        Err(TabError::PositionOutOfRange)
    );
    let many: Vec<TabStop> = (0..51)
        .map(|i| stop(i * 100, TabAlign::Left, TabLeader::None))
        .collect();
    assert_eq!(
        set_tab_stops(&mut d, &pos(0, 0), &pos(0, 0), &many),
        Err(TabError::TooMany)
    );

    let (out, back) = saved(&source, &d);
    assert_same_look(&d, &back);
    assert_eq!(back.paragraphs()[0].1.props.tabs, got);
    let document = part(&out, "word/document.xml");
    assert!(
        document.contains(r#"w:val="clear" w:pos="1000""#),
        "{document}"
    );
    assert!(document.contains(r#"w:leader="dot""#));
    // The stop equal to the style's is not written.
    assert!(!document.contains(r#"w:pos="5000""#), "{document}");
    assert_eq!(changed(&source, &out), vec!["word/document.xml".to_owned()]);
}

#[test]
fn the_default_tab_distance_is_saved_in_the_settings() {
    let source = styled();
    let mut d = read(&source);
    assert_eq!(default_tab(&d), 720);
    assert_eq!(set_default_tab(&mut d, 0), Err(TabError::DefaultOutOfRange));
    assert_eq!(
        set_default_tab(&mut d, 40_000),
        Err(TabError::DefaultOutOfRange)
    );
    assert_eq!(set_default_tab(&mut d, 360), Ok(true));
    assert_eq!(set_default_tab(&mut d, 360), Ok(false));
    let (out, back) = saved(&source, &d);
    assert_eq!(default_tab(&back), 360);
    assert_eq!(changed(&source, &out), vec!["word/settings.xml".to_owned()]);
    assert!(part(&out, "word/settings.xml").contains(r#"<w:defaultTabStop w:val="360"/>"#));
}

#[test]
fn a_list_kind_is_set_and_read_back() {
    let source = doc(r#"<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p><w:r><w:t>b</w:t></w:r></w:p><w:p><w:r><w:t>c</w:t></w:r></w:p>"#)
    .bytes();
    let mut d = read(&source);
    assert_eq!(list::list_kind_at(&d, &pos(0, 0), &pos(2, 0)), None);
    assert!(list::set_list_kind(
        &mut d,
        &pos(0, 0),
        &pos(1, 0),
        ListKind::LowerLetter
    ));
    assert!(!list::set_list_kind(
        &mut d,
        &pos(0, 0),
        &pos(1, 0),
        ListKind::LowerLetter
    ));
    assert_eq!(
        list::list_kind_at(&d, &pos(0, 0), &pos(1, 0)),
        Some(ListKind::LowerLetter)
    );
    assert_eq!(list::list_kind_at(&d, &pos(0, 0), &pos(2, 0)), None);
    // The paragraph after joins the list: the count goes on.
    assert!(list::set_list_kind(
        &mut d,
        &pos(2, 0),
        &pos(2, 0),
        ListKind::LowerLetter
    ));
    assert_eq!(p(&d, 2).label.as_ref().unwrap().text, "c.");
    assert!(list::set_list_kind(
        &mut d,
        &pos(2, 0),
        &pos(2, 0),
        ListKind::ChineseNumber
    ));
    assert_eq!(p(&d, 2).label.as_ref().unwrap().text, "一、");
    assert_eq!(p(&d, 1).label.as_ref().unwrap().text, "b.");
    let (out, back) = saved(&source, &d);
    assert_same_look(&d, &back);
    assert_eq!(
        list::list_kind_at(&back, &pos(0, 0), &pos(1, 0)),
        Some(ListKind::LowerLetter)
    );
    assert!(part(&out, "word/numbering.xml").contains("lowerLetter"));
}

const NUMBERING: &str = concat!(
    r#"<w:abstractNum w:abstractNumId="7"><w:multiLevelType w:val="hybridMultilevel"/>"#,
    r#"<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>"#,
    r#"</w:abstractNum><w:num w:numId="3"><w:abstractNumId w:val="7"/></w:num>"#
);

fn numbered(n: usize) -> Vec<u8> {
    let items: String = (0..n)
        .map(|i| {
            format!(
                r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>item {i}</w:t></w:r></w:p>"#
            )
        })
        .collect();
    doc(&items).numbering(NUMBERING).bytes()
}

fn label(d: &Document, i: usize) -> String {
    p(d, i)
        .label
        .as_ref()
        .map_or(String::new(), |l| l.text.clone())
}

#[test]
fn numbering_is_restarted_continued_and_set() {
    let source = numbered(5);
    let mut d = read(&source);
    let state = list::numbering_state(&d, &pos(3, 0));
    assert_eq!(state.number, Some(4));
    assert!(state.can_restart && state.can_set_value && !state.can_continue);
    assert!(!list::numbering_state(&d, &pos(0, 0)).can_restart);
    assert_eq!(list::numbering_state(&d, &pos(0, 0)).number, Some(1));
    assert!(!list::restart_numbering(&mut d, &pos(0, 0)));

    assert!(list::restart_numbering(&mut d, &pos(3, 0)));
    assert_eq!(
        (0..5).map(|i| label(&d, i)).collect::<Vec<_>>(),
        ["1.", "2.", "3.", "1.", "2."]
    );
    assert!(list::numbering_state(&d, &pos(3, 0)).can_continue);
    let (out, back) = saved(&source, &d);
    assert_same_look(&d, &back);
    let numbering = part(&out, "word/numbering.xml");
    assert!(
        numbering.contains("<w:startOverride w:val=\"1\"/>"),
        "{numbering}"
    );
    assert!(numbering.contains("<w:abstractNumId w:val=\"7\"/>"));
    // No second definition was made, the first one is as it was.
    assert_eq!(numbering.matches("<w:abstractNum ").count(), 1);
    assert!(numbering.starts_with(&part(&source, "word/numbering.xml")[..60]));

    assert!(list::set_number_value(&mut d, &pos(4, 0), 9));
    assert_eq!(label(&d, 4), "9.");
    assert!(!list::set_number_value(&mut d, &pos(4, 0), 0));
    assert!(!list::set_number_value(&mut d, &pos(4, 0), 32_768));
    assert!(list::set_number_value(&mut d, &pos(4, 0), 32_767));
    assert_eq!(label(&d, 4), "32767.");

    assert!(list::continue_numbering(&mut d, &pos(3, 0)));
    // The item with a value of its own is on a list of its own.
    assert_eq!(
        (0..5).map(|i| label(&d, i)).collect::<Vec<_>>(),
        ["1.", "2.", "3.", "4.", "32767."]
    );
    assert!(list::continue_numbering(&mut d, &pos(4, 0)));
    assert_eq!(
        (0..5).map(|i| label(&d, i)).collect::<Vec<_>>(),
        ["1.", "2.", "3.", "4.", "5."]
    );
    assert!(!list::continue_numbering(&mut d, &pos(0, 0)));
    let (_, back) = saved(&source, &d);
    assert_same_look(&d, &back);
}

#[test]
fn clearing_formatting_goes_back_to_the_style() {
    let source = doc(r#"<w:p><w:pPr><w:pStyle w:val="Body"/><w:jc w:val="center"/><w:ind w:left="500"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val="40"/><w:color w:val="FF0000"/></w:rPr><w:t>loud</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t> quiet</w:t></w:r></w:p>"#)
    .styles(STYLES)
    .bytes();
    let mut d = read(&source);
    // Half of the first run: the rest of the paragraph stays.
    assert!(clear_formatting(&mut d, &pos(0, 0), &pos(0, 2)));
    let runs = &p(&d, 0).runs;
    assert_eq!(runs[0].text, "lo");
    assert!(!runs[0].look.bold && runs[0].look.size == 11.0 && runs[0].look.color.is_none());
    assert!(runs[1].look.bold && runs[1].look.size == 20.0);
    assert_eq!(p(&d, 0).props.align, Align::Center);
    // The whole paragraph: the paragraph formatting goes too.
    assert!(clear_formatting(&mut d, &pos(0, 0), &pos(0, 10)));
    assert!(!clear_formatting(&mut d, &pos(0, 0), &pos(0, 10)));
    assert_eq!(p(&d, 0).props.align, Align::Left);
    assert_eq!(p(&d, 0).props.indent_left, 0);
    assert_eq!(p(&d, 0).props.style.as_deref(), Some("Body"));
    assert!(p(&d, 0).runs.iter().all(|r| r.look == p(&d, 0).base));
    let (_, back) = saved(&source, &d);
    assert_same_look(&d, &back);
}

#[test]
fn a_file_without_a_styles_part_gets_one_for_the_style_that_changed() {
    let source = doc(r#"<w:p><w:r><w:t>plain</w:t></w:r></w:p>"#).bytes();
    assert!(!parts(&source).contains_key("word/styles.xml"));
    let mut d = read(&source);
    let id = d.styles.default_style.clone().expect("a default style");
    let patch = StylePatch {
        size: Some(14.0),
        ..StylePatch::default()
    };
    assert_eq!(modify_style(&mut d, &id, &patch), Ok(true));
    let (out, back) = saved(&source, &d);
    assert!(parts(&out).contains_key("word/styles.xml"));
    assert_eq!(style_format(&back, &id).unwrap().size, 14.0);
    assert_eq!(p(&back, 0).runs[0].look.size, 14.0);
    assert_same_look(&d, &back);
}

#[test]
fn nothing_changes_in_a_file_when_no_style_was_touched() {
    let source = styled();
    let d = read(&source);
    let (out, _) = saved(&source, &d);
    assert_eq!(out, source);
}

fn settings_parts(out: &[u8]) -> Vec<String> {
    parts(out)
        .keys()
        .filter(|k| k.starts_with("word/settings"))
        .cloned()
        .collect()
}

#[test]
fn a_file_without_a_settings_part_gets_one_for_the_default_tab() {
    let source = doc(r#"<w:p><w:r><w:t>plain</w:t></w:r></w:p>"#).bytes();
    assert!(!parts(&source).contains_key("word/settings.xml"));
    let mut d = read(&source);
    assert_eq!(set_default_tab(&mut d, 360), Ok(true));
    let (out, back) = saved(&source, &d);
    assert_eq!(default_tab(&back), 360);
    assert_eq!(settings_parts(&out), vec!["word/settings.xml"]);
    let xml = part(&out, "word/settings.xml");
    assert!(xml.contains(r#"<w:defaultTabStop w:val="360"/>"#), "{xml}");
    assert!(part(&out, "[Content_Types].xml").contains("/word/settings.xml"));
    assert!(part(&out, "word/_rels/document.xml.rels").contains("settings.xml"));
}

#[test]
fn the_default_tab_and_another_switch_share_one_new_settings_part() {
    let source = doc(r#"<w:p><w:r><w:t>plain</w:t></w:r></w:p>"#).bytes();
    // With a page switch (made first) ...
    let mut d = read(&source);
    assert_eq!(set_default_tab(&mut d, 360), Ok(true));
    assert!(set_different_odd_even(&mut d, true));
    let (out, back) = saved(&source, &d);
    assert_eq!(settings_parts(&out), vec!["word/settings.xml"]);
    assert_eq!(default_tab(&back), 360);
    assert!(different_odd_even(&back));
    // ... and with change tracking (made before both).
    let mut d = read(&source);
    d.settings.track_changes = true;
    assert_eq!(set_default_tab(&mut d, 1000), Ok(true));
    assert!(set_different_odd_even(&mut d, true));
    let (out, back) = saved(&source, &d);
    assert_eq!(settings_parts(&out), vec!["word/settings.xml"]);
    assert_eq!(default_tab(&back), 1000);
    assert!(back.settings.track_changes && different_odd_even(&back));
    assert_eq!(
        part(&out, "[Content_Types].xml")
            .matches("/word/settings.xml")
            .count(),
        1
    );
}

#[test]
fn a_numbering_part_with_an_empty_root_takes_the_new_list() {
    let part_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering {}/>"#,
        docx_doc::NS
    );
    let source = doc(r#"<w:p><w:r><w:t>a</w:t></w:r></w:p>"#)
        .numbering_part(&part_xml)
        .bytes();
    let mut d = read(&source);
    assert!(list::set_list_kind(
        &mut d,
        &pos(0, 0),
        &pos(0, 0),
        ListKind::UpperRoman
    ));
    let (out, back) = saved(&source, &d);
    assert_eq!(
        list::list_kind_at(&back, &pos(0, 0), &pos(0, 0)),
        Some(ListKind::UpperRoman)
    );
    let xml = part(&out, "word/numbering.xml");
    assert!(
        xml.contains("upperRoman") && xml.ends_with("</w:numbering>"),
        "{xml}"
    );
    assert!(
        xml.contains("<w:abstractNum") && xml.contains("<w:num "),
        "{xml}"
    );
}

#[test]
fn a_style_change_in_a_file_with_tracked_formatting_rejects_to_the_old_direct_formatting_on_the_new_style()
 {
    let who = r#"w:id="5" w:author="Ann" w:date="2024-05-01T09:30:00Z""#;
    let body = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Body"/><w:jc w:val="center"/><w:pPrChange {who}><w:pPr><w:pStyle w:val="Body"/></w:pPr></w:pPrChange></w:pPr><w:r><w:rPr><w:b/><w:rPrChange w:id="6" w:author="Ann"><w:rPr/></w:rPrChange></w:rPr><w:t>tracked</w:t></w:r></w:p>"#
    );
    let source = doc(&body)
        .styles(STYLES)
        .settings("<w:zoom w:percent=\"100\"/><w:compat/>")
        .bytes();
    let mut d = read(&source);
    assert!(d.has_changes());
    let patch = StylePatch {
        size: Some(12.0),
        space_after: Some(120),
        ..StylePatch::default()
    };
    assert_eq!(modify_style(&mut d, "Body", &patch), Ok(true));
    let (out, back) = saved(&source, &d);
    assert!(back.has_changes());
    for mut document in [d.clone(), back.clone()] {
        reject_all(&mut document);
        let run = &p(&document, 0).runs[0];
        assert!(!run.look.bold, "the bold set by hand is gone");
        assert_eq!(run.look.size, 12.0, "the new size of the style");
        assert_eq!(p(&document, 0).props.space_after, 120);
        assert_eq!(p(&document, 0).props.align, Align::Left);
        assert!(!document.has_changes());
    }
    // Accepting what was read back keeps the formatting set by hand.
    let mut accepted = back;
    accept_all(&mut accepted);
    assert!(p(&accepted, 0).runs[0].look.bold);
    assert_eq!(p(&accepted, 0).props.align, Align::Center);
    assert!(part(&out, "word/styles.xml").contains("w:val=\"24\""));
}

#[test]
fn a_list_made_while_tracking_and_rejected_leaves_a_valid_numbering_part() {
    let source =
        doc(r#"<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p><w:r><w:t>b</w:t></w:r></w:p>"#).bytes();
    let who = aster_writer::Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    for accept in [false, true] {
        let mut d = read(&source);
        let (from, to) = (pos(0, 0), pos(1, 0));
        record::format(&mut d, Some(&who), &from, &to, |d| {
            assert!(list::set_list_kind(d, &from, &to, ListKind::LowerRoman));
        });
        assert!(d.has_changes());
        if accept {
            accept_all(&mut d);
        } else {
            reject_all(&mut d);
        }
        let (out, back) = saved(&source, &d);
        assert!(!back.has_changes());
        let listed = list::list_kind_at(&back, &pos(0, 0), &pos(1, 0));
        assert_eq!(listed.is_some(), accept);
        if parts(&out).contains_key("word/numbering.xml") {
            // Part and its relationship are there together and well formed
            // (`saved` checked that).
            assert!(part(&out, "[Content_Types].xml").contains("/word/numbering.xml"));
        }
    }
}
