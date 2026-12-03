//! Styles, list kinds, tab stops and clearing formatting, in the model.

use super::list::{self, ListKind};
use super::style::{self, StyleError, StylePatch};
use super::tests::{bold, doc_of, look, p, pos, read, styles, text_para};
use super::*;
use crate::{TabAlign, TabLeader, TabStop};

fn heading_doc() -> Document {
    let sheet = styles();
    let heading = sheet.paragraph_look(Some("Heading1"));
    let (props, base) = (heading.0.clone(), heading.1.clone());
    let mut title = text_para("Title");
    title.props = props;
    title.base = base.clone();
    title.mark = base.clone();
    title.runs[0].look = base;
    let mut doc = doc_of(vec![
        read(title),
        read(text_para("Body one")),
        read(text_para("Body two")),
    ]);
    doc.styles = sheet;
    doc
}

#[test]
fn a_style_change_reaches_the_paragraphs_that_follow_it() {
    let mut doc = heading_doc();
    let patch = StylePatch {
        size: Some(20.0),
        space_after: Some(200),
        ..StylePatch::default()
    };
    assert_eq!(style::modify_style(&mut doc, "Heading1", &patch), Ok(true));
    assert_eq!(p(&doc, 0).runs[0].look.size, 20.0);
    assert_eq!(p(&doc, 0).base.size, 20.0);
    assert_eq!(p(&doc, 0).props.space_after, 200);
    // The paragraph of another style is as it was.
    assert_eq!(p(&doc, 1).runs[0].look.size, look().size);
    // The same patch again changes nothing.
    assert_eq!(style::modify_style(&mut doc, "Heading1", &patch), Ok(false));
    assert_eq!(doc.styles.edits.len(), 1);
}

#[test]
fn what_a_run_sets_itself_stays_when_its_style_changes() {
    let mut doc = heading_doc();
    // A run that was made small by hand.
    let mut para = doc.body.blocks[0].as_paragraph().unwrap().clone();
    para.runs[0].look.size = 9.0;
    doc.body.blocks[0] = Block::paragraph(para);
    let patch = StylePatch {
        size: Some(24.0),
        ..StylePatch::default()
    };
    style::modify_style(&mut doc, "Heading1", &patch).unwrap();
    assert_eq!(p(&doc, 0).runs[0].look.size, 9.0);
    assert_eq!(p(&doc, 0).base.size, 24.0);
}

#[test]
fn a_list_item_with_a_list_of_its_own_keeps_the_indents_of_that_list() {
    let mut doc = heading_doc();
    // The style has a list of its own; the first paragraph has another, and
    // by chance the same indent as the style.
    {
        let sheet = Arc::make_mut(&mut doc.styles);
        let at = sheet
            .styles
            .iter()
            .position(|s| &*s.id == "Heading1")
            .unwrap();
        sheet.styles[at].para.list = Some(ListRef { list: 1, level: 0 });
        sheet.styles[at].own_para = sheet.styles[at].own_para.union(crate::ParaFields::NUM);
    }
    let mut para = doc.body.blocks[0].as_paragraph().unwrap().clone();
    para.props.list = Some(ListRef { list: 2, level: 0 });
    doc.body.blocks[0] = Block::paragraph(para);
    let patch = StylePatch {
        left_indent: Some(500),
        ..StylePatch::default()
    };
    assert_eq!(style::modify_style(&mut doc, "Heading1", &patch), Ok(true));
    assert_eq!(p(&doc, 0).props.indent_left, 0);
    assert_eq!(p(&doc, 0).props.list, Some(ListRef { list: 2, level: 0 }));
}

#[test]
fn refused_changes_leave_the_document_alone() {
    let mut doc = heading_doc();
    let before = doc.styles.clone();
    let patch = StylePatch {
        size: Some(0.2),
        ..StylePatch::default()
    };
    assert!(matches!(
        style::modify_style(&mut doc, "Heading1", &patch),
        Err(StyleError::BadValue(_))
    ));
    assert_eq!(
        style::modify_style(&mut doc, "Nope", &StylePatch::default()),
        Err(StyleError::UnknownStyle)
    );
    assert!(Arc::ptr_eq(&before, &doc.styles));
    assert_eq!(
        style::add_style(&mut doc, "  ", None, None),
        Err(StyleError::EmptyName)
    );
    assert_eq!(
        style::add_style(&mut doc, "HEADING 1", None, None),
        Err(StyleError::NameTaken)
    );
}

#[test]
fn a_style_is_made_from_a_paragraph() {
    let mut doc = heading_doc();
    let mut para = doc.body.blocks[1].as_paragraph().unwrap().clone();
    para.props.align = Align::Center;
    para.props.space_after = 300;
    doc.body.blocks[1] = Block::paragraph(para);
    let id = style::add_style(&mut doc, "Centred", None, Some(&pos(1, 0))).unwrap();
    let made = doc.styles.get(&id).unwrap();
    assert_eq!(made.para.align, Align::Center);
    assert_eq!(made.para.space_after, 300);
    assert_eq!(p(&doc, 1).props.style.as_deref(), Some(&*id));
    assert!(doc.styles.edits.iter().any(|e| e.added && e.id == id));
    // A style made from nothing starts as its parent.
    let plain = style::add_style(&mut doc, "Plain", Some("Heading1"), None).unwrap();
    assert_eq!(doc.styles.get(&plain).unwrap().run.size, 16.0);
}

#[test]
fn a_style_is_updated_from_a_paragraph() {
    let mut doc = heading_doc();
    let mut para = doc.body.blocks[0].as_paragraph().unwrap().clone();
    para.props.align = Align::Right;
    doc.body.blocks[0] = Block::paragraph(para);
    assert_eq!(
        style::update_style_from(&mut doc, "Heading1", &pos(0, 0)),
        Ok(true)
    );
    assert_eq!(
        style::style_format(&doc, "Heading1").map(|f| f.align),
        Some(Align::Right)
    );
    assert_eq!(
        style::update_style_from(&mut doc, "Heading1", &pos(0, 0)),
        Ok(false)
    );
}

#[test]
fn list_kinds_are_set_read_and_numbered() {
    let mut doc = heading_doc();
    assert_eq!(list::list_kind_at(&doc, &pos(1, 0), &pos(2, 0)), None);
    assert!(list::set_list_kind(
        &mut doc,
        &pos(1, 0),
        &pos(2, 0),
        ListKind::UpperRoman
    ));
    assert_eq!(
        list::list_kind_at(&doc, &pos(1, 0), &pos(2, 0)),
        Some(ListKind::UpperRoman)
    );
    assert_eq!(list::numbering_state(&doc, &pos(2, 0)).number, Some(2));
    // Another kind on the second item only.
    assert!(list::set_list_kind(
        &mut doc,
        &pos(2, 0),
        &pos(2, 0),
        ListKind::Bullet
    ));
    assert_eq!(
        list::list_kind_at(&doc, &pos(2, 0), &pos(2, 0)),
        Some(ListKind::Bullet)
    );
    // The same kind again is no change.
    assert!(!list::set_list_kind(
        &mut doc,
        &pos(2, 0),
        &pos(2, 0),
        ListKind::Bullet
    ));
}

#[test]
fn numbering_is_restarted_and_given_a_value() {
    let mut doc = heading_doc();
    list::set_list_kind(&mut doc, &pos(0, 0), &pos(2, 0), ListKind::Number);
    assert_eq!(list::numbering_state(&doc, &pos(2, 0)).number, Some(3));
    assert!(list::restart_numbering(&mut doc, &pos(2, 0)));
    assert_eq!(list::numbering_state(&doc, &pos(2, 0)).number, Some(1));
    assert!(list::set_number_value(&mut doc, &pos(1, 0), 7));
    assert_eq!(list::numbering_state(&doc, &pos(1, 0)).number, Some(7));
    assert!(!list::set_number_value(&mut doc, &pos(1, 0), 0));
    assert!(!list::set_number_value(&mut doc, &pos(1, 0), 40_000));
    // A paragraph that is no list item has nothing to restart.
    let mut plain = heading_doc();
    assert!(!list::restart_numbering(&mut plain, &pos(1, 0)));
}

#[test]
fn tab_stops_and_the_default_tab_are_checked() {
    let mut doc = heading_doc();
    let stops = [
        TabStop {
            position: 4000,
            align: TabAlign::Right,
            leader: TabLeader::Dots,
        },
        TabStop {
            position: 1000,
            align: TabAlign::Left,
            leader: TabLeader::None,
        },
    ];
    assert_eq!(
        set_tab_stops(&mut doc, &pos(1, 0), &pos(2, 0), &stops),
        Ok(true)
    );
    // Kept in order of position.
    let got = tab_stops(&doc, &pos(1, 0), &pos(1, 0)).unwrap();
    assert_eq!(got[0].position, 1000);
    assert_eq!(got[1].position, 4000);
    assert_eq!(
        set_tab_stops(&mut doc, &pos(1, 0), &pos(1, 0), &stops),
        Ok(false)
    );
    let far = [TabStop {
        position: MAX_TAB_POSITION + 1,
        align: TabAlign::Left,
        leader: TabLeader::None,
    }];
    assert_eq!(
        set_tab_stops(&mut doc, &pos(1, 0), &pos(1, 0), &far),
        Err(TabError::PositionOutOfRange)
    );
    assert_eq!(set_default_tab(&mut doc, 360), Ok(true));
    assert_eq!(default_tab(&doc), 360);
    assert_eq!(set_default_tab(&mut doc, 360), Ok(false));
    assert_eq!(
        set_default_tab(&mut doc, 0),
        Err(TabError::DefaultOutOfRange)
    );
}

#[test]
fn clearing_takes_direct_formatting_and_keeps_the_style() {
    let mut doc = heading_doc();
    let mut para = doc.body.blocks[1].as_paragraph().unwrap().clone();
    para.runs[0].look = bold();
    para.props.align = Align::Center;
    doc.body.blocks[1] = Block::paragraph(para);
    assert!(clear_formatting(&mut doc, &pos(1, 0), &pos(1, 8)));
    assert!(!p(&doc, 1).runs[0].look.bold);
    assert_eq!(p(&doc, 1).props.align, Align::Left);
    // The style of the heading stays, and so does its bold look.
    assert!(!clear_formatting(&mut doc, &pos(0, 0), &pos(0, 5)));
    assert!(p(&doc, 0).runs[0].look.bold);
    assert_eq!(p(&doc, 0).props.style.as_deref(), Some("Heading1"));
}

#[test]
fn rejecting_a_tracked_formatting_change_after_a_style_change_gives_the_old_direct_formatting_on_the_new_style()
 {
    let who = crate::track::Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    let mut doc = heading_doc();
    let (from, to) = (pos(0, 0), pos(0, 5));
    let path = from.path.clone();
    record::format(&mut doc, Some(&who), &from, &to, |d| {
        let italic = RunPatch {
            italic: Some(true),
            ..RunPatch::default()
        };
        apply_run_patch(d, &from, &to, &italic);
        d.paragraph_mut(&path).unwrap().props.align = crate::Align::Center;
    });
    let listed = doc.changes().len();
    assert!(listed > 0);
    // A style change is not a tracked change and must not touch the old
    // formatting the records keep.
    let patch = StylePatch {
        size: Some(24.0),
        space_after: Some(200),
        ..StylePatch::default()
    };
    assert_eq!(style::modify_style(&mut doc, "Heading1", &patch), Ok(true));
    assert!(doc.has_changes());
    assert_eq!(doc.changes().len(), listed);
    let mut accepted = doc.clone();
    accept_all(&mut accepted);
    assert!(p(&accepted, 0).runs[0].look.italic);
    assert_eq!(p(&accepted, 0).runs[0].look.size, 24.0);
    assert_eq!(p(&accepted, 0).props.align, crate::Align::Center);
    reject_all(&mut doc);
    let rejected = p(&doc, 0);
    assert!(
        !rejected.runs[0].look.italic,
        "the direct formatting is back"
    );
    assert!(rejected.runs[0].look.bold, "the style's own bold stays");
    assert_eq!(rejected.runs[0].look.size, 24.0, "the new style's size");
    assert_eq!(rejected.props.align, crate::Align::Left);
    assert_eq!(rejected.props.space_after, 200, "the new style's spacing");
    assert!(!doc.has_changes());
}
