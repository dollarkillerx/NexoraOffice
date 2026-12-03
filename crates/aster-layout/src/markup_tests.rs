//! Tracked changes and comments on the page: coloured text, change bars,
//! the marks of comments, and the text as it was with markup off.

use std::sync::Arc;

use aster_writer::*;

use crate::{Item, Layout, Layouter};

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn change(id: i64, author: &str) -> Change {
    Change {
        id,
        author: Arc::from(author),
        date: None,
        moved: false,
    }
}

fn inserted(text: &str, author: &str) -> Run {
    let mut run = Run::text(text, look());
    run.annotation = Some(Annotation::Inserted(Arc::new(change(1, author))));
    run
}

fn deleted(text: &str, author: &str) -> Run {
    let mut run = Run::object(Inline::Marker, look());
    run.annotation = Some(Annotation::Deleted(Arc::new(Deleted {
        change: change(2, author),
        runs: vec![Run::text(text, look())],
        base: look(),
        inside: None,
    })));
    run
}

fn mark(annotation: Annotation) -> Run {
    let mut run = Run::object(Inline::Marker, look());
    run.annotation = Some(annotation);
    run
}

fn paragraph(runs: Vec<Run>) -> Paragraph {
    Paragraph {
        runs,
        base: look(),
        mark: look(),
        ..Paragraph::default()
    }
}

fn doc(paragraphs: Vec<Paragraph>) -> Document {
    Document {
        body: Story {
            blocks: paragraphs.into_iter().map(Block::paragraph).collect(),
            part: None,
        },
        last_section: Arc::new(Section {
            page: (6_000, 4_000),
            margins: Margins {
                top: 400,
                right: 400,
                bottom: 400,
                left: 400,
                header: 200,
                footer: 200,
                gutter: 0,
            },
            ..Section::default()
        }),
        ..Document::default()
    }
}

fn sample() -> Document {
    doc(vec![paragraph(vec![
        Run::text("one ", look()),
        inserted("two ", "Ann"),
        deleted("gone ", "Bob"),
        Run::text("three", look()),
    ])])
}

fn lay(document: &Document, markup: bool) -> Layout {
    let mut layouter = Layouter::new();
    layouter.set_markup(markup);
    layouter.layout(document)
}

/// The text the first page's first text item shows.
fn shown(layout: &Layout) -> String {
    layout.pages[0]
        .items
        .iter()
        .find_map(|item| match item {
            Item::Text(text) => Some(text.paragraph.text().to_owned()),
            _ => None,
        })
        .unwrap_or_default()
}

fn rules(layout: &Layout) -> usize {
    layout.pages[0]
        .items
        .iter()
        .filter(|item| matches!(item, Item::Rule { .. }))
        .count()
}

#[test]
fn deleted_text_is_shown_in_the_text_with_markup_on_and_not_with_it_off() {
    let document = sample();
    assert_eq!(shown(&lay(&document, true)), "one two gone three");
    assert_eq!(shown(&lay(&document, false)), "one two three");
}

#[test]
fn positions_in_the_text_ignore_the_deleted_text() {
    let document = sample();
    let on = lay(&document, true);
    let off = lay(&document, false);
    let at = |offset| Pos::new(Path::body(0), offset);
    // Before the deleted text's place and after it: the same offsets mean the
    // same characters, shown or not.
    for offset in [0, 4, 8, 9, 13] {
        assert!(on.caret(&at(offset)).is_some());
        assert!(off.caret(&at(offset)).is_some());
    }
    let after = on.caret(&at(9)).unwrap();
    let before = on.caret(&at(8)).unwrap();
    // "t" of "three" is further right than the end of "two " by the width of
    // the deleted text.
    assert!(after.x > before.x + 10.0, "{after:?} {before:?}");
    // A click on "three" finds a place in it.
    let hit = on
        .hit(0, after.x + 2.0, after.top + after.height / 2.0)
        .unwrap();
    assert_eq!(hit.offset, 9);
}

#[test]
fn changes_have_the_colour_of_their_author() {
    let document = sample();
    let layout = lay(&document, true);
    assert_eq!(layout.authors.len(), 2);
    let ann = layout.author_color("Ann");
    let bob = layout.author_color("Bob");
    assert_ne!(ann, bob);
    let item = layout.pages[0]
        .items
        .iter()
        .find_map(|item| match item {
            Item::Text(text) => Some(text.paragraph.clone()),
            _ => None,
        })
        .unwrap();
    // The inserted text is underlined and the deleted struck through, each in
    // its author's colour; a strike-through is higher than an underline.
    let lines = item.decorations_in(0..item.lines().len(), 0.0);
    let underline = lines.iter().find(|d| d.color == ann).expect("an underline");
    let strike = lines
        .iter()
        .find(|d| d.color == bob)
        .expect("a strike-through");
    assert!(strike.y < underline.y, "{lines:?}");
}

#[test]
fn a_line_with_a_change_has_a_bar_in_the_margin() {
    let document = doc(vec![
        paragraph(vec![Run::text("plain", look())]),
        paragraph(vec![inserted("added", "Ann")]),
        paragraph(vec![Run::text("plain", look())]),
    ]);
    let on = lay(&document, true);
    let bars: Vec<_> = on.pages[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Rule {
                from, to, color, ..
            } => Some((*from, *to, *color)),
            _ => None,
        })
        .collect();
    assert_eq!(bars.len(), 1, "{bars:?}");
    let (from, to, color) = bars[0];
    // In the left margin (the page margin is 20 points), as tall as the line.
    assert!(from.0 < 20.0 && from.0 > 0.0);
    assert_eq!(from.0, to.0);
    assert!(to.1 > from.1);
    assert_eq!(color, on.author_color("Ann"));
    assert_eq!(rules(&lay(&document, false)), 0);
}

#[test]
fn a_deletion_and_a_paragraph_change_get_bars_too() {
    let mut marked = paragraph(vec![Run::text("mark", look())]);
    marked.changes.inserted_mark = Some(Arc::new(change(9, "Cy")));
    let mut formatted = paragraph(vec![Run::text("fmt", look())]);
    formatted.changes.formatting = true;
    let document = doc(vec![
        paragraph(vec![deleted("gone", "Bob")]),
        marked,
        formatted,
        paragraph(vec![Run::text("plain", look())]),
    ]);
    assert_eq!(rules(&lay(&document, true)), 3);
    assert_eq!(rules(&lay(&document, false)), 0);
}

#[test]
fn commented_text_has_a_light_background_and_a_mark_in_the_right_margin() {
    let mut document = doc(vec![paragraph(vec![
        Run::text("ab ", look()),
        mark(Annotation::CommentStart(5)),
        Run::text("cd", look()),
        mark(Annotation::CommentEnd(5)),
        mark(Annotation::CommentReference(5)),
        Run::text(" ef", look()),
    ])]);
    document.comments = vec![Arc::new(Comment {
        id: 5,
        author: "Dee".into(),
        initials: "D".into(),
        date: None,
        paragraphs: vec!["hi".into()],
        rich: false,
    })];
    let on = lay(&document, true);
    let color = on.author_color("Dee");
    let fills: Vec<_> = on.pages[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Fill { rect, color } => Some((*rect, *color)),
            _ => None,
        })
        .collect();
    // The background, translucent, over "cd"; the mark beyond the right
    // margin (the page is 300 wide, the margin 20).
    let back = fills
        .iter()
        .find(|(r, c)| c[3] < 0xff && r.x1 < 280.0)
        .unwrap();
    assert_eq!(&back.1[..3], &color[..3]);
    let mark = fills.iter().find(|(r, _)| r.x0 > 280.0).unwrap();
    assert_eq!(mark.1, color);
    // With markup off there is nothing of either.
    let off = lay(&document, false);
    assert!(
        !off.pages[0]
            .items
            .iter()
            .any(|item| matches!(item, Item::Fill { .. }))
    );
}

#[test]
fn markup_off_lays_out_as_if_the_changes_were_accepted() {
    // A document whose deleted text would take a line or more.
    let long = "a long deleted sentence that goes on ".repeat(8);
    let with = doc(vec![paragraph(vec![
        Run::text("start ", look()),
        deleted(&long, "Bob"),
        Run::text("end", look()),
    ])]);
    let without = doc(vec![paragraph(vec![Run::text("start end", look())])]);
    let (a, b) = (lay(&with, false), lay(&without, false));
    let height = |layout: &Layout| {
        layout.pages[0]
            .items
            .iter()
            .find_map(|item| match item {
                Item::Text(t) => Some(t.paragraph.height()),
                _ => None,
            })
            .unwrap_or(0.0)
    };
    assert_eq!(height(&a), height(&b));
    assert!(height(&lay(&with, true)) > height(&a));
}

#[test]
fn the_cache_follows_the_switch() {
    let document = sample();
    let mut layouter = Layouter::new();
    let on = layouter.layout(&document);
    let off = {
        layouter.set_markup(false);
        layouter.layout(&document)
    };
    assert!(on.markup && !off.markup);
    let again = {
        layouter.set_markup(true);
        layouter.layout(&document)
    };
    assert_eq!(shown(&again), shown(&on));
    assert_ne!(shown(&off), shown(&on));
}

fn tracked_rows() -> Document {
    let cell = || Cell {
        blocks: vec![Block::paragraph(paragraph(vec![]))],
        ..Cell::default()
    };
    let row = |inserted: Option<&str>, deleted: Option<&str>| Row {
        cells: vec![cell(), cell()],
        inserted: inserted.map(|a| Arc::new(change(7, a))),
        deleted: deleted.map(|a| Arc::new(change(8, a))),
        ..Row::default()
    };
    let table = Table {
        columns: vec![1_000, 1_000],
        rows: vec![
            row(None, None),
            row(Some("Ann"), None),
            row(None, Some("Bob")),
        ],
        ..Table::default()
    };
    let mut document = doc(vec![paragraph(vec![
        inserted("two ", "Ann"),
        deleted("gone ", "Bob"),
    ])]);
    document.body.blocks.push(Block::table(table));
    document
}

type Tints = Vec<(crate::Rect, [u8; 4])>;
type Lines = Vec<(f32, f32, f32, [u8; 4])>;

/// The fills with an alpha of `0x30` and the horizontal one-point lines.
fn row_marks(layout: &Layout) -> (Tints, Lines) {
    let mut tints = Vec::new();
    let mut lines = Vec::new();
    for item in &layout.pages[0].items {
        match item {
            Item::Fill { rect, color } if color[3] == 0x30 => tints.push((*rect, *color)),
            Item::Rule {
                from,
                to,
                width,
                color,
                ..
            } if from.1 == to.1 && (*width - 1.0).abs() < 0.01 => {
                lines.push((from.0, to.0, from.1, *color));
            }
            _ => {}
        }
    }
    (tints, lines)
}

#[test]
fn inserted_and_deleted_rows_are_tinted_and_a_deleted_one_is_struck_through() {
    use crate::shape::author_color;
    let document = tracked_rows();
    let (tints, lines) = row_marks(&lay(&document, true));
    let (ann, bob) = (author_color(0), author_color(1));
    // Two cells in each of two rows.
    assert_eq!(tints.len(), 4, "{tints:?}");
    let of = |color: [u8; 4]| tints.iter().filter(|t| t.1[..3] == color[..3]).count();
    assert_eq!((of(ann), of(bob)), (2, 2));
    // One line, in Bob's colour, from the left edge of the row to its right
    // edge, in the middle of the row.
    assert_eq!(lines.len(), 1, "{lines:?}");
    let (from, to, y, color) = lines[0];
    assert_eq!(color, bob);
    let bob_cells: Vec<_> = tints.iter().filter(|t| t.1[..3] == bob[..3]).collect();
    let left = bob_cells.iter().map(|t| t.0.x0).fold(f32::MAX, f32::min);
    let right = bob_cells.iter().map(|t| t.0.x1).fold(f32::MIN, f32::max);
    let (top, bottom) = (bob_cells[0].0.y0, bob_cells[0].0.y1);
    assert!((from - left).abs() < 0.01 && (to - right).abs() < 0.01);
    assert!((y - (top + bottom) / 2.0).abs() < 0.01);
}

#[test]
fn tracked_rows_look_like_any_row_with_markup_off() {
    let (tints, lines) = row_marks(&lay(&tracked_rows(), false));
    assert!(tints.is_empty() && lines.is_empty(), "{tints:?} {lines:?}");
}

fn margin_bars(layout: &Layout) -> Vec<(f32, f32, [u8; 4])> {
    layout.pages[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Rule {
                from,
                to,
                width,
                color,
                ..
            } if from.0 == to.0 && (*width - 1.5).abs() < 0.01 => Some((from.1, to.1, *color)),
            _ => None,
        })
        .collect()
}

#[test]
fn inserted_and_deleted_cells_are_tinted_and_a_row_only_change_has_a_bar() {
    use crate::shape::author_color;
    let cell = |track: CellTrack| Cell {
        blocks: vec![Block::paragraph(paragraph(vec![]))],
        track,
        ..Cell::default()
    };
    let inserted_cell = CellTrack {
        inserted: Some(Arc::new(change(11, "Ann"))),
        ..CellTrack::default()
    };
    let deleted_cell = CellTrack {
        deleted: Some(Arc::new(change(12, "Bob"))),
        ..CellTrack::default()
    };
    let plain = Row {
        cells: vec![cell(inserted_cell), cell(deleted_cell)],
        ..Row::default()
    };
    let only = Row {
        cells: vec![cell(CellTrack::default())],
        inserted: Some(Arc::new(change(13, "Bob"))),
        ..Row::default()
    };
    let table = Table {
        columns: vec![1_000, 1_000],
        rows: vec![plain, only],
        ..Table::default()
    };
    let mut document = doc(vec![paragraph(vec![])]);
    document.body.blocks.push(Block::table(table));
    let on = lay(&document, true);
    let (tints, _) = row_marks(&on);
    let (ann, bob) = (author_color(0), author_color(1));
    let of = |c: [u8; 4]| tints.iter().filter(|t| t.1[..3] == c[..3]).count();
    // Ann's cell and Bob's two (one deleted cell, one in the inserted row).
    assert_eq!((of(ann), of(bob)), (1, 2), "{tints:?}");
    // One diagonal through the deleted cell.
    let diagonals = on.pages[0]
        .items
        .iter()
        .filter(|i| matches!(i, Item::Rule { from, to, .. } if from.1 != to.1 && from.0 != to.0))
        .count();
    assert_eq!(diagonals, 1);
    // The row of the inserted cell is barred in Ann's colour; the row-only
    // inserted row in Bob's.
    let bars = margin_bars(&on);
    assert!(bars.iter().any(|b| b.2 == ann), "{bars:?}");
    assert!(bars.iter().any(|b| b.2 == bob), "{bars:?}");
    let off = lay(&document, false);
    assert!(row_marks(&off).0.is_empty());
    assert!(margin_bars(&off).is_empty());
}

#[test]
fn the_bars_of_cell_row_and_table_formatting_are_those_of_a_paragraph_change() {
    let was = |id: i64| Arc::new(change(id, "Ann"));
    let values = CellValues {
        span: 1,
        merge: VMerge::None,
        borders: [None; 4],
        shading: None,
        margins: [0; 4],
        align: CellAlign::Top,
        width: None,
    };
    let cell = |track: CellTrack| Cell {
        blocks: vec![Block::paragraph(paragraph(vec![Run::text("c", look())]))],
        track,
        ..Cell::default()
    };
    let formatted_cell = cell(CellTrack {
        was: Some(Arc::new(CellWas {
            change: was(21),
            values,
            rejected: false,
        })),
        ..CellTrack::default()
    });
    let formatted_row = Row {
        cells: vec![cell(CellTrack::default())],
        track: RowTrack {
            was: Some(Arc::new(RowWas {
                change: was(22),
                height: RowHeight::Auto,
                header: false,
                cant_split: false,
                grid_before: 0,
                grid_after: 0,
                rejected: false,
            })),
            ..RowTrack::default()
        },
        ..Row::default()
    };
    let table = Table {
        columns: vec![1_000],
        rows: vec![
            Row {
                cells: vec![formatted_cell],
                ..Row::default()
            },
            formatted_row,
        ],
        ..Table::default()
    };
    let mut changed_paragraph = paragraph(vec![Run::text("p", look())]);
    changed_paragraph.changes.formatting = true;
    let mut document = doc(vec![changed_paragraph]);
    document.body.blocks.push(Block::table(table));
    let on = lay(&document, true);
    let bars: Vec<(f32, f32, f32, [u8; 4])> = on.pages[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Rule {
                from,
                to,
                width,
                color,
                ..
            } if from.0 == to.0 && (*width - 1.5).abs() < 0.01 => {
                Some((from.0, from.1, to.1, *color))
            }
            _ => None,
        })
        .collect();
    // One bar for the paragraph, one for each of the two table rows: the
    // same distance from the text edge (the margin is 20 points) and the
    // same colour.
    assert_eq!(bars.len(), 3, "{bars:?}");
    for bar in &bars {
        assert!((bar.0 - 15.0).abs() < 0.01, "{bars:?}");
        assert_eq!(bar.3, bars[0].3, "{bars:?}");
    }
    assert!(margin_bars(&lay(&document, false)).is_empty());
}

#[test]
fn a_comment_in_a_text_box_has_its_mark_in_the_pages_right_margin() {
    let mut inside = paragraph(vec![
        mark(Annotation::CommentStart(5)),
        Run::text("boxed", look()),
        mark(Annotation::CommentEnd(5)),
        mark(Annotation::CommentReference(5)),
    ]);
    inside.base = look();
    let drawing = Drawing {
        size: (120 * 12_700, 40 * 12_700),
        content: DrawingContent::TextBox(TextBox {
            blocks: vec![Block::paragraph(inside)],
            fill: None,
            line: None,
            insets: [0; 4],
            autofit: false,
            shape: None,
            direction: Default::default(),
        }),
        float: None,
        alt: None,
        vml: false,
    };
    let mut host = paragraph(vec![Run::text("host", look())]);
    host.runs
        .push(Run::object(Inline::Drawing(Arc::new(drawing)), look()));
    let mut document = doc(vec![host]);
    document.comments = vec![Arc::new(Comment {
        id: 5,
        author: "Dee".into(),
        initials: "D".into(),
        date: None,
        paragraphs: vec!["hi".into()],
        rich: false,
    })];
    let on = lay(&document, true);
    let color = on.author_color("Dee");
    // The page is 300 wide with a margin of 20: the mark is beyond x = 280.
    let marks: Vec<_> = on.pages[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Fill { rect, color } if rect.x0 > 280.0 => Some((*rect, *color)),
            _ => None,
        })
        .collect();
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!(marks[0].1, color);
    assert!((marks[0].0.width() - 7.0).abs() < 0.01);
    // No change bar is drawn for a box, and nothing with markup off.
    assert!(margin_bars(&on).is_empty());
    assert!(
        !lay(&document, false).pages[0]
            .items
            .iter()
            .any(|item| matches!(item, Item::Fill { rect, .. } if rect.x0 > 280.0))
    );
}
