//! A doc loaded again is the doc the room had: a long seeded run
//! of every kind of change, then the room is dropped and read back from the
//! stored file and changes, and compared cell by cell, style by style, size
//! by size. The same state is also saved to .xlsx and read again.

mod common;

use std::sync::Arc;

use aster_web::book::Book;
use aster_web::protocol::{Align, Axis, CellView, ClearWhat, Op, SheetMeta, Style, StylePatch};
use aster_web::protocol::DocKind;
use aster_web::room::{Caller, Hub};
use common::*;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}

fn random_op(rng: &mut Rng, sheets: &[u32]) -> Op {
    let sheet = *rng.pick(sheets);
    let inputs = [
        "1",
        "2.5",
        "-7",
        "hello",
        "2026-12-12",
        "TRUE",
        "50%",
        "1,200",
        "",
        "=A1+1",
        "=SUM(A1:A5)",
        "=B2*2",
        "'007",
        "=C1&\"x\"",
        "=IF(A1>1,1,0)",
        "=Sheet1!A1*3",
        "text 文字",
    ];
    let cell = |rng: &mut Rng| (rng.below(14) as u32, rng.below(6) as u32);
    match rng.below(12) {
        0..=4 => Op::SetCells {
            sheet,
            cells: (0..1 + rng.below(6))
                .map(|_| {
                    let (r, c) = cell(rng);
                    aster_web::protocol::CellInput {
                        r,
                        c,
                        input: (*rng.pick(&inputs)).to_owned(),
                    }
                })
                .collect(),
        },
        5 => {
            let (r, c) = cell(rng);
            Op::Clear {
                sheet,
                range: range(r, c, r + rng.below(4) as u32, c + rng.below(3) as u32),
                what: *rng.pick(&[ClearWhat::Contents, ClearWhat::Formats, ClearWhat::All]),
            }
        }
        6 | 7 => {
            let (r, c) = cell(rng);
            let formats = ["0.00", "0%", "yyyy-mm-dd", "#,##0", "General"];
            Op::Format {
                sheet,
                range: range(r, c, r + rng.below(4) as u32, c + rng.below(3) as u32),
                style: StylePatch {
                    bold: (rng.below(2) == 0).then_some(Some(rng.below(2) == 0)),
                    fill: (rng.below(3) == 0).then(|| Some("#ddd5f7".to_owned())),
                    number_format: (rng.below(3) == 0)
                        .then(|| Some((*rng.pick(&formats)).to_owned())),
                    align: (rng.below(4) == 0).then_some(Some(Align::Right)),
                    ..StylePatch::default()
                },
            }
        }
        8 => Op::Resize {
            sheet,
            axis: *rng.pick(&[Axis::Row, Axis::Col]),
            index: rng.below(8) as u32,
            count: 1 + rng.below(3) as u32,
            size: 20.0 + rng.below(100) as f64,
        },
        9 => {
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
        10 => match rng.below(3) {
            0 => Op::AddSheet { name: None },
            1 => Op::RenameSheet {
                sheet,
                name: format!("S{}", rng.below(50)),
            },
            _ => Op::DeleteSheet { sheet },
        },
        _ => Op::SetCells {
            sheet,
            cells: vec![
                aster_web::protocol::CellInput {
                    r: 0,
                    c: 0,
                    input: "3".into(),
                },
                aster_web::protocol::CellInput {
                    r: 1,
                    c: 0,
                    input: "=A1*2".into(),
                },
            ],
        },
    }
}

/// A blank cell whose format shows nothing is not kept in an .xlsx (Excel
/// does the same on reading it), so it is not part of what must survive.
fn matters(cell: &CellView, style: &Option<Style>) -> bool {
    cell.t.is_some()
        || cell.i.is_some()
        || style
            .as_ref()
            .is_some_and(|s| s.fill.is_some() || s.border.is_some())
}

/// Everything a client could see of a doc: the sheets and, for every
/// cell in the corner that gets used, what it shows with its style spelled
/// out (style ids are not comparable between a room and a loaded one).
#[derive(Debug, PartialEq)]
struct Look {
    sheets: Vec<SheetMeta>,
    cells: Vec<(u32, CellView, Option<Style>)>,
}

async fn look(hub: &Arc<Hub>, wb: &str) -> Look {
    let info = hub.info(wb, None).await.unwrap();
    let mut cells = Vec::new();
    for sheet in &info.sheets {
        let got = hub
            .cells(wb, sheet.id, range(0, 0, 40, 20), None)
            .await
            .unwrap();
        for mut cell in got.cells {
            let style = cell.s.take().map(|id| got.styles[&id.to_string()].clone());
            if matters(&cell, &style) {
                cells.push((sheet.id, cell, style));
            }
        }
    }
    Look {
        sheets: info.sheets,
        cells,
    }
}

/// The same from a file: read the .xlsx back and look at it the same way.
fn look_at_file(bytes: Vec<u8>, ids: (Vec<u32>, u32)) -> Look {
    let book = Book::from_xlsx(bytes, Some(ids), 0).unwrap();
    let sheets = book.sheets_meta();
    let mut cells = Vec::new();
    for sheet in &sheets {
        let got = book.cells(sheet.id, range(0, 0, 40, 20)).unwrap();
        for mut cell in got.cells {
            let style = cell.s.take().map(|id| got.styles[&id.to_string()].clone());
            if matters(&cell, &style) {
                cells.push((sheet.id, cell, style));
            }
        }
    }
    Look { sheets, cells }
}

async fn drop_the_room(hub: &Arc<Hub>) {
    for _ in 0..100 {
        if hub.open_rooms() == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the room was not dropped");
}

fn same_sheets(a: &[SheetMeta], b: &[SheetMeta], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: sheets");
    for (x, y) in a.iter().zip(b) {
        assert_eq!((x.id, &x.name), (y.id, &y.name), "{what}");
        assert_eq!(x.merges, y.merges, "{what}");
        assert_eq!(
            x.row_heights.len(),
            y.row_heights.len(),
            "{what}: row heights of {}",
            x.name
        );
        for (p, q) in x
            .row_heights
            .iter()
            .zip(&y.row_heights)
            .chain(x.col_widths.iter().zip(&y.col_widths))
        {
            assert_eq!(p.0, q.0, "{what}");
            assert!((p.1 - q.1).abs() < 1.5, "{what}: {p:?} against {q:?}");
        }
        assert_eq!(
            x.col_widths.len(),
            y.col_widths.len(),
            "{what}: column widths of {}",
            x.name
        );
    }
}

async fn run(hub: Arc<Hub>, seed: u64, count: u64) {
    let owner = account(&hub, "replay-owner").await;
    let wb = hub
        .create_doc(Some(&owner), DocKind::Sheet, Some("Replay".into()), None)
        .await
        .unwrap()
        .id;
    let people: Vec<Caller> = (1..=3).map(caller).collect();
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (mut done, mut undone) = (0u32, 0u32);
    for n in 0..count {
        let who = rng.pick(&people).clone();
        let info = hub.info(&wb, None).await.unwrap();
        let ids: Vec<u32> = info.sheets.iter().map(|s| s.id).collect();
        let base = info.seq.saturating_sub(rng.below(3));
        let result = match rng.below(12) {
            0 => hub.undo(&wb, &who, &op_id(n), true).await,
            1 => hub.undo(&wb, &who, &op_id(n), false).await,
            _ => {
                let op = random_op(&mut rng, &ids);
                hub.apply(&wb, &who, &op_id(n), base, op).await
            }
        };
        if result.is_ok() {
            done += 1;
        } else {
            undone += 1;
        }
    }
    assert!(
        done as u64 > count / 2,
        "seed {seed}: only {done} changes went through"
    );
    assert!(undone > 0, "seed {seed}: no change was ever refused");
    let live = settled(|| async {
        let l = look(&hub, &wb).await;
        format!("{l:?}")
    })
    .await;
    let live_look = look(&hub, &wb).await;
    assert_eq!(format!("{live_look:?}"), live);
    // Save it, and read the file: the same cells.
    let bytes = hub.download(&wb).await.unwrap().bytes;
    let ids = hub
        .inspect(&wb, |book, _| {
            let (ids, next) = book.sheet_ids();
            serde_json::json!({"ids": ids, "next": next})
        })
        .await
        .unwrap();
    let ids: Vec<u32> = serde_json::from_value(ids["ids"].clone()).unwrap();
    let next = hub
        .inspect(&wb, |book, _| serde_json::json!(book.sheet_ids().1))
        .await
        .unwrap();
    let file = look_at_file(bytes, (ids, next.as_u64().unwrap() as u32));
    same_sheets(
        &live_look.sheets,
        &file.sheets,
        &format!("seed {seed}: saved file"),
    );
    assert_eq!(
        live_look.cells.len(),
        file.cells.len(),
        "seed {seed}: cells in the saved file"
    );
    for (a, b) in live_look.cells.iter().zip(&file.cells) {
        assert_eq!(a, b, "seed {seed}: saved file");
    }
    // Drop the room, load it again.
    drop_the_room(&hub).await;
    let again = settled(|| async {
        let l = look(&hub, &wb).await;
        format!("{l:?}")
    })
    .await;
    let reloaded = look(&hub, &wb).await;
    assert_eq!(format!("{reloaded:?}"), again);
    same_sheets(
        &live_look.sheets,
        &reloaded.sheets,
        &format!("seed {seed}: reloaded"),
    );
    assert_eq!(
        live_look.cells.len(),
        reloaded.cells.len(),
        "seed {seed}: cells reloaded"
    );
    for (a, b) in live_look.cells.iter().zip(&reloaded.cells) {
        assert_eq!(a, b, "seed {seed}: reloaded");
    }
    // Everything but the extent: a room that has cleared cells keeps the
    // extent it grew to until it is loaded again.
    let flat = |sheets: &[SheetMeta]| -> Vec<SheetMeta> {
        sheets
            .iter()
            .cloned()
            .map(|mut s| {
                s.rows = 0;
                s.cols = 0;
                s
            })
            .collect()
    };
    assert_eq!(
        flat(&live_look.sheets),
        flat(&reloaded.sheets),
        "seed {seed}: sizes and names exactly"
    );
}

#[tokio::test]
async fn a_room_loaded_again_is_the_room_that_was_dropped_for_four_seeds() {
    for seed in [1, 2, 3, 4] {
        run(hub(), seed, 700).await;
    }
}

#[tokio::test]
async fn the_same_on_postgres() {
    let Some(pg) = pg("the_same_on_postgres").await else {
        return;
    };
    run(pg.hub(), 5, 450).await;
    pg.finish().await;
}
