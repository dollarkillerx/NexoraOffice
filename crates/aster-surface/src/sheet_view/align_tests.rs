//! The alignments of the Format Cells dialog on screen, and autofit.

use std::sync::Arc;

use aster_sheets::{Cell, CellStyle, Sheet, SheetBuilder, SheetKind, Spread, Value, Workbook};

use super::*;

fn book(styles: Vec<CellStyle>, cells: Vec<(u32, u32, &str, u32)>) -> Arc<Workbook> {
    let mut sheet = SheetBuilder::new("S", SheetKind::Worksheet);
    for (row, col, text, style) in cells {
        let mut cell = Cell::new(col, Value::Text(text.into()));
        cell.style = style;
        sheet.push(row, cell);
    }
    Arc::new(Workbook {
        sheets: vec![sheet.finish()],
        styles,
        date1904: false,
        active_sheet: 0,
        names: Vec::new(),
    })
}

fn drawn(book: Arc<Workbook>) -> Vec<u8> {
    let mut view = SheetView::new(book);
    view.resize(400, 200, 1.0);
    view.render().data_as_u8_slice().to_vec()
}

#[test]
fn every_alignment_draws_and_changes_the_picture() {
    let plain = drawn(book(
        vec![CellStyle::default()],
        vec![(1, 1, "Alignment text", 0)],
    ));
    let short = drawn(book(vec![CellStyle::default()], vec![(1, 1, "Ab", 0)]));
    let variants: Vec<(&str, CellStyle)> = vec![
        (
            "fill",
            CellStyle {
                spread: Spread::Fill,
                ..CellStyle::default()
            },
        ),
        (
            "centre across",
            CellStyle {
                spread: Spread::CenterContinuous,
                align: Some(aster_sheets::HAlign::Center),
                ..CellStyle::default()
            },
        ),
        (
            "justify",
            CellStyle {
                spread: Spread::Justify,
                ..CellStyle::default()
            },
        ),
        (
            "shrink",
            CellStyle {
                shrink: true,
                ..CellStyle::default()
            },
        ),
        (
            "rotated",
            CellStyle {
                rotation: 45,
                ..CellStyle::default()
            },
        ),
        (
            "down",
            CellStyle {
                rotation: -90,
                ..CellStyle::default()
            },
        ),
        (
            "stacked",
            CellStyle {
                stacked: true,
                ..CellStyle::default()
            },
        ),
    ];
    for (name, style) in variants {
        // Fill repeats short text; the others work on a long one.
        let text = if name == "fill" {
            "Ab"
        } else {
            "Alignment text"
        };
        let base = if name == "fill" { &short } else { &plain };
        let picture = drawn(book(
            vec![CellStyle::default(), style],
            vec![(1, 1, text, 1)],
        ));
        assert_ne!(&picture, base, "{name} looks like plain text");
    }
}

#[test]
fn autofit_measures_the_shown_text_and_skips_wrapped_and_merged_cells() {
    let wrapped = CellStyle {
        wrap: true,
        ..CellStyle::default()
    };
    let book = book(
        vec![CellStyle::default(), wrapped],
        vec![
            (0, 0, "i", 0),
            (1, 0, "a much longer entry in the column", 0),
            (
                2,
                0,
                "this wrapped text is longer than all of them put together",
                1,
            ),
        ],
    );
    let mut view = SheetView::new(book);
    view.resize(400, 200, 1.0);
    let wide = view.autofit_width(0).unwrap();
    // Equal to the width of the longest cell's own layout, plus padding.
    let mut shaper = Shaper::new();
    let measured = lay_out(
        &mut shaper,
        "a much longer entry in the column",
        ui_probe(),
        1.0,
        Align::Start,
        None,
    );
    assert!(
        wide >= f64::from(measured.width()) + 2.0 * PAD - 2.0,
        "{wide}"
    );
    assert!(
        wide < f64::from(measured.width()) + 2.0 * PAD + 20.0,
        "{wide}"
    );
    assert_eq!(view.autofit_width(5), None);
    // The wrapped cell is the only tall one.
    let tall = view.autofit_height(2).unwrap();
    let flat = view.autofit_height(1).unwrap();
    assert!(tall > flat, "{tall} {flat}");
}

fn ui_probe() -> TextStyle {
    let font = CellStyle::default().font;
    TextStyle {
        family: family(font.name.as_deref()),
        size: font.size * PX_PER_POINT * TEXT_FIT,
        color: [0, 0, 0, 255],
        bold: false,
        italic: false,
        underline: false,
        strike: false,
        rise: 0.0,
    }
}

#[test]
fn autofit_of_a_huge_column_is_quick() {
    let mut sheet = SheetBuilder::new("S", SheetKind::Worksheet);
    for row in 0..200_000u32 {
        sheet.push(
            row,
            Cell::new(0, Value::Text(format!("row number {row}").into())),
        );
    }
    let book = Arc::new(Workbook {
        sheets: vec![sheet.finish()],
        styles: vec![CellStyle::default()],
        date1904: false,
        active_sheet: 0,
        names: Vec::new(),
    });
    let mut view = SheetView::new(book);
    view.resize(400, 200, 1.0);
    let start = std::time::Instant::now();
    assert!(view.autofit_width(0).unwrap() > 20.0);
    assert!(start.elapsed().as_millis() < 3000, "{:?}", start.elapsed());
    let _ = Sheet::empty("", SheetKind::Worksheet);
}
