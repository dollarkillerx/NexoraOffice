//! Paragraph borders with styles (item 14 of the seams).

use super::*;
use aster_writer::{
    Border, BorderStyle, ParaFields, ParaProps, RunFields, Style, StyleKind, StyleSheet,
};

fn red() -> ParaLine {
    ParaLine {
        style: ParaLineStyle::Dashed,
        width: 2.0,
        color: Some([255, 0, 0, 255]),
        distance: 3.0,
    }
}

fn blue_border() -> Border {
    Border {
        style: BorderStyle::Single,
        width: 1.0,
        color: Some([0, 0, 255, 255]),
        space: 2.0,
    }
}

fn style(id: &str, kind: StyleKind) -> Style {
    Style {
        id: id.into(),
        name: id.to_owned(),
        kind,
        based_on: None,
        next: None,
        para: ParaProps::default(),
        run: look(),
        hidden: false,
        quick: true,
        priority: 0,
        own_para: ParaFields::NONE,
        own_run: RunFields::NONE,
    }
}

fn sheet() -> Arc<StyleSheet> {
    let mut normal = style("Normal", StyleKind::Paragraph);
    normal.para.style = Some("Normal".into());
    let mut boxed = style("Boxed", StyleKind::Paragraph);
    boxed.based_on = Some("Normal".into());
    boxed.para.style = Some("Boxed".into());
    boxed.para.borders = [Some(blue_border()); 4];
    boxed.own_para = ParaFields::BORDERS;
    let mut child = style("Child", StyleKind::Paragraph);
    child.based_on = Some("Boxed".into());
    child.para = boxed.para.clone();
    child.para.style = Some("Child".into());
    let mut plain = style("Plain", StyleKind::Paragraph);
    plain.based_on = Some("Normal".into());
    plain.para.style = Some("Plain".into());
    let mut strong = style("Strong", StyleKind::Character);
    strong.run.bold = true;
    strong.own_run = RunFields::BOLD;
    Arc::new(StyleSheet {
        styles: vec![normal, boxed, child, plain, strong],
        default_para: ParaProps::default(),
        default_run: look(),
        default_style: Some("Normal".into()),
        edits: Vec::new(),
        links: Vec::new(),
    })
}

fn view() -> DocView {
    let mut p = paragraph("boxed text");
    p.props.style = Some("Child".into());
    p.props.borders = [Some(blue_border()); 4];
    let mut document = doc(vec![Block::paragraph(p), pb("tail")]);
    document.styles = sheet();
    let mut view = view_of(document);
    view.set_selection(pos(0, 2), pos(0, 2));
    view
}

fn side(view: &DocView, side: ParaSide) -> ParaSideState {
    view.paragraph_borders().side(side)
}

fn is_line(state: ParaSideState) -> bool {
    matches!(state, ParaSideState::Line(_))
}

#[test]
fn a_style_with_borders_shows_in_the_query_and_a_side_changed_is_direct_and_survives() {
    let mut view = view();
    for s in [
        ParaSide::Left,
        ParaSide::Top,
        ParaSide::Right,
        ParaSide::Bottom,
    ] {
        assert!(is_line(side(&view, s)), "{s:?}");
    }
    // One side through the command: that side is the new line, the others
    // are as they were.
    let patch = ParaBorderPatch {
        bottom: Some(Some(red())),
        ..ParaBorderPatch::default()
    };
    assert_eq!(view.set_paragraph_borders(patch), Ok(true));
    assert_eq!(side(&view, ParaSide::Bottom), ParaSideState::Line(red()));
    assert!(is_line(side(&view, ParaSide::Left)));
    // Clear formatting leaves the borders alone, and so does a character
    // style over the text.
    view.set_selection(pos(0, 0), pos(0, 10));
    let before = view.document().clone();
    view.clear_formatting();
    assert_eq!(
        view.document()
            .paragraph(&Path::body(0))
            .unwrap()
            .props
            .borders,
        before.paragraph(&Path::body(0)).unwrap().props.borders
    );
    assert_eq!(view.apply_character_style(Some("Strong")), Ok(true));
    assert_eq!(side(&view, ParaSide::Bottom), ParaSideState::Line(red()));
    assert!(is_line(side(&view, ParaSide::Top)));
    // Changing what the style is based on keeps the direct side.
    use super::super::style_list::StyleChange;
    let change = StyleChange {
        based_on: Some(Some("Plain".into())),
        ..StyleChange::default()
    };
    assert_eq!(view.modify_style("Child", &change), Ok(true));
    assert_eq!(side(&view, ParaSide::Bottom), ParaSideState::Line(red()));
    // Undo each step in turn.
    while view.undo() {}
    for s in [
        ParaSide::Left,
        ParaSide::Top,
        ParaSide::Right,
        ParaSide::Bottom,
    ] {
        assert!(is_line(side(&view, s)), "{s:?} after undo");
    }
    assert_ne!(side(&view, ParaSide::Bottom), ParaSideState::Line(red()));
}
