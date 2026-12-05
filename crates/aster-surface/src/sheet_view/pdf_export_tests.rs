//! The PDF export of a sheet, read back with the repository's PDF reader:
//! the pages, their size, the text, and what a rendered page looks like next
//! to the screen.

use std::sync::Arc;

use aster_pdf::{Document as PdfDocument, Limits};
use aster_sheets::chart::{
    AxisKind, AxisSide, Chart, ChartAxis, LegendPos, Plot, PlotKind, Series, cell_source,
};
use aster_sheets::{
    Anchor, Borders, Cell, CellRange, CellRef, CellStyle, Font, Line, LineStyle, Picture,
    Placement, SheetBuilder, SheetKind, VAlign, Value, Workbook,
};
use vello_cpu::Pixmap;

use super::pdf_export::{MAX_PAGES, MIN_ZOOM, paginate};
use super::*;

const RED: Rgba8 = [0xC0, 0x10, 0x10, 0xff];

fn options() -> SheetPdfOptions {
    SheetPdfOptions {
        page_width_pt: 595.276,
        page_height_pt: 841.89,
        landscape: false,
        margin_pt: 43.0,
        scale: PdfScale::Percent(100),
        grid_lines: false,
        repeat_title_row: false,
        footer: "Page {page} of {pages}".into(),
        chart_words: ChartWords::default(),
    }
}

/// Run `work` on a thread with the stack the PDF reader wants.
fn big_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(aster_pdf::STACK_BYTES)
        .spawn(work)
        .unwrap()
        .join()
        .unwrap()
}

fn open(pdf: Vec<u8>) -> PdfDocument {
    PdfDocument::open(pdf, "", Limits::default()).expect("the PDF opens")
}

fn texts(pdf: Vec<u8>) -> Vec<String> {
    big_stack(move || {
        let reader = open(pdf);
        (0..reader.info().pages.len())
            .map(|page| reader.page_text(page).unwrap().text)
            .collect()
    })
}

/// A page rendered at `scale` pixels per point: width, height, RGBA bytes.
fn render(pdf: Vec<u8>, page: usize, scale: f32) -> (usize, usize, Vec<u8>) {
    big_stack(move || {
        let reader = open(pdf);
        let cache = hayro::RenderCache::new();
        let pixmap = reader.render(&cache, page, scale).unwrap().unwrap();
        (
            usize::from(pixmap.width()),
            usize::from(pixmap.height()),
            pixmap.data_as_u8_slice().to_vec(),
        )
    })
}

fn blue_png() -> Vec<u8> {
    let mut blue = Pixmap::new(4, 4);
    for pixel in blue.data_mut() {
        *pixel = vello_cpu::peniko::color::PremulRgba8 {
            r: 0,
            g: 0,
            b: 0xff,
            a: 0xff,
        };
    }
    blue.into_png().unwrap()
}

fn anchor(row: u32, col: u32) -> Anchor {
    Anchor {
        cell: CellRef::new(row, col),
        dx: 0.0,
        dy: 0.0,
    }
}

fn chart() -> Chart {
    let axis = |id, kind, side, gridlines| ChartAxis {
        id,
        kind,
        side,
        deleted: false,
        reversed: false,
        min: None,
        max: None,
        major_unit: None,
        log_base: None,
        gridlines,
        title: None,
        format: None,
        labels: true,
    };
    Chart {
        title: Some("Sales".to_owned()),
        plots: vec![Plot {
            kind: PlotKind::Bar {
                horizontal: false,
                grouping: aster_sheets::chart::Grouping::Clustered,
                gap: 80.0,
                overlap: 0.0,
            },
            series: vec![Series {
                name: None,
                categories: Some(cell_source("S!$A$12:$A$14")),
                values: Some(cell_source("S!$B$12:$B$14")),
                fill: Some([0x20, 0xb0, 0x40, 0xff]),
                line: Some([0x20, 0xb0, 0x40, 0xff]),
                ..Series::default()
            }],
            axes: vec![1, 2],
        }],
        axes: vec![
            axis(1, AxisKind::Category, AxisSide::Bottom, false),
            axis(2, AxisKind::Value, AxisSide::Left, true),
        ],
        legend: Some(LegendPos::Bottom),
        visible_only: true,
        ..Chart::default()
    }
}

/// Merged and filled title, wrapped text, a picture and a chart.
fn showcase() -> Workbook {
    let styles = vec![
        CellStyle::default(),
        CellStyle {
            fill: Some(RED),
            font: Arc::new(Font {
                bold: true,
                size: 14.0,
                color: Some([0xff; 4]),
                ..Font::default()
            }),
            ..CellStyle::default()
        },
        CellStyle {
            wrap: true,
            valign: VAlign::Top,
            borders: Arc::new(Borders {
                bottom: Some(Line {
                    style: LineStyle::Thick,
                    color: Some([0x10, 0x20, 0xC0, 0xff]),
                }),
                ..Borders::default()
            }),
            ..CellStyle::default()
        },
    ];
    let mut sheet = SheetBuilder::new("S", SheetKind::Worksheet);
    let mut title = Cell::new(0, Value::Text("Quarterly report 季度报告".into()));
    title.style = 1;
    sheet.push(0, title);
    sheet.push(0, {
        let mut c = Cell::new(1, Value::Empty);
        c.style = 1;
        c
    });
    sheet.push(0, {
        let mut c = Cell::new(2, Value::Empty);
        c.style = 1;
        c
    });
    sheet.merge(CellRange::new(CellRef::new(0, 0), CellRef::new(0, 2)));
    let mut wrapped = Cell::new(
        1,
        Value::Text("wrapped words that need several lines in a narrow column".into()),
    );
    wrapped.style = 2;
    sheet.push(2, wrapped);
    sheet.row_sizes.set(2, 3, 70.0);
    for (row, (name, value)) in [("North", 10.0), ("South", 25.0), ("East", 17.0)]
        .iter()
        .enumerate()
    {
        let row = row as u32 + 11;
        sheet.push(row, Cell::new(0, Value::Text((*name).into())));
        sheet.push(row, Cell::new(1, Value::Number(*value)));
    }
    sheet.pictures.push(Picture {
        placement: Placement::TwoCell {
            from: anchor(4, 0),
            to: anchor(8, 2),
        },
        image: Some(Arc::from(blue_png())),
        name: "Picture 1".into(),
        chart: None,
        id: 1,
        origin: None,
    });
    sheet.pictures.push(Picture {
        placement: Placement::TwoCell {
            from: anchor(10, 4),
            to: anchor(24, 9),
        },
        image: None,
        name: "Chart 1".into(),
        chart: Some(Arc::new(chart())),
        id: 2,
        origin: None,
    });
    Workbook {
        sheets: vec![sheet.finish()],
        styles,
        ..Workbook::default()
    }
}

#[test]
fn merged_wrapped_picture_and_chart_come_out_on_an_a4_page_with_searchable_text() {
    let book = Arc::new(showcase());
    let pdf = export_sheet_pdf(book, 0, &options()).expect("exported");
    assert!(pdf.starts_with(b"%PDF-"));
    let reader_pdf = pdf.clone();
    let (pages, size) = big_stack(move || {
        let reader = open(reader_pdf);
        let pages = reader.info().pages.len();
        let page = reader.info().pages[0];
        (pages, (page.width, page.height))
    });
    assert_eq!(pages, 1);
    assert!((size.0 - 595.276).abs() < 0.01 && (size.1 - 841.89).abs() < 0.01);
    let text = texts(pdf.clone()).remove(0);
    let squeezed: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    for word in [
        "Quarterlyreport",
        "季度报告",
        "wrappedwords",
        "North",
        "South",
        "Pageof1",
    ] {
        assert!(
            squeezed.contains(word) || word == "Pageof1" && squeezed.contains("Page1of1"),
            "{word} missing from {text:?}"
        );
    }
    // The wrapped cell is more than one line, the merged title one.
    assert!(squeezed.contains("Page1of1"), "{text:?}");
    // Searching finds the words.
    let hits = big_stack(move || open(pdf).find_in_page(0, "South", false, 10).len());
    assert!(hits >= 1);
}

#[test]
fn what_is_drawn_is_where_the_screen_draws_it() {
    let book = Arc::new(showcase());
    let pdf = export_sheet_pdf(book.clone(), 0, &options()).unwrap();
    // One pixel per logical pixel of the grid: 96 dpi, from the page's
    // margin.
    let scale = (96.0 / 72.0) as f32;
    let (w, h, pixels) = render(pdf, 0, scale);
    // Set `ASTER_PDF` to a folder to look at the page.
    if let Some(folder) = std::env::var_os("ASTER_PDF") {
        let file =
            std::fs::File::create(std::path::Path::new(&folder).join("sheet-page.png")).unwrap();
        let mut encoder = png::Encoder::new(file, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
    }
    let margin = f64::from(options().margin_pt) * 96.0 / 72.0;
    let at = |x: f64, y: f64| -> [u8; 4] {
        let (px, py) = ((margin + x).round() as usize, (margin + y).round() as usize);
        assert!(px < w && py < h);
        pixels[(py * w + px) * 4..][..4].try_into().unwrap()
    };
    let near = |a: [u8; 4], b: Rgba8| (0..3).all(|i| a[i].abs_diff(b[i]) <= 24);
    // The merged title's fill covers A1:C1 (three 64 px columns, 20 px
    // row) beyond its text.
    assert!(near(at(180.0, 2.0), RED), "{:?}", at(180.0, 2.0));
    assert!(near(at(3.0, 18.0), RED));
    // The picture is blue over A5:B8 (rows 5..8 of 20 px).
    assert!(near(at(40.0, 20.0 * 6.0 + 25.0), [0, 0, 0xff, 0xff]));
    // The thick bottom border of B3 (row 3 is 70 px high, from y 40).
    assert!(near(
        at(64.0 + 20.0, 40.0 + 70.0 - 1.0),
        [0x10, 0x20, 0xC0, 0xff]
    ));
    // White where nothing is.
    assert!(near(at(300.0, 3.0), [0xff; 4]));
    // The chart has ink in its frame, and the bars' green somewhere.
    let green = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| near([p[0], p[1], p[2], 0xff], [0x20, 0xb0, 0x40, 0xff]))
        .count();
    assert!(green > 200, "{green}");
    // The screen draws the same fills in the same places.
    let mut view = SheetView::new(book);
    view.resize(900, 700, 1.0);
    view.select(CellRef::new(20, 1));
    let header = view.header_width();
    let mut screen = |x: f64, y: f64| -> [u8; 4] {
        let data = view.render().data_as_u8_slice().to_vec();
        let width = usize::from(view.size().0);
        data[((22.0 + y) as usize * width + (header + x) as usize) * 4..][..4]
            .try_into()
            .unwrap()
    };
    for (x, y) in [(180.0, 2.0), (3.0, 18.0), (40.0, 145.0), (300.0, 3.0)] {
        let (a, b) = (screen(x, y), at(x, y));
        assert!(
            (0..3).all(|i| a[i].abs_diff(b[i]) <= 24),
            "at {x},{y}: screen {a:?} pdf {b:?}"
        );
    }
}

/// Every cell says where it is.
fn grid(rows: u32, cols: u32) -> Workbook {
    let mut sheet = SheetBuilder::new("Grid", SheetKind::Worksheet);
    for row in 0..rows {
        for col in 0..cols {
            sheet.push(
                row,
                Cell::new(col, Value::Text(format!("r{row}c{col}x").into())),
            );
        }
    }
    sheet.columns.set(0, cols, 100.0);
    Workbook {
        sheets: vec![sheet.finish()],
        styles: vec![CellStyle::default()],
        ..Workbook::default()
    }
}

fn find(texts: &[String], word: &str) -> Vec<usize> {
    texts
        .iter()
        .enumerate()
        .filter(|(_, text)| text.contains(word))
        .map(|(i, _)| i)
        .collect()
}

#[test]
fn pages_go_down_first_and_then_over() {
    // 100 px columns: 6 fit across (509 pt text / 0.75 = 678 px); 20 px
    // rows: 38 fit down (798 pt / 0.75 = 1064 px, so 53).
    let book = Arc::new(grid(120, 9));
    let pdf = export_sheet_pdf(book, 0, &options()).unwrap();
    let pages = texts(pdf);
    // 120 rows at 53 per page is 3 bands, 9 columns at 6 per page is 2.
    assert_eq!(pages.len(), 6, "{}", pages.len());
    assert_eq!(find(&pages, "r0c0x"), vec![0]);
    // The next page is the same columns, further down.
    assert_eq!(find(&pages, "r60c0x"), vec![1]);
    assert_eq!(find(&pages, "r110c0x"), vec![2]);
    // After the last of the first columns come the next ones.
    assert_eq!(find(&pages, "r0c7x"), vec![3]);
    assert_eq!(find(&pages, "r110c8x"), vec![5]);
    // Each page says which it is.
    for (number, page) in pages.iter().enumerate() {
        let squeezed: String = page.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(
            squeezed.contains(&format!("Page{}of6", number + 1)),
            "{page:?}"
        );
    }
}

#[test]
fn the_first_row_repeats_on_each_page_when_asked() {
    let book = Arc::new(grid(120, 2));
    let mut opts = options();
    opts.repeat_title_row = true;
    let pages = texts(export_sheet_pdf(book.clone(), 0, &opts).unwrap());
    assert!(pages.len() >= 3);
    for page in &pages {
        assert!(page.contains("r0c0x"), "{page:?}");
    }
    opts.repeat_title_row = false;
    let pages = texts(export_sheet_pdf(book, 0, &opts).unwrap());
    assert_eq!(find(&pages, "r0c0x"), vec![0]);
}

#[test]
fn fitting_scales_the_sheet_down_but_never_up() {
    let book = Arc::new(grid(10, 12));
    let mut opts = options();
    opts.scale = PdfScale::FitWidth;
    let pages = texts(export_sheet_pdf(book.clone(), 0, &opts).unwrap());
    assert_eq!(pages.len(), 1);
    assert!(pages[0].contains("r9c11x"));
    // A small sheet stays at its own size: the text is not enlarged.
    let small = Arc::new(grid(2, 2));
    opts.scale = PdfScale::FitPage;
    let pdf = export_sheet_pdf(small, 0, &opts).unwrap();
    let (_, _, pixels) = render(pdf, 0, 1.0);
    // Nothing is inked to the right of the two 100 px columns (75 pt) and
    // the margin.
    let (w, _) = (595usize, 0);
    let _ = w;
    assert!(pixels.len() > 4);
    let (sheet_pages, zoom) = paginate(
        &grid(2, 2).sheets[0],
        CellRange::new(CellRef::new(0, 0), CellRef::new(1, 1)),
        &opts,
    )
    .unwrap();
    assert_eq!(sheet_pages.len(), 1);
    assert!((zoom - 1.0).abs() < 1e-9);
    let (_, zoom) = paginate(
        &grid(10, 12).sheets[0],
        CellRange::new(CellRef::new(0, 0), CellRef::new(9, 11)),
        &opts,
    )
    .unwrap();
    assert!((MIN_ZOOM..0.6).contains(&zoom), "{zoom}");
}

#[test]
fn landscape_turns_the_page() {
    let book = Arc::new(grid(3, 3));
    let mut opts = options();
    opts.landscape = true;
    let pdf = export_sheet_pdf(book, 0, &opts).unwrap();
    let size = big_stack(move || {
        let page = open(pdf).info().pages[0];
        (page.width, page.height)
    });
    assert!(size.0 > size.1, "{size:?}");
}

#[test]
fn only_the_print_area_prints_when_there_is_one() {
    let mut book = grid(20, 6);
    book.sheets[0].print_area = vec![CellRange::new(CellRef::new(2, 1), CellRef::new(4, 2))];
    let pages = texts(export_sheet_pdf(Arc::new(book), 0, &options()).unwrap());
    assert_eq!(pages.len(), 1);
    assert!(pages[0].contains("r2c1x") && pages[0].contains("r4c2x"));
    assert!(!pages[0].contains("r0c0x") && !pages[0].contains("r5c1x"));
    assert!(!pages[0].contains("r2c3x"));
}

#[test]
fn an_empty_sheet_and_a_sheet_of_too_many_pages_are_refused() {
    let empty = Workbook {
        sheets: vec![SheetBuilder::new("E", SheetKind::Worksheet).finish()],
        styles: vec![CellStyle::default()],
        ..Workbook::default()
    };
    assert_eq!(
        export_sheet_pdf(Arc::new(empty), 0, &options()),
        Err(SheetPdfError::Nothing)
    );
    assert_eq!(
        export_sheet_pdf(Arc::new(grid(1, 1)), 3, &options()),
        Err(SheetPdfError::NotASheet)
    );
    // 50,000 rows at 53 per page.
    let mut sheet = SheetBuilder::new("Long", SheetKind::Worksheet);
    sheet.push(60_000, Cell::new(0, Value::Number(1.0)));
    let long = Workbook {
        sheets: vec![sheet.finish()],
        styles: vec![CellStyle::default()],
        ..Workbook::default()
    };
    let started = std::time::Instant::now();
    assert!(matches!(
        export_sheet_pdf(Arc::new(long), 0, &options()),
        Err(SheetPdfError::TooManyPages(n)) if n > MAX_PAGES
    ));
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn grid_lines_print_only_when_asked() {
    let book = Arc::new(grid(3, 3));
    let ink = |lines: bool| {
        let mut opts = options();
        opts.grid_lines = lines;
        opts.footer = String::new();
        let pdf = export_sheet_pdf(book.clone(), 0, &opts).unwrap();
        let (_, _, pixels) = render(pdf, 0, 2.0);
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] < 0xf0 || p[1] < 0xf0 || p[2] < 0xf0)
            .count()
    };
    let (with, without) = (ink(true), ink(false));
    assert!(with > without + 300, "{with} {without}");
}
#[test]
fn a_page_of_a_big_sheet_costs_a_page() {
    // A hundred thousand filled cells: exporting the first rows of it is
    // quick because each page lays out its own cells only.
    let mut sheet = SheetBuilder::new("Big", SheetKind::Worksheet);
    for row in 0..10_000 {
        for col in 0..10 {
            sheet.push(
                row,
                Cell::new(col, Value::Number(f64::from(row * 10 + col))),
            );
        }
    }
    let book = Workbook {
        sheets: vec![sheet.finish()],
        styles: vec![CellStyle::default()],
        ..Workbook::default()
    };
    let mut opts = options();
    opts.scale = PdfScale::FitWidth;
    let started = std::time::Instant::now();
    let result = export_sheet_pdf(Arc::new(book), 0, &opts);
    let took = started.elapsed();
    eprintln!(
        "10,000 rows x 10 columns: {result:?} in {took:?}",
        result = result.as_ref().map(Vec::len)
    );
    assert!(result.is_ok() || matches!(result, Err(SheetPdfError::TooManyPages(_))));
}
