//! Saving the borders, margins, text direction and options of a table: only
//! what changed is written, in the schema's order, and the file reads back as
//! edited.

mod common;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::table::{TableStyle, new_table_shape};
use aster_slides::{
    CellDirection, CellRange, Dash, EdgeKind, EdgeState, Edges, Outline, Presentation, SlideLook,
    Table, TableOption,
};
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

fn slide(bytes: &[u8]) -> String {
    String::from_utf8(parts(bytes)["ppt/slides/slide1.xml"].clone()).unwrap()
}

fn read(bytes: &[u8]) -> Presentation {
    Pptx.read(bytes.to_vec()).unwrap()
}

/// A line as PowerPoint writes one, with a cap, a compound type and joins.
const LEFT_LINE: &str = r#"<a:lnL w="12700" cap="rnd" cmpd="dbl" algn="ctr"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:prstDash val="solid"/><a:round/><a:headEnd type="none" w="med" len="med"/><a:tailEnd type="none" w="med" len="med"/></a:lnL>"#;

/// A 2 by 2 table: the first cell has a red left line (with a cap and a
/// compound type), a margin and a fill; the others are plain.
fn table_xml() -> String {
    format!(
        r#"<p:graphicFrame>
  <p:nvGraphicFramePr><p:cNvPr id="40" name="Table 39"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>
  <p:xfrm><a:off x="1000000" y="2000000"/><a:ext cx="4000000" cy="800000"/></p:xfrm>
  <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table">
    <a:tbl>
      <a:tblPr firstRow="1" bandRow="1"><a:tableStyleId>{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}</a:tableStyleId></a:tblPr>
      <a:tblGrid><a:gridCol w="2000000"/><a:gridCol w="2000000"/></a:tblGrid>
      <a:tr h="400000">
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>A</a:t></a:r></a:p></a:txBody><a:tcPr marL="45720">{LEFT_LINE}<a:solidFill><a:srgbClr val="FFFF00"/></a:solidFill></a:tcPr></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>B</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
      </a:tr>
      <a:tr h="400000">
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>C</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>D</a:t></a:r></a:p></a:txBody><a:tcPr><a:extLst><a:ext uri="{{Q}}"/></a:extLst></a:tcPr></a:tc>
      </a:tr>
    </a:tbl>
  </a:graphicData></a:graphic>
</p:graphicFrame>
"#
    )
}

fn deck() -> Vec<u8> {
    let blank = blank::presentation(&NAMES);
    let mut all = parts(&blank);
    let slide = String::from_utf8(all["ppt/slides/slide1.xml"].clone()).unwrap();
    let at = slide.rfind("</p:spTree>").unwrap();
    let slide = format!("{}{}{}", &slide[..at], table_xml(), &slide[at..]);
    all.insert("ppt/slides/slide1.xml".into(), slide.into_bytes());
    let list: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    package(&list)
}

fn table_mut(presentation: &mut Presentation) -> &mut Table {
    presentation.slides[0]
        .shapes
        .iter_mut()
        .find_map(|s| s.table.as_mut())
        .unwrap()
}

fn table_of(presentation: &Presentation) -> &Table {
    presentation.slides[0]
        .shapes
        .iter()
        .find_map(|s| s.table.as_ref())
        .unwrap()
}

/// The `a:tc` elements of the slide.
fn cells(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find("<a:tc>") {
        let tail = &rest[at..];
        let end = tail.find("</a:tc>").unwrap() + "</a:tc>".len();
        out.push(tail[..end].to_owned());
        rest = &tail[end..];
    }
    out
}

fn red(width: i64) -> Outline {
    Outline::new([0xFF, 0, 0, 0xFF], width)
}

/// The red line as the test file has it: its `a:lnL` says `cap="rnd"`.
fn red_round(width: i64) -> Outline {
    let mut line = red(width);
    line.cap = aster_shapes::LineCap::Round;
    line
}

#[test]
fn borders_and_diagonals_are_read() {
    let mut presentation = read(&deck());
    let table = table_mut(&mut presentation);
    let cell = &table.rows[0].cells[0];
    assert!(cell.own_borders[0]);
    assert_eq!(cell.borders[0], Some(red_round(12_700)));
    assert_eq!(
        table.edge_state(CellRange::new((0, 0), (0, 0)), EdgeKind::Left),
        Some(EdgeState::Line(red_round(12_700)))
    );
}

#[test]
fn a_changed_side_is_written_in_its_element_and_keeps_what_else_it_had() {
    let source = deck();
    let mut presentation = read(&source);
    let mut dashed = red(38_100);
    dashed.dash = Dash::Dash;
    dashed.color = [0, 0x80, 0, 0xFF];
    {
        let table = table_mut(&mut presentation);
        assert!(table.set_borders(CellRange::new((0, 0), (0, 0)), Edges::LEFT, Some(dashed)));
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let (before, after) = (slide(&source), slide(&saved));
    let (old, new) = (cells(&before), cells(&after));
    // Only the first cell changed, in its a:lnL only.
    assert_eq!(old.len(), 4);
    assert_eq!(&old[1..], &new[1..]);
    assert!(
        new[0].contains(r#"<a:lnL w="38100" cap="rnd" cmpd="dbl" algn="ctr">"#),
        "{}",
        new[0]
    );
    assert!(
        new[0].contains(r#"<a:srgbClr val="008000"/>"#),
        "{}",
        new[0]
    );
    assert!(new[0].contains(r#"<a:prstDash val="dash"/>"#), "{}", new[0]);
    assert!(new[0].contains("<a:round/><a:headEnd"), "{}", new[0]);
    assert!(new[0].contains(r#"<a:tcPr marL="45720">"#), "{}", new[0]);
    assert!(new[0].contains(r#"<a:solidFill><a:srgbClr val="FFFF00"/></a:solidFill></a:tcPr>"#));
    let again = read(&saved);
    let table = table_of(&again);
    // The line was in the file with round caps and keeps them.
    let mut kept = dashed;
    kept.cap = aster_shapes::LineCap::Round;
    assert_eq!(table.rows[0].cells[0].borders[0], Some(kept));
    assert!(table.rows[0].cells[0].own_borders[0]);
}

#[test]
fn lines_on_cells_without_any_are_written_in_the_schemas_order() {
    let source = deck();
    let mut presentation = read(&source);
    let mut dotted = red(19_050);
    dotted.dash = Dash::Dot;
    {
        let table = table_mut(&mut presentation);
        // The first row: top, bottom and the line between the cells; the
        // second row's cells get the matching sides.
        assert!(table.set_borders(CellRange::new((0, 0), (0, 1)), Edges::ALL, Some(dotted)));
        assert!(table.set_borders(
            CellRange::new((1, 1), (1, 1)),
            Edges::DIAGONAL_UP,
            Some(red(12_700))
        ));
        assert!(table.set_borders(CellRange::new((1, 0), (1, 0)), Edges::BOTTOM, None));
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let after = slide(&saved);
    let new = cells(&after);
    // The order inside a:tcPr: lnL, lnR, lnT, lnB, diagonals, fill.
    let order = |cell: &str, names: &[&str]| {
        let positions: Vec<usize> = names
            .iter()
            .map(|n| {
                cell.find(&format!("<a:{n} "))
                    .unwrap_or_else(|| panic!("{n} in {cell}"))
            })
            .collect();
        assert!(positions.windows(2).all(|w| w[0] < w[1]), "{cell}");
    };
    order(&new[0], &["lnL", "lnR", "lnT", "lnB"]);
    assert!(
        new[0].find("<a:lnB ").unwrap()
            < new[0]
                .find("<a:solidFill><a:srgbClr val=\"FFFF00\"")
                .unwrap()
    );
    order(&new[1], &["lnL", "lnR", "lnT", "lnB"]);
    // The second row: top from the first row's bottom, the no-line bottom
    // as a no-fill element; the diagonal in the cell that has it.
    assert!(new[2].contains("<a:lnT "), "{}", new[2]);
    assert!(
        new[2].contains(r#"<a:lnB w="12700" cmpd="sng"><a:noFill/></a:lnB>"#),
        "{}",
        new[2]
    );
    order(&new[3], &["lnT", "lnBlToTr"]);
    assert!(new[3].contains("<a:extLst>"), "{}", new[3]);
    assert!(new[3].find("<a:lnBlToTr").unwrap() < new[3].find("<a:extLst>").unwrap());
    let again = read(&saved);
    let table = table_of(&again);
    for (r, c, side) in [(0, 0, 3), (0, 1, 3), (1, 0, 1), (1, 1, 1)] {
        assert_eq!(
            table.rows[r].cells[c].borders[side],
            Some(dotted),
            "{r} {c} {side}"
        );
    }
    let mut kept = dotted;
    kept.cap = aster_shapes::LineCap::Round;
    assert_eq!(table.rows[0].cells[0].borders[0], Some(kept));
    assert_eq!(table.rows[1].cells[0].borders[3], None);
    assert!(table.rows[1].cells[0].own_borders[3]);
    assert_eq!(table.rows[1].cells[1].diagonals[1], Some(red(12_700)));
    assert_eq!(table.rows[1].cells[1].diagonals[0], None);
    // A diagonal taken away is taken out of the file.
    let mut presentation = read(&saved);
    assert!(table_mut(&mut presentation).set_borders(
        CellRange::new((1, 1), (1, 1)),
        Edges::DIAGONAL_UP,
        None
    ));
    let again = save(saved.clone(), &presentation).unwrap();
    assert!(!slide(&again).contains("lnBlToTr"));
}

#[test]
fn margins_and_direction_are_attributes_of_the_cells_properties() {
    let source = deck();
    let mut presentation = read(&source);
    {
        let table = table_mut(&mut presentation);
        assert!(table.set_margins(
            CellRange::new((0, 0), (0, 1)),
            [None, Some(10_000), Some(20_000), None]
        ));
        assert!(table.set_direction(CellRange::new((1, 0), (1, 0)), CellDirection::Rotate270));
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let new = cells(&slide(&saved));
    let (old, _) = (cells(&slide(&source)), ());
    assert!(
        new[0].contains(r#"marL="45720""#)
            && new[0].contains(r#"marT="10000""#)
            && new[0].contains(r#"marR="20000""#),
        "{}",
        new[0]
    );
    assert!(new[0].contains(LEFT_LINE), "{}", new[0]);
    assert!(new[1].contains(r#"marT="10000""#), "{}", new[1]);
    assert!(new[2].contains(r#"vert="vert270""#), "{}", new[2]);
    assert_eq!(new[3], old[3]);
    let again = read(&saved);
    let table = table_of(&again);
    assert_eq!(
        table.margins_of(CellRange::new((0, 0), (0, 1))),
        [None, Some(10_000), Some(20_000), Some(45_720)]
    );
    assert_eq!(
        table.direction_of(CellRange::new((1, 0), (1, 0))),
        Some(CellDirection::Rotate270)
    );
    // And back to horizontal removes the attribute.
    let mut presentation = read(&saved);
    assert!(
        table_mut(&mut presentation)
            .set_direction(CellRange::new((1, 0), (1, 0)), CellDirection::Horizontal)
    );
    let again = save(saved.clone(), &presentation).unwrap();
    assert!(!slide(&again).contains("vert="));
}

#[test]
fn options_are_the_attributes_of_the_table_properties_only() {
    let source = deck();
    let mut presentation = read(&source);
    {
        let table = table_mut(&mut presentation);
        assert!(table.set_option(TableOption::HeaderRow, false));
        assert!(table.set_option(TableOption::LastColumn, true));
        assert!(table.set_option(TableOption::BandedColumns, true));
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let (before, after) = (slide(&source), slide(&saved));
    assert!(
        after.contains("<a:tblPr bandRow=\"1\" lastCol=\"1\" bandCol=\"1\">"),
        "{after}"
    );
    assert!(
        after.contains("<a:tableStyleId>{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}</a:tableStyleId>")
    );
    // Everything after the table properties is as it was.
    let tail = |s: &str| s[s.find("<a:tblGrid>").unwrap()..s.find("</a:tbl>").unwrap()].to_owned();
    assert_eq!(tail(&before), tail(&after));
    let again = read(&saved);
    let table = table_of(&again);
    assert!(!table.option(TableOption::HeaderRow));
    assert!(table.option(TableOption::LastColumn));
    assert!(table.option(TableOption::BandedColumns));
    assert!(table.option(TableOption::BandedRows));
    // Without the header row the first cell does not have the header's look.
    assert_ne!(
        table.rows[0].cells[0].fill,
        Some(aster_slides::Fill::Solid([0x44, 0x72, 0xC4, 0xFF]))
    );
}

#[test]
fn the_style_is_the_style_id_and_comes_from_the_files_list() {
    // A package with a table styles part with a second style.
    let source = deck();
    let mut all = parts(&source);
    let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}"><a:tblStyle styleId="{AAAA}" styleName="Plain"><a:wholeTbl><a:tcStyle><a:tcBdr/><a:fill><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></a:fill></a:tcStyle></a:wholeTbl></a:tblStyle></a:tblStyleLst>"#;
    all.insert("ppt/tableStyles.xml".into(), styles.as_bytes().to_vec());
    let rels = String::from_utf8(all["ppt/_rels/presentation.xml.rels"].clone()).unwrap();
    if !rels.contains("tableStyles") {
        let rels = rels.replace(
            "</Relationships>",
            r#"<Relationship Id="rIdTS" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles" Target="tableStyles.xml"/></Relationships>"#,
        );
        all.insert("ppt/_rels/presentation.xml.rels".into(), rels.into_bytes());
    }
    let list: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    let source = package(&list);
    let mut presentation = read(&source);
    let ids: Vec<(String, String)> = table_of(&presentation)
        .style_choices()
        .iter()
        .map(|c| (c.id.clone(), c.name.clone()))
        .collect();
    assert!(ids.contains(&("{AAAA}".into(), "Plain".into())), "{ids:?}");
    assert!(
        ids.iter()
            .any(|(_, name)| name == "Medium Style 2 - Accent 1")
    );
    {
        let table = table_mut(&mut presentation);
        assert!(table.set_style("{AAAA}"));
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let after = slide(&saved);
    assert!(
        after.contains("<a:tableStyleId>{AAAA}</a:tableStyleId>"),
        "{after}"
    );
    assert!(!after.contains("5C22544A"));
    let again = read(&saved);
    assert_eq!(table_of(&again).style_id.as_deref(), Some("{AAAA}"));
    assert_eq!(
        table_of(&again).rows[1].cells[1].fill,
        Some(aster_slides::Fill::Solid([0, 0xFF, 0, 0xFF]))
    );
}

#[test]
fn a_new_table_keeps_the_dash_of_its_lines_and_its_margins() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let look: SlideLook = (*presentation.slides[0].look).clone();
    let style = TableStyle::medium_style_2([0x44, 0x72, 0xC4, 0xFF], [0xFF; 4], [0, 0, 0, 0xFF]);
    let table = Table::new_table(2, 2, (3_000_000, 800_000), style, &look).unwrap();
    let shape = new_table_shape(table, presentation.size);
    presentation.slides[0].shapes.push(shape);
    let mut dashed = red(25_400);
    dashed.dash = Dash::LongDash;
    {
        let table = table_mut(&mut presentation);
        assert!(table.set_borders(CellRange::new((0, 0), (1, 1)), Edges::OUTSIDE, Some(dashed)));
        assert!(table.set_borders(
            CellRange::new((0, 0), (0, 0)),
            Edges::DIAGONAL_DOWN,
            Some(red(12_700))
        ));
        assert!(table.set_margins(CellRange::new((1, 1), (1, 1)), [Some(0), None, None, None]));
        assert!(table.set_direction(CellRange::new((1, 1), (1, 1)), CellDirection::Rotate90));
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = slide(&saved);
    assert!(xml.contains(r#"<a:prstDash val="lgDash"/>"#), "{xml}");
    let again = read(&saved);
    let table = table_of(&again);
    assert_eq!(table.rows[0].cells[0].borders[1], Some(dashed));
    assert_eq!(table.rows[1].cells[1].borders[2], Some(dashed));
    assert_eq!(table.rows[0].cells[0].diagonals[0], Some(red(12_700)));
    assert_eq!(table.margins_of(CellRange::new((1, 1), (1, 1)))[0], Some(0));
    assert_eq!(
        table.direction_of(CellRange::new((1, 1), (1, 1))),
        Some(CellDirection::Rotate90)
    );
}

/// The table of `table_xml` inside a group that doubles it.
fn grouped_deck() -> Vec<u8> {
    let table = table_xml().replace(
        r#"<p:xfrm><a:off x="1000000" y="2000000"/><a:ext cx="4000000" cy="800000"/></p:xfrm>"#,
        r#"<p:xfrm><a:off x="0" y="0"/><a:ext cx="4000000" cy="800000"/></p:xfrm>"#,
    );
    let group = format!(
        r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="30" name="Group"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="1000000" y="2000000"/><a:ext cx="8000000" cy="1600000"/><a:chOff x="0" y="0"/><a:chExt cx="4000000" cy="800000"/></a:xfrm></p:grpSpPr>{table}</p:grpSp>"#
    );
    let blank = blank::presentation(&NAMES);
    let mut all = parts(&blank);
    let slide = String::from_utf8(all["ppt/slides/slide1.xml"].clone()).unwrap();
    let at = slide.rfind("</p:spTree>").unwrap();
    let slide = format!("{}{group}{}", &slide[..at], &slide[at..]);
    all.insert("ppt/slides/slide1.xml".into(), slide.into_bytes());
    let list: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    package(&list)
}

#[test]
fn a_table_in_a_group_is_edited_and_written_in_the_groups_own_units() {
    let source = grouped_deck();
    let mut presentation = read(&source);
    let mut frame = presentation.slides[0]
        .shapes
        .iter()
        .find(|s| s.table.is_some())
        .unwrap()
        .frame;
    // The group doubles the table's size on the slide.
    assert_eq!(
        (frame.x, frame.y, frame.width, frame.height),
        (1_000_000, 2_000_000, 8_000_000, 1_600_000)
    );
    {
        let table = table_mut(&mut presentation);
        assert!(table.set_borders(
            CellRange::new((1, 0), (1, 1)),
            Edges::BOTTOM,
            Some(red(12_700))
        ));
        // A row that grew by 100000 of the table's own units, 200000 on
        // the slide.
        table.rows[1].height += 100_000;
    }
    frame.height += 200_000;
    presentation.slides[0]
        .shapes
        .iter_mut()
        .find(|s| s.table.is_some())
        .unwrap()
        .frame = frame;
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = slide(&saved);
    assert!(
        xml.contains(r#"<a:ext cx="4000000" cy="900000"/>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"<a:tr h="500000">"#), "{xml}");
    assert!(xml.contains("<a:lnB "));
    let again = read(&saved);
    let table = table_of(&again);
    assert_eq!(table.rows[1].cells[0].borders[3], Some(red(12_700)));
    let shape = again.slides[0]
        .shapes
        .iter()
        .find(|s| s.table.is_some())
        .unwrap();
    assert_eq!(shape.frame.height, frame.height);
}
