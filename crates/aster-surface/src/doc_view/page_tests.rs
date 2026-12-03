//! Page setup, section breaks, endnotes, the look of cells and the space
//! round paragraphs in the view.

use std::sync::Arc;

use aster_writer::edit;
use aster_writer::{
    Block, CellAlign, Document, Inline, Margins, Paragraph, Path, Pos, Row, Run, RunLook, Section,
    SectionStart, Story, StoryId, Table,
};

use super::*;
use crate::text_surface::ImeEvent;

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn paragraph(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    }
}

fn pb(text: &str) -> Block {
    Block::paragraph(paragraph(text))
}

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

/// `n` lines on small pages.
fn lines(n: usize) -> Document {
    Document {
        body: Story {
            blocks: (0..n).map(|i| pb(&format!("line number {i}"))).collect(),
            part: None,
        },
        last_section: Arc::new(small()),
        ..Document::default()
    }
}

fn view_of(document: Document) -> DocView {
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn body(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn caret(view: &DocView) -> Pos {
    view.caret().cloned().expect("a caret")
}

fn page_of(view: &DocView, pos: &Pos) -> usize {
    view.layout().caret(pos).expect("on a page").page
}

#[test]
fn the_setup_of_the_caret_section_is_asked_and_set_as_one_step() {
    let mut view = view_of(lines(5));
    view.set_selection(body(1, 2), body(1, 2));
    assert_eq!(view.current_section(), Some(0));
    assert_eq!(view.section_count(), 1);
    let setup = view.page_setup().unwrap();
    assert_eq!((setup.width, setup.height), (6_000, 4_000));
    assert_eq!(setup.orientation(), Orientation::Landscape);
    let before = view.document().clone();
    let turned = setup.with_orientation(Orientation::Portrait);
    assert_eq!(view.set_page_setup(PageScope::Section(0), turned), Ok(true));
    assert_eq!(view.page_setup(), Some(turned));
    // The pages are the new size.
    let page = &view.layout().pages[0];
    assert_eq!((page.width, page.height), (200.0, 300.0));
    // The caret stays.
    assert_eq!(caret(&view), body(1, 2));
    // Doing it again changes nothing and adds no step.
    assert_eq!(
        view.set_page_setup(PageScope::Section(0), turned),
        Ok(false)
    );
    assert!(view.undo());
    assert!(edit::same_content(view.document(), &before));
    assert_eq!(view.page_setup(), Some(setup));
    assert!(view.redo());
    assert_eq!(view.page_setup(), Some(turned));
}

#[test]
fn a_setup_out_of_limits_is_refused_with_the_reason() {
    let mut view = view_of(lines(2));
    let mut setup = view.page_setup().unwrap();
    setup.margins.left = 3_000;
    setup.margins.right = 3_000;
    assert_eq!(
        view.set_page_setup(PageScope::Document, setup),
        Err(PageSetupError::TextArea { width: true })
    );
    setup = view.page_setup().unwrap();
    assert_eq!(
        view.set_page_setup(PageScope::Section(4), setup),
        Err(PageSetupError::NoSuchSection)
    );
    assert!(!view.can_undo());
}

#[test]
fn page_setup_works_in_the_body_only_and_not_while_composing() {
    let mut doc = lines(3);
    doc.marginals.push(Arc::new(Story {
        blocks: vec![pb("head")],
        part: None,
    }));
    Arc::make_mut(&mut doc.last_section).headers.default = Some(0);
    let mut view = view_of(doc);
    let setup = view.page_setup().unwrap();
    let mut wide = setup;
    wide.margins.top = 800;
    assert!(view.enter_header());
    assert!(view.page_setup().is_none());
    assert!(!view.can_set_page_setup());
    assert!(!view.can_insert_section_break());
    assert!(!view.can_insert_endnote());
    assert_eq!(view.set_page_setup(PageScope::Section(0), wide), Ok(false));
    assert!(!view.insert_section_break(SectionStart::NextPage));
    assert!(view.leave_marginal());
    assert!(view.can_set_page_setup());
    // An input method composing waits.
    view.set_selection(body(0, 4), body(0, 4));
    view.ime(ImeEvent::Preedit {
        text: "ni".to_owned(),
        cursor: Some((2, 2)),
    });
    assert!(view.is_composing());
    assert_eq!(view.set_page_setup(PageScope::Section(0), wide), Ok(false));
    assert!(!view.insert_section_break(SectionStart::Continuous));
    assert!(!view.insert_endnote());
    assert!(!view.can_set_page_setup());
    assert!(!view.can_style_cells());
    assert!(!view.set_space_before(12.0));
    assert!(!view.command(DocCommand::SectionBreak(SectionStart::NextPage)));
    view.cancel_composition();
    assert_eq!(view.set_page_setup(PageScope::Section(0), wide), Ok(true));
}

#[test]
fn a_next_page_break_starts_the_text_after_it_on_a_new_page() {
    let mut view = view_of(lines(12));
    view.set_selection(body(2, 4), body(2, 4));
    assert_eq!(page_of(&view, &body(2, 0)), 0);
    assert!(view.can_insert_section_break());
    assert!(view.insert_section_break(SectionStart::NextPage));
    assert_eq!(view.section_count(), 2);
    assert_eq!(view.current_section(), Some(1));
    // The caret is at the start of the text after the break.
    assert_eq!(caret(&view), body(3, 0));
    assert_eq!(
        view.document().paragraph(&Path::body(2)).unwrap().text(),
        "line"
    );
    assert_eq!(
        view.document().paragraph(&Path::body(3)).unwrap().text(),
        " number 2"
    );
    assert_eq!(page_of(&view, &body(2, 0)), 0);
    assert_eq!(page_of(&view, &body(3, 0)), 1);
    // One step of undo.
    assert!(view.undo());
    assert_eq!(view.section_count(), 1);
    assert_eq!(view.document().body.blocks.len(), 12);
}

#[test]
fn a_continuous_break_keeps_the_text_on_the_page_and_the_second_section_has_its_own_setup() {
    let mut view = view_of(lines(16));
    view.set_selection(body(2, 11), body(2, 11));
    assert!(view.insert_section_break(SectionStart::Continuous));
    assert_eq!(page_of(&view, &body(2, 0)), page_of(&view, &body(3, 0)));
    // Two columns for the second section only.
    let mut setup = view.page_setup().unwrap();
    assert_eq!(view.current_section(), Some(1));
    setup.columns.count = 2;
    setup.columns.space = 200;
    assert_eq!(view.set_page_setup(PageScope::Section(1), setup), Ok(true));
    assert_eq!(view.page_setup_of(0).unwrap().columns.count, 1);
    assert_eq!(view.page_setup_of(1).unwrap().columns.count, 2);
    // The later lines are in the left and right columns.
    let a = view.layout().caret(&body(3, 0)).unwrap();
    let right = (4..17)
        .filter_map(|i| view.layout().caret(&body(i, 0)))
        .any(|c| c.x > a.x + 50.0);
    assert!(right, "some line is in the second column");
    // And the first section is still one column.
    let first = view.layout().caret(&body(0, 0)).unwrap();
    assert!(first.x < a.x + 1.0);
}

#[test]
fn the_break_can_be_removed_right_after_inserting_it() {
    let mut view = view_of(lines(6));
    view.set_selection(body(2, 4), body(2, 4));
    assert!(!view.has_section_break());
    assert!(view.insert_section_break(SectionStart::NextPage));
    // The caret is in the first paragraph of the new section.
    assert_eq!(caret(&view), body(3, 0));
    assert!(view.has_section_break());
    assert!(view.remove_section_break());
    assert_eq!(view.section_count(), 1);
    // The selection is kept, the break is gone, one step undoes it.
    assert_eq!(caret(&view), body(3, 0));
    assert!(!view.has_section_break());
    assert!(view.undo());
    assert_eq!(view.section_count(), 2);
    assert_eq!(caret(&view), body(3, 0));
    assert!(view.has_section_break());
    // Two paragraphs on, the break is no longer the previous paragraph's.
    view.set_selection(body(4, 0), body(4, 0));
    assert!(!view.has_section_break());
    assert!(!view.remove_section_break());
}

#[test]
fn removing_a_break_gives_the_text_the_setup_of_the_section_after_it() {
    let mut view = view_of(lines(6));
    view.set_selection(body(2, 4), body(2, 4));
    view.insert_section_break(SectionStart::NextPage);
    let mut setup = view.page_setup_of(0).unwrap();
    setup = setup.with_paper(4_000, 5_000);
    view.set_page_setup(PageScope::Section(0), setup).unwrap();
    assert_ne!(view.page_setup_of(0), view.page_setup_of(1));
    view.set_selection(body(2, 4), body(2, 4));
    assert!(view.has_section_break());
    assert!(view.remove_section_break());
    assert_eq!(view.section_count(), 1);
    assert_eq!(view.page_setup().unwrap().width, 6_000);
    assert!(!view.has_section_break());
    assert!(!view.remove_section_break());
    assert!(view.undo());
    assert_eq!(view.section_count(), 2);
    // Delete at the end of the paragraph before the break does the same.
    view.set_selection(body(2, 4), body(2, 4));
    assert!(view.delete_forward(Unit::Cluster));
    assert_eq!(view.section_count(), 1);
}

#[test]
fn a_break_cannot_be_made_inside_a_table() {
    let mut doc = lines(2);
    let cell = |text: &str| aster_writer::Cell {
        blocks: vec![pb(text)],
        ..aster_writer::Cell::default()
    };
    doc.body.blocks.push(Block::table(Table {
        columns: vec![2000, 2000],
        rows: vec![Row {
            cells: vec![cell("a"), cell("b")],
            ..Row::default()
        }],
        ..Table::default()
    }));
    let mut view = view_of(doc);
    let inside = Pos::new(Path::body(2).cell_block(0, 0, 0), 0);
    view.set_selection(inside.clone(), inside);
    assert!(!view.can_insert_section_break());
    assert!(!view.insert_section_break(SectionStart::Continuous));
    assert!(!view.can_undo());
}

#[test]
fn an_endnote_goes_in_the_endnotes_and_the_caret_into_it() {
    let mut view = view_of(lines(3));
    view.set_selection(body(1, 4), body(1, 4));
    assert!(view.can_insert_endnote());
    assert!(view.insert_endnote());
    assert_eq!(view.active_story(), StoryId::Endnote(1));
    assert_eq!(view.document().endnotes.notes.len(), 1);
    assert!(view.document().footnotes.notes.is_empty());
    assert!(matches!(
        view.document().paragraph(&Path::body(1)).unwrap().runs[1].kind,
        Inline::Endnote(1)
    ));
    assert!(view.type_text("text"));
    let text = view.document().paragraphs_in(StoryId::Endnote(1))[0]
        .1
        .text();
    assert!(text.ends_with("text"));
    // In the note it cannot be made again.
    assert!(!view.can_insert_endnote());
    assert!(!view.insert_endnote());
    // Undo takes the typing, then the note.
    assert!(view.undo());
    assert!(view.undo());
    assert!(view.document().endnotes.notes.is_empty());
    assert_eq!(view.active_story(), StoryId::Body);
}

fn table_view() -> DocView {
    let mut doc = lines(1);
    let cell = |text: &str| aster_writer::Cell {
        blocks: vec![pb(text)],
        ..aster_writer::Cell::default()
    };
    doc.body.blocks.push(Block::table(Table {
        columns: vec![1500, 1500],
        rows: (0..2)
            .map(|_| Row {
                cells: vec![cell("a"), cell("b")],
                ..Row::default()
            })
            .collect(),
        ..Table::default()
    }));
    doc.body.blocks.push(pb("after"));
    view_of(doc)
}

fn cell_pos(row: usize, cell: usize) -> Pos {
    Pos::new(Path::body(1).cell_block(row, cell, 0), 0)
}

fn cells(view: &DocView) -> Vec<Vec<aster_writer::Cell>> {
    let table = view.document().body.blocks[1].as_table().unwrap();
    table.rows.iter().map(|r| r.cells.clone()).collect()
}

#[test]
fn cell_looks_are_set_asked_and_undone() {
    let mut view = table_view();
    // Outside a table: nothing.
    view.set_selection(body(0, 0), body(0, 0));
    assert!(!view.can_style_cells());
    assert!(!view.set_cell_shading(Some([255, 0, 0, 255])));
    assert!(view.cell_look().is_none());
    // Two cells.
    view.set_selection(cell_pos(0, 0), cell_pos(0, 1));
    assert!(view.can_style_cells());
    assert!(view.set_cell_shading(Some([255, 0, 0, 255])));
    assert_eq!(cells(&view)[0][1].shading, Some([255, 0, 0, 255]));
    assert_eq!(cells(&view)[1][0].shading, None);
    assert_eq!(
        view.cell_look().unwrap().shading,
        Some(Some([255, 0, 0, 255]))
    );
    assert!(!view.set_cell_shading(Some([255, 0, 0, 255])), "no change");
    assert!(view.command(DocCommand::CellAlign(CellAlign::Center)));
    assert_eq!(view.cell_look().unwrap().align, Some(CellAlign::Center));
    assert!(view.command(DocCommand::CellBorders {
        scope: BorderScope::Table,
        preset: BorderPreset::All,
        width: 1.0,
        color: None,
    }));
    assert!(view.border_state(BorderScope::Table).unwrap().all);
    assert!(view.set_cell_borders(BorderScope::Cells, BorderPreset::None, 1.0, None));
    assert!(view.cell_look().unwrap().borders.none);
    assert!(!view.border_state(BorderScope::Table).unwrap().all);
    // Each is one step.
    for _ in 0..4 {
        assert!(view.undo());
    }
    assert_eq!(cells(&view)[0][0].shading, None);
    assert!(view.cell_look().unwrap().borders.none);
    assert!(!view.can_undo());
}

#[test]
fn spacing_and_the_page_break_are_set_and_asked() {
    let mut view = view_of(lines(5));
    view.set_selection(body(1, 0), body(2, 3));
    assert_eq!(view.paragraph_spacing().before, Some(0.0));
    assert!(view.set_space_before(12.0));
    assert!(view.command(DocCommand::SpaceAfter(6.5)));
    assert!(view.command(DocCommand::PageBreakBefore(true)));
    let state = view.paragraph_spacing();
    assert_eq!(state.before, Some(12.0));
    assert_eq!(state.after, Some(6.5));
    assert_eq!(state.page_break_before, Some(true));
    // Mixed over a wider selection.
    view.set_selection(body(0, 0), body(2, 3));
    let state = view.paragraph_spacing();
    assert_eq!(
        (state.before, state.after, state.page_break_before),
        (None, None, None)
    );
    // The page break starts the paragraph on a new page.
    assert_eq!(page_of(&view, &body(0, 0)), 0);
    assert_eq!(page_of(&view, &body(1, 0)), 1);
    // Silly values are held.
    view.set_selection(body(3, 0), body(3, 0));
    assert!(view.set_space_before(1e9));
    assert_eq!(view.paragraph_spacing().before, Some(1584.0));
    assert!(view.undo());
}

#[test]
fn a_column_break_sends_the_text_after_it_to_the_next_column() {
    let mut view = view_of(lines(4));
    let mut setup = view.page_setup().unwrap();
    setup.columns.count = 2;
    setup.columns.space = 200;
    assert_eq!(view.set_page_setup(PageScope::Document, setup), Ok(true));
    let before = view.layout().caret(&body(2, 0)).unwrap();
    let first = view.layout().caret(&body(0, 0)).unwrap();
    assert!(
        before.x < first.x + 1.0,
        "the third line is in the left column"
    );
    view.set_selection(body(1, 11), body(1, 11));
    assert!(view.insert_break(Break::Column));
    // The text after the break is in the right column, level with the top.
    let after = view.layout().caret(&body(1, 12)).unwrap();
    assert!(after.x > first.x + 50.0, "{} {}", after.x, first.x);
    assert!((after.top - first.top).abs() < 1.0);
    assert!(view.undo());
    let again = view.layout().caret(&body(2, 0)).unwrap();
    assert!(again.x < first.x + 1.0);
}

#[test]
fn backspace_at_the_start_of_the_paragraph_after_a_break_takes_the_break_out() {
    let mut view = view_of(lines(6));
    view.set_selection(body(2, 4), body(2, 4));
    assert!(view.insert_section_break(SectionStart::NextPage));
    assert_eq!(view.section_count(), 2);
    // The caret is at the start of the text after the break.
    assert!(view.backspace(Unit::Cluster));
    assert_eq!(view.section_count(), 1);
    assert!(view.undo());
    assert_eq!(view.section_count(), 2);
    assert_eq!(caret(&view), body(3, 0));
}
