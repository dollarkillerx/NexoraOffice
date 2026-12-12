//! Tests of the state of a workbook: every kind of change, undo, moving
//! changes made against an older `seq`, and saving.

use aster_sheets::{CellRef, Value};

use super::*;
use crate::protocol::{CellInput, Op};

pub(super) const ME: Who<'static> = Who {
    id: "u_me",
    ai: false,
};
pub(super) const YOU: Who<'static> = Who {
    id: "u_you",
    ai: false,
};
pub(super) const ROBOT: Who<'static> = Who {
    id: "t_1",
    ai: true,
};
const NOW: i64 = 1_797_000_000_000; // December 2026

pub(super) fn book() -> Book {
    Book::from_xlsx(blank(), None, 0).expect("a blank workbook reads")
}

pub(super) fn put(cells: &[(u32, u32, &str)]) -> Op {
    Op::SetCells {
        sheet: 1,
        cells: cells
            .iter()
            .map(|&(r, c, input)| CellInput {
                r,
                c,
                input: input.to_owned(),
            })
            .collect(),
    }
}

pub(super) fn run(book: &mut Book, who: Who<'_>, op: &Op) -> Applied {
    book.apply(who, NOW, &Record::Op { op: op.clone() }, true)
        .unwrap_or_else(|e| panic!("{op:?} failed: {e}"))
}

pub(super) fn fails(book: &mut Book, who: Who<'_>, op: &Op) -> ApiError {
    book.apply(who, NOW, &Record::Op { op: op.clone() }, true)
        .expect_err("the change must fail")
}

pub(super) fn undo(book: &mut Book, who: Who<'_>) -> ApiResult<Applied> {
    let target = book
        .next_step(who.id, true)
        .ok_or_else(|| ApiError::invalid_op(reason::NOTHING_TO_UNDO, "nothing"))?;
    book.apply(who, NOW, &Record::Undo { target_seq: target }, true)
}

pub(super) fn redo(book: &mut Book, who: Who<'_>) -> ApiResult<Applied> {
    let target = book
        .next_step(who.id, false)
        .ok_or_else(|| ApiError::invalid_op(reason::NOTHING_TO_REDO, "nothing"))?;
    book.apply(who, NOW, &Record::Redo { target_seq: target }, true)
}

/// What the grid shows at `r, c` of the first sheet, after calculating.
pub(super) fn shown(book: &Book, r: u32, c: u32) -> Option<String> {
    let sheet = &book.workbook().sheets[0];
    let cell = sheet.cell(CellRef::new(r, c))?;
    book.workbook().display(cell).map(|d| d.text)
}

/// Calculate every formula, as the room's calculation thread does.
pub(super) fn calculate(book: &mut Book) {
    let mut engine = aster_calc::Formualizer::load(book.workbook()).expect("the engine loads");
    let results = aster_sheets::CalcEngine::apply(&mut engine, &[], &aster_sheets::Cancel::new())
        .expect("calculates");
    book.apply_results(&results, false);
}

#[test]
fn typed_text_is_read_as_the_desktop_reads_it() {
    let mut book = book();
    let applied = run(
        &mut book,
        ME,
        &put(&[
            (0, 0, "hello"),
            (0, 1, "12.5"),
            (0, 2, "2026-12-12"),
            (0, 3, "TRUE"),
            (0, 4, "50%"),
            (1, 0, "=B1*2"),
            (1, 1, "'007"),
            (1, 2, ""),
        ]),
    );
    assert_eq!(applied.seq, 1);
    calculate(&mut book);
    assert_eq!(shown(&book, 0, 0).as_deref(), Some("hello"));
    assert_eq!(shown(&book, 0, 1).as_deref(), Some("12.5"));
    assert_eq!(shown(&book, 0, 2).as_deref(), Some("2026/12/12"));
    assert_eq!(shown(&book, 0, 3).as_deref(), Some("TRUE"));
    assert_eq!(shown(&book, 0, 4).as_deref(), Some("50%"));
    assert_eq!(shown(&book, 1, 0).as_deref(), Some("25"));
    assert_eq!(shown(&book, 1, 1).as_deref(), Some("007"));
    // The date got a date format of its own, and the patch tells it.
    let cells = &applied.patch.cells[0].cells;
    let date = cells.iter().find(|c| (c.r, c.c) == (0, 2)).unwrap();
    assert_eq!(date.k, Some(crate::protocol::CellKind::Date));
    let style = date.s.expect("a date format is a style");
    assert!(applied.patch.styles.contains_key(&style.to_string()));
}

#[test]
fn a_date_without_a_year_takes_the_year_of_the_change() {
    let mut book = book();
    run(&mut book, ME, &put(&[(0, 0, "12-24")]));
    let sheet = &book.workbook().sheets[0];
    let cell = sheet.cell(CellRef::new(0, 0)).unwrap();
    let Value::Number(serial) = cell.value else {
        panic!("a date is a number: {:?}", cell.value);
    };
    let parts = aster_sheets::date_parts(serial, false).unwrap();
    assert_eq!(parts[0], 2026);
}

fn style_of(book: &Book, r: u32, c: u32) -> aster_sheets::CellStyle {
    let sheet = &book.workbook().sheets[0];
    book.workbook().style(sheet.style_at(CellRef::new(r, c)))
}

fn format_op(range: Range, style: StylePatch) -> Op {
    Op::Format {
        sheet: 1,
        range,
        style,
    }
}

fn cell_range(r0: u32, c0: u32, r1: u32, c1: u32) -> Range {
    Range { r0, c0, r1, c1 }
}

fn bold() -> StylePatch {
    StylePatch {
        bold: Some(Some(true)),
        ..StylePatch::default()
    }
}

use crate::protocol::{Axis, ClearWhat, Range, StylePatch};

#[test]
fn clearing_contents_keeps_the_format_and_clearing_all_takes_it() {
    let mut book = book();
    run(
        &mut book,
        ME,
        &put(&[(0, 0, "a"), (0, 1, "2"), (1, 0, "=B1")]),
    );
    run(&mut book, ME, &format_op(cell_range(0, 0, 0, 1), bold()));
    assert!(style_of(&book, 0, 0).font.bold);
    run(
        &mut book,
        ME,
        &Op::Clear {
            sheet: 1,
            range: cell_range(0, 0, 1, 1),
            what: ClearWhat::Contents,
        },
    );
    let sheet = &book.workbook().sheets[0];
    assert!(!sheet.is_filled(CellRef::new(0, 0)));
    assert!(!sheet.is_filled(CellRef::new(1, 0)));
    // The format stays on a cell that had one.
    assert!(style_of(&book, 0, 0).font.bold);
    run(
        &mut book,
        ME,
        &Op::Clear {
            sheet: 1,
            range: cell_range(0, 0, 1, 1),
            what: ClearWhat::All,
        },
    );
    assert!(book.workbook().sheets[0].cell(CellRef::new(0, 0)).is_none());
    // Clearing formats only leaves the content.
    run(&mut book, ME, &put(&[(0, 0, "x")]));
    run(&mut book, ME, &format_op(cell_range(0, 0, 0, 0), bold()));
    run(
        &mut book,
        ME,
        &Op::Clear {
            sheet: 1,
            range: cell_range(0, 0, 0, 0),
            what: ClearWhat::Formats,
        },
    );
    assert_eq!(shown(&book, 0, 0).as_deref(), Some("x"));
    assert!(!style_of(&book, 0, 0).font.bold);
}

#[test]
fn a_format_is_a_patch_and_null_goes_back_to_the_default() {
    let mut book = book();
    run(&mut book, ME, &put(&[(0, 0, "1234.5")]));
    let applied = run(
        &mut book,
        ME,
        &format_op(
            cell_range(0, 0, 1, 1),
            StylePatch {
                bold: Some(Some(true)),
                fill: Some(Some("#ddd5f7".into())),
                number_format: Some(Some("0.00%".into())),
                align: Some(Some(crate::protocol::Align::Center)),
                font_size: Some(Some(14.0)),
                ..StylePatch::default()
            },
        ),
    );
    let style = style_of(&book, 0, 0);
    assert!(style.font.bold);
    assert_eq!(style.fill, Some([0xDD, 0xD5, 0xF7, 0xFF]));
    assert_eq!(style.format.code(), "0.00%");
    assert_eq!(style.font.size, 14.0);
    // Empty cells of the range got the format too, and the patch says so.
    let cells = &applied.patch.cells[0].cells;
    assert_eq!(cells.len(), 4);
    let id = cells[0].s.expect("a style");
    let wire = &applied.patch.styles[&id.to_string()];
    assert_eq!(wire.bold, Some(true));
    assert_eq!(wire.fill.as_deref(), Some("#ddd5f7"));
    assert_eq!(wire.number_format.as_deref(), Some("0.00%"));
    // null: back to the default; absent: left alone.
    run(
        &mut book,
        ME,
        &format_op(
            cell_range(0, 0, 0, 0),
            StylePatch {
                bold: Some(None),
                fill: Some(None),
                font_size: Some(None),
                ..StylePatch::default()
            },
        ),
    );
    let style = style_of(&book, 0, 0);
    assert!(!style.font.bold);
    assert_eq!(style.fill, None);
    assert_eq!(style.font.size, 11.0);
    assert_eq!(style.format.code(), "0.00%");
    // A colour that is not one is refused and nothing changes.
    let seq = book.seq();
    let styles = book.workbook().styles.len();
    let error = fails(
        &mut book,
        ME,
        &format_op(
            cell_range(0, 0, 0, 0),
            StylePatch {
                bold: Some(Some(false)),
                color: Some(Some("red".into())),
                ..StylePatch::default()
            },
        ),
    );
    assert_eq!(error.reason, Some(reason::BAD_STYLE));
    assert_eq!((book.seq(), book.workbook().styles.len()), (seq, styles));
}

#[test]
fn whole_columns_are_formatted_as_columns() {
    let mut book = book();
    run(&mut book, ME, &put(&[(0, 2, "x")]));
    run(
        &mut book,
        ME,
        &format_op(cell_range(0, 2, aster_sheets::MAX_ROWS - 1, 2), bold()),
    );
    let sheet = &book.workbook().sheets[0];
    let style = sheet.column_style(2).expect("the column has a format");
    assert!(book.workbook().style(style).font.bold);
    // A cell far down the column looks bold without a cell of its own.
    assert!(style_of(&book, 500, 2).font.bold);
    // Undo takes the column's format away again.
    undo(&mut book, ME).unwrap();
    assert_eq!(book.workbook().sheets[0].column_style(2), None);
}

#[test]
fn limits_are_kept() {
    let mut book = book();
    let many: Vec<(u32, u32, &str)> = (0..50_001).map(|i| (i, 0, "1")).collect();
    let error = fails(&mut book, ME, &put(&many));
    assert_eq!(error.reason, Some(reason::TOO_MANY_CELLS));
    let error = fails(&mut book, ME, &put(&[(aster_sheets::MAX_ROWS, 0, "1")]));
    assert_eq!(error.reason, Some(reason::OUT_OF_RANGE));
    let error = fails(&mut book, ME, &format_op(cell_range(0, 0, 999, 99), bold()));
    assert_eq!(error.reason, Some(reason::TOO_MANY_CELLS));
    let error = fails(
        &mut book,
        ME,
        &Op::SetCells {
            sheet: 99,
            cells: Vec::new(),
        },
    );
    assert_eq!(error.kind, crate::error::Kind::NotFound);
    assert_eq!(book.seq(), 0);
}

#[test]
fn a_formula_the_engine_cannot_read_is_refused() {
    let mut book = book();
    let error = fails(&mut book, ME, &put(&[(0, 0, "1"), (1, 0, "=SUM(")]));
    assert_eq!(error.reason, Some(reason::BAD_FORMULA));
    assert_eq!(book.seq(), 0);
    assert!(book.workbook().sheets[0].cell(CellRef::new(0, 0)).is_none());
}

#[test]
fn ai_may_not_write_formulas_that_reach_outside_but_people_may() {
    let mut book = book();
    let formula = "=WEBSERVICE(\"https://x.example\")";
    let error = fails(&mut book, ROBOT, &put(&[(0, 0, formula)]));
    assert_eq!(error.reason, Some(reason::FORMULA_REACHES_OUTSIDE));
    run(&mut book, ME, &put(&[(0, 0, formula)]));
    run(&mut book, ROBOT, &put(&[(0, 1, "=SUM(A1:A3)")]));
}

#[test]
fn resizing_sets_each_line_and_undo_puts_it_back() {
    let mut book = book();
    let applied = run(
        &mut book,
        ME,
        &Op::Resize {
            sheet: 1,
            axis: Axis::Col,
            index: 0,
            count: 2,
            size: 120.0,
        },
    );
    let meta = &applied.patch.sheets.as_ref().unwrap()[0];
    assert_eq!(meta.col_widths, vec![(0, 120.0), (1, 120.0)]);
    run(
        &mut book,
        ME,
        &Op::Resize {
            sheet: 1,
            axis: Axis::Row,
            index: 4,
            count: 3,
            size: 32.0,
        },
    );
    assert_eq!(book.workbook().sheets[0].row_sizes.size(5), 32.0);
    undo(&mut book, ME).unwrap();
    assert_eq!(book.workbook().sheets[0].row_sizes.size(5), 20.0);
    redo(&mut book, ME).unwrap();
    assert_eq!(book.workbook().sheets[0].row_sizes.size(5), 32.0);
    let error = fails(
        &mut book,
        ME,
        &Op::Resize {
            sheet: 1,
            axis: Axis::Row,
            index: 0,
            count: 1,
            size: 0.0,
        },
    );
    assert_eq!(error.reason, Some(reason::OUT_OF_RANGE));
}

fn lines(axis: Axis, index: u32, count: u32, insert: bool) -> Op {
    if insert {
        Op::Insert {
            sheet: 1,
            axis,
            index,
            count,
        }
    } else {
        Op::Delete {
            sheet: 1,
            axis,
            index,
            count,
        }
    }
}

#[test]
fn inserting_and_deleting_rows_moves_cells_and_formulas() {
    let mut book = book();
    run(
        &mut book,
        ME,
        &put(&[(0, 0, "1"), (1, 0, "2"), (2, 0, "3"), (3, 0, "=SUM(A1:A3)")]),
    );
    calculate(&mut book);
    assert_eq!(shown(&book, 3, 0).as_deref(), Some("6"));
    let applied = run(&mut book, ME, &lines(Axis::Row, 1, 2, true));
    // The client reads the sheet again.
    assert_eq!(applied.patch.reload, Some(vec![1]));
    assert_eq!(applied.calc, Calc::Reload);
    calculate(&mut book);
    assert_eq!(shown(&book, 5, 0).as_deref(), Some("6"));
    assert_eq!(shown(&book, 3, 0).as_deref(), Some("2"));
    assert_eq!(
        book.workbook().sheets[0]
            .cell(CellRef::new(5, 0))
            .unwrap()
            .formula
            .as_deref(),
        Some("SUM(A1:A5)")
    );
    // Deleting the two again: the formula shrinks back.
    run(&mut book, ME, &lines(Axis::Row, 1, 2, false));
    calculate(&mut book);
    assert_eq!(shown(&book, 3, 0).as_deref(), Some("6"));
    // Columns too.
    run(&mut book, ME, &lines(Axis::Col, 0, 1, true));
    assert_eq!(shown(&book, 0, 1).as_deref(), Some("1"));
}

#[test]
fn undoing_a_delete_brings_back_cells_and_the_formulas_that_pointed_at_them() {
    let mut book = book();
    run(
        &mut book,
        ME,
        &put(&[(0, 0, "1"), (1, 0, "2"), (2, 0, "3"), (0, 1, "=A2*10")]),
    );
    run(&mut book, ME, &lines(Axis::Row, 1, 1, false));
    calculate(&mut book);
    assert_eq!(shown(&book, 0, 1).as_deref(), Some("#REF!"));
    undo(&mut book, ME).unwrap();
    calculate(&mut book);
    assert_eq!(shown(&book, 1, 0).as_deref(), Some("2"));
    assert_eq!(shown(&book, 0, 1).as_deref(), Some("20"));
    redo(&mut book, ME).unwrap();
    assert_eq!(shown(&book, 1, 0).as_deref(), Some("3"));
}

#[test]
fn sheets_come_go_and_change_names() {
    let mut book = book();
    run(&mut book, ME, &put(&[(0, 0, "5")]));
    let applied = run(&mut book, ME, &Op::AddSheet { name: None });
    assert_eq!(book.workbook().sheets[1].name, "Sheet2");
    assert_eq!(applied.patch.sheets.as_ref().unwrap().len(), 2);
    assert_eq!(book.sheet_ids().0, &[1, 2]);
    run(
        &mut book,
        ME,
        &Op::AddSheet {
            name: Some("汇总".into()),
        },
    );
    assert_eq!(book.sheet_ids().0, &[1, 2, 3]);
    let error = fails(
        &mut book,
        ME,
        &Op::AddSheet {
            name: Some("汇总".into()),
        },
    );
    assert_eq!(error.reason, Some(reason::NAME_TAKEN));
    let error = fails(
        &mut book,
        ME,
        &Op::AddSheet {
            name: Some("a/b".into()),
        },
    );
    assert_eq!(error.reason, Some(reason::BAD_SHEET_NAME));
    // Formulas that name a sheet follow its name.
    run(
        &mut book,
        ME,
        &Op::SetCells {
            sheet: 3,
            cells: vec![CellInput {
                r: 0,
                c: 0,
                input: "=Sheet1!A1+1".into(),
            }],
        },
    );
    run(
        &mut book,
        ME,
        &Op::RenameSheet {
            sheet: 1,
            name: "Data".into(),
        },
    );
    let formula = book.workbook().sheets[2]
        .cell(CellRef::new(0, 0))
        .unwrap()
        .formula
        .clone();
    assert_eq!(formula.as_deref(), Some("Data!A1+1"));
    // Deleting one: the others keep their ids.
    run(&mut book, ME, &Op::DeleteSheet { sheet: 2 });
    assert_eq!(book.sheet_ids().0, &[1, 3]);
    let applied = run(&mut book, ME, &Op::AddSheet { name: None });
    assert_eq!(book.sheet_ids().0, &[1, 3, 4], "ids are never reused");
    assert_eq!(applied.patch.sheets.as_ref().unwrap().len(), 3);
    // The last sheet cannot go.
    run(&mut book, ME, &Op::DeleteSheet { sheet: 3 });
    run(&mut book, ME, &Op::DeleteSheet { sheet: 4 });
    let error = fails(&mut book, ME, &Op::DeleteSheet { sheet: 1 });
    assert_eq!(error.reason, Some(reason::LAST_SHEET));
}

#[test]
fn undo_and_redo_are_per_caller_and_keep_their_order() {
    let mut book = book();
    run(&mut book, ME, &put(&[(0, 0, "a")]));
    run(&mut book, YOU, &put(&[(5, 5, "b")]));
    run(&mut book, ME, &put(&[(1, 0, "c")]));
    let undone = undo(&mut book, ME).unwrap();
    assert_eq!(
        undone.op,
        crate::protocol::AppliedOp::Undo { target_seq: 3 }
    );
    assert_eq!(undone.seq, 4);
    assert_eq!(undone.note.kind, EntryType::Undo);
    assert_eq!(undone.note.range.as_deref(), Some("A2"));
    // The blank cell is told so the client forgets it.
    assert_eq!(undone.patch.cells[0].cells[0].t, None);
    assert!(book.workbook().sheets[0].cell(CellRef::new(1, 0)).is_none());
    // Your change is not touched by mine.
    assert_eq!(shown(&book, 5, 5).as_deref(), Some("b"));
    undo(&mut book, ME).unwrap();
    assert_eq!(shown(&book, 0, 0), None);
    let error = undo(&mut book, ME).unwrap_err();
    assert_eq!(error.reason, Some(reason::NOTHING_TO_UNDO));
    let redone = redo(&mut book, ME).unwrap();
    assert_eq!(
        redone.op,
        crate::protocol::AppliedOp::Redo { target_seq: 1 }
    );
    assert_eq!(shown(&book, 0, 0).as_deref(), Some("a"));
    // A new change starts the redo list over.
    run(&mut book, ME, &put(&[(9, 9, "z")]));
    let error = redo(&mut book, ME).unwrap_err();
    assert_eq!(error.reason, Some(reason::NOTHING_TO_REDO));
    // And you can undo what you undid and redid.
    undo(&mut book, ME).unwrap();
    undo(&mut book, ME).unwrap();
    assert_eq!(shown(&book, 0, 0), None);
}

#[test]
fn an_undo_that_would_overwrite_someone_elses_change_is_a_conflict() {
    let mut book = book();
    run(&mut book, ME, &put(&[(0, 0, "mine")]));
    run(&mut book, YOU, &put(&[(0, 0, "yours")]));
    let error = undo(&mut book, ME).unwrap_err();
    assert_eq!(error.kind, crate::error::Kind::Conflict);
    assert_eq!(shown(&book, 0, 0).as_deref(), Some("yours"));
    // The change left the list.
    let error = undo(&mut book, ME).unwrap_err();
    assert_eq!(error.reason, Some(reason::NOTHING_TO_UNDO));
}

#[test]
fn an_undo_after_someone_changed_the_structure_is_a_conflict() {
    let mut book = book();
    run(&mut book, ME, &put(&[(3, 0, "")]));
    run(&mut book, ME, &put(&[(3, 0, "x")]));
    run(&mut book, YOU, &lines(Axis::Row, 0, 1, true));
    let error = undo(&mut book, ME).unwrap_err();
    assert_eq!(error.kind, crate::error::Kind::Conflict);
    // An undo of lines needs the workbook as the change left it.
    let mut book = self::book();
    run(&mut book, ME, &lines(Axis::Row, 0, 1, true));
    run(&mut book, YOU, &put(&[(0, 0, "typed in the new row")]));
    let error = undo(&mut book, ME).unwrap_err();
    assert_eq!(error.kind, crate::error::Kind::Conflict);
    assert_eq!(shown(&book, 0, 0).as_deref(), Some("typed in the new row"));
}

#[test]
fn an_undo_is_not_fooled_by_results_the_engine_filled_in_since() {
    let mut book = book();
    run(&mut book, ME, &put(&[(0, 0, "=1+1")]));
    calculate(&mut book);
    assert_eq!(shown(&book, 0, 0).as_deref(), Some("2"));
    undo(&mut book, ME).unwrap();
    assert!(book.workbook().sheets[0].cell(CellRef::new(0, 0)).is_none());
    redo(&mut book, ME).unwrap();
    // Structure too: the snapshot taken then had no result yet.
    run(&mut book, ME, &lines(Axis::Row, 0, 1, true));
    calculate(&mut book);
    undo(&mut book, ME).unwrap();
}

#[test]
fn undoing_sheet_changes() {
    let mut book = book();
    run(
        &mut book,
        ME,
        &Op::AddSheet {
            name: Some("B".into()),
        },
    );
    run(
        &mut book,
        ME,
        &Op::RenameSheet {
            sheet: 2,
            name: "C".into(),
        },
    );
    run(&mut book, ME, &Op::DeleteSheet { sheet: 1 });
    assert_eq!(book.sheet_ids().0, &[2]);
    undo(&mut book, ME).unwrap();
    assert_eq!(book.sheet_ids().0, &[1, 2]);
    assert_eq!(book.workbook().sheets[0].name, "Sheet1");
    undo(&mut book, ME).unwrap();
    assert_eq!(book.workbook().sheets[1].name, "B");
    undo(&mut book, ME).unwrap();
    assert_eq!(book.sheet_ids().0, &[1]);
    redo(&mut book, ME).unwrap();
    assert_eq!(book.sheet_ids().0, &[1, 2]);
    // The id given again is not a new one.
    let applied = run(&mut book, ME, &Op::AddSheet { name: None });
    assert_eq!(book.sheet_ids().0, &[1, 2, 3]);
    assert!(applied.patch.sheets.is_some());
}

#[test]
fn a_change_made_against_an_older_seq_follows_inserted_and_deleted_rows() {
    let mut book = book();
    run(&mut book, ME, &put(&[(0, 0, "x")])); // seq 1
    run(&mut book, YOU, &lines(Axis::Row, 0, 2, true)); // seq 2
    let moved = book.resolve(&put(&[(4, 1, "later")]), 1).expect("moves");
    assert_eq!(moved, put(&[(6, 1, "later")]));
    // Nothing moves for a change made against the latest, or for another sheet.
    assert_eq!(
        book.resolve(&put(&[(4, 1, "now")]), 2).unwrap(),
        put(&[(4, 1, "now")])
    );
    // A range widens or moves; one on deleted rows is a conflict.
    run(&mut book, YOU, &lines(Axis::Row, 3, 2, false)); // seq 3
    let format = format_op(cell_range(2, 0, 4, 3), bold());
    let moved = book.resolve(&format, 2).unwrap();
    assert_eq!(moved, format_op(cell_range(2, 0, 2, 3), bold()));
    let error = book.resolve(&put(&[(3, 0, "gone")]), 2).unwrap_err();
    assert_eq!(error.kind, crate::error::Kind::Conflict);
    let error = book.resolve(&put(&[(3, 0, "gone")]), 99).unwrap_err();
    assert_eq!(error.kind, crate::error::Kind::InvalidParams);
    // A column insert does not move rows.
    run(&mut book, YOU, &lines(Axis::Col, 0, 1, true)); // seq 4
    assert_eq!(
        book.resolve(&put(&[(2, 0, "c")]), 3).unwrap(),
        put(&[(2, 1, "c")])
    );
    // Resizes and inserts move with their lines.
    let resize = Op::Resize {
        sheet: 1,
        axis: Axis::Col,
        index: 2,
        count: 1,
        size: 50.0,
    };
    assert_eq!(
        book.resolve(&resize, 3).unwrap(),
        Op::Resize {
            sheet: 1,
            axis: Axis::Col,
            index: 3,
            count: 1,
            size: 50.0
        }
    );
    // A deleted sheet is not found.
    run(&mut book, YOU, &Op::AddSheet { name: None }); // seq 5
    run(&mut book, YOU, &Op::DeleteSheet { sheet: 1 }); // seq 6
    let error = book.resolve(&put(&[(0, 0, "x")]), 5).unwrap_err();
    assert_eq!(error.kind, crate::error::Kind::NotFound);
}

fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut package = aster_ooxml::Package::open(bytes.to_vec()).unwrap();
    package
        .has(name)
        .then(|| String::from_utf8(package.read(name).unwrap()).unwrap())
}

fn raw(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut package = aster_ooxml::Package::open(bytes.to_vec()).unwrap();
    package.has(name).then(|| package.read(name).unwrap())
}

fn rich() -> Book {
    Book::from_xlsx(super::fixture::workbook(), None, 0).expect("the fixture reads")
}

#[test]
fn what_the_file_holds_but_the_server_does_not_show_survives_edits_and_a_download() {
    let source = super::fixture::workbook();
    let mut book = rich();
    let sheet = &book.workbook().sheets[0];
    assert_eq!(
        sheet.pictures.len(),
        2,
        "the chart and the picture are read"
    );
    assert_eq!(sheet.cond_formats.len(), 1);
    assert_eq!(sheet.validations.len(), 1);
    // Nothing changed: the same file, part for part.
    let same = book.save().unwrap();
    for name in super::fixture::KEPT_PARTS {
        assert_eq!(raw(&same, name), raw(&source, name), "{name}");
    }
    // Edits of every kind the server makes.
    run(
        &mut book,
        ME,
        &put(&[(1, 1, "99"), (5, 0, "=SUM(B2:B4)"), (1, 2, "yes")]),
    );
    run(&mut book, ME, &format_op(cell_range(0, 0, 0, 1), bold()));
    run(
        &mut book,
        ME,
        &Op::Resize {
            sheet: 1,
            axis: Axis::Col,
            index: 0,
            count: 1,
            size: 140.0,
        },
    );
    run(&mut book, ME, &lines(Axis::Row, 0, 2, true));
    run(
        &mut book,
        ME,
        &Op::AddSheet {
            name: Some("Notes".into()),
        },
    );
    run(
        &mut book,
        ME,
        &Op::SetCells {
            sheet: 2,
            cells: vec![CellInput {
                r: 0,
                c: 0,
                input: "=Sheet1!B4*2".into(),
            }],
        },
    );
    calculate(&mut book);
    let saved = book.save().expect("saves");
    // The parts for the chart are still there, and so is the file's own
    // conditional format and validation.
    for name in super::fixture::KEPT_PARTS {
        assert!(raw(&saved, name).is_some(), "{name} is gone");
        if name.contains("media/") {
            // The drawing and the chart follow inserted rows; a picture is byte for byte.
            assert_eq!(raw(&saved, name), raw(&source, name), "{name} changed");
        }
    }
    let sheet_xml = part(&saved, "xl/worksheets/sheet1.xml").unwrap();
    assert!(sheet_xml.contains("conditionalFormatting"), "{sheet_xml}");
    assert!(sheet_xml.contains("dataValidation"), "{sheet_xml}");
    assert!(sheet_xml.contains("<drawing"), "{sheet_xml}");
    // Read back: the same cells, and the rules and the chart moved with the rows.
    let again = aster_ooxml::xlsx::read(saved).unwrap();
    assert_eq!(again.sheets.len(), 2);
    assert_eq!(again.sheets[1].name, "Notes");
    let first = &again.sheets[0];
    assert_eq!(first.pictures.len(), 2);
    assert_eq!(first.cond_formats.len(), 1);
    assert_eq!(first.validations.len(), 1);
    let value = |r: u32, c: u32| first.cell(CellRef::new(r, c)).map(|c| c.value.clone());
    assert_eq!(value(3, 1), Some(Value::Number(99.0)));
    assert_eq!(value(2, 0), Some(Value::Text("Region".into())));
    assert_eq!(value(7, 0), Some(Value::Number(99.0 + 30.0 + 20.0)));
    assert_eq!(
        again.sheets[1]
            .cell(CellRef::new(0, 0))
            .map(|c| c.value.clone()),
        Some(Value::Number(198.0))
    );
    assert_eq!(first.columns.size(0), 140.0);
    // The model the server holds and the file it writes agree.
    assert_eq!(first.rows().len(), book.workbook().sheets[0].rows().len());
}

#[test]
fn a_workbook_read_back_from_what_was_saved_is_the_workbook() {
    let mut book = book();
    run(
        &mut book,
        ME,
        &put(&[
            (0, 0, "名前"),
            (0, 1, "12.5"),
            (1, 0, "2026-12-12"),
            (1, 1, "=B1*2"),
            (2, 0, "TRUE"),
        ]),
    );
    run(&mut book, ME, &format_op(cell_range(0, 0, 0, 1), bold()));
    calculate(&mut book);
    let saved = book.save().unwrap();
    let again = Book::from_xlsx(saved, None, 1).unwrap();
    let (a, b) = (&book.workbook().sheets[0], &again.workbook().sheets[0]);
    for (r, c) in [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0)] {
        let at = CellRef::new(r, c);
        let (x, y) = (a.cell(at).unwrap(), b.cell(at).unwrap());
        assert_eq!(x.value, y.value, "{at}");
        assert_eq!(x.formula, y.formula, "{at}");
        assert!(
            book.workbook()
                .style(x.style)
                .looks_like(&again.workbook().style(y.style)),
            "{at}"
        );
    }
}

/// A small deterministic generator of numbers: the tests must give the same
/// series every time.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}

/// One random change that makes sense for the book as it is now.
fn random_op(rng: &mut Rng, book: &Book) -> Op {
    let ids: Vec<u32> = book.sheet_ids().0.to_vec();
    let sheet = *rng.pick(&ids);
    let row = |rng: &mut Rng| rng.below(14) as u32;
    let col = |rng: &mut Rng| rng.below(6) as u32;
    let inputs = [
        "1",
        "2.5",
        "-7",
        "hello",
        "2026-12-12",
        "TRUE",
        "50%",
        "¥1,200",
        "",
        "=A1+1",
        "=SUM(A1:A5)",
        "=B2*2",
        "'007",
        "=C1&\"x\"",
        "=IF(A1>1,1,0)",
    ];
    match rng.below(11) {
        0..=3 => {
            let count = 1 + rng.below(6);
            Op::SetCells {
                sheet,
                cells: (0..count)
                    .map(|_| CellInput {
                        r: row(rng),
                        c: col(rng),
                        input: (*rng.pick(&inputs)).to_owned(),
                    })
                    .collect(),
            }
        }
        4 => {
            let (r0, c0) = (row(rng), col(rng));
            Op::Clear {
                sheet,
                range: cell_range(r0, c0, r0 + rng.below(4) as u32, c0 + rng.below(3) as u32),
                what: *rng.pick(&[ClearWhat::Contents, ClearWhat::Formats, ClearWhat::All]),
            }
        }
        5 => {
            let (r0, c0) = (row(rng), col(rng));
            let formats = ["0.00", "0%", "yyyy-mm-dd", "#,##0", "General"];
            Op::Format {
                sheet,
                range: cell_range(r0, c0, r0 + rng.below(4) as u32, c0 + rng.below(3) as u32),
                style: StylePatch {
                    bold: rng.below(2).eq(&0).then_some(Some(rng.below(2) == 0)),
                    fill: (rng.below(3) == 0).then(|| Some("#ddd5f7".to_owned())),
                    number_format: (rng.below(3) == 0)
                        .then(|| Some((*rng.pick(&formats)).to_owned())),
                    align: (rng.below(4) == 0).then_some(Some(crate::protocol::Align::Right)),
                    ..StylePatch::default()
                },
            }
        }
        6 => Op::Resize {
            sheet,
            axis: *rng.pick(&[Axis::Row, Axis::Col]),
            index: rng.below(8) as u32,
            count: 1 + rng.below(3) as u32,
            size: 10.0 + rng.below(100) as f64,
        },
        7 => {
            let axis = *rng.pick(&[Axis::Row, Axis::Col]);
            let (index, count) = (rng.below(8) as u32, 1 + rng.below(2) as u32);
            if rng.below(2) == 0 {
                Op::Insert {
                    sheet,
                    axis,
                    index,
                    count,
                }
            } else {
                Op::Delete {
                    sheet,
                    axis,
                    index,
                    count,
                }
            }
        }
        8 => match rng.below(3) {
            0 => Op::AddSheet { name: None },
            1 => Op::RenameSheet {
                sheet,
                name: format!("S{}", rng.below(50)),
            },
            _ => Op::DeleteSheet { sheet },
        },
        _ => put_formula_chain(sheet),
    }
}

fn put_formula_chain(sheet: u32) -> Op {
    Op::SetCells {
        sheet,
        cells: vec![
            CellInput {
                r: 0,
                c: 0,
                input: "3".into(),
            },
            CellInput {
                r: 1,
                c: 0,
                input: "=A1*2".into(),
            },
            CellInput {
                r: 2,
                c: 0,
                input: "=A2+A1".into(),
            },
        ],
    }
}

fn same_state(a: &Book, b: &Book) {
    assert_eq!(a.seq(), b.seq());
    assert_eq!(a.sheet_ids(), b.sheet_ids());
    assert_eq!(a.workbook().styles, b.workbook().styles);
    assert_eq!(a.workbook().names, b.workbook().names);
    for (x, y) in a.workbook().sheets.iter().zip(&b.workbook().sheets) {
        assert_eq!(x, y, "sheet {}", x.name);
    }
    assert_eq!(a.workbook().sheets.len(), b.workbook().sheets.len());
}

#[test]
fn replaying_what_was_stored_gives_exactly_the_state_the_room_had() {
    for seed in [1u64, 7, 99, 2026, 31337] {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut live = book();
        let mut log: Vec<(bool, i64, Record)> = Vec::new();
        let (mut applied, mut undone, mut refused) = (0, 0, 0);
        for step in 0..400 {
            let me = rng.below(3) != 0;
            let who = if me { ME } else { YOU };
            let at = NOW + step * 1_000;
            let record = match rng.below(10) {
                0 => live
                    .next_step(who.id, true)
                    .map(|target_seq| Record::Undo { target_seq }),
                1 => live
                    .next_step(who.id, false)
                    .map(|target_seq| Record::Redo { target_seq }),
                _ => {
                    let op = random_op(&mut rng, &live);
                    // Sometimes made against an older seq, as a slow client would.
                    let base = live.seq().saturating_sub(rng.below(3));
                    live.resolve(&op, base).ok().map(|op| Record::Op { op })
                }
            };
            let Some(record) = record else { continue };
            match live.apply(who, at, &record, true) {
                Ok(done) => {
                    applied += 1;
                    if matches!(record, Record::Undo { .. } | Record::Redo { .. }) {
                        undone += 1;
                    }
                    assert_eq!(done.seq, live.seq());
                    log.push((me, at, record));
                }
                Err(_) => refused += 1,
            }
            if step % 7 == 0 {
                calculate(&mut live);
            }
        }
        assert!(
            applied > 150,
            "seed {seed}: only {applied} changes were made"
        );
        assert!(undone > 5, "seed {seed}: only {undone} undos and redos");
        let _ = refused;
        // The room is dropped; another one reads the same start and the
        // stored changes in order.
        let mut loaded = book();
        for (me, at, record) in &log {
            let who = if *me { ME } else { YOU };
            loaded.apply(who, *at, record, false).unwrap_or_else(|e| {
                let who_log: Vec<String> = log
                    .iter()
                    .enumerate()
                    .filter(|(_, (m, _, _))| m == me)
                    .map(|(i, (_, _, r))| format!("{i}:{r:?}").chars().take(60).collect())
                    .collect();
                panic!(
                    "seed {seed}: replay of {record:?} failed: {e}\n{}",
                    who_log.join("\n")
                )
            });
        }
        calculate(&mut live);
        calculate(&mut loaded);
        same_state(&live, &loaded);
        // And saving, then reading the file, gives the same cells again.
        let saved = live.save().expect("saves");
        let read = Book::from_xlsx(
            saved,
            Some((live.sheet_ids().0.to_vec(), live.sheet_ids().1)),
            live.seq(),
        )
        .unwrap();
        for (x, y) in live.workbook().sheets.iter().zip(&read.workbook().sheets) {
            assert_eq!(x.name, y.name);
            let range = aster_sheets::CellRange::new(CellRef::new(0, 0), CellRef::new(40, 20));
            for (at, cell) in x.cells_in(range).filter(|(_, c)| !c.is_blank()) {
                let other = y.cell(at).unwrap_or_else(|| {
                    panic!("seed {seed}: {} {at} is missing after a save", x.name)
                });
                assert_eq!(cell.formula, other.formula, "seed {seed} {at}");
                if cell.formula.is_none() {
                    assert_eq!(cell.value, other.value, "seed {seed} {at}");
                }
            }
        }
    }
}
