//! Formatting marks. A child of `tests`, for its helpers.

use super::*;
use crate::{MarkKind, MarkLabels};

fn labels() -> MarkLabels {
    MarkLabels {
        page_break: "PB".into(),
        column_break: "CB".into(),
        section_next_page: "SN".into(),
        section_continuous: "SC".into(),
        section_even_page: "SE".into(),
        section_odd_page: "SO".into(),
        section_next_column: "SX".into(),
    }
}

fn runs(block: &mut Block, runs: Vec<Run>) {
    if let Block::Paragraph(p) = block {
        Arc::make_mut(p).runs = runs;
    }
}

/// Paragraphs with a tab, a line break, no-break space, an empty paragraph,
/// a page break, a table, and the end of a section.
fn sample() -> Document {
    let mut a = pb("");
    runs(
        &mut a,
        vec![
            Run::text("a b", look()),
            Run::object(Inline::Tab, look()),
            Run::text("c", look()),
            Run::object(Inline::Break(Break::Line), look()),
            Run::text("d e\u{a0}f", look()),
        ],
    );
    let mut last = pb("end");
    if let Block::Paragraph(p) = &mut last {
        Arc::make_mut(p).section = Some(Arc::new(small()));
    }
    let mut document = doc(vec![
        a,
        pb(""),
        paragraph_ending_in(Break::Page),
        paragraph_ending_in(Break::Column),
        table(vec![1_000, 1_000], rows_of(&[&["x y", "z"]])),
        last,
        pb("tail"),
    ]);
    document.last_section = Arc::new(Section {
        start: aster_writer::SectionStart::Continuous,
        ..small()
    });
    document
}

fn marks(layout: &Layout) -> Vec<crate::MarkItem> {
    layout
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .filter_map(|item| match item {
            Item::Mark(m) => Some(m.clone()),
            _ => None,
        })
        .collect()
}

fn count(marks: &[crate::MarkItem], kind: MarkKind) -> usize {
    marks.iter().filter(|m| m.kind == kind).count()
}

#[test]
fn no_marks_unless_asked_for() {
    let layout = lay(&sample());
    assert!(marks(&layout).is_empty());
}

#[test]
fn the_marks_are_where_the_things_they_mark_are() {
    let document = sample();
    let mut layouter = Layouter::new();
    layouter.set_mark_labels(labels());
    layouter.set_marks(true);
    let layout = layouter.layout(&document);
    let marks = marks(&layout);
    // Spaces: "a b", "d e", "x y".
    assert_eq!(count(&marks, MarkKind::Space), 3);
    assert_eq!(count(&marks, MarkKind::NoBreakSpace), 1);
    assert_eq!(count(&marks, MarkKind::Tab), 1);
    assert_eq!(count(&marks, MarkKind::LineBreak), 1);
    // The paragraphs that are not cells' or ends of a section: the empty
    // one, the two with breaks, the one after the table (none: it is the
    // one with the section), and the last.
    assert_eq!(count(&marks, MarkKind::Paragraph), 1 + 2 + 1 + 1);
    // The cells' ends, and the end of the row.
    assert_eq!(count(&marks, MarkKind::CellEnd), 3);
    let page = marks
        .iter()
        .find(|m| m.kind == MarkKind::PageBreak)
        .unwrap();
    assert_eq!(page.label.as_ref().unwrap().paragraph.text(), "PB");
    assert!(page.width > 100.0);
    let column = marks
        .iter()
        .find(|m| m.kind == MarkKind::ColumnBreak)
        .unwrap();
    assert_eq!(column.label.as_ref().unwrap().paragraph.text(), "CB");
    // The section ends where the next one starts on the same page.
    let section = marks
        .iter()
        .find(|m| matches!(m.kind, MarkKind::SectionBreak(_)))
        .unwrap();
    assert_eq!(
        section.kind,
        MarkKind::SectionBreak(aster_writer::SectionStart::Continuous)
    );
    assert_eq!(section.label.as_ref().unwrap().paragraph.text(), "SC");
    // A tab's arrow is as wide as the tab.
    let tab = marks.iter().find(|m| m.kind == MarkKind::Tab).unwrap();
    assert!(tab.width > 1.0);
}

#[test]
fn without_labels_only_the_dotted_line_is_drawn() {
    let mut layouter = Layouter::new();
    layouter.set_marks(true);
    let layout = layouter.layout(&sample());
    let marks = marks(&layout);
    assert_eq!(
        marks
            .iter()
            .filter(|m| matches!(
                m.kind,
                MarkKind::PageBreak | MarkKind::ColumnBreak | MarkKind::SectionBreak(_)
            ))
            .count(),
        3
    );
    assert!(marks.iter().all(|m| m.label.is_none()));
}

/// Everything that is not a mark, in a form that can be compared.
fn shown(layout: &Layout) -> Vec<String> {
    layout
        .pages
        .iter()
        .enumerate()
        .flat_map(|(n, page)| {
            page.items
                .iter()
                .filter(|i| !matches!(i, Item::Mark(_)))
                .map(move |item| match item {
                    Item::Text(t) => format!(
                        "{n} text {} {} {:?} {}",
                        t.x,
                        t.y,
                        t.lines,
                        t.paragraph.text()
                    ),
                    other => format!("{n} {other:?}"),
                })
        })
        .collect()
}

#[test]
fn marks_move_nothing() {
    let document = sample();
    let plain = lay(&document);
    let mut layouter = Layouter::new();
    layouter.set_mark_labels(labels());
    layouter.set_marks(true);
    let with = layouter.layout(&document);
    assert_eq!(plain.pages.len(), with.pages.len());
    assert_eq!(shown(&plain), shown(&with));
    for block in 0..document.body.blocks.len() {
        for offset in 0..6 {
            let pos = Pos::new(Path::body(block), offset);
            let (a, b) = (plain.caret(&pos), with.caret(&pos));
            assert_eq!(a.is_some(), b.is_some());
            if let (Some(a), Some(b)) = (a, b) {
                assert_eq!(
                    (a.page, a.x, a.top, a.height),
                    (b.page, b.x, b.top, b.height)
                );
            }
        }
    }
    // Switched off again, the same as before.
    layouter.set_marks(false);
    assert!(marks(&layouter.layout(&document)).is_empty());
}

#[test]
fn headers_and_footers_have_marks_too() {
    let mut document = doc(vec![pb("body")]);
    document.marginals = vec![
        Arc::new(Story {
            blocks: vec![pb("head er"), pb("two")],
            part: None,
        }),
        Arc::new(Story {
            blocks: vec![pb("foot")],
            part: None,
        }),
    ];
    let mut section = small();
    section.headers.default = Some(0);
    section.footers.default = Some(1);
    document.last_section = Arc::new(section);
    let plain = lay(&document);
    let mut layouter = Layouter::new();
    layouter.set_mark_labels(labels());
    layouter.set_marks(true);
    let layout = layouter.layout(&document);
    let marks = marks(&layout);
    // Body, two header paragraphs and the footer end in a pilcrow; "head er"
    // has a space.
    assert_eq!(count(&marks, MarkKind::Paragraph), 4);
    assert_eq!(count(&marks, MarkKind::Space), 1);
    assert_eq!(shown(&plain), shown(&layout));
}

#[test]
fn the_pilcrow_after_a_superscript_has_the_paragraph_marks_size() {
    let mut sup = look();
    sup.position = VertAlign::Superscript;
    sup.underline = Some(aster_writer::Underline {
        style: aster_writer::UnderlineStyle::Single,
        color: None,
    });
    let mut p = paragraph("");
    p.runs = vec![Run::text("point", look()), Run::text("1", sup)];
    let document = doc(vec![Block::paragraph(p)]);
    let plain = lay(&document);
    let mut layouter = Layouter::new();
    layouter.set_marks(true);
    let layout = layouter.layout(&document);
    let marks = marks(&layout);
    let mark = marks
        .iter()
        .find(|m| m.kind == MarkKind::Paragraph)
        .expect("a pilcrow");
    assert!((mark.size - 10.0).abs() < 0.01, "size {}", mark.size);
    // The mark sits on the line's baseline, not raised with the superscript.
    let sup_baseline = layout.pages[0]
        .items
        .iter()
        .find_map(|i| match i {
            Item::Text(t) => Some(t.y + t.paragraph.lines()[0].baseline),
            _ => None,
        })
        .unwrap();
    assert!((mark.baseline - sup_baseline).abs() < 0.01);
    assert_eq!(shown(&plain), shown(&layout));
}

#[test]
fn the_pilcrow_takes_the_mark_runs_size_when_it_differs() {
    let mut big = look();
    big.size = 20.0;
    let mut p = paragraph("");
    p.runs = vec![Run::text("text", look())];
    p.mark = big;
    let mut layouter = Layouter::new();
    layouter.set_marks(true);
    let layout = layouter.layout(&doc(vec![Block::paragraph(p)]));
    let marks = marks(&layout);
    let mark = marks
        .iter()
        .find(|m| m.kind == MarkKind::Paragraph)
        .unwrap();
    assert!((mark.size - 20.0).abs() < 0.01);
}
