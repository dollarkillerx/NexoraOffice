//! Saving edited tables: a table not edited keeps its bytes, an edit
//! rewrites only what it must, and the file reads back as edited.

mod common;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::table::{TableStyle, new_table_shape};
use aster_slides::{CellRange, Fill, Paragraph, Presentation, Role, Run, SlideLook, Table};
use common::package;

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

/// The table as PowerPoint writes it, indented, with an extension list on
/// a row, merged cells and an own fill: a header, a row with a merged
/// pair, and a row with a vertical merge.
const TABLE: &str = r#"<p:graphicFrame>
  <p:nvGraphicFramePr><p:cNvPr id="40" name="Table 39"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>
  <p:xfrm><a:off x="1000000" y="2000000"/><a:ext cx="6000000" cy="1200000"/></p:xfrm>
  <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table">
    <a:tbl>
      <a:tblPr firstRow="1" bandRow="1"><a:tableStyleId>{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}</a:tableStyleId></a:tblPr>
      <a:tblGrid>
        <a:gridCol w="2000000"><a:extLst><a:ext uri="{X}"/></a:extLst></a:gridCol>
        <a:gridCol w="2000000"/>
        <a:gridCol w="2000000"/>
      </a:tblGrid>
      <a:tr h="400000">
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>Name</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>Year</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>Note</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:extLst><a:ext uri="{R}"/></a:extLst>
      </a:tr>
      <a:tr h="400000">
        <a:tc gridSpan="2"><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="ja-JP" dirty="0"/><a:t>東京</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc hMerge="1"><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang="en-US"/></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc rowSpan="2"><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>tall</a:t></a:r></a:p></a:txBody><a:tcPr anchor="ctr"><a:solidFill><a:srgbClr val="FFFF00"/></a:solidFill></a:tcPr></a:tc>
      </a:tr>
      <a:tr h="400000">
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>A</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang="en-US"/></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc vMerge="1"><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang="en-US"/></a:p></a:txBody><a:tcPr/></a:tc>
      </a:tr>
    </a:tbl>
  </a:graphicData></a:graphic>
</p:graphicFrame>
"#;

/// The blank deck with `TABLE` on its first slide.
fn deck() -> Vec<u8> {
    deck_with(TABLE)
}

/// The blank deck with a table element on its first slide.
fn deck_with(table: &str) -> Vec<u8> {
    let blank = blank::presentation(&NAMES);
    let mut all = parts(&blank);
    let slide = String::from_utf8(all["ppt/slides/slide1.xml"].clone()).unwrap();
    let at = slide.rfind("</p:spTree>").unwrap();
    let slide = format!("{}{table}{}", &slide[..at], &slide[at..]);
    all.insert("ppt/slides/slide1.xml".into(), slide.into_bytes());
    let list: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    package(&list)
}

fn table_of(presentation: &Presentation) -> &Table {
    presentation.slides[0]
        .shapes
        .iter()
        .find_map(|s| s.table.as_ref())
        .unwrap()
}

fn table_mut(presentation: &mut Presentation) -> &mut Table {
    presentation.slides[0]
        .shapes
        .iter_mut()
        .find_map(|s| s.table.as_mut())
        .unwrap()
}

fn cell_text(table: &Table, r: usize, c: usize) -> String {
    table
        .rows
        .get(r)
        .and_then(|row| row.cells.get(c))
        .and_then(|cell| cell.text.as_ref())
        .map(|body| body.plain_text())
        .unwrap_or_default()
}

/// The `a:tc` elements of the slide, in order.
fn cells(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find("<a:tc") {
        let tail = &rest[at..];
        if !tail[5..].starts_with([' ', '>']) {
            rest = &tail[5..];
            continue;
        }
        let end = tail.find("</a:tc>").unwrap() + "</a:tc>".len();
        out.push(tail[..end].to_owned());
        rest = &tail[end..];
    }
    out
}

fn type_at_end(presentation: &mut Presentation, r: usize, c: usize, text: &str) {
    let cell = &mut table_mut(presentation).rows[r].cells[c];
    let body = cell.text.as_mut().unwrap();
    body.ensure_paragraph();
    let end = body.end();
    body.insert(end, text);
}

#[test]
fn a_table_not_edited_is_written_back_byte_for_byte() {
    let source = deck();
    let presentation = read(&source);
    let table = table_of(&presentation);
    assert_eq!((table.rows.len(), table.columns.len()), (3, 3));
    assert_eq!(table.rows[1].cells[0].span, (2, 1));
    assert!(table.rows[2].cells[2].merged);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn typing_into_a_cell_rewrites_only_that_cell() {
    let source = deck();
    let mut presentation = read(&source);
    type_at_end(&mut presentation, 0, 1, "!");
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), ["ppt/slides/slide1.xml"]);
    let (before, after) = (
        text(&source, "ppt/slides/slide1.xml"),
        text(&saved, "ppt/slides/slide1.xml"),
    );
    let (old, new) = (cells(&before), cells(&after));
    assert_eq!(old.len(), new.len());
    for (i, (a, b)) in old.iter().zip(&new).enumerate() {
        if i == 1 {
            assert!(b.contains("Year!"), "{b}");
            assert!(b.contains(r#"<a:rPr lang="en-US" dirty="0"/>"#), "{b}");
        } else {
            assert_eq!(a, b, "cell {i}");
        }
    }
    // Everything outside the cell is the same too: the table properties,
    // the grid with its extension, the row extension list.
    // (The slide writer does not keep the white space between shapes.)
    assert_eq!(
        before.replace(&old[1], &new[1]).replace(
            "</p:graphicFrame>\n</p:spTree>",
            "</p:graphicFrame></p:spTree>"
        ),
        after,
        "only the one cell differs"
    );
    let again = read(&saved);
    assert_eq!(cell_text(table_of(&again), 0, 1), "Year!");
    assert_eq!(cell_text(table_of(&again), 0, 0), "Name");
    // An empty cell takes text as well.
    let mut presentation = read(&source);
    type_at_end(&mut presentation, 2, 1, "新しい");
    let saved = save(source.clone(), &presentation).unwrap();
    let again = read(&saved);
    assert_eq!(cell_text(table_of(&again), 2, 1), "新しい");
    let (old, new) = (
        cells(&text(&source, "ppt/slides/slide1.xml")),
        cells(&text(&saved, "ppt/slides/slide1.xml")),
    );
    assert_eq!(
        old.iter().zip(&new).filter(|(a, b)| a != b).count(),
        1,
        "{new:?}"
    );
}

#[test]
fn a_row_added_keeps_the_rows_of_the_file_as_they_were() {
    let source = deck();
    let mut presentation = read(&source);
    {
        let table = table_mut(&mut presentation);
        assert!(table.insert_row(1, 0));
        assert_eq!(table.rows.len(), 4);
    }
    let shape = &mut presentation.slides[0]
        .shapes
        .iter_mut()
        .find(|s| s.table.is_some())
        .unwrap();
    shape.frame.height += 400_000;
    let saved = save(source.clone(), &presentation).unwrap();
    let (before, after) = (
        text(&source, "ppt/slides/slide1.xml"),
        text(&saved, "ppt/slides/slide1.xml"),
    );
    // The old header row, with its extension list and its whitespace, is
    // in the new file as it was.
    let row_start = before.find("<a:tr h=\"400000\">").unwrap();
    let row_end = before[row_start..].find("</a:tr>").unwrap() + row_start + 7;
    assert!(after.contains(&before[row_start..row_end]));
    assert!(
        after.contains(r#"<a:ext cx="6000000" cy="1600000"/>"#),
        "{after}"
    );
    let again = read(&saved);
    let table = table_of(&again);
    assert_eq!(table.rows.len(), 4);
    assert_eq!(cell_text(table, 0, 0), "Name");
    assert_eq!(cell_text(table, 1, 0), "");
    assert_eq!(cell_text(table, 2, 0), "東京");
    assert_eq!(table.rows[2].cells[0].span, (2, 1));
    // The vertical merge ends where it did.
    assert_eq!(table.rows[2].cells[2].span, (1, 2));
    assert!(table.rows[3].cells[2].merged);
    // The row added looks like the header's neighbour: banded, own fill none.
    assert_eq!(table.rows[1].cells[0].own_fill, None);
}

#[test]
fn a_column_deleted_rewrites_the_grid_and_keeps_the_other_cells() {
    let source = deck();
    let mut presentation = read(&source);
    assert!(table_mut(&mut presentation).delete_columns(1, 1));
    presentation.slides[0]
        .shapes
        .iter_mut()
        .find(|s| s.table.is_some())
        .unwrap()
        .frame
        .width = 4_000_000;
    let saved = save(source.clone(), &presentation).unwrap();
    let (before, after) = (
        text(&source, "ppt/slides/slide1.xml"),
        text(&saved, "ppt/slides/slide1.xml"),
    );
    // The first column's cells and its grid column, extension and all.
    assert!(
        after.contains(
            r#"<a:gridCol w="2000000"><a:extLst><a:ext uri="{X}"/></a:extLst></a:gridCol>"#
        )
    );
    assert_eq!(after.matches("<a:gridCol").count(), 2);
    assert!(after.contains("<a:extLst><a:ext uri=\"{R}\"/></a:extLst>"));
    let old = cells(&before);
    let new = cells(&after);
    assert_eq!(new.len(), 6);
    assert_eq!(new[0], old[0]);
    assert_eq!(new[1], old[2]);
    let again = read(&saved);
    let table = table_of(&again);
    assert_eq!(table.columns.len(), 2);
    assert_eq!(cell_text(table, 0, 1), "Note");
    // The merged pair lost a column: it is one cell now.
    assert_eq!(table.rows[1].cells[0].span, (1, 1));
    assert_eq!(table.rows[1].cells[1].span, (1, 2));
}

#[test]
fn merging_and_splitting_set_the_spans_and_marks() {
    let source = deck();
    let mut presentation = read(&source);
    {
        let table = table_mut(&mut presentation);
        assert!(table.merge(CellRange::new((0, 0), (0, 1))));
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let after = text(&saved, "ppt/slides/slide1.xml");
    let new = cells(&after);
    assert!(new[0].starts_with(r#"<a:tc gridSpan="2">"#), "{}", new[0]);
    assert!(new[1].starts_with(r#"<a:tc hMerge="1">"#), "{}", new[1]);
    // The text of the cell covered joined the first one's.
    let again = read(&saved);
    assert_eq!(cell_text(table_of(&again), 0, 0), "Name\nYear");
    // Splitting the merged cell of the file takes its marks away.
    let mut presentation = read(&source);
    assert!(table_mut(&mut presentation).split((1, 0)));
    let saved = save(source.clone(), &presentation).unwrap();
    let new = cells(&text(&saved, "ppt/slides/slide1.xml"));
    assert!(new[3].starts_with("<a:tc>"), "{}", new[3]);
    assert!(new[4].starts_with("<a:tc>"), "{}", new[4]);
    let again = read(&saved);
    assert!(!table_of(&again).rows[1].cells[1].merged);
}

#[test]
fn cell_fills_and_alignment_go_into_the_cell_properties() {
    let source = deck();
    let mut presentation = read(&source);
    {
        let table = table_mut(&mut presentation);
        let red = Some(Some(Fill::Solid([0xC0, 0, 0, 0xFF])));
        assert!(table.set_fill(CellRange::new((0, 2), (0, 2)), red));
        // The yellow cell gives its fill up.
        assert!(table.set_fill(CellRange::new((1, 2), (1, 2)), Some(None)));
        assert!(table.set_anchor(CellRange::new((0, 0), (0, 0)), aster_slides::Anchor::Bottom));
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let new = cells(&text(&saved, "ppt/slides/slide1.xml"));
    assert!(
        new[2].contains(
            r#"<a:tcPr><a:solidFill><a:srgbClr val="C00000"></a:srgbClr></a:solidFill></a:tcPr>"#
        ),
        "{}",
        new[2]
    );
    assert!(
        new[5].contains("<a:noFill/>") && !new[5].contains("FFFF00"),
        "{}",
        new[5]
    );
    assert!(new[0].contains(r#"<a:tcPr anchor="b"/>"#), "{}", new[0]);
    let again = read(&saved);
    let table = table_of(&again);
    assert_eq!(
        table.rows[0].cells[2].fill,
        Some(Fill::Solid([0xC0, 0, 0, 0xFF]))
    );
    assert_eq!(table.rows[1].cells[2].fill, None);
    assert_eq!(
        table.rows[0].cells[0].text.as_ref().unwrap().anchor,
        aster_slides::Anchor::Bottom
    );
}

#[test]
fn a_row_above_the_header_does_not_write_the_headers_look_into_its_runs() {
    let source = deck();
    let mut presentation = read(&source);
    assert!(table_mut(&mut presentation).insert_row(0, 0));
    // The old header is a body row now: not bold, not light.
    {
        let table = table_of(&presentation);
        let run = &table.rows[1].cells[0].text.as_ref().unwrap().paragraphs[0].runs[0];
        assert!(!run.bold);
        let header = &table.rows[0].cells[0].text.as_ref().unwrap().level_looks()[0];
        assert!(header.bold);
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let (before, after) = (
        text(&source, "ppt/slides/slide1.xml"),
        text(&saved, "ppt/slides/slide1.xml"),
    );
    // Its cells are written as they were: no explicit `b="0"`.
    assert!(!after.contains(r#"b="0""#), "{after}");
    assert!(after.contains(&cells(&before)[0]));
    let again = read(&saved);
    let table = table_of(&again);
    assert!(
        table.rows[0].cells[0].text.as_ref().unwrap().level_looks()[0].bold,
        "the new first row is the header"
    );
    let run = &table.rows[1].cells[0].text.as_ref().unwrap().paragraphs[0].runs[0];
    assert!(!run.bold);
    assert_eq!(run.text, "Name");
}

fn new_table_deck(source: &[u8], rows: usize, columns: usize) -> (Presentation, Vec<u8>) {
    let mut presentation = read(source);
    let look: SlideLook = (*presentation.slides[0].look).clone();
    let style = TableStyle::medium_style_2([0x44, 0x72, 0xC4, 0xFF], [0xFF; 4], [0, 0, 0, 0xFF]);
    let table = Table::new_table(
        rows,
        columns,
        (columns as i64 * 1_500_000, rows as i64 * 370_840),
        style,
        &look,
    )
    .unwrap();
    let shape = new_table_shape(table, presentation.size);
    presentation.slides[0].shapes.push(shape);
    let saved = save(source.to_vec(), &presentation).unwrap();
    (presentation, saved)
}

#[test]
fn a_new_table_is_a_graphic_frame_that_reads_back_equal() {
    let source = blank::presentation(&NAMES);
    let (mut presentation, _) = new_table_deck(&source, 3, 4);
    // Type into a cell and a header, format a cell, merge, fill.
    {
        let table = presentation.slides[0]
            .shapes
            .last_mut()
            .unwrap()
            .table
            .as_mut()
            .unwrap();
        let body = table.rows[0].cells[1].text.as_mut().unwrap();
        body.paragraphs[0].runs = vec![Run::new("見出し", 18.0)];
        let body = table.rows[2].cells[3].text.as_mut().unwrap();
        body.paragraphs[0].runs = vec![Run::new("end", 18.0)];
        assert!(table.merge(CellRange::new((1, 0), (1, 1))));
        assert!(table.set_fill(
            CellRange::new((2, 0), (2, 0)),
            Some(Some(Fill::Solid([1, 2, 3, 0xFF])))
        ));
    }
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(
        changed(&source, &saved),
        ["ppt/slides/slide1.xml"],
        "the blank deck already lists the table styles"
    );
    let xml = text(&saved, "ppt/slides/slide1.xml");
    assert!(xml.contains("<p:graphicFrame>"), "{xml}");
    assert!(
        xml.contains(r#"<a:tblPr firstRow="1" bandRow="1">"#),
        "{xml}"
    );
    assert!(
        xml.contains("{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}"),
        "{xml}"
    );
    assert!(
        xml.contains(r#"gridSpan="2""#) && xml.contains(r#"hMerge="1""#),
        "{xml}"
    );
    // The header's bold and light text are the style's, not written.
    assert!(!xml.contains(r#" b="1""#), "{xml}");
    let again = read(&saved);
    let was = presentation.slides[0].shapes.last().unwrap();
    let now = again.slides[0]
        .shapes
        .iter()
        .find(|s| s.table.is_some())
        .unwrap();
    assert_eq!(now.role, Role::Table);
    assert_eq!(now.frame, was.frame);
    let (was, now) = (was.table.as_ref().unwrap(), now.table.as_ref().unwrap());
    assert_eq!(now.columns, was.columns);
    assert_eq!(now.rows.len(), was.rows.len());
    for (r, (a, b)) in was.rows.iter().zip(&now.rows).enumerate() {
        assert_eq!(a.height, b.height);
        for (c, (x, y)) in a.cells.iter().zip(&b.cells).enumerate() {
            assert_eq!(x.span, y.span, "{r},{c}");
            assert_eq!(x.merged, y.merged, "{r},{c}");
            assert_eq!(x.fill, y.fill, "{r},{c}");
            assert_eq!(cell_text(was, r, c), cell_text(now, r, c), "{r},{c}");
            let look = |cell: &aster_slides::TableCell| {
                cell.text.as_ref().map(|b| {
                    let l = &b.level_looks()[0];
                    (l.bold, l.color)
                })
            };
            assert_eq!(look(x), look(y), "{r},{c}");
        }
    }
    // Saving what was read again changes nothing.
    assert_eq!(parts(&save(saved.clone(), &again).unwrap()), parts(&saved));
}

#[test]
fn a_package_without_table_styles_gets_the_part_for_a_new_table() {
    let blank = blank::presentation(&NAMES);
    let mut all = parts(&blank);
    all.remove("ppt/tableStyles.xml");
    let rels = String::from_utf8(all["ppt/_rels/presentation.xml.rels"].clone()).unwrap();
    let start = rels.find("<Relationship Id=\"rId6\"").unwrap();
    let end = rels[start..].find("/>").unwrap() + start + 2;
    let rels = format!("{}{}", &rels[..start], &rels[end..]);
    all.insert("ppt/_rels/presentation.xml.rels".into(), rels.into_bytes());
    let types = String::from_utf8(all["[Content_Types].xml"].clone()).unwrap();
    let start = types
        .find("<Override PartName=\"/ppt/tableStyles.xml\"")
        .unwrap();
    let end = types[start..].find("/>").unwrap() + start + 2;
    let types = format!("{}{}", &types[..start], &types[end..]);
    all.insert("[Content_Types].xml".into(), types.into_bytes());
    let list: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    let source = package(&list);
    let (_, saved) = new_table_deck(&source, 2, 2);
    let written = parts(&saved);
    let styles = String::from_utf8(written["ppt/tableStyles.xml"].clone()).unwrap();
    assert!(
        styles.contains(r#"def="{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}""#),
        "{styles}"
    );
    assert!(text(&saved, "[Content_Types].xml").contains("/ppt/tableStyles.xml"));
    assert!(text(&saved, "ppt/_rels/presentation.xml.rels").contains("/tableStyles\""));
    // And the file reads, the table in its default style.
    let again = read(&saved);
    let table = again.slides[0]
        .shapes
        .iter()
        .find_map(|s| s.table.as_ref())
        .unwrap();
    assert_eq!(table.rows.len(), 2);
    assert!(table.rows[0].cells[0].fill.is_some());
    // Without a table nothing is added.
    let untouched = save(source.clone(), &read(&source)).unwrap();
    assert_eq!(changed(&source, &untouched), Vec::<String>::new());
}

#[test]
fn a_copied_table_is_written_with_a_new_id() {
    let source = deck();
    let mut presentation = read(&source);
    let copy = {
        let shape = presentation.slides[0]
            .shapes
            .iter()
            .find(|s| s.table.is_some())
            .unwrap();
        let mut copy = shape.clone();
        copy.source.as_mut().unwrap().copy = true;
        copy.frame.y += 100_000;
        copy
    };
    presentation.slides[0].shapes.push(copy);
    let saved = save(source, &presentation).unwrap();
    let again = read(&saved);
    let tables: Vec<_> = again.slides[0]
        .shapes
        .iter()
        .filter_map(|s| s.table.as_ref())
        .collect();
    assert_eq!(tables.len(), 2);
    assert_eq!(cell_text(tables[1], 1, 0), "東京");
    let xml = text(&saved, "ppt/slides/slide1.xml");
    assert_eq!(xml.matches("<p:graphicFrame>").count(), 2);
    let _ = Paragraph::default();
}

#[test]
fn a_row_shorter_than_the_grid_is_kept_as_it_is() {
    // The last row lacks its third cell.
    let start = TABLE.rfind("<a:tc vMerge").unwrap();
    let end = start + TABLE[start..].find("</a:tc>").unwrap() + "</a:tc>".len();
    let ragged = format!("{}{}", &TABLE[..start], &TABLE[end..]);
    let source = deck_with(&ragged);
    let mut presentation = read(&source);
    assert_eq!(table_of(&presentation).rows[2].cells.len(), 3);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
    // An edit elsewhere leaves that row's bytes alone.
    type_at_end(&mut presentation, 0, 1, "!");
    let saved = save(source.clone(), &presentation).unwrap();
    let (before, after) = (
        cells(&text(&source, "ppt/slides/slide1.xml")),
        cells(&text(&saved, "ppt/slides/slide1.xml")),
    );
    assert_eq!(before.len(), after.len());
    assert_eq!(before[2..], after[2..]);
}

/// A look the user gives a run whose look follows the table style (turning
/// the header's bold off, or bold on in a body cell) is written; only the
/// look the style gives by position goes back to what was read.
#[test]
fn a_look_set_on_a_run_that_followed_the_style_is_saved() {
    use aster_slides::edit::TextPos;
    let source = deck();
    let mut presentation = read(&source);
    let bold_of = |p: &Presentation, r: usize, c: usize| {
        let body = table_of(p).rows[r].cells[c].text.as_ref().unwrap();
        body.paragraphs[0].runs[0].bold
    };
    let (header, body) = (bold_of(&presentation, 0, 0), bold_of(&presentation, 2, 0));
    for (r, c) in [(0, 0), (2, 0)] {
        let text = table_mut(&mut presentation).rows[r].cells[c]
            .text
            .as_mut()
            .unwrap();
        let end = text.end();
        text.format(TextPos::new(0, 0), end, |run| run.bold = !run.bold);
    }
    let saved = save(source, &presentation).unwrap();
    let again = read(&saved);
    assert_eq!(bold_of(&again, 0, 0), !header);
    assert_eq!(bold_of(&again, 2, 0), !body);
}
