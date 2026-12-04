//! Copied table cells carry only what the cell sets itself, never a look the
//! table style gave it by its place; saved and read back.

use std::io::{Cursor, Read};

use aster_slides::{Edges, Outline, TableOption};

use super::*;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn view() -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let mut view = SlideView::new(Arc::new(aster_ooxml::pptx::read(bytes).unwrap()));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

fn table(view: &SlideView, shape: usize) -> &Table {
    view.presentation().slides[0].shapes[shape]
        .table
        .as_ref()
        .unwrap()
}

fn centre(view: &mut SlideView, shape: usize, at: Cell) -> (f64, f64) {
    let rect = view.cell_rect(shape, at).unwrap();
    let frame = view.presentation().slides[0].shapes[shape].frame;
    let (page, per) = view.page();
    (
        page.x0 + frame.x as f64 * per + (rect.x0 + rect.x1) / 2.0,
        page.y0 + frame.y as f64 * per + (rect.y0 + rect.y1) / 2.0,
    )
}

fn select(view: &mut SlideView, shape: usize, from: Cell, to: Cell) {
    let (x0, y0) = centre(view, shape, from);
    let (x1, y1) = centre(view, shape, to);
    view.press(x0, y0, false, 1);
    view.drag(x1, y1, false);
    view.release();
}

fn slide_xml(bytes: Vec<u8>) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    let mut file = zip.by_name("ppt/slides/slide1.xml").unwrap();
    file.read_to_string(&mut xml).unwrap();
    xml
}

/// A table with the first column and the header row styled, the cell
/// (2, 1) with a border of its own only, the cell (1, 1) with a fill and
/// lines of its own.
fn styled() -> (SlideView, usize) {
    let mut view = view();
    assert!(view.insert_table(4, 3));
    view.render();
    let shape = view.selection().shape().unwrap();
    assert!(view.set_table_option(TableOption::FirstColumn, true));
    select(&mut view, shape, (1, 1), (1, 1));
    assert!(view.set_cell_fill(Some(Some([1, 2, 3, 0xFF]))));
    select(&mut view, shape, (2, 1), (2, 1));
    assert!(view.set_cell_borders(Edges::TOP, Some(Outline::new([9, 9, 9, 0xFF], 12_700))));
    (view, shape)
}

#[test]
fn a_first_column_cell_pasted_into_the_body_follows_the_style_there() {
    let (mut view, shape) = styled();
    let dark = table(&view, shape).cell((2, 0)).unwrap().fill.clone();
    assert!(dark.is_some());
    select(&mut view, shape, (2, 0), (2, 1));
    let clip = view.copy_cells(false).unwrap();
    select(&mut view, shape, (3, 1), (3, 1));
    assert_eq!(view.paste_cells(&clip), Ok(true));
    let t = table(&view, shape);
    let a = t.cell((3, 1)).unwrap();
    assert_eq!(a.own_fill, None);
    assert_ne!(a.fill, dark);
    // The source's own border came along; the style's did not.
    let b = t.cell((3, 2)).unwrap();
    assert_eq!(b.own_fill, None);
    assert_eq!(b.own_borders, t.cell((2, 1)).unwrap().own_borders);
    assert!(b.own_borders.iter().any(|o| *o));
    assert_eq!(a.own_borders, [false; 4]);
    // Saved: the pasted cells have no fill in the file, the cell with an
    // explicit fill keeps it, and nothing carries the style's colour.
    let saved = aster_ooxml::pptx_save::save(
        aster_ooxml::pptx_save::blank::presentation(&NAMES),
        view.presentation(),
    )
    .unwrap();
    let read = aster_ooxml::pptx::read(saved.clone()).unwrap();
    let rt = read.slides[0].shapes[shape].table.as_ref().unwrap();
    assert_eq!(rt.cell((3, 1)).unwrap().own_fill, None);
    assert_eq!(rt.cell((3, 2)).unwrap().own_fill, None);
    assert_eq!(rt.cell((3, 2)).unwrap().own_borders, b.own_borders);
    assert!(rt.cell((1, 1)).unwrap().own_fill.is_some());
    let xml = slide_xml(saved);
    assert_eq!(
        xml.matches("<a:solidFill><a:srgbClr val=\"010203\"></a:srgbClr>")
            .count(),
        1
    );
    assert_eq!(xml.matches("4472C4").count(), 0, "{xml}");
}

#[test]
fn cells_with_their_own_fill_and_lines_paste_them_and_the_header_goes_to_the_body() {
    let (mut view, shape) = styled();
    select(&mut view, shape, (1, 1), (1, 2));
    let clip = view.copy_cells(false).unwrap();
    select(&mut view, shape, (3, 1), (3, 1));
    assert_eq!(view.paste_cells(&clip), Ok(true));
    let c = table(&view, shape).cell((3, 1)).unwrap();
    assert_eq!(c.own_fill, Some(Some(Fill::Solid([1, 2, 3, 0xFF]))));
    // A header cell into the body, and a body cell into the header.
    select(&mut view, shape, (0, 1), (0, 2));
    let head = view.copy_cells(false).unwrap();
    select(&mut view, shape, (2, 1), (2, 1));
    assert_eq!(view.paste_cells(&head), Ok(true));
    let t = table(&view, shape);
    assert_eq!(t.cell((2, 1)).unwrap().own_fill, None);
    assert_ne!(t.cell((2, 1)).unwrap().fill, t.cell((0, 1)).unwrap().fill);
    select(&mut view, shape, (2, 1), (2, 2));
    let body = view.copy_cells(false).unwrap();
    select(&mut view, shape, (0, 1), (0, 1));
    assert_eq!(view.paste_cells(&body), Ok(true));
    let t = table(&view, shape);
    assert_eq!(t.cell((0, 1)).unwrap().own_fill, None);
    assert_eq!(
        t.cell((0, 1)).unwrap().fill,
        t.cell((0, 2)).unwrap().fill,
        "the header again shows the header's fill"
    );
}

#[test]
fn cells_pasted_into_another_presentation_follow_its_table_style() {
    let (mut source, shape) = styled();
    select(&mut source, shape, (2, 0), (2, 1));
    let clip = source.copy_cells(false).unwrap();
    let mut target = view();
    assert!(target.insert_table(4, 3));
    target.render();
    let tshape = target.selection().shape().unwrap();
    select(&mut target, tshape, (3, 1), (3, 1));
    assert_eq!(target.paste_cells(&clip), Ok(true));
    let t = table(&target, tshape);
    assert_eq!(t.cell((3, 1)).unwrap().own_fill, None);
    assert_eq!(t.cell((3, 2)).unwrap().own_fill, None);
    // The plain text side of the clipboard is the text only.
    assert_eq!(clip.text, "\t");
}
