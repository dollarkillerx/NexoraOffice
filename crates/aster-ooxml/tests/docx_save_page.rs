//! Saving page setup, section breaks, endnotes and the look of cells and
//! paragraphs: what changes in the package and what stays as it was.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::*;
use aster_writer::{
    CellAlign, Document, Inline, MarginalKind, MarginalSlot, Path, Pos, Rgba, SectionStart, StoryId,
};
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

/// Save `edited`, read it back, and check the package is well formed.
fn saved(source: &[u8], edited: &Document) -> (Vec<u8>, Document) {
    let out = save(source.to_vec(), edited).expect("saves");
    assert_well_formed(&out);
    let back = read(&out);
    (out, back)
}

#[test]
fn a_page_setup_rewrites_only_what_changed_in_the_section() {
    let source = simple();
    let mut d = read(&source);
    let mut setup = page_setup(&d, 0).unwrap();
    setup = setup.with_orientation(Orientation::Landscape);
    setup.margins.top = 900;
    setup.columns.count = 2;
    setup.columns.separator = true;
    assert_eq!(
        set_page_setup(&mut d, PageScope::Section(0), &setup),
        Ok(true)
    );
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    let xml = part(&out, "word/document.xml");
    let was = part(&source, "word/document.xml");
    // Everything outside the section is as it was.
    let (a, b) = (
        was.find("<w:sectPr").unwrap(),
        xml.find("<w:sectPr").unwrap(),
    );
    assert_eq!(was[..a], xml[..b]);
    // Inside: the three children, the grid and the attribute kept.
    let sect = &xml[b..];
    assert!(sect.starts_with(r#"<w:sectPr w:rsidR="00A1">"#), "{sect}");
    assert!(sect.contains(r#"<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>"#));
    assert!(sect.contains(r#"w:top="900""#), "{sect}");
    assert!(
        sect.contains(r#"<w:cols w:space="425" w:num="2" w:sep="1"/>"#),
        "{sect}"
    );
    assert!(sect.contains(r#"<w:docGrid w:type="lines" w:linePitch="312"/>"#));
    assert_eq!(page_setup(&back, 0), Some(setup));
}

#[test]
fn the_last_section_and_the_sections_before_it_each_get_the_setup() {
    let first = format!(
        "<w:p><w:pPr>{}</w:pPr><w:r><w:t>a</w:t></w:r></w:p>",
        SECT.replace("11906", "12240")
    );
    let source = doc(&format!("{first}{}{SECT}", paragraph("b"))).bytes();
    let mut d = read(&source);
    assert_eq!(d.sections().len(), 2);
    let mut setup = page_setup(&d, 1).unwrap();
    setup.margins.left = 720;
    set_page_setup(&mut d, PageScope::Document, &setup).unwrap();
    let (out, back) = saved(&source, &d);
    assert_eq!(page_setup(&back, 0), Some(setup));
    assert_eq!(page_setup(&back, 1), Some(setup));
    let xml = part(&out, "word/document.xml");
    assert_eq!(xml.matches(r#"w:left="720""#).count(), 2);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
}

#[test]
fn a_section_break_gives_two_sections_and_the_second_keeps_the_old_bytes() {
    let source = simple();
    let mut d = read(&source);
    insert_section_break(&mut d, &pos(1, 1), SectionStart::Continuous).unwrap();
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    assert_eq!(back.sections().len(), 2);
    let xml = part(&out, "word/document.xml");
    // The first section is a copy of the old one's bytes; the final one has
    // the break's type.
    assert_eq!(xml.matches("<w:sectPr").count(), 2);
    assert_eq!(xml.matches("w:linePitch=\"312\"").count(), 2);
    assert!(xml.matches("<w:type w:val=\"continuous\"/>").count() == 1);
    let sections = back.sections();
    assert_eq!(sections[0].1.start, SectionStart::NextPage);
    assert_eq!(sections[1].1.start, SectionStart::Continuous);
    assert_eq!(sections[0].1.page, sections[1].1.page);
    assert_eq!(back.paragraph(&Path::body(1)).unwrap().text(), "t");
    assert_eq!(back.paragraph(&Path::body(2)).unwrap().text(), "wo");
    // The paragraph before the break carries the first section.
    assert!(back.paragraph(&Path::body(1)).unwrap().section.is_some());
}

#[test]
fn headers_follow_a_section_break_and_survive_its_removal() {
    let sect = |extra: &str| {
        format!(
            r#"<w:sectPr>{extra}<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1800" w:bottom="1440" w:left="1800" w:header="851" w:footer="992" w:gutter="0"/></w:sectPr>"#
        )
    };
    let first = format!(
        r#"<w:p><w:pPr>{}</w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#,
        sect(r#"<w:headerReference w:type="default" r:id="rIdH"/>"#)
    );
    let source = doc(&format!("{first}{}{}", paragraph("b"), sect("")))
        .marginal(
            "rIdH",
            "header",
            "header1.xml",
            "<w:p><w:r><w:t>head</w:t></w:r></w:p>",
        )
        .bytes();
    let original = read(&source);
    assert_eq!(original.sections().len(), 2);
    // Both show the header (the second inherits it).
    assert_eq!(original.sections()[1].1.headers.default, Some(0));
    // Take the first section's break out: the second must name the header.
    let mut d = original.clone();
    assert!(remove_section_break(&mut d, &Path::body(0)));
    let (out, back) = saved(&source, &d);
    assert_eq!(back.sections().len(), 1);
    assert_eq!(back.last_section.headers.default, Some(0));
    let xml = part(&out, "word/document.xml");
    assert_eq!(xml.matches("headerReference").count(), 1, "{xml}");
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    // A break inside the second section copies the setup and inherits.
    let mut d = original.clone();
    insert_section_break(&mut d, &pos(1, 1), SectionStart::NextPage).unwrap();
    let (_, back) = saved(&source, &d);
    assert_eq!(back.sections().len(), 3);
    for (_, section) in back.sections() {
        assert_eq!(section.headers.default, Some(0));
    }
}

#[test]
fn a_new_header_in_the_section_after_a_break_is_referenced_there_only() {
    let source = simple();
    let mut d = read(&source);
    insert_section_break(&mut d, &pos(1, 1), SectionStart::NextPage).unwrap();
    // A header for the second section only.
    let story = ensure_marginal(&mut d, 1, MarginalKind::Header, MarginalSlot::Default).unwrap();
    assert!(matches!(story, StoryId::Marginal(_)));
    let at = d.story_start(story).unwrap();
    insert_text(&mut d, &at, "second", None);
    let (out, back) = saved(&source, &d);
    let xml = part(&out, "word/document.xml");
    assert_eq!(xml.matches("<w:headerReference").count(), 1, "{xml}");
    let sections = back.sections();
    assert_eq!(sections[0].1.headers.default, None);
    assert!(sections[1].1.headers.default.is_some());
}

// ---------------------------------------------------------------------------
// Endnotes
// ---------------------------------------------------------------------------

#[test]
fn an_endnote_makes_the_part_with_its_separators_and_names_them_in_the_settings() {
    let source = simple();
    let mut d = read(&source);
    let selection = insert_endnote(&mut d, &pos(0, 3)).unwrap();
    insert_text(&mut d, &selection.focus, "note text", None);
    let (out, back) = saved(&source, &d);
    assert_eq!(
        changed(&source, &out),
        vec![
            "[Content_Types].xml",
            "word/_rels/document.xml.rels",
            "word/document.xml",
            "word/endnotes.xml",
            "word/settings.xml"
        ]
    );
    let notes = part(&out, "word/endnotes.xml");
    assert!(notes.contains(r#"<w:endnote w:type="separator" w:id="-1">"#));
    assert!(notes.contains(r#"<w:endnote w:type="continuationSeparator" w:id="0">"#));
    assert!(notes.contains(r#"<w:endnote w:id="1">"#), "{notes}");
    assert!(notes.contains("<w:endnoteRef/>"));
    assert!(notes.contains("note text"));
    assert!(part(&out, "word/document.xml").contains(r#"<w:endnoteReference w:id="1"/>"#));
    assert!(part(&out, "[Content_Types].xml").contains(
        r#"PartName="/word/endnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml""#
    ));
    assert!(part(&out, "word/_rels/document.xml.rels").contains(r#"Target="endnotes.xml""#));
    // The settings: only the new element, before `compat`.
    assert_eq!(
        part(&out, "word/settings.xml"),
        part(&source, "word/settings.xml").replace(
            "<w:compat/>",
            r#"<w:endnotePr><w:endnote w:id="-1"/><w:endnote w:id="0"/></w:endnotePr><w:compat/>"#
        )
    );
    assert_eq!(back.endnotes.notes.len(), 1);
    let note = back.endnotes.notes[0].blocks[0].as_paragraph().unwrap();
    assert!(note.text().contains("note text"));
    assert!(matches!(
        back.paragraph(&Path::body(0))
            .unwrap()
            .runs
            .last()
            .unwrap()
            .kind,
        Inline::Endnote(1)
    ));
}

#[test]
fn a_footnote_and_an_endnote_together_name_both_in_the_settings() {
    let source = simple();
    let mut d = read(&source);
    insert_footnote(&mut d, &pos(0, 3)).unwrap();
    insert_endnote(&mut d, &pos(1, 3)).unwrap();
    let (out, back) = saved(&source, &d);
    let settings = part(&out, "word/settings.xml");
    let foot = settings.find("<w:footnotePr>").unwrap();
    let end = settings.find("<w:endnotePr>").unwrap();
    assert!(
        foot < end && end < settings.find("<w:compat/>").unwrap(),
        "{settings}"
    );
    assert_eq!(back.footnotes.notes.len(), 1);
    assert_eq!(back.endnotes.notes.len(), 1);
}

#[test]
fn an_endnote_in_a_file_that_has_the_part_leaves_the_settings_alone() {
    let source = doc(&format!("{}{SECT}", paragraph("one")))
        .settings("<w:compat/>")
        .endnotes(
            r#"<w:endnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:endnote><w:endnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:endnote>"#,
        )
        .bytes();
    let mut d = read(&source);
    insert_endnote(&mut d, &pos(0, 3)).unwrap();
    let (out, _) = saved(&source, &d);
    assert_eq!(
        changed(&source, &out),
        vec!["word/document.xml", "word/endnotes.xml"]
    );
}

#[test]
fn a_package_without_settings_gets_the_part_and_no_settings() {
    let source = doc(&format!("{}{SECT}", paragraph("one"))).bytes();
    let mut d = read(&source);
    insert_endnote(&mut d, &pos(0, 3)).unwrap();
    let (out, back) = saved(&source, &d);
    assert!(!parts(&out).contains_key("word/settings.xml"));
    assert_eq!(back.endnotes.notes.len(), 1);
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

fn tc(width: u32, props: &str, text: &str) -> String {
    format!(
        r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/>{props}</w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#
    )
}

fn table_doc() -> Vec<u8> {
    let mut t = String::from(
        r#"<w:tbl><w:tblPr><w:tblW w:w="6000" w:type="dxa"/><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="FFFFFF"/><w:left w:val="single" w:sz="4" w:space="0" w:color="FFFFFF"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="FFFFFF"/><w:right w:val="single" w:sz="4" w:space="0" w:color="FFFFFF"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="FFFFFF"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="FFFFFF"/></w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="2000" w:extra="a"/><w:gridCol w:w="2100" w:extra="b"/><w:gridCol w:w="2200" w:extra="c"/></w:tblGrid>"#,
    );
    for r in 0..2 {
        t += "<w:tr>";
        for c in 0..3 {
            let props = if r == 0 && c == 0 {
                r#"<w:noWrap/><w:tcBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/></w:tcBorders><w:shd w:val="clear" w:color="auto" w:fill="EEEEEE"/>"#
            } else {
                ""
            };
            t += &tc(2000 + 100 * c as u32, props, &format!("r{r}c{c}"));
        }
        t += "</w:tr>";
    }
    t += "</w:tbl>";
    doc(&format!("{t}{}{SECT}", paragraph("after"))).bytes()
}

fn cpos(row: usize, cell: usize) -> Pos {
    Pos::new(Path::body(0).cell_block(row, cell, 0), 0)
}

#[test]
fn shading_borders_and_alignment_of_cells_are_written_in_the_cell_properties() {
    let source = table_doc();
    let mut d = read(&source);
    let red: Rgba = [255, 0, 0, 255];
    assert!(set_cell_shading(
        &mut d,
        &cpos(0, 1),
        &cpos(0, 2),
        Some(red)
    ));
    assert!(set_cell_align(
        &mut d,
        &cpos(1, 0),
        &cpos(1, 0),
        CellAlign::Center
    ));
    assert!(set_cell_borders(
        &mut d,
        &cpos(1, 1),
        &cpos(1, 1),
        BorderScope::Cells,
        BorderPreset::Outside,
        &BorderLook {
            width: 1.5,
            color: Some([0, 0, 255, 255]),
        },
    ));
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    let xml = part(&out, "word/document.xml");
    assert!(xml.contains(r#"w:fill="FF0000""#));
    assert!(xml.contains(r#"<w:vAlign w:val="center"/>"#));
    assert!(xml.contains(r#"w:sz="12""#) && xml.contains(r#"w:color="0000FF""#));
    // The table's own borders stay, and so do the lines of the cells that
    // were not touched.
    assert!(xml.contains("<w:tblBorders>"), "{xml}");
    assert_eq!(
        t(&back, 0).rows[0].cells[2].borders[0].unwrap().color,
        Some([255, 255, 255, 255])
    );
    // The unmodeled child and the first cell's own properties stay.
    assert!(xml.contains("<w:noWrap/>"));
    assert!(xml.contains(r#"w:fill="EEEEEE""#));
    // The grid is not rewritten.
    assert!(xml.contains(r#"<w:gridCol w:w="2000" w:extra="a"/>"#));
    let table = t(&back, 0);
    assert_eq!(table.rows[0].cells[1].shading, Some(red));
    assert_eq!(table.rows[0].cells[2].shading, Some(red));
    assert_eq!(table.rows[1].cells[0].align, CellAlign::Center);
    let b = table.rows[1].cells[1].borders;
    assert!(b.iter().all(Option::is_some));
    assert_eq!(b[0].unwrap().width, 1.5);
    assert_eq!(b[0].unwrap().color, Some([0, 0, 255, 255]));
}

#[test]
fn borders_and_shading_taken_away_are_written_as_nothing_not_left_out() {
    let source = table_doc();
    let mut d = read(&source);
    assert!(set_cell_shading(&mut d, &cpos(0, 0), &cpos(0, 0), None));
    assert!(set_cell_borders(
        &mut d,
        &cpos(0, 0),
        &cpos(0, 0),
        BorderScope::Cells,
        BorderPreset::None,
        &BorderLook::default(),
    ));
    let (out, back) = saved(&source, &d);
    let xml = part(&out, "word/document.xml");
    assert!(xml.contains(r#"w:fill="auto""#), "{xml}");
    assert!(xml.contains(r#"<w:top w:val="nil"/>"#), "{xml}");
    let cell = &t(&back, 0).rows[0].cells[0];
    assert_eq!(cell.shading, None);
    assert!(cell.borders.iter().all(Option::is_none));
}

#[test]
fn a_table_that_was_read_keeps_the_lines_of_its_cells_after_every_kind_of_change() {
    let source = table_doc();
    let white = Some([255, 255, 255, 255]);
    let check = |d: &Document| {
        let (out, back) = saved(&source, d);
        assert_well_formed(&out);
        let table = t(&back, 0);
        // Every cell that was there has lines, and the untouched ones the
        // table's white.
        assert!(
            table
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .filter(|c| c.borders[3].is_some_and(|b| b.color == white))
                .count()
                >= table.rows.len() * 3 - 3,
            "{}",
            part(&out, "word/document.xml")
        );
        assert!(
            table
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .all(|c| c.borders.iter().any(Option::is_some)),
            "{}",
            part(&out, "word/document.xml")
        );
    };
    let mut d = read(&source);
    insert_rows(&mut d, &cpos(1, 1), &cpos(1, 1), false);
    check(&d);
    let mut d = read(&source);
    insert_columns(&mut d, &cpos(0, 1), &cpos(0, 1), true);
    set_cell_shading(&mut d, &cpos(0, 0), &cpos(0, 0), Some([1, 2, 3, 255]));
    check(&d);
    let mut d = read(&source);
    set_cell_borders(
        &mut d,
        &cpos(0, 0),
        &cpos(0, 0),
        BorderScope::Cells,
        BorderPreset::All,
        &BorderLook {
            width: 2.0,
            color: Some([9, 9, 9, 255]),
        },
    );
    check(&d);
    // A table nobody touched is copied byte for byte.
    let d = read(&source);
    let (out, _) = saved(&source, &d);
    assert_eq!(out, source);
}

#[test]
fn the_attributes_of_the_columns_that_stay_are_kept() {
    let source = table_doc();
    let mut d = read(&source);
    // A column comes in at the right and the table shrinks to fit: widths
    // change, so the columns are matched in order.
    insert_columns(&mut d, &cpos(0, 1), &cpos(0, 1), false);
    let (out, back) = saved(&source, &d);
    let xml = part(&out, "word/document.xml");
    let grid = &xml[xml.find("<w:tblGrid>").unwrap()..xml.find("</w:tblGrid>").unwrap()];
    assert_eq!(grid.matches("<w:gridCol").count(), 4, "{grid}");
    assert!(grid.contains(r#"w:extra="a""#), "{grid}");
    assert_eq!(t(&back, 0).columns.len(), 4);
    // Deleting a column keeps the attributes of the other two.
    let mut d = read(&source);
    delete_columns(&mut d, &cpos(0, 1), &cpos(0, 1));
    let (out, back) = saved(&source, &d);
    let xml = part(&out, "word/document.xml");
    let grid = &xml[xml.find("<w:tblGrid>").unwrap()..xml.find("</w:tblGrid>").unwrap()];
    assert_eq!(grid.matches("<w:gridCol").count(), 2, "{grid}");
    assert!(grid.contains(r#"w:extra="a""#) && grid.contains(r#"w:extra="c""#));
    assert!(!grid.contains(r#"w:extra="b""#));
    assert_eq!(t(&back, 0).columns.len(), 2);
}

#[test]
fn a_merged_cell_split_in_two_reads_back_as_two_cells() {
    let source = table_doc();
    let mut d = read(&source);
    merge_cells(&mut d, &cpos(0, 0), &cpos(0, 2));
    split_cell(&mut d, &cpos(0, 0), 2, 1);
    let (out, back) = saved(&source, &d);
    let table = t(&back, 0);
    assert_eq!(table.rows[0].cells.len(), 2);
    // Two equal halves of 6300: the middle grid column is cut in two.
    assert_eq!(table.rows[0].cells[0].span, 2);
    assert_eq!(table.rows[0].cells[1].span, 2);
    assert_eq!(table.columns, vec![2000, 1150, 950, 2200]);
    assert_well_formed(&out);
}

// ---------------------------------------------------------------------------
// Paragraphs
// ---------------------------------------------------------------------------

#[test]
fn spacing_and_the_page_break_before_are_written_in_the_paragraph_properties() {
    let source = simple();
    let mut d = read(&source);
    set_space_before(&mut d, &pos(1, 0), &pos(1, 0), 240);
    set_space_after(&mut d, &pos(1, 0), &pos(2, 0), 120);
    set_page_break_before(&mut d, &pos(2, 0), &pos(2, 0), true);
    let (out, back) = saved(&source, &d);
    assert_eq!(changed(&source, &out), vec!["word/document.xml"]);
    let xml = part(&out, "word/document.xml");
    assert!(xml.contains("<w:pageBreakBefore/>"), "{xml}");
    assert!(xml.contains(r#"w:before="240""#));
    assert!(xml.contains(r#"w:after="120""#));
    assert_eq!(p(&back, 1).props.space_before, 240);
    assert_eq!(p(&back, 2).props.space_after, 120);
    assert!(p(&back, 2).props.page_break_before);
    assert!(!p(&back, 1).props.page_break_before);
    // The first paragraph is untouched, byte for byte.
    assert!(xml.starts_with(&part(&source, "word/document.xml")[..200]));
    // Taking them away again.
    let mut again = back.clone();
    set_page_break_before(&mut again, &pos(2, 0), &pos(2, 0), false);
    set_space_after(&mut again, &pos(1, 0), &pos(2, 0), 0);
    let out2 = save(out.clone(), &again).unwrap();
    let back2 = read(&out2);
    assert!(!p(&back2, 2).props.page_break_before);
    assert_eq!(p(&back2, 1).props.space_after, 0);
}

/// Every edge two cells of `table` share is the same line on both sides.
fn assert_shared_edges_agree(table: &aster_writer::Table) {
    let cells = |r: usize| &table.rows[r].cells;
    for r in 0..table.rows.len() {
        for c in 0..cells(r).len() {
            if c + 1 < cells(r).len() && cells(r)[c].span == 1 && cells(r)[c + 1].span == 1 {
                assert_eq!(
                    cells(r)[c].borders[2],
                    cells(r)[c + 1].borders[0],
                    "right of {r},{c}"
                );
            }
            if r + 1 < table.rows.len()
                && cells(r).len() == cells(r + 1).len()
                && cells(r)[c].span == 1
                && cells(r + 1)[c].span == 1
            {
                assert_eq!(
                    cells(r)[c].borders[3],
                    cells(r + 1)[c].borders[1],
                    "bottom of {r},{c}"
                );
            }
        }
    }
}

#[test]
fn a_border_preset_is_the_same_on_both_sides_of_every_shared_edge_after_saving() {
    let source = table_doc();
    for preset in [
        BorderPreset::None,
        BorderPreset::All,
        BorderPreset::Outside,
        BorderPreset::Inside,
    ] {
        let mut d = read(&source);
        assert!(
            set_cell_borders(
                &mut d,
                &cpos(0, 0),
                &cpos(0, 0),
                BorderScope::Cells,
                preset,
                &BorderLook {
                    width: 2.0,
                    color: Some([9, 9, 9, 255]),
                },
            ) || preset == BorderPreset::Inside
        );
        let (out, back) = saved(&source, &d);
        let table = t(&back, 0);
        assert_shared_edges_agree(table);
        // What was written is what was edited: the cell and its neighbours
        // read back with the same lines the model had.
        for (r, c) in [(0, 0), (0, 1), (1, 0)] {
            assert_eq!(
                table.rows[r].cells[c].borders,
                t(&d, 0).rows[r].cells[c].borders,
                "{preset:?} {r},{c}\n{}",
                part(&out, "word/document.xml")
            );
        }
    }
    // None: the table's white lines do not come back in a cell that says nil,
    // and the neighbours' facing lines say nil too.
    let mut d = read(&source);
    set_cell_borders(
        &mut d,
        &cpos(0, 0),
        &cpos(0, 0),
        BorderScope::Cells,
        BorderPreset::None,
        &BorderLook::default(),
    );
    let (_, back) = saved(&source, &d);
    let table = t(&back, 0);
    assert!(table.rows[0].cells[0].borders.iter().all(Option::is_none));
    assert_eq!(table.rows[0].cells[1].borders[0], None);
    assert_eq!(table.rows[1].cells[0].borders[1], None);
    assert!(table.rows[0].cells[1].borders[2].is_some());
    assert!(table.rows[1].cells[0].borders[3].is_some());
}

#[test]
fn no_borders_next_to_a_cell_merged_downwards_reads_back_the_same_on_both_sides() {
    let source = table_doc();
    let mut d = read(&source);
    // Merge the cells r0c1 and r1c1, then take the borders off r1c0.
    merge_cells(&mut d, &cpos(0, 1), &cpos(1, 1));
    set_cell_borders(
        &mut d,
        &cpos(1, 0),
        &cpos(1, 0),
        BorderScope::Cells,
        BorderPreset::None,
        &BorderLook::default(),
    );
    let (_, back) = saved(&source, &d);
    let table = t(&back, 0);
    // The first cell of the merge and the one that goes on both say nil on
    // the side facing r1c0.
    assert_eq!(table.rows[1].cells[1].borders[0], None);
    assert_eq!(table.rows[0].cells[1].borders[0], None);
    assert!(table.rows[1].cells[0].borders[2].is_none());
}
