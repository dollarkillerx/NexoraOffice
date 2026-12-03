//! Saving what the format dialogs set: header and footer distance and
//! gutter, whole-table looks and alignment, distributed sizes, paragraph and
//! character formats. Each is saved, read again and compared; what was not
//! edited stays byte for byte.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::*;
use aster_writer::{Align, Document, LineSpacing, Path, Pos, RunPatch, VertAlign};
use docx_doc::{doc, p, t};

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

fn saved(source: &[u8], edited: &Document) -> (Vec<u8>, Document) {
    let out = save(source.to_vec(), edited).expect("saves");
    let back = read(&out);
    (out, back)
}

fn pos(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn paragraph(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"#)
}

const SECT: &str = r#"<w:sectPr w:rsidR="00A1"><w:pgSz w:w="11906" w:h="16838" w:code="9"/><w:pgMar w:top="1440" w:right="1800" w:bottom="1440" w:left="1800" w:header="851" w:footer="992" w:gutter="0"/><w:cols w:space="425"/><w:docGrid w:type="lines" w:linePitch="312"/></w:sectPr>"#;

fn simple() -> Vec<u8> {
    doc(&format!(
        "{}{}{}{SECT}",
        paragraph("one"),
        paragraph("two"),
        paragraph("three")
    ))
    .settings("<w:zoom w:percent=\"100\"/><w:compat/>")
    .bytes()
}

// ---------------------------------------------------------------------------
// Page setup
// ---------------------------------------------------------------------------

#[test]
fn header_footer_distance_and_gutter_change_only_their_attributes() {
    let source = simple();
    let mut d = read(&source);
    let mut setup = page_setup(&d, 0).unwrap();
    setup.margins.header = 300;
    setup.margins.gutter = 360;
    assert_eq!(
        set_page_setup(&mut d, PageScope::Section(0), &setup),
        Ok(true)
    );
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    let xml = part(&out, "word/document.xml");
    // The footer distance was not changed: its attribute is as it was.
    assert!(xml.contains(r#"w:footer="992""#), "{xml}");
    assert!(xml.contains(r#"w:header="300""#) && xml.contains(r#"w:gutter="360""#));
    assert!(xml.contains(r#"w:top="1440" w:right="1800" w:bottom="1440" w:left="1800""#));
    assert!(xml.contains(r#"<w:docGrid w:type="lines" w:linePitch="312"/>"#));
    assert_eq!(page_setup(&back, 0), Some(setup));
    // Now only the footer.
    setup.margins.footer = 500;
    set_page_setup(&mut d, PageScope::Section(0), &setup).unwrap();
    let (out, back) = saved(&source, &d);
    assert!(part(&out, "word/document.xml").contains(r#"w:footer="500""#));
    assert_eq!(page_setup(&back, 0), Some(setup));
    // No change at all: the file is the file.
    let d = read(&source);
    assert_eq!(save(source.clone(), &d).unwrap(), source);
}

// ---------------------------------------------------------------------------
// The whole table
// ---------------------------------------------------------------------------

fn tc(width: u32, text: &str) -> String {
    format!(
        r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/><w:noWrap/></w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#
    )
}

fn table_doc() -> Vec<u8> {
    let mut t = String::from(
        r#"<w:tbl><w:tblPr><w:tblW w:w="6000" w:type="dxa"/><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="1000" w:extra="a"/><w:gridCol w:w="2000" w:extra="b"/><w:gridCol w:w="3000" w:extra="c"/></w:tblGrid>"#,
    );
    for r in 0..3 {
        t += "<w:tr>";
        for c in 0..3u32 {
            t += &tc(1000 * (c + 1), &format!("r{r}c{c}"));
        }
        t += "</w:tr>";
    }
    t += "</w:tbl>";
    doc(&format!(
        "{}{t}{}{SECT}",
        paragraph("before"),
        paragraph("after")
    ))
    .bytes()
}

fn cpos(row: usize, cell: usize) -> Pos {
    Pos::new(Path::body(1).cell_block(row, cell, 0), 0)
}

#[test]
fn the_table_alignment_goes_in_its_properties_in_the_right_place() {
    let source = table_doc();
    let mut d = read(&source);
    assert!(set_table_align(&mut d, &cpos(1, 1), Align::Center));
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    let xml = part(&out, "word/document.xml");
    assert!(
        xml.contains(
            r#"<w:tblW w:w="6000" w:type="dxa"/><w:jc w:val="center"/><w:tblLayout w:type="fixed"/>"#
        ),
        "{xml}"
    );
    // The rest is as it was: grid attributes, cell properties, paragraphs.
    assert!(xml.contains(r#"<w:gridCol w:w="2000" w:extra="b"/>"#));
    assert_eq!(xml.matches("<w:noWrap/>").count(), 9);
    assert!(xml.contains(&paragraph("before")) && xml.contains(&paragraph("after")));
    assert_eq!(t(&back, 1).props.align, Align::Center);
    // Right, then left again (written out), then the same again.
    let mut d = back;
    assert!(set_table_align(&mut d, &cpos(0, 0), Align::Right));
    let (out2, back2) = saved(&out, &d);
    assert!(part(&out2, "word/document.xml").contains(r#"<w:jc w:val="right"/>"#));
    assert_eq!(t(&back2, 1).props.align, Align::Right);
    let mut d = back2;
    assert!(set_table_align(&mut d, &cpos(0, 0), Align::Left));
    let (out3, back3) = saved(&out2, &d);
    assert_eq!(t(&back3, 1).props.align, Align::Left);
    assert_eq!(
        part(&out3, "word/document.xml").matches("<w:jc ").count(),
        1
    );
}

#[test]
fn whole_table_borders_and_shading_are_written_in_every_cell() {
    let source = table_doc();
    let mut d = read(&source);
    let caret = cpos(0, 0);
    assert!(set_cell_borders(
        &mut d,
        &caret,
        &caret,
        BorderScope::Table,
        BorderPreset::All,
        &BorderLook {
            width: 4.5,
            color: Some([1, 2, 3, 255]),
        },
    ));
    assert!(set_shading(
        &mut d,
        &caret,
        &caret,
        BorderScope::Table,
        Some([250, 128, 7, 255])
    ));
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    let xml = part(&out, "word/document.xml");
    assert_eq!(xml.matches(r#"w:fill="FA8007""#).count(), 9);
    assert!(xml.contains(r#"w:sz="36""#) && xml.contains(r#"w:color="010203""#));
    assert_eq!(xml.matches("<w:noWrap/>").count(), 9);
    for row in &t(&back, 1).rows {
        for cell in &row.cells {
            assert_eq!(cell.shading, Some([250, 128, 7, 255]));
            for side in cell.borders {
                let line = side.unwrap();
                assert_eq!((line.width, line.color), (4.5, Some([1, 2, 3, 255])));
            }
        }
    }
    let look = cell_look_in(&back, &caret, &caret, BorderScope::Table).unwrap();
    assert!(look.borders.all && look.borders.outside && look.borders.inside);
}

#[test]
fn distributed_columns_and_rows_save_and_read_back() {
    let source = table_doc();
    let mut d = read(&source);
    let caret = cpos(0, 0);
    assert!(distribute_columns(
        &mut d,
        &caret,
        &caret,
        BorderScope::Table
    ));
    assert!(distribute_rows(
        &mut d,
        &caret,
        &caret,
        BorderScope::Table,
        1_800
    ));
    let (out, back) = saved(&source, &d);
    assert_eq!(t(&back, 1).columns, vec![2000, 2000, 2000]);
    let xml = part(&out, "word/document.xml");
    assert!(
        xml.contains(r#"<w:gridCol w:w="2000" w:extra="a"/>"#),
        "{xml}"
    );
    assert_eq!(
        xml.matches(r#"<w:tcW w:w="2000" w:type="dxa"/>"#).count(),
        9
    );
    assert_eq!(xml.matches(r#"w:hRule="atLeast""#).count(), 3);
    assert_eq!(
        row_heights(&back, &caret, &caret, BorderScope::Table),
        Some(vec![aster_writer::RowHeight::AtLeast(600); 3])
    );
    assert_eq!(xml.matches("<w:noWrap/>").count(), 9);
    // Exact width for two columns.
    let mut d = back;
    assert!(set_columns_width(
        &mut d,
        &caret,
        &cpos(0, 1),
        BorderScope::Cells,
        1500
    ));
    let (_, back2) = saved(&out, &d);
    assert_eq!(t(&back2, 1).columns, vec![1500, 1500, 2000]);
}

// ---------------------------------------------------------------------------
// Paragraph and character formats
// ---------------------------------------------------------------------------

#[test]
fn the_paragraph_format_is_written_and_read_back_and_other_paragraphs_stay() {
    let source = simple();
    let mut d = read(&source);
    let patch = ParagraphFormat {
        left_indent: Some(720),
        right_indent: Some(360),
        first_line: Some(-360),
        space_before: Some(120),
        space_after: Some(240),
        line: Some(LineSpacing::Exactly(300)),
        keep_with_next: Some(true),
        keep_lines_together: Some(true),
        widow_control: Some(false),
        page_break_before: Some(true),
    };
    assert_eq!(
        set_paragraph_format(&mut d, &pos(1, 0), &pos(1, 0), &patch),
        Ok(true)
    );
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    let xml = part(&out, "word/document.xml");
    for needle in [
        r#"w:left="720""#,
        r#"w:right="360""#,
        r#"w:hanging="360""#,
        r#"w:before="120""#,
        r#"w:after="240""#,
        r#"w:line="300""#,
        r#"w:lineRule="exact""#,
        "<w:keepNext/>",
        "<w:keepLines/>",
        "<w:pageBreakBefore/>",
        r#"<w:widowControl w:val="0"/>"#,
    ] {
        assert!(xml.contains(needle), "{needle} in {xml}");
    }
    let got = paragraph_format(&back, &pos(1, 0), &pos(1, 0));
    assert_eq!(got, patch);
    // The others: byte for byte.
    assert!(xml.contains(&paragraph("one")) && xml.contains(&paragraph("three")));
    assert_eq!(
        paragraph_format(&back, &pos(0, 0), &pos(2, 0)).left_indent,
        None
    );
    // A multiple and "at least".
    let mut d = back;
    let multiple = ParagraphFormat {
        line: Some(LineSpacing::Multiple(1.5)),
        ..ParagraphFormat::default()
    };
    set_paragraph_format(&mut d, &pos(1, 0), &pos(1, 0), &multiple).unwrap();
    let (_, back2) = saved(&out, &d);
    assert_eq!(p(&back2, 1).props.line, LineSpacing::Multiple(1.5));
    let least = ParagraphFormat {
        line: Some(LineSpacing::AtLeast(280)),
        ..ParagraphFormat::default()
    };
    let mut d = back2;
    set_paragraph_format(&mut d, &pos(1, 0), &pos(1, 0), &least).unwrap();
    let (_, back3) = saved(&out, &d);
    assert_eq!(p(&back3, 1).props.line, LineSpacing::AtLeast(280));
}

#[test]
fn the_character_format_is_written_and_read_back() {
    let source = simple();
    let mut d = read(&source);
    apply_run_patch(
        &mut d,
        &pos(1, 0),
        &pos(1, 2),
        &RunPatch {
            superscript: Some(true),
            small_caps: Some(true),
            double_strike: Some(true),
            hidden: Some(true),
            spacing: Some(-40),
            raise: Some(3.5),
            ..RunPatch::default()
        },
    );
    apply_run_patch(
        &mut d,
        &pos(2, 0),
        &pos(2, 5),
        &RunPatch {
            subscript: Some(true),
            caps: Some(true),
            ..RunPatch::default()
        },
    );
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    let xml = part(&out, "word/document.xml");
    for needle in [
        r#"<w:vertAlign w:val="superscript"/>"#,
        r#"<w:vertAlign w:val="subscript"/>"#,
        "<w:smallCaps/>",
        "<w:caps/>",
        "<w:dstrike/>",
        "<w:vanish/>",
        r#"<w:spacing w:val="-40"/>"#,
        r#"<w:position w:val="7"/>"#,
    ] {
        assert!(xml.contains(needle), "{needle} in {xml}");
    }
    let first = &p(&back, 1).runs[0].look;
    assert_eq!(first.position, VertAlign::Superscript);
    assert!(first.small_caps && first.double_strike && first.hidden && !first.strike);
    assert_eq!((first.spacing, first.raise), (-40, 3.5));
    assert_eq!(p(&back, 1).runs[0].text, "tw");
    assert!(!p(&back, 1).runs[1].look.small_caps);
    let third = &p(&back, 2).runs[0].look;
    assert_eq!(third.position, VertAlign::Subscript);
    assert!(third.caps);
    // The untouched paragraph is as it was.
    assert!(xml.contains(&paragraph("one")));
}
