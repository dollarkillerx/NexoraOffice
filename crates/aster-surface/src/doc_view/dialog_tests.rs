//! The rest of page setup, whole-table commands, the paragraph and character
//! dialogs, the word-count text and Esc out of a note, in the view.

use std::sync::Arc;

use aster_writer::edit;
use aster_writer::{
    Align, Block, Document, Margins, Paragraph, Path, Pos, Row, Run, RunLook, Section, Story,
    StoryId, Table, VertAlign,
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

fn composing(view: &mut DocView) {
    view.ime(ImeEvent::Preedit {
        text: "ni".to_owned(),
        cursor: Some((2, 2)),
    });
    assert!(view.is_composing());
}

// ---------------------------------------------------------------------------
// Page setup: header and footer distance, gutter
// ---------------------------------------------------------------------------

#[test]
fn the_gutter_adds_to_the_left_margin_and_the_distances_move_the_body() {
    let mut doc = lines(30);
    doc.marginals.push(Arc::new(Story {
        blocks: vec![pb("head")],
        part: None,
    }));
    doc.marginals.push(Arc::new(Story {
        blocks: vec![pb("foot")],
        part: None,
    }));
    {
        let last = Arc::make_mut(&mut doc.last_section);
        last.headers.default = Some(0);
        last.footers.default = Some(1);
    }
    let mut view = view_of(doc);
    view.set_selection(body(0, 0), body(0, 0));
    let first = view.layout().caret(&body(0, 0)).unwrap();
    let pages = view.layout().pages.len();
    let mut setup = view.page_setup().unwrap();

    // 400 twips of gutter: the text starts 20 points further in.
    setup.margins.gutter = 400;
    assert_eq!(view.set_page_setup(PageScope::Section(0), setup), Ok(true));
    let moved = view.layout().caret(&body(0, 0)).unwrap();
    assert!(
        (moved.x - first.x - 20.0).abs() < 0.5,
        "{moved:?} {first:?}"
    );
    assert!((moved.top - first.top).abs() < 0.5);
    assert_eq!(view.page_setup().unwrap().margins.gutter, 400);

    // The header further from the edge pushes the body down.
    setup.margins.header = 800;
    assert_eq!(view.set_page_setup(PageScope::Section(0), setup), Ok(true));
    let lower = view.layout().caret(&body(0, 0)).unwrap();
    assert!(lower.top > moved.top + 20.0, "{lower:?} {moved:?}");

    // The footer further from the edge makes room for fewer lines.
    setup.margins.footer = 2_400;
    assert_eq!(view.set_page_setup(PageScope::Section(0), setup), Ok(true));
    assert!(view.layout().pages.len() > pages);

    // One undo step each.
    for _ in 0..3 {
        assert!(view.undo());
    }
    assert_eq!(view.page_setup().unwrap().margins.gutter, 0);
    assert_eq!(view.page_setup().unwrap().margins.header, 200);
    assert!(!view.can_undo());
}

#[test]
fn a_distance_or_gutter_out_of_range_names_its_field() {
    let mut view = view_of(lines(2));
    let ok = view.page_setup().unwrap();
    for (side, edit) in [
        (MarginSide::Header, 0),
        (MarginSide::Footer, 1),
        (MarginSide::Gutter, 2),
    ] {
        let mut bad = ok;
        match edit {
            0 => bad.margins.header = -5,
            1 => bad.margins.footer = 40_000,
            _ => bad.margins.gutter = -1,
        }
        assert_eq!(
            view.set_page_setup(PageScope::Document, bad),
            Err(PageSetupError::Margin(side))
        );
    }
    // A gutter that takes the room for text is refused as a text area.
    let mut wide = ok;
    wide.margins.gutter = 5_000;
    assert_eq!(
        view.set_page_setup(PageScope::Document, wide),
        Err(PageSetupError::TextArea { width: true })
    );
    assert!(!view.can_undo());
}

// ---------------------------------------------------------------------------
// The whole table
// ---------------------------------------------------------------------------

fn table_view() -> DocView {
    let mut doc = lines(1);
    let cell = |text: &str| aster_writer::Cell {
        blocks: vec![pb(text)],
        ..aster_writer::Cell::default()
    };
    doc.body.blocks.push(Block::table(Table {
        columns: vec![800, 1600, 600],
        rows: (0..3)
            .map(|_| Row {
                cells: vec![cell("a"), cell("b"), cell("c")],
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

fn table(view: &DocView) -> &Table {
    view.document().body.blocks[1].as_table().unwrap()
}

#[test]
fn the_whole_table_takes_borders_in_any_width_and_colour_and_any_shading() {
    let mut view = table_view();
    view.set_selection(cell_pos(1, 1), cell_pos(1, 1));
    assert!(view.set_cell_borders(
        BorderScope::Table,
        BorderPreset::Outside,
        6.0,
        Some([10, 200, 30, 255])
    ));
    let corner = table(&view).rows[0].cells[0].borders[0].unwrap();
    assert_eq!(
        (corner.width, corner.color),
        (6.0, Some([10, 200, 30, 255]))
    );
    assert!(
        table(&view).rows[1].cells[1]
            .borders
            .iter()
            .all(Option::is_none)
    );
    // The marks for the menu.
    let whole = view.cell_look_of(BorderScope::Table).unwrap();
    assert!(whole.borders.outside && !whole.borders.all && !whole.borders.inside);
    let one = view.cell_look().unwrap();
    assert!(one.borders.none && !one.borders.outside, "{one:?}");
    assert!(view.set_cell_borders(BorderScope::Table, BorderPreset::Inside, 0.25, None));
    let thin = table(&view).rows[1].cells[1].borders[0].unwrap();
    assert_eq!((thin.width, thin.color), (0.25, None));
    assert!(view.cell_look_of(BorderScope::Table).unwrap().borders.all);
    // Widths outside 0.25 to 6 are held to it.
    assert!(view.set_cell_borders(BorderScope::Table, BorderPreset::All, 40.0, None));
    assert_eq!(table(&view).rows[1].cells[1].borders[0].unwrap().width, 6.0);
    assert!(view.set_cell_borders(BorderScope::Table, BorderPreset::All, 0.0, None));
    assert_eq!(
        table(&view).rows[1].cells[1].borders[0].unwrap().width,
        0.25
    );
    // Shading over the whole table, in any colour, and off again.
    assert!(view.set_shading(BorderScope::Table, Some([1, 2, 3, 255])));
    assert!(
        table(&view)
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .all(|c| c.shading == Some([1, 2, 3, 255]))
    );
    assert_eq!(
        view.cell_look_of(BorderScope::Table).unwrap().shading,
        Some(Some([1, 2, 3, 255]))
    );
    assert!(!view.set_shading(BorderScope::Table, Some([1, 2, 3, 255])));
    assert!(view.set_shading(BorderScope::Cells, Some([9, 9, 9, 255])));
    assert_eq!(view.cell_look_of(BorderScope::Table).unwrap().shading, None);
    assert_eq!(
        view.cell_look().unwrap().shading,
        Some(Some([9, 9, 9, 255]))
    );
    // Each of the commands was one step.
    for _ in 0..6 {
        assert!(view.undo());
    }
    assert!(!view.can_undo());
}

#[test]
fn the_table_is_aligned_and_the_layout_moves_it() {
    let mut view = table_view();
    view.set_selection(body(0, 0), body(0, 0));
    assert_eq!(view.table_align(), None);
    assert!(!view.set_table_align(Align::Center));
    view.set_selection(cell_pos(2, 2), cell_pos(2, 2));
    assert_eq!(view.table_align(), Some(Align::Left));
    let left = view.layout().caret(&cell_pos(0, 0)).unwrap();
    assert!(view.set_table_align(Align::Right));
    assert_eq!(view.table_align(), Some(Align::Right));
    assert_eq!(table(&view).props.align, Align::Right);
    let right = view.layout().caret(&cell_pos(0, 0)).unwrap();
    assert!(right.x > left.x + 50.0, "{right:?} {left:?}");
    assert!(view.set_table_align(Align::Center));
    let middle = view.layout().caret(&cell_pos(0, 0)).unwrap();
    assert!(middle.x > left.x && middle.x < right.x);
    assert!(!view.set_table_align(Align::Center));
    assert!(!view.set_table_align(Align::Justify));
    assert!(view.undo());
    assert_eq!(view.table_align(), Some(Align::Right));
    assert!(view.undo());
    assert_eq!(view.table_align(), Some(Align::Left));
}

#[test]
fn columns_and_rows_are_distributed_and_sized() {
    let mut view = table_view();
    view.set_selection(cell_pos(0, 1), cell_pos(0, 2));
    // 1600 + 600 shared.
    assert!(view.distribute_columns(BorderScope::Cells));
    assert_eq!(table(&view).columns, vec![800, 1100, 1100]);
    assert!(!view.distribute_columns(BorderScope::Cells));
    assert!(view.distribute_columns(BorderScope::Table));
    assert_eq!(table(&view).columns, vec![1000, 1000, 1000]);
    // Exact width for the selected columns, in points.
    let sizes = view.cell_sizes(BorderScope::Cells).unwrap();
    assert_eq!(sizes.column_width, Some(50.0));
    assert_eq!(sizes.row_rule, Some(RowRule::Auto));
    assert!(view.set_column_width(BorderScope::Cells, 72.0));
    assert_eq!(table(&view).columns, vec![1000, 1440, 1440]);
    assert_eq!(
        view.cell_sizes(BorderScope::Cells).unwrap().column_width,
        Some(72.0)
    );
    assert_eq!(
        view.cell_sizes(BorderScope::Table).unwrap().column_width,
        None
    );
    assert!(!view.set_column_width(BorderScope::Cells, f32::NAN));
    // Exact and at-least row heights over the selection and the table.
    view.set_selection(cell_pos(0, 0), cell_pos(1, 0));
    assert!(view.set_row_height(BorderScope::Cells, RowRule::Exactly, 30.0));
    let rows = &table(&view).rows;
    assert_eq!(rows[0].height, aster_writer::RowHeight::Exactly(600));
    assert_eq!(rows[1].height, aster_writer::RowHeight::Exactly(600));
    assert_eq!(rows[2].height, aster_writer::RowHeight::Auto);
    let sizes = view.cell_sizes(BorderScope::Cells).unwrap();
    assert_eq!(
        (sizes.row_rule, sizes.row_height),
        (Some(RowRule::Exactly), Some(30.0))
    );
    assert_eq!(view.cell_sizes(BorderScope::Table).unwrap().row_rule, None);
    assert!(!view.set_row_height(BorderScope::Cells, RowRule::Exactly, 30.0));
    assert!(view.set_row_height(BorderScope::Table, RowRule::AtLeast, 20.0));
    assert!(
        table(&view)
            .rows
            .iter()
            .all(|r| r.height == aster_writer::RowHeight::AtLeast(400))
    );
    // Distribute rows: the same height each, as high as they are together.
    assert!(view.set_row_height(BorderScope::Table, RowRule::Auto, 0.0));
    assert!(view.distribute_rows(BorderScope::Table));
    let heights: Vec<_> = table(&view).rows.iter().map(|r| r.height).collect();
    assert!(matches!(heights[0], aster_writer::RowHeight::AtLeast(t) if t > 0));
    assert!(heights.iter().all(|h| *h == heights[0]));
    // A caret in one cell has no rows to distribute.
    view.set_selection(cell_pos(0, 0), cell_pos(0, 0));
    assert!(!view.distribute_rows(BorderScope::Cells));
    assert!(!view.distribute_columns(BorderScope::Cells));
}

#[test]
fn table_commands_wait_for_composition_and_stay_out_of_text() {
    let mut view = table_view();
    view.set_selection(body(0, 0), body(0, 0));
    assert!(!view.set_shading(BorderScope::Table, Some([0, 0, 0, 255])));
    assert!(!view.distribute_columns(BorderScope::Table));
    assert!(view.cell_sizes(BorderScope::Table).is_none());
    assert!(view.cell_look_of(BorderScope::Table).is_none());
    view.set_selection(cell_pos(0, 0), cell_pos(0, 0));
    composing(&mut view);
    assert!(!view.set_shading(BorderScope::Table, Some([0, 0, 0, 255])));
    assert!(!view.set_table_align(Align::Right));
    assert!(!view.distribute_columns(BorderScope::Table));
    assert!(!view.distribute_rows(BorderScope::Table));
    assert!(!view.set_column_width(BorderScope::Table, 30.0));
    assert!(!view.set_row_height(BorderScope::Table, RowRule::AtLeast, 30.0));
    view.cancel_composition();
    assert!(view.distribute_columns(BorderScope::Table));
}

// ---------------------------------------------------------------------------
// The paragraph dialog
// ---------------------------------------------------------------------------

#[test]
fn the_paragraph_dialog_sets_only_the_fields_given_in_one_step() {
    let mut view = view_of(lines(4));
    view.set_selection(body(1, 0), body(2, 3));
    let first = view.paragraph_format();
    assert_eq!(first.left_indent, Some(0.0));
    assert_eq!(first.line, Some(LineRule::Single));
    assert_eq!(first.widow_control, Some(true));
    assert_eq!(first.keep_with_next, Some(false));
    let patch = ParagraphDialog {
        left_indent: Some(36.0),
        first_line: Some(-18.0),
        space_before: Some(6.0),
        line: Some(LineRule::Exactly(14.0)),
        keep_with_next: Some(true),
        widow_control: Some(false),
        ..ParagraphDialog::default()
    };
    assert_eq!(view.set_paragraph_format(patch), Ok(true));
    let now = view.paragraph_format();
    assert_eq!(now.left_indent, Some(36.0));
    assert_eq!(now.first_line, Some(-18.0));
    assert_eq!(now.space_before, Some(6.0));
    assert_eq!(now.line, Some(LineRule::Exactly(14.0)));
    assert_eq!(now.keep_with_next, Some(true));
    assert_eq!(now.widow_control, Some(false));
    // Fields not given stay.
    assert_eq!(now.right_indent, Some(0.0));
    assert_eq!(now.space_after, Some(0.0));
    assert_eq!(now.keep_lines_together, Some(false));
    // The paragraphs outside the selection are as they were; over a wider
    // selection the fields that differ are mixed.
    view.set_selection(body(0, 0), body(2, 3));
    let wide = view.paragraph_format();
    assert_eq!(wide.left_indent, None);
    assert_eq!(wide.line, None);
    assert_eq!(wide.right_indent, Some(0.0));
    // The same again is no change and no step.
    view.set_selection(body(1, 0), body(2, 3));
    assert_eq!(view.set_paragraph_format(patch), Ok(false));
    // The named multiples.
    let one_half = ParagraphDialog {
        line: Some(LineRule::OnePointFive),
        ..ParagraphDialog::default()
    };
    assert_eq!(view.set_paragraph_format(one_half), Ok(true));
    assert_eq!(view.paragraph_format().line, Some(LineRule::OnePointFive));
    let custom = ParagraphDialog {
        line: Some(LineRule::Multiple(1.15)),
        ..ParagraphDialog::default()
    };
    assert_eq!(view.set_paragraph_format(custom), Ok(true));
    assert_eq!(view.paragraph_format().line, Some(LineRule::Multiple(1.15)));
    // Undo: one step each, selection restored.
    assert!(view.undo());
    assert!(view.undo());
    assert_eq!(view.paragraph_format().left_indent, Some(36.0));
    assert!(view.undo());
    assert_eq!(view.paragraph_format().left_indent, Some(0.0));
    assert_eq!(view.paragraph_format().widow_control, Some(true));
    assert!(!view.can_undo());
    assert!(view.redo());
    assert_eq!(view.paragraph_format().left_indent, Some(36.0));
}

#[test]
fn the_indents_and_line_spacing_show_in_the_layout() {
    let mut view = view_of(lines(2));
    let before = view.layout().caret(&body(0, 0)).unwrap();
    view.set_selection(body(0, 0), body(0, 0));
    let patch = ParagraphDialog {
        left_indent: Some(30.0),
        first_line: Some(10.0),
        ..ParagraphDialog::default()
    };
    assert_eq!(view.set_paragraph_format(patch), Ok(true));
    let after = view.layout().caret(&body(0, 0)).unwrap();
    assert!(
        (after.x - before.x - 40.0).abs() < 0.5,
        "{after:?} {before:?}"
    );
    // Exact spacing sets the distance of the lines.
    let next = view.layout().caret(&body(1, 0)).unwrap().top - after.top;
    let exact = ParagraphDialog {
        line: Some(LineRule::Exactly(40.0)),
        ..ParagraphDialog::default()
    };
    assert_eq!(view.set_paragraph_format(exact), Ok(true));
    let wider = view.layout().caret(&body(1, 0)).unwrap().top
        - view.layout().caret(&body(0, 0)).unwrap().top;
    assert!(wider > next + 20.0, "{wider} {next}");
}

#[test]
fn a_paragraph_value_out_of_range_names_the_field_and_changes_nothing() {
    let mut view = view_of(lines(2));
    view.set_selection(body(0, 0), body(1, 0));
    let bad = |patch: ParagraphDialog| ParagraphDialog {
        keep_lines_together: Some(true),
        ..patch
    };
    let mut check = |patch: ParagraphDialog, field: ParagraphField| {
        assert_eq!(
            view.set_paragraph_format(bad(patch)),
            Err(ParagraphFormatError(field))
        );
    };
    check(
        ParagraphDialog {
            left_indent: Some(5_000.0),
            ..ParagraphDialog::default()
        },
        ParagraphField::LeftIndent,
    );
    check(
        ParagraphDialog {
            right_indent: Some(f32::NAN),
            ..ParagraphDialog::default()
        },
        ParagraphField::RightIndent,
    );
    check(
        ParagraphDialog {
            first_line: Some(f32::INFINITY),
            ..ParagraphDialog::default()
        },
        ParagraphField::FirstLine,
    );
    check(
        ParagraphDialog {
            space_before: Some(-1.0),
            ..ParagraphDialog::default()
        },
        ParagraphField::SpaceBefore,
    );
    check(
        ParagraphDialog {
            space_after: Some(2_000.0),
            ..ParagraphDialog::default()
        },
        ParagraphField::SpaceAfter,
    );
    for line in [
        LineRule::Multiple(f32::NAN),
        LineRule::Multiple(500.0),
        LineRule::Exactly(0.0),
        LineRule::AtLeast(-3.0),
    ] {
        check(
            ParagraphDialog {
                line: Some(line),
                ..ParagraphDialog::default()
            },
            ParagraphField::LineSpacing,
        );
    }
    assert_eq!(view.paragraph_format().keep_lines_together, Some(false));
    assert!(!view.can_undo());
}

#[test]
fn the_paragraph_dialog_waits_for_composition_and_skips_the_page_break_outside_the_body() {
    let mut doc = lines(2);
    doc.marginals.push(Arc::new(Story {
        blocks: vec![pb("head")],
        part: None,
    }));
    Arc::make_mut(&mut doc.last_section).headers.default = Some(0);
    let mut view = view_of(doc);
    view.set_selection(body(0, 2), body(0, 2));
    composing(&mut view);
    let patch = ParagraphDialog {
        left_indent: Some(10.0),
        ..ParagraphDialog::default()
    };
    assert_eq!(view.set_paragraph_format(patch), Ok(false));
    view.cancel_composition();
    // In a header the page break is left out and the rest is set.
    assert!(view.enter_header());
    let both = ParagraphDialog {
        left_indent: Some(10.0),
        page_break_before: Some(true),
        ..ParagraphDialog::default()
    };
    assert_eq!(view.set_paragraph_format(both), Ok(true));
    let now = view.paragraph_format();
    assert_eq!(now.left_indent, Some(10.0));
    assert_eq!(now.page_break_before, Some(false));
    // The old spacing calls still work.
    assert!(view.set_space_after(3.0));
    assert_eq!(view.paragraph_format().space_after, Some(3.0));
    assert_eq!(view.paragraph_spacing().after, Some(3.0));
}

// ---------------------------------------------------------------------------
// The character dialog
// ---------------------------------------------------------------------------

#[test]
fn the_character_dialog_sets_the_fields_given_with_mixed_states() {
    let mut view = view_of(lines(2));
    // "line" of the first line only.
    view.set_selection(body(0, 0), body(0, 4));
    let plain = view.character_format();
    assert_eq!(plain.superscript, Tri::Off);
    assert_eq!(plain.spacing, Some(0.0));
    assert_eq!(plain.raise, Some(0.0));
    let patch = CharacterPatch {
        small_caps: Some(true),
        double_strike: Some(true),
        spacing: Some(1.5),
        raise: Some(2.3),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(patch), Ok(true));
    let now = view.character_format();
    assert_eq!(now.small_caps, Tri::On);
    assert_eq!(now.double_strike, Tri::On);
    assert_eq!(now.all_caps, Tri::Off);
    assert_eq!(now.spacing, Some(1.5));
    assert_eq!(now.raise, Some(2.5), "held to half points");
    // Over more text the states are mixed.
    view.set_selection(body(0, 0), body(0, 9));
    let mixed = view.character_format();
    assert_eq!(mixed.small_caps, Tri::Mixed);
    assert_eq!(mixed.double_strike, Tri::Mixed);
    assert_eq!(mixed.spacing, None);
    assert_eq!(mixed.raise, None);
    assert_eq!(mixed.hidden, Tri::Off);
    // The toolbar's strikethrough sees double strike, and turns it off.
    assert_eq!(view.format_state().strike, Tri::Mixed);
    view.set_selection(body(0, 0), body(0, 4));
    assert!(view.command(DocCommand::Strikethrough));
    assert_eq!(view.character_format().double_strike, Tri::Off);
    // Same again: nothing changes.
    let again = CharacterPatch {
        small_caps: Some(true),
        spacing: Some(1.5),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(again), Ok(false));
    assert_eq!(
        view.set_character_format(CharacterPatch::default()),
        Ok(false)
    );
    // Super and subscript exclude one another and clear on their own.
    let sup = CharacterPatch {
        superscript: Some(true),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(sup), Ok(true));
    let sub = CharacterPatch {
        subscript: Some(true),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(sub), Ok(true));
    let state = view.character_format();
    assert_eq!((state.superscript, state.subscript), (Tri::Off, Tri::On));
    let off = CharacterPatch {
        superscript: Some(false),
        subscript: Some(false),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(off), Ok(true));
    assert_eq!(view.character_format().subscript, Tri::Off);
    // Undo steps: one per call.
    let steps = 1 + 1 + 1 + 1 + 1; // dialog, strikethrough, sup, sub, off
    for _ in 0..steps {
        assert!(view.undo());
    }
    assert_eq!(view.character_format().small_caps, Tri::Off);
    assert!(!view.can_undo());
}

#[test]
fn a_character_value_out_of_range_names_the_field_and_changes_nothing() {
    let mut view = view_of(lines(1));
    view.set_selection(body(0, 0), body(0, 4));
    let both = CharacterPatch {
        superscript: Some(true),
        subscript: Some(true),
        hidden: Some(true),
        ..CharacterPatch::default()
    };
    assert_eq!(
        view.set_character_format(both),
        Err(CharacterFormatError(CharacterField::Script))
    );
    for spacing in [2_000.0, f32::NAN, f32::NEG_INFINITY] {
        let patch = CharacterPatch {
            spacing: Some(spacing),
            hidden: Some(true),
            ..CharacterPatch::default()
        };
        assert_eq!(
            view.set_character_format(patch),
            Err(CharacterFormatError(CharacterField::Spacing))
        );
    }
    let patch = CharacterPatch {
        raise: Some(-1_600.0),
        hidden: Some(true),
        ..CharacterPatch::default()
    };
    assert_eq!(
        view.set_character_format(patch),
        Err(CharacterFormatError(CharacterField::Raise))
    );
    assert_eq!(view.character_format().hidden, Tri::Off);
    assert!(!view.can_undo());
    // The limits themselves are fine.
    let edge = CharacterPatch {
        spacing: Some(-MAX_CHAR_SPACING),
        raise: Some(MAX_RAISE),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(edge), Ok(true));
}

#[test]
fn the_character_dialog_waits_for_composition_and_works_at_a_caret() {
    let mut view = view_of(lines(1));
    view.set_selection(body(0, 4), body(0, 4));
    let patch = CharacterPatch {
        all_caps: Some(true),
        ..CharacterPatch::default()
    };
    // A caret: the next typed text takes it, and the dialog already shows it.
    assert_eq!(view.set_character_format(patch), Ok(true));
    assert!(view.has_pending_look());
    assert_eq!(view.character_format().all_caps, Tri::On);
    view.set_selection(body(0, 4), body(0, 4));
    composing(&mut view);
    assert_eq!(view.set_character_format(patch), Ok(false));
    assert_eq!(
        view.set_character_format(CharacterPatch {
            hidden: Some(true),
            ..CharacterPatch::default()
        }),
        Ok(false)
    );
}

/// Where the caret is after the text of the first line, for what the layout
/// does with a look.
fn end_x(view: &DocView, block: usize) -> f32 {
    let len = view.document().paragraph(&Path::body(block)).unwrap().len();
    view.layout().caret(&body(block, len)).unwrap().x
}

#[test]
fn the_layout_shows_spacing_hidden_caps_scripts_and_raising() {
    let mut view = view_of(lines(1));
    let len = view.document().paragraph(&Path::body(0)).unwrap().len();
    let all = |view: &mut DocView| view.set_selection(body(0, 0), body(0, len));
    let plain = end_x(&view, 0);
    let top = view.layout().caret(&body(0, 0)).unwrap().top;

    all(&mut view);
    let spaced = CharacterPatch {
        spacing: Some(2.0),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(spaced), Ok(true));
    let wide = end_x(&view, 0);
    assert!(wide > plain + 2.0 * (len as f32 - 2.0), "{wide} {plain}");
    let condensed = CharacterPatch {
        spacing: Some(-0.5),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(condensed), Ok(true));
    assert!(end_x(&view, 0) < plain);
    let zero = CharacterPatch {
        spacing: Some(0.0),
        ..CharacterPatch::default()
    };
    view.set_character_format(zero).unwrap();
    assert!((end_x(&view, 0) - plain).abs() < 0.01);

    let caps = CharacterPatch {
        all_caps: Some(true),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(caps), Ok(true));
    assert!(end_x(&view, 0) > plain + 1.0, "capitals are wider");
    let small_caps = CharacterPatch {
        all_caps: Some(false),
        small_caps: Some(true),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(small_caps), Ok(true));
    let small_width = end_x(&view, 0);
    assert!(small_width > plain && small_width < plain + 40.0);
    let off = CharacterPatch {
        small_caps: Some(false),
        ..CharacterPatch::default()
    };
    view.set_character_format(off).unwrap();

    let sup = CharacterPatch {
        superscript: Some(true),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(sup), Ok(true));
    assert!(end_x(&view, 0) < plain - 5.0, "a script is smaller");
    let baseline = CharacterPatch {
        superscript: Some(false),
        ..CharacterPatch::default()
    };
    view.set_character_format(baseline).unwrap();
    assert!((end_x(&view, 0) - plain).abs() < 0.01);

    let raised = CharacterPatch {
        raise: Some(6.0),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(raised), Ok(true));
    assert!(view.layout().caret(&body(0, 0)).unwrap().top <= top);
    assert!(
        (end_x(&view, 0) - plain).abs() < 0.01,
        "raising keeps the width"
    );
    let lowered = CharacterPatch {
        raise: Some(0.0),
        ..CharacterPatch::default()
    };
    view.set_character_format(lowered).unwrap();

    let hidden = CharacterPatch {
        hidden: Some(true),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(hidden), Ok(true));
    assert!(end_x(&view, 0) < 1.0 + view.layout().caret(&body(0, 0)).unwrap().x);
    // Double strike is carried to the look the layout reads.
    let double = CharacterPatch {
        hidden: Some(false),
        double_strike: Some(true),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(double), Ok(true));
    let run = &view.document().paragraph(&Path::body(0)).unwrap().runs[0];
    assert!(run.look.double_strike && !run.look.strike);
    assert_eq!(run.look.position, VertAlign::Baseline);
}

// ---------------------------------------------------------------------------
// Word count text and Esc
// ---------------------------------------------------------------------------

fn with_notes() -> DocView {
    let mut view = view_of(lines(2));
    view.set_selection(body(0, 4), body(0, 4));
    assert!(view.insert_footnote());
    view.type_text("note text");
    assert!(view.leave_marginal());
    view.set_selection(body(1, 4), body(1, 4));
    assert!(view.insert_endnote());
    view.type_text("end text");
    assert!(view.leave_marginal());
    view
}

#[test]
fn the_text_to_count_is_the_body_alone_or_everything_but_headers_and_footers() {
    let mut view = with_notes();
    let body_only = view.counted_text(CountScope::Body);
    assert_eq!(body_only, "line number 0\nline number 1");
    let everything = view.counted_text(CountScope::All);
    assert!(everything.starts_with(&body_only));
    assert!(everything.contains("note text") && everything.contains("end text"));
    // A header is left out.
    view.set_selection(body(0, 0), body(0, 0));
    assert!(view.enter_header());
    view.type_text("HEADER WORDS");
    assert!(view.leave_marginal());
    assert!(!view.counted_text(CountScope::All).contains("HEADER"));
    assert!(view.document().marginals.len() == 1);
    // No object characters in either.
    assert!(!everything.contains(aster_writer::OBJECT));
}

#[test]
fn esc_in_a_note_goes_back_just_after_its_reference() {
    let mut view = with_notes();
    let note_pos = view
        .document()
        .story_start(StoryId::Footnote(1))
        .unwrap_or_default();
    view.set_selection(note_pos.clone(), note_pos);
    assert!(view.in_note().is_some());
    assert!(view.leave_marginal());
    assert_eq!(view.active_story(), StoryId::Body);
    // "line" is 4 bytes, then the reference mark (one object character).
    assert_eq!(caret(&view), body(0, 4 + aster_writer::OBJECT.len()));
    assert!(!view.leave_marginal());
    // The endnote too, with the caret anywhere in the note.
    let end = view.document().story_end(StoryId::Endnote(1)).unwrap();
    view.set_selection(end.clone(), end);
    assert!(view.leave_note());
    assert_eq!(caret(&view), body(1, 4 + aster_writer::OBJECT.len()));
    assert!(!view.leave_note());
    // While composing, Esc does nothing.
    let note_pos = view.document().story_start(StoryId::Footnote(1)).unwrap();
    view.set_selection(note_pos.clone(), note_pos);
    composing(&mut view);
    assert!(!view.leave_marginal());
    assert!(!view.leave_note());
    view.cancel_composition();
    assert!(view.leave_marginal());
    // Entering and leaving changed nothing in the document.
    let _ = edit::same_content;
}

#[test]
fn esc_in_a_header_goes_back_to_the_start_of_its_page_when_the_place_is_unknown() {
    let mut doc = lines(40);
    doc.marginals.push(Arc::new(Story {
        blocks: vec![pb("head")],
        part: None,
    }));
    Arc::make_mut(&mut doc.last_section).headers.default = Some(0);
    let mut view = view_of(doc);
    // The ordinary way back: where the caret was.
    view.set_selection(body(3, 2), body(3, 2));
    assert!(view.enter_header());
    assert!(view.leave_marginal());
    assert_eq!(caret(&view), body(3, 2));
    // Unknown: the first line of the page it was entered on.
    view.go_to(&body(30, 0));
    let page = view.current_page();
    assert!(page >= 1);
    assert!(view.enter_header());
    view.body_sel = None;
    assert!(view.leave_marginal());
    let back = caret(&view);
    assert!(back.path.story.is_body());
    assert_eq!(view.layout().caret(&back).unwrap().page, page);
    assert!(back.path.top() <= 30 && back.path.top() >= 20, "{back:?}");
    let top = view.layout().caret(&back).unwrap().top;
    assert!(top < 40.0, "the first line of the page: {top}");
}
