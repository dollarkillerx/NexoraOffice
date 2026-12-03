//! Text direction with everything that draws or asks for positions: a turned
//! cell, a turned text box and a vertical section, each holding hidden text,
//! a link, a comment, tracked changes, a deleted drawing, a shape, a nested
//! text box and bordered paragraphs (item 9 of the seams).

use super::*;
use aster_writer::graphic::{BoxShape, Geometry, ShapeLook, Xform};
use aster_writer::{
    Border, BorderStyle, Drawing, DrawingContent, Float, FloatAt, FloatAxis, FloatFrom, Graphic,
    PageBorderShow, PageBorders, TextBox, TextDir, Wrap, WrapText,
};

const PT: i64 = 12_700;

#[derive(Clone, Copy, Debug)]
enum Where {
    Cell,
    TextBox,
    Section,
}

fn floating() -> Float {
    Float {
        wrap_text: WrapText::BothSides,
        x: FloatAxis {
            from: FloatFrom::Margin,
            at: FloatAt::Offset(20 * PT),
        },
        y: FloatAxis {
            from: FloatFrom::Paragraph,
            at: FloatAt::Offset(2 * PT),
        },
        wrap: Wrap::None,
        behind: false,
        distance: [0; 4],
        polygon: None,
    }
}

fn drawing(content: DrawingContent, float: Option<Float>) -> Run {
    let drawing = Drawing {
        size: (40 * PT, 20 * PT),
        content,
        float,
        alt: None,
        vml: false,
    };
    Run::object(Inline::Drawing(Arc::new(drawing)), look())
}

fn text_box(blocks: Vec<Block>, direction: TextDir) -> DrawingContent {
    DrawingContent::TextBox(TextBox {
        blocks,
        fill: None,
        line: None,
        insets: [0; 4],
        autofit: false,
        shape: None,
        direction,
    })
}

fn rectangle() -> DrawingContent {
    DrawingContent::Graphic(Graphic::Shape(Arc::new(BoxShape {
        look: ShapeLook {
            geometry: Geometry::Preset {
                name: "rect".into(),
                adjust: vec![],
            },
            fill: Some([200, 0, 0, 255]),
            line: None,
        },
        xform: Xform::default(),
        fill_other: false,
        text_color: None,
    })))
}

fn line() -> Border {
    Border {
        style: BorderStyle::Single,
        width: 1.0,
        color: Some([0, 0, 255, 255]),
        space: 2.0,
    }
}

fn with(text: &str, mut more: Vec<Run>) -> Block {
    let mut p = paragraph(text);
    p.runs.append(&mut more);
    Block::paragraph(p)
}

/// The paragraphs that go into the turned story.
fn sink_blocks(direction: TextDir) -> Vec<Block> {
    let hidden = RunLook {
        hidden: true,
        ..look()
    };
    let mut linked = Run::text("site", look());
    linked.link = Some(Arc::new(Link {
        target: "https://example.com/".into(),
        tooltip: None,
    }));
    let mut bordered = paragraph("bordered");
    bordered.props.borders = [Some(line()); 4];
    bordered.props.shading = Some([230, 230, 120, 255]);
    let mut heading = paragraph("Heading one");
    heading.props.outline_level = Some(0);
    let inner = with("inner box", vec![]);
    let texts = vec![
        pb("alpha beta gamma"),
        with(
            "a ",
            vec![Run::text("secret", hidden), Run::text(" b", look())],
        ),
        with("see ", vec![linked, Run::text(" now", look())]),
        Block::paragraph(bordered),
        Block::paragraph(heading),
    ];
    if !OBJECTS.get() {
        return texts.into_iter().take(4).collect();
    }
    let mut all = texts;
    all.extend([
        // A shape; one that will be deleted with tracking on.
        with("shape", vec![drawing(rectangle(), Some(floating()))]),
        with("doomed", vec![drawing(rectangle(), Some(floating()))]),
        // A box holding a box.
        with(
            "outer",
            vec![drawing(
                text_box(
                    vec![with(
                        "in outer",
                        vec![drawing(text_box(vec![inner], direction), Some(floating()))],
                    )],
                    direction,
                ),
                Some(floating()),
            )],
        ),
        pb("tail"),
    ]);
    all
}

thread_local! {
    /// Whether the sink has its drawings (the test of the links has none:
    /// floating drawings lie over the text and take the pointer).
    static OBJECTS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

fn build(place: Where, direction: TextDir) -> Document {
    let mut section = small();
    let mut blocks;
    match place {
        Where::Cell => {
            let cell = Cell {
                blocks: sink_blocks(direction),
                direction,
                ..Cell::default()
            };
            let table = Table {
                columns: vec![4_500],
                rows: vec![Row {
                    cells: vec![cell],
                    ..Row::default()
                }],
                ..Table::default()
            };
            blocks = vec![pb("before"), Block::table(table), pb("after")];
        }
        Where::TextBox => {
            blocks = vec![
                with(
                    "host",
                    vec![drawing(
                        text_box(sink_blocks(direction), direction),
                        Some(floating()),
                    )],
                ),
                pb("after"),
            ];
        }
        Where::Section => {
            section.vertical_text = true;
            section.direction = direction;
            section.page_borders = Some(PageBorders {
                sides: [Some(line()); 4],
                from_text: false,
                show: PageBorderShow::AllPages,
            });
            blocks = sink_blocks(direction);
        }
    }
    blocks.push(pb("end"));
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(section),
        ..Document::default()
    }
}

fn find(view: &mut DocView, pattern: &str) -> Option<Pos> {
    let count = view.set_find(DocQuery {
        pattern: pattern.to_owned(),
        ..DocQuery::default()
    });
    let hit = (count > 0)
        .then(|| view.hit(0).map(|h| h.0.clone()))
        .flatten();
    view.clear_find();
    hit
}

/// Every place of the document, one step at a time, is on a page of the
/// layout, inside the page, and a click on its rectangle gives a place in
/// the same paragraph.
fn every_place_is_found(view: &mut DocView, what: &str) {
    view.render();
    let first = [
        "before", "host", "alpha", "gamma", "bordered", "tail", "end",
    ]
    .iter()
    .find_map(|p| find(view, p));
    let start = first.expect("a first place");
    view.set_selection(start.clone(), start);
    view.move_caret(Move::DocStart, false);
    let mut steps = 0;
    let mut seen = 0;
    let mut visited = std::collections::HashSet::new();
    visited.insert(view.caret().cloned());
    // Walk by the arrow keys, whichever way the text runs: take the first
    // key that leads to a place not yet visited.
    loop {
        steps += 1;
        if steps > 600 {
            break;
        }
        let mut moved = false;
        for key in [Move::Right, Move::Down, Move::Left, Move::Up] {
            let back = view.caret().cloned();
            if view.move_caret(key, false) && !visited.contains(&view.caret().cloned()) {
                moved = true;
                break;
            }
            if let Some(back) = back {
                view.set_selection(back.clone(), back);
            }
        }
        if !moved {
            break;
        }
        visited.insert(view.caret().cloned());
        let Some(here) = view.caret().cloned() else {
            panic!("{what}: no caret after {steps} steps");
        };
        let Some(caret) = view.layout().caret(&here) else {
            // A place the layout does not show (inside hidden text with the
            // marks off) is skipped by the keys; it must not be where the
            // caret rests.
            panic!("{what}: {here:?} has no caret rectangle");
        };
        let rect = view.page_rect(caret.page);
        let ppp = view.pixels_per_point();
        let (w, h) = (
            (rect.x1 - rect.x0) / ppp + 1.0,
            (rect.y1 - rect.y0) / ppp + 1.0,
        );
        assert!(
            f64::from(caret.x) >= -1.0
                && f64::from(caret.x + caret.width) <= w
                && f64::from(caret.top) >= -1.0
                && f64::from(caret.top + caret.height) <= h,
            "{what}: {here:?} {caret:?} outside {w} x {h}"
        );
        seen += 1;
    }
    assert!(seen > 10, "{what}: only {seen} places");
}

/// Edits that put every kind of mark into the document.
fn mark_up(view: &mut DocView, what: &str) {
    view.set_reviewer("Rae Reviewer", "RR");
    view.set_review_date(Some("2024-07-01T12:00:00Z"));
    // A comment on a word.
    let beta = find(view, "beta").unwrap_or_else(|| panic!("{what}: no beta"));
    let end = Pos::new(beta.path.clone(), beta.offset + 4);
    view.set_selection(beta, end);
    assert!(view.add_comment("remark").is_some(), "{what}: comment");
    assert!(view.set_tracking(true));
    // Tracked: some text typed, some deleted, a drawing deleted.
    let gamma = find(view, "gamma").unwrap_or_else(|| panic!("{what}: no gamma"));
    view.set_selection(gamma.clone(), gamma);
    assert!(view.type_text("new "), "{what}: type");
    let alpha = find(view, "alpha").unwrap();
    let to = Pos::new(alpha.path.clone(), alpha.offset + 3);
    view.set_selection(alpha, to);
    assert!(view.delete_forward(Unit::Cluster), "{what}: delete text");
    let doomed = find(view, "doomed").unwrap_or_else(|| panic!("{what}: no doomed"));
    let at = Pos::new(doomed.path.clone(), doomed.offset + 6);
    let end = Pos::new(at.path.clone(), at.offset + aster_writer::OBJECT.len());
    view.set_selection(at, end);
    assert!(view.delete_forward(Unit::Cluster), "{what}: delete drawing");
    assert!(view.set_tracking(false));
}

fn exercise_all(view: &mut DocView, what: &str) {
    for marks in [false, true] {
        assert!(view.set_show_marks(marks) || view.show_marks() == marks);
        every_place_is_found(view, &format!("{what} marks {marks}"));
        view.render();
    }
    // A shape marker, the object under the caret and its handles: the
    // selection frame of a shape has a rectangle inside the page.
    let shape = find(view, "shape").unwrap();
    let at = Pos::new(shape.path.clone(), shape.offset + 5);
    let end = Pos::new(at.path.clone(), at.offset + aster_writer::OBJECT.len());
    view.set_selection(at, end);
    // (A shape inside a text box is not selected as an object, turned or
    // not; that is how the view always was.)
    if !what.starts_with("TextBox") {
        let object = view
            .selected_object()
            .unwrap_or_else(|| panic!("{what}: shape selected"));
        let _ = object;
    }
    view.render();
    // Moving about in marks mode, clicks everywhere and the keys stay valid.
    let rect = view.page_rect(0);
    for fx in [0.05, 0.3, 0.5, 0.7, 0.95] {
        for fy in [0.05, 0.3, 0.5, 0.7, 0.95] {
            let x = rect.x0 + (rect.x1 - rect.x0) * fx;
            let y = rect.y0 + (rect.y1 - rect.y0) * fy;
            view.press(x, y, 1, false);
            view.release();
            let _ = view.link_hint_at(x, y);
            if let Some(caret) = view.caret().cloned() {
                assert!(view.layout().caret(&caret).is_some(), "{what}: click");
            }
        }
    }
}

#[test]
fn every_kind_of_mark_in_turned_text_leaves_every_place_findable() {
    for place in [Where::Cell, Where::TextBox, Where::Section] {
        for direction in [
            TextDir::Horizontal,
            TextDir::Down,
            TextDir::DownUpright,
            TextDir::Up,
        ] {
            let what = format!("{place:?} {direction:?}");
            let mut view = view_of(build(place, direction));
            mark_up(&mut view, &what);
            exercise_all(&mut view, &what);
            // Undo everything: still valid.
            while view.undo() {}
            exercise_all(&mut view, &format!("{what} undone"));
        }
    }
}

#[test]
fn a_table_of_contents_in_a_vertical_section_and_a_link_hint_through_the_turn() {
    let mut view = view_of(build(Where::Section, TextDir::DownUpright));
    let head = find(&mut view, "Heading one").unwrap();
    view.set_selection(head.clone(), head);
    // A contents is inserted at the caret (its place is above the heading).
    let before = view.document().body.blocks.len();
    assert_eq!(view.insert_toc(1..=3), Ok(true));
    assert!(view.document().body.blocks.len() > before);
    every_place_is_found(&mut view, "toc in a vertical section");
    view.set_selection(Pos::new(Path::body(0), 0), Pos::new(Path::body(0), 0));
    assert!(view.update_toc().is_ok());
    every_place_is_found(&mut view, "toc updated");
    // The hint of a link in turned text is found at its own rectangle.
    let site = find(&mut view, "site").unwrap();
    view.set_selection(
        Pos::new(site.path.clone(), site.offset + 1),
        Pos::new(site.path.clone(), site.offset + 1),
    );
    let caret = view
        .layout()
        .caret(&Pos::new(site.path.clone(), site.offset + 1))
        .unwrap();
    let rect = view.page_rect(caret.page);
    let ppp = view.pixels_per_point();
    let x = rect.x0 + f64::from(caret.x + caret.width / 2.0) * ppp;
    let y = rect.y0 + f64::from(caret.top + caret.height / 2.0) * ppp;
    assert_eq!(view.link_at(x, y).as_deref(), Some("https://example.com/"));
    assert!(view.link_hint_at(x, y).is_some());
    assert!(view.link_hint_at_caret().is_some());
}

/// The PDF export of every new feature together: a shape with a fill, a
/// drawing in a tracked deletion, bordered paragraphs, a page border, a
/// turned cell, a turned box and a vertical section export without error,
/// with the markup shown and without.
#[test]
fn a_document_with_every_new_feature_exports_to_pdf_with_and_without_markup() {
    use crate::doc_pdf::{DocPdfInfo, export_document_with};
    for place in [Where::Cell, Where::TextBox, Where::Section] {
        for direction in [
            TextDir::Horizontal,
            TextDir::Down,
            TextDir::DownUpright,
            TextDir::Up,
        ] {
            let what = format!("{place:?} {direction:?}");
            let mut view = view_of(build(place, direction));
            mark_up(&mut view, &what);
            for markup in [true, false] {
                let bytes = export_document_with(view.document(), &DocPdfInfo::default(), markup)
                    .unwrap_or_else(|e| panic!("{what} markup {markup}: {e}"));
                assert!(bytes.starts_with(b"%PDF"), "{what}");
                assert!(bytes.len() > 1_000, "{what}: {}", bytes.len());
            }
            // The export does not change the view's state: same pages,
            // same selection.
            let pages = view.page_count();
            let caret = view.caret().cloned();
            let _ = export_document_with(view.document(), &DocPdfInfo::default(), true);
            assert_eq!(view.page_count(), pages);
            assert_eq!(view.caret().cloned(), caret);
        }
    }
}

#[test]
fn a_pointer_finds_the_place_above_a_bordered_paragraph() {
    for bordered_below in [false, true] {
        let mut below = paragraph("bordered below");
        if bordered_below {
            below.props.borders = [Some(line()); 4];
            below.props.shading = Some([230, 230, 120, 255]);
        }
        let mut view = view_of(doc(vec![
            pb("one"),
            pb("two two two"),
            Block::paragraph(below.clone()),
            pb("tail"),
        ]));
        let target = pos(1, 4);
        click_and_expect(&mut view, &target, bordered_below);
        // The same inside a table cell.
        let cell = Cell {
            blocks: vec![pb("one"), pb("two two two"), Block::paragraph(below)],
            ..Cell::default()
        };
        let table = Table {
            columns: vec![4_500],
            rows: vec![Row {
                cells: vec![cell],
                ..Row::default()
            }],
            ..Table::default()
        };
        let mut view = view_of(doc(vec![pb("top"), Block::table(table)]));
        let target = Pos::new(Path::body(1).cell_block(0, 0, 1), 4);
        click_and_expect(&mut view, &target, bordered_below);
    }
}

fn click_and_expect(view: &mut DocView, target: &Pos, bordered_below: bool) {
    {
        let caret = view.layout().caret(target).unwrap();
        let rect = view.page_rect(caret.page);
        let ppp = view.pixels_per_point();
        let (x, y) = (
            rect.x0 + (f64::from(caret.x) + 1.5) * ppp,
            rect.y0 + f64::from(caret.top + caret.height / 2.0) * ppp,
        );
        view.press(x, y, 1, false);
        view.release();
        let got = view.caret().cloned().unwrap();
        assert_eq!(got.path, target.path, "bordered below: {bordered_below}");
    }
}

#[test]
fn a_link_is_found_by_the_pointer_in_a_turned_cell() {
    OBJECTS.set(false);
    for place in [Where::Cell] {
        for direction in [
            TextDir::Horizontal,
            TextDir::Down,
            TextDir::DownUpright,
            TextDir::Up,
        ] {
            let mut view = view_of(build(place, direction));
            let site = find(&mut view, "site").unwrap();
            let middle = Pos::new(site.path.clone(), site.offset + 2);
            let caret = view.layout().caret(&middle).unwrap();
            let rect = view.page_rect(caret.page);
            let ppp = view.pixels_per_point();
            let (x, y) = if caret.is_flat() {
                (
                    rect.x0 + f64::from(caret.x + caret.width / 2.0) * ppp,
                    rect.y0 + f64::from(caret.top) * ppp,
                )
            } else {
                (
                    rect.x0 + (f64::from(caret.x) + 1.5) * ppp,
                    rect.y0 + f64::from(caret.top + caret.height / 2.0) * ppp,
                )
            };
            assert_eq!(
                view.link_at(x, y).as_deref(),
                Some("https://example.com/"),
                "{place:?} {direction:?}"
            );
            // Beside the column there is none.
            assert_eq!(
                view.link_at(x + 40.0 * ppp, y),
                None,
                "{place:?} {direction:?}"
            );
        }
    }
}
