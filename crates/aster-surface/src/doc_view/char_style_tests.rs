//! Character styles and "based on" in the view.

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
    let other = Style {
        id: "Other".into(),
        name: "Other".to_owned(),
        para: ParaProps {
            style: Some("Other".into()),
            ..ParaProps::default()
        },
        run: RunLook {
            size: 12.0,
            ..look()
        },
        own_run: RunFields::SIZE,
        ..normal.clone()
    };
    let strong = Style {
        id: "Strong".into(),
        name: "Strong".to_owned(),
        kind: StyleKind::Character,
        para: ParaProps::default(),
        run: RunLook {
            bold: true,
            ..look()
        },
        own_run: RunFields::BOLD,
        ..normal.clone()
    };
    Arc::new(StyleSheet {
        styles: vec![normal, other, strong],
        default_para: ParaProps::default(),
        default_run: look(),
        default_style: Some("Normal".into()),
        edits: Vec::new(),
        links: Vec::new(),
    })
}

fn para(text: &str) -> Block {
    Block::paragraph(Paragraph {
        runs: vec![Run::text(text, look())],
        props: ParaProps::default(),
        base: look(),
        mark: look(),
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

fn paragraph(view: &DocView, i: usize) -> &Paragraph {
    view.document().body.blocks[i].as_paragraph().unwrap()
}

#[test]
fn a_character_style_is_applied_read_removed_and_undone() {
    let mut view = view_with(vec![para("hello world")]);
    assert_eq!(
        view.character_styles(),
        vec![("Strong".to_owned(), "Strong".to_owned())]
    );
    view.set_selection(pos(0, 0), pos(0, 5));
    assert_eq!(view.character_style(), None);
    assert!(view.can_apply_character_style());
    assert_eq!(view.apply_character_style(Some("Strong")), Ok(true));
    assert_eq!(view.character_style().as_deref(), Some("Strong"));
    assert!(paragraph(&view, 0).runs[0].look.bold);
    assert_eq!(view.apply_character_style(Some("Strong")), Ok(false));
    assert_eq!(view.apply_character_style(None), Ok(true));
    assert_eq!(view.character_style(), None);
    // Two steps of undo go back to the start.
    assert!(view.undo());
    assert!(paragraph(&view, 0).runs[0].look.bold);
    assert!(view.undo());
    assert!(!paragraph(&view, 0).runs[0].look.bold);
    assert_eq!(paragraph(&view, 0).runs.len(), 1);
}

#[test]
fn a_caret_applies_the_style_to_the_word_around_it() {
    let mut view = view_with(vec![para("hello world")]);
    view.set_selection(pos(0, 8), pos(0, 8));
    assert_eq!(view.apply_character_style(Some("Strong")), Ok(true));
    let runs = &paragraph(&view, 0).runs;
    assert_eq!(
        runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        ["hello ", "world"]
    );
    assert!(runs[1].look.bold && runs[1].style.is_some());
    // A caret in no word: nothing to style.
    let mut view = view_with(vec![para("a  b")]);
    view.set_selection(pos(0, 2), pos(0, 2));
    assert!(!view.can_apply_character_style());
    assert_eq!(view.apply_character_style(Some("Strong")), Ok(false));
}

#[test]
fn applying_a_style_is_a_tracked_formatting_change() {
    let mut view = view_with(vec![para("hello world")]);
    view.set_tracking(true);
    view.set_selection(pos(0, 0), pos(0, 5));
    assert_eq!(view.apply_character_style(Some("Strong")), Ok(true));
    assert!(paragraph(&view, 0).changes.formatting);
    assert!(paragraph(&view, 0).runs[0].was.is_some());
}

#[test]
fn character_style_commands_refuse_bad_ids_and_composing() {
    let mut view = view_with(vec![para("hello world")]);
    view.set_selection(pos(0, 0), pos(0, 5));
    assert_eq!(
        view.apply_character_style(Some("Nope")),
        Err(StyleError::UnknownStyle)
    );
    assert_eq!(
        view.apply_character_style(Some("Other")),
        Err(StyleError::NotCharacterStyle)
    );
    assert_eq!(
        view.modify_character_style("Other", &CharStyleChange::default()),
        Err(StyleError::NotCharacterStyle)
    );
    view.ime(ImeEvent::Preedit {
        text: "ni".to_owned(),
        cursor: Some((2, 2)),
    });
    assert!(!view.can_apply_character_style());
    assert_eq!(view.apply_character_style(Some("Strong")), Ok(false));
    let italic = CharStyleChange {
        italic: Some(true),
        ..CharStyleChange::default()
    };
    assert_eq!(view.modify_character_style("Strong", &italic), Ok(false));
    assert_eq!(
        view.add_character_style("New", None, false),
        Err(StyleError::NoParagraph)
    );
    assert_eq!(
        view.update_character_style_from_selection("Strong"),
        Ok(false)
    );
}

#[test]
fn a_character_style_is_edited_made_and_updated() {
    let mut view = view_with(vec![para("hello world")]);
    view.set_selection(pos(0, 0), pos(0, 5));
    view.apply_character_style(Some("Strong")).unwrap();
    let change = CharStyleChange {
        size: Some(14.0),
        italic: Some(true),
        ..CharStyleChange::default()
    };
    assert_eq!(view.modify_character_style("Strong", &change), Ok(true));
    let f = view.character_style_format("Strong").unwrap();
    assert!(f.bold && f.italic && f.size == 14.0);
    assert!(paragraph(&view, 0).runs[0].look.italic);
    assert_eq!(
        view.modify_character_style(
            "Strong",
            &CharStyleChange {
                size: Some(0.0),
                ..CharStyleChange::default()
            }
        ),
        Err(StyleError::BadValue(StyleField::Size))
    );
    assert!(view.undo());
    assert!(!view.character_style_format("Strong").unwrap().italic);
    // A new one from the formatting at the caret.
    view.set_selection(pos(0, 8), pos(0, 8));
    view.apply_character_style(Some("Strong")).unwrap();
    let id = view.add_character_style("Mine", None, true).unwrap();
    assert!(view.character_styles().iter().any(|(i, _)| *i == id));
    assert_eq!(view.character_style().as_deref(), Some(id.as_str()));
    assert_eq!(
        view.add_character_style("mine", None, false),
        Err(StyleError::NameTaken)
    );
    // Based on: refused ones.
    let change = |parent: &str| CharStyleChange {
        based_on: Some(Some(parent.to_owned())),
        ..CharStyleChange::default()
    };
    assert_eq!(
        view.modify_character_style("Strong", &change("Other")),
        Err(StyleError::BasedOnWrongKind)
    );
    assert_eq!(
        view.modify_character_style("Strong", &change("Strong")),
        Err(StyleError::BasedOnSelf)
    );
    assert_eq!(
        view.modify_character_style(&id, &change("Strong")),
        Ok(true)
    );
    assert_eq!(
        view.modify_character_style("Strong", &change(&id)),
        Err(StyleError::BasedOnCycle)
    );
}

#[test]
fn the_parent_of_a_paragraph_style_is_changed_and_offered() {
    let mut view = view_with(vec![para("one")]);
    let f = view.style_format("Other").unwrap();
    assert_eq!(
        f.based_on_choices,
        vec![("Normal".to_owned(), "Normal".to_owned())]
    );
    let change = StyleChange {
        based_on: Some(Some("Normal".to_owned())),
        ..StyleChange::default()
    };
    assert_eq!(view.modify_style("Other", &change), Ok(true));
    assert_eq!(
        view.style_format("Other").unwrap().based_on.as_deref(),
        Some("Normal")
    );
    assert_eq!(
        view.modify_style(
            "Normal",
            &StyleChange {
                based_on: Some(Some("Other".to_owned())),
                ..StyleChange::default()
            }
        ),
        Err(StyleError::BasedOnCycle)
    );
    assert!(view.undo());
    assert_eq!(view.style_format("Other").unwrap().based_on, None);
}
