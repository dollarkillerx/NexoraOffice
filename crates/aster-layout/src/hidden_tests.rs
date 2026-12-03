//! Hidden text with formatting marks, the end-of-row mark, borders of
//! paragraphs that touch, and the borders of a page.

use std::sync::Arc;

use aster_writer::*;

use crate::{Item, Layout, Layouter, MarkKind, RuleStyle};

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn hidden() -> RunLook {
    RunLook {
        hidden: true,
        ..look()
    }
}

/// 300 by 200 points, 20-point margins.
fn small() -> Section {
    Section {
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
    }
}

fn para(runs: Vec<Run>) -> Paragraph {
    Paragraph {
        runs,
        base: look(),
        mark: look(),
        ..Paragraph::default()
    }
}

fn doc(blocks: Vec<Block>, section: Section) -> Document {
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(section),
        ..Document::default()
    }
}

fn lay(document: &Document, marks: bool) -> Layout {
    let mut layouter = Layouter::new();
    layouter.set_marks(marks);
    layouter.layout(document)
}

fn caret_x(layout: &Layout, block: usize, offset: usize) -> f32 {
    layout
        .caret(&Pos::new(Path::body(block), offset))
        .expect("a caret")
        .x
}

fn first_text(layout: &Layout) -> String {
    layout
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .find_map(|i| match i {
            Item::Text(t) => Some(t.paragraph.text().to_owned()),
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
fn hidden_text_has_no_width_without_marks_and_its_own_with_them() {
    let document = doc(
        vec![Block::paragraph(para(vec![
            Run::text("ab", look()),
            Run::text("hidden", hidden()),
            Run::text("cd", look()),
        ]))],
        small(),
    );
    let plain = lay(&document, false);
    let marked = lay(&document, true);
    // Without marks the hidden text takes no room: the place after it is the
    // place before it.
    assert_eq!(caret_x(&plain, 0, 2), caret_x(&plain, 0, 8));
    // With marks it takes its own width.
    let width = caret_x(&marked, 0, 8) - caret_x(&marked, 0, 2);
    let one = caret_x(&marked, 0, 1) - caret_x(&marked, 0, 0);
    assert!(width > one * 4.0, "{width} {one}");
    // The text after it moved right by that much.
    assert!(
        (caret_x(&marked, 0, 10) - caret_x(&plain, 0, 10) - width).abs() < 0.5,
        "after"
    );
}

#[test]
fn hidden_text_is_shown_with_marks_only() {
    let document = doc(
        vec![Block::paragraph(para(vec![
            Run::text("ab", look()),
            Run::text("hidden", hidden()),
        ]))],
        small(),
    );
    assert_eq!(first_text(&lay(&document, true)), "abhidden");
    assert_eq!(first_text(&lay(&document, false)), "ab");
}

#[test]
fn a_wholly_hidden_paragraph_takes_room_with_marks_and_none_without() {
    let mut gone = para(vec![Run::text("secret", hidden())]);
    gone.mark = hidden();
    let document = doc(
        vec![
            Block::paragraph(para(vec![Run::text("one", look())])),
            Block::paragraph(gone),
            Block::paragraph(para(vec![Run::text("two", look())])),
        ],
        small(),
    );
    let top = |layout: &Layout, block| {
        layout
            .caret(&Pos::new(Path::body(block), 0))
            .expect("a caret")
            .top
    };
    let plain = lay(&document, false);
    let marked = lay(&document, true);
    let line = top(&plain, 2) - top(&plain, 0);
    let more = top(&marked, 2) - top(&marked, 0);
    assert!(more > line + 5.0, "{more} {line}");
}

#[test]
fn the_end_of_a_row_has_a_cell_mark_beside_the_table() {
    let cell = |text: &str| Cell {
        blocks: vec![Block::paragraph(para(vec![Run::text(text, look())]))],
        ..Cell::default()
    };
    let table = Table {
        columns: vec![1_000, 1_000],
        rows: vec![
            Row {
                cells: vec![cell("a"), cell("b")],
                ..Row::default()
            },
            Row {
                cells: vec![cell("c"), cell("d")],
                ..Row::default()
            },
        ],
        ..Table::default()
    };
    let document = doc(vec![Block::table(table)], small());
    let layout = lay(&document, true);
    let ends: Vec<_> = layout
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .filter_map(|i| match i {
            Item::Mark(m) if m.kind == MarkKind::CellEnd => Some(m.clone()),
            _ => None,
        })
        .collect();
    // Four cells and two rows.
    assert_eq!(ends.len(), 6);
    // The row marks are the two furthest right, one per row, level.
    let far = ends.iter().map(|m| m.x).fold(0.0_f32, f32::max);
    let at_edge: Vec<_> = ends.iter().filter(|m| m.x >= far - 0.5).collect();
    assert_eq!(at_edge.len(), 2);
    assert_ne!(at_edge[0].baseline, at_edge[1].baseline);
    // Without marks there are none.
    assert!(
        lay(&document, false)
            .pages
            .iter()
            .flat_map(|p| p.items.iter())
            .all(|i| !matches!(i, Item::Mark(_)))
    );
}

type Rule = (f32, f32, f32, f32, RuleStyle);

fn rules(layout: &Layout) -> Vec<Rule> {
    layout
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .filter_map(|i| match i {
            Item::Rule {
                from, to, style, ..
            } => Some((from.0, from.1, to.0, to.1, *style)),
            _ => None,
        })
        .collect()
}

fn page_borders(from_text: bool, show: PageBorderShow) -> PageBorders {
    let line = |style, space| {
        Some(Border {
            style,
            width: 2.0,
            color: None,
            space,
        })
    };
    PageBorders {
        sides: [
            line(BorderStyle::Single, 10.0),
            line(BorderStyle::Double, 10.0),
            line(BorderStyle::Dotted, 10.0),
            line(BorderStyle::Dashed, 10.0),
        ],
        from_text,
        show,
    }
}

#[test]
fn page_borders_are_four_lines_from_the_page_edge_or_the_text() {
    let mut section = small();
    section.page_borders = Some(page_borders(false, PageBorderShow::AllPages));
    let document = doc(vec![Block::paragraph(para(vec![]))], section.clone());
    let all = rules(&lay(&document, false));
    // The page is 300 by 200: the lines are 10 + 1 points in from the edges.
    assert!(
        all.iter()
            .any(|r| r.0 == 11.0 && r.2 == 11.0 && r.4 == RuleStyle::Single),
        "{all:?}"
    );
    assert!(
        all.iter()
            .any(|r| r.1 == 11.0 && r.3 == 11.0 && r.4 == RuleStyle::Double)
    );
    assert!(all.iter().any(|r| r.0 == 289.0 && r.4 == RuleStyle::Dotted));
    assert!(all.iter().any(|r| r.1 == 189.0 && r.4 == RuleStyle::Dashed));
    // From the text the lines are outside the 20-point margins.
    section.page_borders = Some(page_borders(true, PageBorderShow::AllPages));
    let document = doc(vec![Block::paragraph(para(vec![]))], section);
    let all = rules(&lay(&document, false));
    assert!(all.iter().any(|r| r.0 == 9.0 && r.2 == 9.0), "{all:?}");
    assert!(all.iter().any(|r| r.1 == 9.0 && r.3 == 9.0));
}

#[test]
fn page_borders_follow_the_display_setting() {
    let mut section = small();
    section.page_borders = Some(page_borders(false, PageBorderShow::FirstPage));
    let mut first = para(vec![Run::text("a", look())]);
    first
        .runs
        .push(Run::object(Inline::Break(Break::Page), look()));
    let document = doc(
        vec![
            Block::paragraph(first),
            Block::paragraph(para(vec![Run::text("b", look())])),
        ],
        section,
    );
    let layout = lay(&document, false);
    assert!(layout.pages.len() >= 2);
    let per_page: Vec<usize> = layout
        .pages
        .iter()
        .map(|p| {
            p.items
                .iter()
                .filter(|i| matches!(i, Item::Rule { .. }))
                .count()
        })
        .collect();
    assert_eq!(per_page[0], 4);
    assert_eq!(per_page[1], 0);
}

#[test]
fn neighbours_with_the_same_borders_share_one_box() {
    let line = Border {
        style: BorderStyle::Single,
        width: 1.0,
        color: None,
        space: 2.0,
    };
    let boxed = |text: &str, between: Option<Border>| {
        let mut p = para(vec![Run::text(text, look())]);
        p.props.borders = [Some(line); 4];
        p.props.border_between = between;
        Block::paragraph(p)
    };
    let horizontal = |layout: &Layout| {
        rules(layout)
            .iter()
            .filter(|r| r.1 == r.3 && r.0 < r.2)
            .count()
    };
    let two = doc(vec![boxed("a", None), boxed("b", None)], small());
    // One top and one bottom line for both paragraphs.
    assert_eq!(horizontal(&lay(&two, false)), 2);
    let between = doc(
        vec![boxed("a", Some(line)), boxed("b", Some(line))],
        small(),
    );
    assert_eq!(horizontal(&lay(&between, false)), 3);
    // Another border on the second: two boxes.
    let mut other = boxed("b", None);
    if let Block::Paragraph(p) = &mut other {
        Arc::make_mut(p).props.borders[0] = None;
    }
    let apart = doc(vec![boxed("a", None), other], small());
    assert_eq!(horizontal(&lay(&apart, false)), 4);
}
