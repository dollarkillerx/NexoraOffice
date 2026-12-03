//! Table styles in the view, with a stand-in for what a reader knows of the
//! styles: the style "Fancy" shades the first row.

use std::sync::Arc;

use aster_writer::table_style::{
    CellSpot, Styled, TableLook, TableOwn, TableStyleSet, TableStyles,
};
use aster_writer::{
    Block, Cell, Document, Margins, ParaProps, Paragraph, Path, Pos, Row, Run, RunLook, Section,
    Story, Style, StyleKind, StyleSheet, Table, TableProps, Twips,
};

use super::*;
use crate::text_surface::ImeEvent;

#[derive(Debug)]
struct Fancy;

impl TableStyles for Fancy {
    fn default_style(&self) -> Option<Arc<str>> {
        Some(Arc::from("Plain"))
    }

    fn table_margins(&self, _: Option<&str>, _: &TableOwn) -> [Twips; 4] {
        TableProps::default().cell_margins
    }

    fn cell(
        &self,
        style: Option<&str>,
        look: TableLook,
        spot: &CellSpot,
        _: &TableOwn,
        margins: [Twips; 4],
    ) -> Styled {
        let header = style == Some("Fancy") && look.first_row && spot.row == 0;
        Styled {
            borders: [None; 4],
            shading: header.then_some([200, 0, 0, 255]),
            margins,
            layer: None,
        }
    }
}

fn style(id: &str, name: &str) -> Style {
    Style {
        id: id.into(),
        name: name.to_owned(),
        kind: StyleKind::Table,
        based_on: None,
        next: None,
        para: ParaProps::default(),
        run: RunLook::default(),
        hidden: false,
        quick: false,
        priority: 1,
        own_para: Default::default(),
        own_run: Default::default(),
    }
}

fn cell(text: &str) -> Cell {
    Cell {
        blocks: vec![Block::paragraph(Paragraph {
            runs: vec![Run::text(text, RunLook::default())],
            ..Paragraph::default()
        })],
        ..Cell::default()
    }
}

fn view(styled: bool) -> DocView {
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
        props: TableProps::default(),
        ..Table::default()
    };
    let mut sheet = StyleSheet::default();
    sheet.styles.push(style("Plain", "Plain"));
    sheet.styles.push(style("Fancy", "Fancy"));
    let mut view = DocView::new(Document {
        body: Story {
            blocks: vec![
                Block::Table(Arc::new(table)),
                Block::paragraph(Paragraph {
                    runs: vec![Run::text("after", RunLook::default())],
                    ..Paragraph::default()
                }),
            ],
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
        styles: Arc::new(sheet),
        table_styles: TableStyleSet(styled.then(|| Arc::new(Fancy) as Arc<dyn TableStyles>)),
        ..Document::default()
    });
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn in_cell(row: usize, cell: usize) -> Pos {
    Pos::new(Path::body(0).cell_block(row, cell, 0), 0)
}

fn header_shading(view: &DocView) -> Option<[u8; 4]> {
    view.document().body.blocks[0].as_table().unwrap().rows[0].cells[0].shading
}

#[test]
fn styles_are_offered_and_a_style_and_the_switches_are_set_in_one_undo_step_each() {
    let mut v = view(true);
    v.set_selection(in_cell(1, 1), in_cell(1, 1));
    assert!(v.can_style_table());
    assert_eq!(
        v.table_styles(),
        [
            ("Plain".to_owned(), "Plain".to_owned()),
            ("Fancy".to_owned(), "Fancy".to_owned())
        ]
    );
    let state = v.table_style_state().unwrap();
    assert_eq!(state.style, None);
    assert_eq!(state.effective.as_deref(), Some("Plain"));
    assert!(state.look.first_row);
    assert_eq!(v.set_table_style(Some("Fancy")), Ok(true));
    assert_eq!(v.set_table_style(Some("Fancy")), Ok(false));
    assert_eq!(header_shading(&v), Some([200, 0, 0, 255]));
    let off = TableLookChange {
        first_row: Some(false),
        ..TableLookChange::default()
    };
    assert_eq!(v.set_table_look(&off), Ok(true));
    assert_eq!(v.set_table_look(&off), Ok(false));
    assert_eq!(header_shading(&v), None);
    assert!(!v.table_style_state().unwrap().look.first_row);
    // One step each.
    assert!(v.undo());
    assert_eq!(header_shading(&v), Some([200, 0, 0, 255]));
    assert!(v.undo());
    assert_eq!(header_shading(&v), None);
    assert_eq!(v.table_style_state().unwrap().style, None);
}

#[test]
fn errors_and_refusals() {
    let mut v = view(true);
    // The caret is outside the table.
    v.set_selection(Pos::new(Path::body(1), 0), Pos::new(Path::body(1), 0));
    assert!(!v.can_style_table());
    assert!(v.table_style_state().is_none());
    assert_eq!(
        v.set_table_style(Some("Fancy")),
        Err(TableStyleError::NotInTable)
    );
    assert_eq!(
        v.set_table_look(&TableLookChange::default()),
        Err(TableStyleError::NotInTable)
    );
    v.set_selection(in_cell(0, 0), in_cell(0, 0));
    assert_eq!(
        v.set_table_style(Some("Nope")),
        Err(TableStyleError::UnknownStyle)
    );
    // A paragraph style is no table style.
    // Composing refuses.
    v.ime(ImeEvent::Preedit {
        text: "ni".to_owned(),
        cursor: Some((2, 2)),
    });
    assert!(!v.can_style_table());
    assert_eq!(v.set_table_style(Some("Fancy")), Ok(false));
    assert_eq!(
        v.set_table_look(&TableLookChange {
            last_row: Some(true),
            ..TableLookChange::default()
        }),
        Ok(false)
    );
    // A document without table styles: nothing is offered.
    let mut plain = view(false);
    plain.set_selection(in_cell(0, 0), in_cell(0, 0));
    assert!(!plain.can_style_table());
    assert!(plain.table_styles().is_empty());
    assert_eq!(
        plain.set_table_style(Some("Fancy")),
        Err(TableStyleError::UnknownStyle)
    );
    assert_eq!(
        plain.set_table_look(&TableLookChange::default()),
        Err(TableStyleError::UnknownStyle)
    );
}
