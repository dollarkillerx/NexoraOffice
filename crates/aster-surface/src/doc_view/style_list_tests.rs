//! Styles, list kinds and numbering, tab stops and clear formatting in the
//! view.

use std::sync::Arc;

use aster_writer::{
    Block, Document, Margins, ParaFields, ParaProps, Paragraph, Path, Pos, Run, RunFields, RunLook,
    Section, Story, Style, StyleKind, StyleSheet,
};

use super::*;
use crate::text_surface::ImeEvent;

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn body_look() -> RunLook {
    RunLook {
        size: 11.0,
        ..RunLook::default()
    }
}

fn styles() -> Arc<StyleSheet> {
    let normal = Style {
        id: "Normal".into(),
        name: "Normal".to_owned(),
        kind: StyleKind::Paragraph,
        based_on: None,
        next: None,
        para: ParaProps {
            style: Some("Normal".into()),
            ..ParaProps::default()
        },
        run: look(),
        hidden: false,
        quick: true,
        priority: 0,
        own_para: ParaFields::NONE,
        own_run: RunFields::NONE,
    };
    let body = Style {
        id: "Body".into(),
        name: "Body Text".to_owned(),
        based_on: Some("Normal".into()),
        para: ParaProps {
            style: Some("Body".into()),
            space_after: 100,
            ..ParaProps::default()
        },
        run: body_look(),
        own_para: ParaFields::AFTER,
        own_run: RunFields::SIZE,
        ..normal.clone()
    };
    Arc::new(StyleSheet {
        styles: vec![normal, body],
        default_para: ParaProps::default(),
        default_run: look(),
        default_style: Some("Normal".into()),
        edits: Vec::new(),
        links: Vec::new(),
    })
}

fn para(text: &str, style: &str) -> Block {
    let (props, base) = match style {
        "Body" => (
            ParaProps {
                style: Some("Body".into()),
                space_after: 100,
                ..ParaProps::default()
            },
            body_look(),
        ),
        _ => (ParaProps::default(), look()),
    };
    Block::paragraph(Paragraph {
        runs: vec![Run::text(text, base.clone())],
        props,
        base: base.clone(),
        mark: base,
        ..Paragraph::default()
    })
}

fn section() -> Arc<Section> {
    Arc::new(Section {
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
    })
}

fn view_with(blocks: Vec<Block>) -> DocView {
    let mut view = DocView::new(Document {
        body: Story { blocks, part: None },
        last_section: section(),
        styles: styles(),
        ..Document::default()
    });
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view.set_reviewer("Rae Reviewer", "RR");
    view
}

fn pos(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn composing(view: &mut DocView) {
    view.ime(ImeEvent::Preedit {
        text: "ni".to_owned(),
        cursor: Some((2, 2)),
    });
}

fn paragraph(view: &DocView, i: usize) -> &Paragraph {
    view.document().body.blocks[i].as_paragraph().unwrap()
}

#[test]
fn a_style_is_read_changed_and_undone() {
    let mut view = view_with(vec![para("one", "Body"), para("two", "Normal")]);
    view.set_selection(pos(1, 0), pos(1, 0));
    let f = view.style_format("Body").unwrap();
    assert_eq!(
        (f.size, f.space_after, f.name.as_str()),
        (11.0, 5.0, "Body Text")
    );
    assert!(view.style_format("Nope").is_none());

    let change = StyleChange {
        size: Some(14.0),
        space_after: Some(8.0),
        bold: Some(true),
        ..StyleChange::default()
    };
    assert_eq!(view.modify_style("Body", &change), Ok(true));
    assert_eq!(view.modify_style("Body", &change), Ok(false));
    assert_eq!(paragraph(&view, 0).base.size, 14.0);
    assert_eq!(paragraph(&view, 0).props.space_after, 160);
    assert!(paragraph(&view, 0).runs[0].look.bold);
    assert_eq!(paragraph(&view, 1).base.size, 10.0);
    // The selection is where it was.
    assert_eq!(view.caret(), Some(&pos(1, 0)));
    assert!(view.undo());
    assert_eq!(paragraph(&view, 0).base.size, 11.0);
    assert_eq!(view.style_format("Body").unwrap().size, 11.0);
    assert!(view.redo());
    assert_eq!(view.style_format("Body").unwrap().size, 14.0);

    // Bad values and unknown styles change nothing.
    let before = view.document().clone();
    let bad = StyleChange {
        size: Some(5000.0),
        ..StyleChange::default()
    };
    assert_eq!(
        view.modify_style("Body", &bad),
        Err(StyleError::BadValue(StyleField::Size))
    );
    assert_eq!(
        view.modify_style("Nope", &StyleChange::default()),
        Err(StyleError::UnknownStyle)
    );
    assert_eq!(view.document(), &before);
}

#[test]
fn style_changes_are_not_recorded_while_tracking() {
    let mut view = view_with(vec![para("one", "Body")]);
    view.set_tracking(true);
    let change = StyleChange {
        size: Some(14.0),
        ..StyleChange::default()
    };
    assert_eq!(view.modify_style("Body", &change), Ok(true));
    assert!(!paragraph(&view, 0).changes.formatting);
    assert!(view.add_style("Tracked", None, true).is_ok());
    assert!(!paragraph(&view, 0).changes.formatting);
}

#[test]
fn a_style_is_made_from_the_caret_and_updated_from_it() {
    let mut view = view_with(vec![para("one", "Normal"), para("two", "Body")]);
    view.set_selection(pos(0, 1), pos(0, 1));
    assert!(view.document().styles.get("Mine").is_none());
    assert_eq!(
        view.add_style("Body text", None, false),
        Err(StyleError::NameTaken)
    );
    assert_eq!(view.add_style("", None, false), Err(StyleError::EmptyName));
    let id = view.add_style("Mine", None, true).unwrap();
    assert_eq!(id, "Mine");
    assert_eq!(paragraph(&view, 0).props.style.as_deref(), Some("Mine"));
    assert!(view.undo());
    assert!(view.document().styles.get("Mine").is_none());
    assert_eq!(paragraph(&view, 0).props.style, None);

    // Align the second paragraph by hand and update its style to match.
    view.set_selection(pos(1, 0), pos(1, 0));
    assert!(view.command(DocCommand::Align(Align::Center)));
    assert_eq!(view.update_style_from_selection("Body"), Ok(true));
    assert_eq!(view.update_style_from_selection("Body"), Ok(false));
    assert_eq!(view.style_format("Body").unwrap().align, Align::Center);
    assert_eq!(
        view.update_style_from_selection("Nope"),
        Err(StyleError::UnknownStyle)
    );
}

#[test]
fn nothing_changes_while_an_input_method_composes() {
    let mut view = view_with(vec![para("one", "Body")]);
    view.set_selection(pos(0, 0), pos(0, 3));
    composing(&mut view);
    let before = view.document().clone();
    let change = StyleChange {
        size: Some(14.0),
        ..StyleChange::default()
    };
    assert_eq!(view.modify_style("Body", &change), Ok(false));
    assert!(view.add_style("X", None, true).is_err());
    assert_eq!(view.update_style_from_selection("Body"), Ok(false));
    assert!(!view.set_list_kind(ListKind::Number));
    assert!(!view.restart_numbering());
    assert!(!view.continue_numbering());
    assert!(!view.set_number_value(3));
    assert_eq!(view.set_tab_stops(&[]), Ok(false));
    assert_eq!(view.set_default_tab(18.0), Ok(false));
    assert!(!view.clear_formatting());
    assert!(!view.can_edit_styles());
    assert_eq!(view.numbering_state(), NumberingState::default());
    assert_eq!(view.document(), &before);
}

#[test]
fn list_kinds_and_numbering_continuity() {
    let mut view = view_with(
        (0..4)
            .map(|i| para(&format!("item {i}"), "Normal"))
            .collect(),
    );
    view.set_selection(pos(0, 0), pos(3, 0));
    assert_eq!(view.list_kind(), None);
    assert!(view.set_list_kind(ListKind::UpperRoman));
    assert!(!view.set_list_kind(ListKind::UpperRoman));
    assert_eq!(view.list_kind(), Some(ListKind::UpperRoman));
    let label =
        |view: &DocView, i: usize| paragraph(view, i).label.as_ref().map(|l| l.text.clone());
    assert_eq!(label(&view, 3).as_deref(), Some("IV."));
    assert!(view.undo());
    assert_eq!(view.list_kind(), None);
    assert!(view.redo());

    view.set_selection(pos(2, 0), pos(2, 0));
    let state = view.numbering_state();
    assert_eq!(state.number, Some(3));
    assert!(state.can_restart && state.can_set_value && !state.can_continue);
    assert!(view.restart_numbering());
    assert_eq!(label(&view, 2).as_deref(), Some("I."));
    assert_eq!(label(&view, 3).as_deref(), Some("II."));
    assert!(view.numbering_state().can_continue);
    assert!(view.continue_numbering());
    assert_eq!(label(&view, 3).as_deref(), Some("IV."));
    assert!(view.set_number_value(7));
    assert_eq!(label(&view, 2).as_deref(), Some("VII."));
    assert!(!view.set_number_value(0));
    // A paragraph outside lists has nothing to restart.
    let mut plain = view_with(vec![para("x", "Normal")]);
    plain.set_selection(pos(0, 0), pos(0, 0));
    assert_eq!(plain.numbering_state(), NumberingState::default());
    assert!(!plain.restart_numbering());
}

#[test]
fn tab_stops_are_read_set_and_recorded() {
    let mut view = view_with(vec![para("one", "Normal"), para("two", "Normal")]);
    view.set_selection(pos(0, 0), pos(1, 0));
    assert_eq!(view.tab_stops(), Some(Vec::new()));
    let stops = [
        TabStopDialog {
            position: 100.0,
            align: aster_writer::TabAlign::Right,
            leader: aster_writer::TabLeader::Dots,
        },
        TabStopDialog {
            position: 36.0,
            align: aster_writer::TabAlign::Left,
            leader: aster_writer::TabLeader::None,
        },
    ];
    assert_eq!(view.set_tab_stops(&stops), Ok(true));
    assert_eq!(view.set_tab_stops(&stops), Ok(false));
    let got = view.tab_stops().unwrap();
    assert_eq!(got[0].position, 36.0);
    assert_eq!(got[1].position, 100.0);
    assert_eq!(paragraph(&view, 1).props.tabs.len(), 2);
    assert!(view.undo());
    assert!(paragraph(&view, 1).props.tabs.is_empty());
    assert!(view.redo());
    // Different paragraphs: no common list.
    view.set_selection(pos(0, 0), pos(0, 0));
    assert_eq!(view.set_tab_stops(&stops[..1]), Ok(true));
    view.set_selection(pos(0, 0), pos(1, 0));
    assert_eq!(view.tab_stops(), None);

    let too_close = [
        stops[1],
        TabStopDialog {
            position: 36.5,
            ..stops[1]
        },
    ];
    assert_eq!(view.set_tab_stops(&too_close), Err(TabError::TooClose));
    let far = [TabStopDialog {
        position: 2000.0,
        ..stops[1]
    }];
    assert_eq!(view.set_tab_stops(&far), Err(TabError::PositionOutOfRange));
    let nan = [TabStopDialog {
        position: f32::NAN,
        ..stops[1]
    }];
    assert_eq!(view.set_tab_stops(&nan), Err(TabError::PositionOutOfRange));

    // With tracking on the change is a recorded formatting change.
    let mut tracked = view_with(vec![para("one", "Normal")]);
    tracked.set_tracking(true);
    tracked.set_selection(pos(0, 0), pos(0, 0));
    assert_eq!(tracked.set_tab_stops(&stops), Ok(true));
    assert!(paragraph(&tracked, 0).changes.formatting);
}

#[test]
fn the_default_tab_is_set_in_points() {
    let mut view = view_with(vec![para("one", "Normal")]);
    assert_eq!(view.default_tab(), 36.0);
    assert_eq!(view.set_default_tab(0.0), Err(TabError::DefaultOutOfRange));
    assert_eq!(
        view.set_default_tab(2000.0),
        Err(TabError::DefaultOutOfRange)
    );
    assert_eq!(
        view.set_default_tab(f32::NAN),
        Err(TabError::DefaultOutOfRange)
    );
    assert_eq!(view.set_default_tab(18.0), Ok(true));
    assert_eq!(view.set_default_tab(18.0), Ok(false));
    assert_eq!(view.default_tab(), 18.0);
    assert!(view.undo());
    assert_eq!(view.default_tab(), 36.0);
}

#[test]
fn tab_stops_and_the_default_distance_set_together_are_one_undo_step() {
    let mut view = view_with(vec![para("one", "Normal")]);
    let stop = TabStopDialog {
        position: 72.0,
        align: aster_writer::TabAlign::Left,
        leader: aster_writer::TabLeader::None,
    };
    // A bad default distance changes nothing, the stops included.
    assert_eq!(
        view.set_tabs(Some(&[stop]), Some(0.0)),
        Err(TabError::DefaultOutOfRange)
    );
    assert_eq!(view.tab_stops(), Some(Vec::new()));
    assert_eq!(view.set_tabs(Some(&[stop]), Some(18.0)), Ok(true));
    assert_eq!(view.tab_stops(), Some(vec![stop]));
    assert_eq!(view.default_tab(), 18.0);
    assert_eq!(view.set_tabs(Some(&[stop]), Some(18.0)), Ok(false));
    assert_eq!(view.set_tabs(None, None), Ok(false));
    assert!(view.undo());
    assert_eq!(view.tab_stops(), Some(Vec::new()));
    assert_eq!(view.default_tab(), 36.0);
    assert!(!view.undo());
}

#[test]
fn formatting_is_cleared_from_a_selection_a_word_and_what_is_pending() {
    let mut view = view_with(vec![para("one two three", "Body")]);
    view.set_selection(pos(0, 0), pos(0, 13));
    assert!(view.command(DocCommand::Bold));
    view.set_selection(pos(0, 0), pos(0, 0));
    assert!(view.command(DocCommand::Align(Align::Center)));
    // The caret in a word: that word goes plain.
    view.set_selection(pos(0, 5), pos(0, 5));
    assert!(view.clear_formatting());
    let runs: Vec<(String, bool)> = paragraph(&view, 0)
        .runs
        .iter()
        .map(|r| (r.text.clone(), r.look.bold))
        .collect();
    assert_eq!(
        runs,
        vec![
            ("one ".to_owned(), true),
            ("two".to_owned(), false),
            (" three".to_owned(), true)
        ]
    );
    assert_eq!(paragraph(&view, 0).props.align, Align::Center);
    assert!(view.undo());
    assert!(paragraph(&view, 0).runs.iter().all(|r| r.look.bold));
    // What waits for typed text goes with it.
    view.set_selection(pos(0, 4), pos(0, 4));
    assert!(view.command(DocCommand::Italic));
    assert!(view.has_pending_look());
    assert!(view.clear_formatting());
    assert!(!view.has_pending_look());
    // The whole paragraph: the paragraph formatting goes as well.
    view.set_selection(pos(0, 0), pos(0, 13));
    assert!(view.clear_formatting());
    assert_eq!(paragraph(&view, 0).props.align, Align::Left);
    assert!(paragraph(&view, 0).runs.iter().all(|r| !r.look.bold));
    assert_eq!(paragraph(&view, 0).props.style.as_deref(), Some("Body"));
    assert!(!view.clear_formatting());

    // While tracking, clearing is recorded as a formatting change.
    let mut tracked = view_with(vec![para("one two", "Normal")]);
    tracked.set_selection(pos(0, 0), pos(0, 7));
    assert!(tracked.command(DocCommand::Bold));
    tracked.set_tracking(true);
    assert!(tracked.clear_formatting());
    assert!(
        paragraph(&tracked, 0).changes.formatting
            || paragraph(&tracked, 0).runs.iter().any(|r| r.was.is_some())
    );
}

#[test]
fn list_and_numbering_changes_while_tracking_reject_to_the_old_list_and_accept_keeps_them() {
    let blocks = || -> Vec<Block> {
        (0..4)
            .map(|i| para(&format!("item {i}"), "Normal"))
            .collect()
    };
    let mut view = view_with(blocks());
    // Items 0 and 1 are a list from the start, made before tracking.
    view.set_selection(pos(0, 0), pos(1, 0));
    assert!(view.set_list_kind(ListKind::Number));
    let start: Vec<_> = (0..4)
        .map(|i| {
            (
                paragraph(&view, i).props.list,
                paragraph(&view, i).label.clone(),
            )
        })
        .collect();
    assert!(view.set_tracking(true));
    view.set_selection(pos(0, 0), pos(3, 0));
    assert!(view.set_list_kind(ListKind::UpperRoman));
    view.set_selection(pos(2, 0), pos(2, 0));
    assert!(view.restart_numbering());
    assert!(view.set_number_value(5));
    assert!(view.has_tracked_changes());
    let labels = |view: &DocView| -> Vec<Option<String>> {
        (0..4)
            .map(|i| paragraph(view, i).label.as_ref().map(|l| l.text.clone()))
            .collect()
    };
    assert_eq!(labels(&view)[2].as_deref(), Some("V."));
    // Accept keeps the new numbers.
    assert!(view.accept_all_changes());
    assert!(!view.has_tracked_changes());
    assert_eq!(labels(&view)[2].as_deref(), Some("V."));
    assert!(view.undo());
    assert!(view.has_tracked_changes());
    // Reject gives the old list and the old numbers back.
    assert!(view.reject_all_changes());
    assert!(!view.has_tracked_changes());
    let back: Vec<_> = (0..4)
        .map(|i| {
            (
                paragraph(&view, i).props.list,
                paragraph(&view, i).label.clone(),
            )
        })
        .collect();
    assert_eq!(back, start);
    // The numbering the edit may have made stays and is sound: every list
    // a paragraph names is there.
    let numbering = &view.document().numbering;
    for i in 0..4 {
        if let Some(list) = &paragraph(&view, i).props.list {
            assert!(numbering.lists.iter().any(|l| l.id == list.list));
        }
    }
}
