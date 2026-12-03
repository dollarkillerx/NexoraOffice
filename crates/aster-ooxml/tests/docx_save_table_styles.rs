//! Table styles: the style and the look switches of a table are read, set,
//! and saved; the cells and the paragraphs in them follow, what a cell sets
//! itself stays, and only the table's `tblPr` is written for it.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::{
    LookPatch, TableStyleError, set_cell_shading, set_table_look, set_table_style, table_style_of,
    table_styles,
};
use aster_writer::{Document, Path, Pos, Table};
use docx_doc::doc;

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

const STYLES: &str = concat!(
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
    r#"<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:uiPriority w:val="99"/></w:style>"#,
    r#"<w:style w:type="table" w:styleId="Grid"><w:name w:val="Grid"/><w:basedOn w:val="TableNormal"/><w:uiPriority w:val="1"/>"#,
    r#"<w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:color="auto"/><w:left w:val="single" w:sz="4" w:color="auto"/><w:bottom w:val="single" w:sz="4" w:color="auto"/><w:right w:val="single" w:sz="4" w:color="auto"/><w:insideH w:val="single" w:sz="4" w:color="auto"/><w:insideV w:val="single" w:sz="4" w:color="auto"/></w:tblBorders></w:tblPr>"#,
    r#"<w:tblStylePr w:type="firstRow"><w:rPr><w:b/></w:rPr><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="DDDDDD"/></w:tcPr></w:tblStylePr>"#,
    r#"<w:tblStylePr w:type="band1Horz"><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="EEEEEE"/></w:tcPr></w:tblStylePr></w:style>"#,
    r#"<w:style w:type="table" w:styleId="Plain"><w:name w:val="Plain"/><w:basedOn w:val="TableNormal"/><w:uiPriority w:val="2"/>"#,
    r#"<w:tblStylePr w:type="firstRow"><w:rPr><w:i/></w:rPr></w:tblStylePr></w:style>"#,
);

const LOOK: &str = r#"<w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="1" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/>"#;

fn cell(text: &str) -> String {
    format!(
        r#"<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#
    )
}

fn table(pr: &str, direct: bool) -> String {
    let second = if direct {
        r#"<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="FF0000"/></w:tcPr><w:p><w:r><w:t>b2</w:t></w:r></w:p></w:tc>"#.to_owned()
    } else {
        cell("b2")
    };
    format!(
        r#"<w:tbl><w:tblPr>{pr}</w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p>"#,
        cell("a1"),
        cell("b1"),
        cell("a2"),
        second,
        cell("a3"),
        cell("b3")
    )
}

fn source(direct: bool) -> Vec<u8> {
    let pr = format!(r#"<w:tblStyle w:val="Grid"/><w:tblW w:w="4000" w:type="dxa"/>{LOOK}"#);
    doc(&table(&pr, direct)).styles(STYLES).bytes()
}

fn tbl(d: &Document) -> &Table {
    d.body.blocks[0].as_table().unwrap()
}

/// What the table looks like: style, switches, the cells' values and the
/// look of the paragraphs in them (not where they were read from).
fn summary(d: &Document) -> String {
    let t = tbl(d);
    let mut out = format!(
        "{:?} {:?} {:?}\n",
        t.props.style, t.props.look, t.props.cell_margins
    );
    for (r, row) in t.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            let p = d.paragraph(&Path::body(0).cell_block(r, c, 0)).unwrap();
            out.push_str(&format!(
                "{:?} {:?} {:?} {:?} {:?} {:?}\n",
                cell.borders, cell.shading, cell.margins, cell.layer, p.base, p.props
            ));
        }
    }
    out
}

fn pos() -> Pos {
    Pos::new(Path::body(0).cell_block(0, 0, 0), 0)
}

fn shades(d: &Document) -> Vec<Option<[u8; 4]>> {
    tbl(d)
        .rows
        .iter()
        .map(|r| r.cells[0].shading)
        .collect::<Vec<_>>()
}

fn bold(d: &Document, row: usize) -> bool {
    d.paragraph(&Path::body(0).cell_block(row, 0, 0))
        .unwrap()
        .base
        .bold
}

const GRAY: [u8; 4] = [0xDD, 0xDD, 0xDD, 0xFF];
const LIGHT: [u8; 4] = [0xEE, 0xEE, 0xEE, 0xFF];

#[test]
fn the_style_and_the_switches_are_read_and_the_styles_offered() {
    let d = read(&source(false));
    let state = table_style_of(&d, &pos()).unwrap();
    assert_eq!(state.style.as_deref(), Some("Grid"));
    assert_eq!(state.effective.as_deref(), Some("Grid"));
    assert!(state.look.first_row && state.look.first_col && state.look.no_v_band);
    assert!(!state.look.last_row && !state.look.last_col && !state.look.no_h_band);
    let names: Vec<&str> = state.offered.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Grid", "Plain", "Normal Table"]);
    assert_eq!(table_styles(&d), state.offered);
    assert_eq!(shades(&d), [Some(GRAY), Some(LIGHT), None]);
    assert!(bold(&d, 0) && !bold(&d, 1));
    // Outside a table.
    assert!(table_style_of(&d, &Pos::new(Path::body(1), 0)).is_none());
}

#[test]
fn a_switch_moves_the_cells_and_the_paragraphs_and_only_tblpr_is_written() {
    let bytes = source(false);
    let mut d = read(&bytes);
    let off = LookPatch {
        first_row: Some(false),
        ..LookPatch::default()
    };
    assert_eq!(set_table_look(&mut d, &pos(), &off), Ok(true));
    assert_eq!(set_table_look(&mut d, &pos(), &off), Ok(false));
    // The header row is a banded row now.
    assert_eq!(shades(&d), [Some(LIGHT), None, Some(LIGHT)]);
    assert!(!bold(&d, 0));
    let out = save(bytes.clone(), &d).unwrap();
    assert_eq!(changed(&bytes, &out), vec!["word/document.xml".to_owned()]);
    let xml = part(&out, "word/document.xml");
    assert!(xml.contains(r#"<w:tblLook w:val="0480""#), "{xml}");
    assert!(xml.contains(r#"w:firstRow="0""#), "{xml}");
    // The cells were not written again: no shading of their own appears.
    assert!(!xml.contains("<w:shd"), "{xml}");
    // Read back it is what it was in the model.
    let back = read(&out);
    assert_eq!(summary(&back), summary(&d));
    assert_eq!(shades(&back), shades(&d));
    assert!(!bold(&back, 0));
    // Switching it back gives the bytes of the file again.
    let mut again = read(&out);
    let on = LookPatch {
        first_row: Some(true),
        ..LookPatch::default()
    };
    set_table_look(&mut again, &pos(), &on).unwrap();
    assert_eq!(shades(&again), [Some(GRAY), Some(LIGHT), None]);
    // Banded rows off and the last row on.
    let patch = LookPatch {
        banded_rows: Some(false),
        last_row: Some(true),
        ..LookPatch::default()
    };
    set_table_look(&mut d, &pos(), &patch).unwrap();
    assert_eq!(shades(&d), [None, None, None]);
    let out = save(bytes.clone(), &d).unwrap();
    assert_eq!(shades(&read(&out)), shades(&d));
    assert!(part(&out, "word/document.xml").contains(r#"w:noHBand="1""#));
}

#[test]
fn another_style_gives_the_cells_its_look_and_a_cell_set_by_hand_keeps_its_own() {
    let bytes = source(true);
    let mut d = read(&bytes);
    // b2 was shaded by hand.
    assert_eq!(tbl(&d).rows[1].cells[1].shading, Some([0xFF, 0, 0, 0xFF]));
    assert_eq!(set_table_style(&mut d, &pos(), Some("Plain")), Ok(true));
    assert_eq!(set_table_style(&mut d, &pos(), Some("Plain")), Ok(false));
    assert_eq!(shades(&d), [None, None, None]);
    assert_eq!(tbl(&d).rows[1].cells[1].shading, Some([0xFF, 0, 0, 0xFF]));
    // The borders of Grid are gone, the first row is in italics.
    assert!(tbl(&d).rows[0].cells[0].borders.iter().all(Option::is_none));
    assert!(
        d.paragraph(&Path::body(0).cell_block(0, 0, 0))
            .unwrap()
            .base
            .italic
    );
    let out = save(bytes.clone(), &d).unwrap();
    assert_eq!(changed(&bytes, &out), vec!["word/document.xml".to_owned()]);
    let xml = part(&out, "word/document.xml");
    assert!(xml.contains(r#"<w:tblStyle w:val="Plain"/>"#), "{xml}");
    assert!(xml.contains("FF0000"), "{xml}");
    let back = read(&out);
    assert_eq!(summary(&back), summary(&d));
    assert_eq!(
        table_style_of(&back, &pos()).unwrap().style.as_deref(),
        Some("Plain")
    );
}

#[test]
fn a_shading_set_after_the_style_stays_when_the_look_changes_and_errors_are_named() {
    let bytes = source(false);
    let mut d = read(&bytes);
    assert!(set_cell_shading(
        &mut d,
        &pos(),
        &pos(),
        Some([1, 2, 3, 255])
    ));
    let off = LookPatch {
        first_row: Some(false),
        ..LookPatch::default()
    };
    set_table_look(&mut d, &pos(), &off).unwrap();
    assert_eq!(tbl(&d).rows[0].cells[0].shading, Some([1, 2, 3, 255]));
    assert_eq!(
        set_table_style(&mut d, &pos(), Some("Nope")),
        Err(TableStyleError::UnknownStyle)
    );
    assert_eq!(
        set_table_style(&mut d, &Pos::new(Path::body(1), 0), Some("Grid")),
        Err(TableStyleError::NotInTable)
    );
    assert_eq!(
        set_table_look(&mut d, &Pos::new(Path::body(1), 0), &off),
        Err(TableStyleError::NotInTable)
    );
    // The default style is taken with `None`.
    assert_eq!(set_table_style(&mut d, &pos(), None), Ok(true));
    assert_eq!(
        table_style_of(&d, &pos()).unwrap().effective.as_deref(),
        Some("TableNormal")
    );
    let out = save(bytes, &d).unwrap();
    let back = read(&out);
    assert_eq!(summary(&back), summary(&d));
}
