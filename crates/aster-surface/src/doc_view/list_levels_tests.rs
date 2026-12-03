//! Multilevel lists in the view.

use std::sync::Arc;

use aster_writer::{
    Block, Document, Margins, ParaProps, Paragraph, Path, Pos, Run, RunLook, Section, Story,
    StyleSheet,
};

use super::*;
use crate::text_surface::ImeEvent;

fn para(text: &str) -> Block {
    Block::paragraph(Paragraph {
        runs: vec![Run::text(text, RunLook::default())],
        props: ParaProps::default(),
        ..Paragraph::default()
    })
}

fn view_with(blocks: Vec<Block>) -> DocView {
    let mut view = DocView::new(Document {
        body: Story { blocks, part: None },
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
        styles: Arc::new(StyleSheet::default()),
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

fn labels(view: &DocView) -> Vec<String> {
    view.document()
        .body
        .blocks
        .iter()
        .map(|b| {
            b.as_paragraph()
                .and_then(|p| p.label.as_ref())
                .map(|l| l.text.clone())
                .unwrap_or_default()
        })
        .collect()
}

fn legal() -> DocView {
    let mut view = view_with(vec![para("one"), para("two"), para("three")]);
    view.set_selection(pos(0, 0), pos(2, 0));
    assert_eq!(
        view.apply_multilevel_preset(MultilevelPreset::Legal),
        Ok(true)
    );
    view
}

#[test]
fn a_preset_is_applied_and_levels_move_with_the_commands_and_the_tab_key() {
    let mut view = legal();
    assert_eq!(labels(&view), ["1", "2", "3"]);
    view.set_selection(pos(1, 0), pos(1, 0));
    assert!(view.can_change_list_level(1));
    assert!(!view.can_change_list_level(-1));
    assert!(view.change_list_level(1));
    assert_eq!(labels(&view), ["1", "1.1", "2"]);
    // Tab at the start of the item does the same, Shift+Tab undoes it.
    view.set_selection(pos(2, 0), pos(2, 0));
    assert!(view.tab(false));
    assert_eq!(labels(&view), ["1", "1.1", "1.2"]);
    assert!(view.tab(true));
    assert_eq!(labels(&view), ["1", "1.1", "2"]);
    // A Tab elsewhere in the text stays a tab.
    view.set_selection(pos(2, 2), pos(2, 2));
    assert!(view.tab(false));
    assert!(
        view.document().body.blocks[2]
            .as_paragraph()
            .unwrap()
            .text()
            .contains('\t')
    );
    assert_eq!(labels(&view), ["1", "1.1", "2"]);
}

#[test]
fn a_level_is_read_edited_and_refused_with_errors() {
    let mut view = legal();
    view.set_selection(pos(1, 0), pos(1, 0));
    assert!(view.change_list_level(1));
    let levels = view.list_levels().unwrap();
    assert_eq!(levels.len(), LEVELS);
    assert_eq!(levels[1].sample, "1.1");
    assert_eq!(levels[1].text_indent, 28.8);
    let change = LevelChange {
        text: Some("%1-%2".to_owned()),
        text_indent: Some(40.0),
        number_position: Some(10.0),
        ..LevelChange::default()
    };
    assert_eq!(view.set_list_level(1, &change), Ok(true));
    assert_eq!(labels(&view)[1], "1-1");
    let levels = view.list_levels().unwrap();
    assert_eq!(
        (levels[1].number_position, levels[1].text_indent),
        (10.0, 40.0)
    );
    assert_eq!(view.set_list_level(1, &change), Ok(false));
    // Errors.
    assert_eq!(
        view.set_list_level(
            1,
            &LevelChange {
                text: Some("%3".to_owned()),
                ..LevelChange::default()
            }
        ),
        Err(ListLevelError::BadPattern)
    );
    assert_eq!(
        view.set_list_level(
            9,
            &LevelChange {
                start: Some(1),
                ..LevelChange::default()
            }
        ),
        Err(ListLevelError::LevelOutOfRange)
    );
    assert_eq!(
        view.set_list_level(
            1,
            &LevelChange {
                text_indent: Some(f32::NAN),
                ..LevelChange::default()
            }
        ),
        Err(ListLevelError::PositionOutOfRange)
    );
    assert_eq!(
        view.set_list_level(
            1,
            &LevelChange {
                start: Some(40_000),
                ..LevelChange::default()
            }
        ),
        Err(ListLevelError::StartOutOfRange)
    );
    // One step of undo for the edit.
    assert!(view.undo());
    assert_eq!(labels(&view)[1], "1.1");
    // No item at the caret.
    let mut plain = view_with(vec![para("x")]);
    assert!(plain.list_levels().is_none());
    assert_eq!(
        plain.set_list_level(0, &LevelChange::default()),
        Err(ListLevelError::NotInList)
    );
}

#[test]
fn list_commands_refuse_while_composing_and_presets_are_tracked() {
    let mut view = legal();
    view.set_selection(pos(1, 0), pos(1, 0));
    view.ime(ImeEvent::Preedit {
        text: "ni".to_owned(),
        cursor: Some((2, 2)),
    });
    assert!(!view.can_change_list_level(1));
    assert!(!view.change_list_level(1));
    assert_eq!(
        view.apply_multilevel_preset(MultilevelPreset::Outline),
        Ok(false)
    );
    assert_eq!(
        view.set_list_level(
            0,
            &LevelChange {
                text: Some("%1)".to_owned()),
                ..LevelChange::default()
            }
        ),
        Ok(false)
    );
    // Tracking: a preset on a plain paragraph is a formatting change.
    let mut view = view_with(vec![para("one")]);
    view.set_tracking(true);
    view.set_selection(pos(0, 0), pos(0, 0));
    assert_eq!(
        view.apply_multilevel_preset(MultilevelPreset::Bullets),
        Ok(true)
    );
    assert!(
        view.document().body.blocks[0]
            .as_paragraph()
            .unwrap()
            .changes
            .formatting
    );
    // The chapter preset needs heading styles.
    assert_eq!(
        view.apply_multilevel_preset(MultilevelPreset::Chapter),
        Err(ListLevelError::NoHeadingStyles)
    );
}
