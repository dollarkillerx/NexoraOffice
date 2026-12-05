//! Zoom: everything scales with it, and what is under a point stays
//! right at any zoom, frozen panes included; cells with a link look like
//! links.

use std::sync::Arc;

use aster_sheets::{Cell, CellRef, Hyperlink, SheetBuilder, SheetKind, Value, Workbook};

use super::*;

fn book(frozen: (u32, u32), file_zoom: u16) -> Arc<Workbook> {
    let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet);
    for row in 0..200 {
        for col in 0..30 {
            sheet.push(
                row,
                Cell::new(col, Value::Number(f64::from(row * 100 + col))),
            );
        }
    }
    sheet.push(0, Cell::new(5, Value::Text("link".into())));
    sheet.hyperlinks.push(Hyperlink::to_address(
        CellRef::new(0, 5),
        "https://example.com",
    ));
    sheet.frozen = frozen;
    sheet.zoom = file_zoom;
    Arc::new(Workbook {
        sheets: vec![sheet.finish()],
        styles: vec![aster_sheets::CellStyle::default()],
        ..Workbook::default()
    })
}

fn centre(view: &SheetView, at: CellRef) -> (f64, f64) {
    let (x0, y0, x1, y1) = view.cell_box(at).unwrap();
    ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
}

#[test]
fn a_file_zoom_is_where_the_view_starts_and_the_window_scale_is_kept() {
    let mut view = SheetView::new(book((0, 0), 150));
    view.resize(800, 600, 2.0);
    assert_eq!(view.zoom_percent(), 150);
    // The size the window reports is its own, not the zoomed one.
    assert_eq!(view.size(), (800, 600, 2.0));
    // Not changed by the person, so nothing to save.
    assert!(view.changed_zooms().is_empty());
    assert!(view.set_zoom(75));
    assert_eq!(view.changed_zooms(), vec![(0, 75)]);
    assert!(view.set_zoom(150));
    assert!(view.changed_zooms().is_empty());
    assert!(!view.set_zoom(150));
    // Clamped to 10 to 400.
    view.set_zoom(5);
    assert_eq!(view.zoom_percent(), 10);
    view.set_zoom(4000);
    assert_eq!(view.zoom_percent(), 400);
}

#[test]
fn cells_and_headers_scale_and_hits_stay_right() {
    for frozen in [(0, 0), (2, 1)] {
        let mut view = SheetView::new(book(frozen, 100));
        view.resize(1200, 800, 1.0);
        let base = view.cell_box(CellRef::new(3, 3)).unwrap();
        let base_width = base.2 - base.0;
        for percent in [50u16, 100, 200, 400] {
            view.set_zoom(percent);
            let factor = f64::from(percent) / 100.0;
            // The columns are as wide as the zoom says.
            let (x0, y0, x1, y1) = view.cell_box(CellRef::new(3, 3)).unwrap();
            assert!(((x1 - x0) - base_width * factor).abs() < 0.01, "{percent}");
            assert!(((y1 - y0) - 20.0 * factor).abs() < 0.01);
            // A point in the middle of each cell hits that cell.
            for at in [
                CellRef::new(0, 0),
                CellRef::new(1, 0),
                CellRef::new(3, 3),
                CellRef::new(5, 2),
            ] {
                let (x, y) = centre(&view, at);
                if x < f64::from(view.size().0) && y < f64::from(view.size().1) {
                    assert_eq!(
                        view.hit(x, y),
                        Some(Hit::Cell(at)),
                        "{at} at {percent}% frozen {frozen:?}"
                    );
                }
            }
            // The headers are scaled too: row numbers and column letters.
            let (x, y) = centre(&view, CellRef::new(3, 3));
            assert_eq!(view.hit(x, 5.0 * factor), Some(Hit::Column(3)));
            assert_eq!(view.hit(5.0 * factor, y), Some(Hit::Row(3)));
            assert_eq!(view.hit(1.0, 1.0), Some(Hit::All));
        }
        // Scrolled, with frozen rows and columns not moving.
        view.set_zoom(200);
        view.scroll_by(0.0, 800.0);
        let (x, y) = centre(&view, CellRef::new(1, 0));
        if frozen.0 > 1 {
            assert_eq!(view.cell_at(x, y), Some(CellRef::new(1, 0)));
        }
        let (x, y) = centre(&view, CellRef::new(40, 2));
        assert_eq!(view.cell_at(x, y), Some(CellRef::new(40, 2)));
    }
}

#[test]
fn hit_testing_for_sizes_and_the_fill_handle_follows_the_zoom() {
    let mut view = SheetView::new(book((0, 0), 100));
    view.resize(1200, 800, 1.0);
    view.set_zoom(200);
    view.select(CellRef::new(2, 2));
    let (x, y) = view.fill_handle_point();
    assert!(view.fill_handle_hit(x, y));
    assert!(!view.fill_handle_hit(x + 40.0, y));
    // The edge between columns B and C on the column letters.
    let (_, _, right, _) = view.cell_box(CellRef::new(0, 1)).unwrap();
    assert_eq!(view.resize_hit(right, 10.0), Some(Resize::Column(1)));
    // Dragging 20 logical pixels' worth at 200% is 40 physical pixels.
    let size = view.resized_size(Resize::Column(1), right + 40.0, 10.0);
    assert!((size - 84.0).abs() < 1.0, "{size}");
    // A scroll of 100 physical pixels is 50 logical ones.
    let (before, _) = view.scroll_range_x();
    view.scroll_by(100.0, 0.0);
    let (after, _) = view.scroll_range_x();
    assert!((after - before - 100.0).abs() < 0.01);
}

#[test]
fn zoom_is_kept_for_each_sheet() {
    let mut first = SheetBuilder::new("a", SheetKind::Worksheet);
    first.push(0, Cell::new(0, Value::Number(1.0)));
    let mut second = SheetBuilder::new("b", SheetKind::Worksheet);
    second.zoom = 80;
    let book = Workbook {
        sheets: vec![first.finish(), second.finish()],
        styles: vec![aster_sheets::CellStyle::default()],
        ..Workbook::default()
    };
    let mut view = SheetView::new(Arc::new(book));
    view.resize(600, 400, 1.0);
    view.set_zoom(300);
    assert!(view.set_sheet(1));
    assert_eq!(view.zoom_percent(), 80);
    assert!(view.set_sheet(0));
    assert_eq!(view.zoom_percent(), 300);
    assert_eq!(view.changed_zooms(), vec![(0, 300)]);
}

#[test]
fn a_cell_with_a_link_and_no_format_is_blue_and_underlined() {
    let mut view = SheetView::new(book((0, 0), 100));
    view.resize(800, 400, 1.0);
    let (x0, y0, x1, y1) = view.cell_box(CellRef::new(0, 5)).unwrap();
    let width = usize::from(view.size().0);
    let data = view.render().data_as_u8_slice().to_vec();
    let blue = |x: usize, y: usize| {
        let at = (y * width + x) * 4;
        data[at..at + 3] == LINK_COLOR[..3]
    };
    let count = |from: f64, to: f64| {
        let mut n = 0;
        for y in y0 as usize..y1 as usize {
            for x in from as usize..to as usize {
                if blue(x, y) {
                    n += 1;
                }
            }
        }
        n
    };
    assert!(count(x0, x1) > 10, "link text is drawn in the link colour");
    // The cell next to it is not.
    let (a0, _, a1, _) = view.cell_box(CellRef::new(0, 4)).unwrap();
    assert_eq!(count(a0, a1), 0);
    // A range of one cell: the rest of the sheet has the same link only
    // on its own cell.
    assert!(
        view.workbook().sheets[0]
            .link_at(CellRef::new(0, 5))
            .is_some()
    );
}

#[test]
fn the_pdf_export_ignores_the_zoom_of_the_screen_and_of_the_file() {
    let options = SheetPdfOptions {
        page_width_pt: 595.276,
        page_height_pt: 841.89,
        landscape: false,
        margin_pt: 43.0,
        scale: PdfScale::Percent(100),
        grid_lines: false,
        repeat_title_row: false,
        footer: String::new(),
        chart_words: ChartWords::default(),
    };
    let at_100 = export_sheet_pdf(book((0, 0), 100), 0, &options).expect("exports");
    for file_zoom in [10, 400] {
        let zoomed = export_sheet_pdf(book((0, 0), file_zoom), 0, &options).expect("exports");
        assert_eq!(zoomed.len(), at_100.len(), "file zoom {file_zoom}");
    }
    // A view zoomed on screen is only a view: the workbook it shows is the
    // one that is exported.
    let mut view = SheetView::new(book((0, 0), 100));
    view.resize(800, 600, 2.0);
    view.set_zoom(400);
    let from_view = export_sheet_pdf(Arc::clone(view.workbook()), 0, &options).expect("exports");
    assert_eq!(from_view.len(), at_100.len());
}
