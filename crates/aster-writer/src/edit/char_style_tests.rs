//! "Based on" of styles and character styles, in the model.

use super::char_style::{self as cs, CharPatch};
use super::style::{self, StyleError, StylePatch};
use super::tests::{doc_of, look, p, pos, read, styles, text_para};
use super::*;
use crate::{RunFields, Style, StyleKind, StyleSheet};

/// The style sheet of the other tests with character styles `Strong` (bold),
/// `Emph` (italic), `Fancy` (based on `Strong`, red), and a paragraph style
/// `Quote` linked to the character style `QuoteChar` (both italic).
fn sheet() -> Arc<StyleSheet> {
    let base = styles();
    let mut sheet = (*base).clone();
    let char_style =
        |id: &str, name: &str, based_on: Option<&str>, run: RunLook, own: RunFields| Style {
            id: Arc::from(id),
            name: name.to_owned(),
            kind: StyleKind::Character,
            based_on: based_on.map(Arc::from),
            next: None,
            para: ParaProps::default(),
            run,
            hidden: false,
            quick: true,
            priority: 5,
            own_para: Default::default(),
            own_run: own,
        };
    let strong = RunLook {
        bold: true,
        ..look()
    };
    sheet.styles.push(char_style(
        "Strong",
        "Strong",
        None,
        strong.clone(),
        RunFields::BOLD,
    ));
    sheet.styles.push(char_style(
        "Emph",
        "Emphasis",
        None,
        RunLook {
            italic: true,
            ..look()
        },
        RunFields::ITALIC,
    ));
    sheet.styles.push(char_style(
        "Fancy",
        "Fancy",
        Some("Strong"),
        RunLook {
            color: Some([200, 0, 0, 255]),
            ..strong
        },
        RunFields::COLOR,
    ));
    sheet.styles.push(char_style(
        "QuoteChar",
        "Quote Char",
        None,
        RunLook {
            italic: true,
            ..look()
        },
        RunFields::ITALIC,
    ));
    let normal = sheet.get("Normal").unwrap().clone();
    sheet.styles.push(Style {
        id: Arc::from("Quote"),
        name: "Quote".to_owned(),
        para: ParaProps {
            style: Some(Arc::from("Quote")),
            ..normal.para.clone()
        },
        run: RunLook {
            italic: true,
            ..look()
        },
        own_run: RunFields::ITALIC,
        ..normal
    });
    sheet
        .links
        .push((Arc::from("Quote"), Arc::from("QuoteChar")));
    Arc::new(sheet)
}

fn doc() -> Document {
    let mut doc = doc_of(vec![
        read(text_para("Hello world")),
        read(text_para("Second")),
    ]);
    doc.styles = sheet();
    doc
}

fn bold_of(doc: &Document, block: usize, run: usize) -> bool {
    p(doc, block).runs[run].look.bold
}

// ---------------------------------------------------------------------------
// Based on
// ---------------------------------------------------------------------------

fn based(parent: Option<&str>) -> StylePatch {
    StylePatch {
        based_on: Some(parent.map(Arc::from)),
        ..StylePatch::default()
    }
}

#[test]
fn a_style_is_given_another_parent_and_follows_it() {
    let mut doc = doc();
    // Quote sets only italic; the rest comes from its parent.
    style::modify_style(
        &mut doc,
        "Heading1",
        &StylePatch {
            size: Some(30.0),
            ..StylePatch::default()
        },
    )
    .unwrap();
    assert_eq!(
        style::modify_style(&mut doc, "Quote", &based(Some("Heading1"))),
        Ok(true)
    );
    let quote = doc.styles.get("Quote").unwrap();
    assert_eq!(quote.based_on.as_deref(), Some("Heading1"));
    assert!(quote.run.italic, "what the style sets itself stays");
    // Heading1 sets its size itself (the patch made it its own): the child
    // takes it, and the keep-with-next of the heading too.
    assert_eq!(quote.run.size, 30.0);
    assert!(quote.para.keep_next);
    assert!(
        doc.styles
            .edits
            .iter()
            .any(|e| e.id.as_ref() == "Quote" && e.based_on)
    );
    // The same parent again is no change.
    assert_eq!(
        style::modify_style(&mut doc, "Quote", &based(Some("Heading1"))),
        Ok(false)
    );
    // No parent: back to the document defaults.
    assert_eq!(
        style::modify_style(&mut doc, "Quote", &based(None)),
        Ok(true)
    );
    let quote = doc.styles.get("Quote").unwrap();
    assert_eq!(quote.based_on, None);
    assert_eq!(quote.run.size, look().size);
    assert!(!quote.para.keep_next);
}

#[test]
fn the_styles_based_on_a_changed_style_follow_it_and_the_paragraphs_too() {
    let mut doc = doc();
    // Quote is based on Heading1; a paragraph with Quote.
    style::modify_style(&mut doc, "Quote", &based(Some("Heading1"))).unwrap();
    let styles = doc.styles.clone();
    let (props, base) = {
        let (a, b) = styles.paragraph_look(Some("Quote"));
        (a.clone(), b.clone())
    };
    let mut para = text_para("Quoted");
    para.props = props;
    para.base = base.clone();
    para.mark = base.clone();
    para.runs[0].look = base;
    doc.body.blocks.push(Block::paragraph(read(para)));
    assert_eq!(p(&doc, 2).runs[0].look.size, 16.0);
    // Now Quote takes Normal as its parent: the heading size goes.
    style::modify_style(&mut doc, "Quote", &based(Some("Normal"))).unwrap();
    assert_eq!(p(&doc, 2).runs[0].look.size, look().size);
    assert!(p(&doc, 2).runs[0].look.italic);
    // A child of Quote follows when Quote's parent changes.
    let child = style::add_style(&mut doc, "Child", Some("Quote"), None).unwrap();
    style::modify_style(&mut doc, "Quote", &based(Some("Heading1"))).unwrap();
    assert_eq!(doc.styles.get(&child).unwrap().run.size, 16.0);
}

#[test]
fn a_parent_that_cannot_be_is_refused_and_changes_nothing() {
    let mut doc = doc();
    let before = doc.styles.clone();
    let err = |doc: &mut Document, id: &str, parent: &str| {
        style::modify_style(doc, id, &based(Some(parent)))
    };
    assert_eq!(err(&mut doc, "Quote", "Nope"), Err(StyleError::UnknownBase));
    assert_eq!(
        err(&mut doc, "Quote", "Strong"),
        Err(StyleError::BasedOnWrongKind)
    );
    assert_eq!(
        err(&mut doc, "Quote", "Quote"),
        Err(StyleError::BasedOnSelf)
    );
    // Heading1 -> Quote -> Heading1 would be a cycle, and so would a longer one.
    style::modify_style(&mut doc, "Quote", &based(Some("Heading1"))).unwrap();
    let child = style::add_style(&mut doc, "Deep", Some("Quote"), None).unwrap();
    assert_eq!(
        err(&mut doc, "Heading1", "Quote"),
        Err(StyleError::BasedOnCycle)
    );
    assert_eq!(
        err(&mut doc, "Heading1", &child),
        Err(StyleError::BasedOnCycle)
    );
    assert_eq!(
        style::modify_style(&mut doc, "Nope", &based(Some("Normal"))),
        Err(StyleError::UnknownStyle)
    );
    // Only the successful change is in the sheet.
    assert!(!Arc::ptr_eq(&before, &doc.styles));
    assert_eq!(doc.styles.get("Heading1").unwrap().based_on, None);
}

#[test]
fn a_character_style_cannot_be_based_on_a_paragraph_style_or_in_a_cycle() {
    let mut doc = doc();
    let patch = |parent: Option<&str>| CharPatch {
        based_on: Some(parent.map(Arc::from)),
        ..CharPatch::default()
    };
    assert_eq!(
        cs::modify_character_style(&mut doc, "Emph", &patch(Some("Normal"))),
        Err(StyleError::BasedOnWrongKind)
    );
    assert_eq!(
        cs::modify_character_style(&mut doc, "Strong", &patch(Some("Fancy"))),
        Err(StyleError::BasedOnCycle)
    );
    assert_eq!(
        cs::modify_character_style(&mut doc, "Strong", &patch(Some("Strong"))),
        Err(StyleError::BasedOnSelf)
    );
    assert_eq!(
        cs::modify_character_style(&mut doc, "Emph", &patch(Some("Strong"))),
        Ok(true)
    );
    assert!(
        doc.styles.get("Emph").unwrap().run.bold,
        "bold now comes from Strong"
    );
    assert!(doc.styles.get("Emph").unwrap().run.italic);
    // The paragraph style Normal is no character style.
    assert_eq!(
        cs::modify_character_style(&mut doc, "Normal", &CharPatch::default()),
        Err(StyleError::NotCharacterStyle)
    );
}

#[test]
fn the_parents_to_choose_from_leave_out_the_style_and_its_children() {
    let mut doc = doc();
    style::modify_style(&mut doc, "Quote", &based(Some("Heading1"))).unwrap();
    let f = style::style_format(&doc, "Heading1").unwrap();
    let ids: Vec<&str> = f.based_on_choices.iter().map(|r| &*r.id).collect();
    assert!(ids.contains(&"Normal"));
    assert!(!ids.contains(&"Heading1"));
    assert!(!ids.contains(&"Quote"), "Quote is based on Heading1");
    assert!(!ids.contains(&"Strong"), "a character style is no parent");
    let q = style::style_format(&doc, "Quote").unwrap();
    assert_eq!(q.based_on.as_deref(), Some("Heading1"));
    assert!(q.based_on_choices.iter().any(|r| &*r.id == "Heading1"));
    let c = cs::character_style_format(&doc, "Strong").unwrap();
    let ids: Vec<&str> = c.based_on_choices.iter().map(|r| &*r.id).collect();
    assert!(ids.contains(&"Emph") && !ids.contains(&"Fancy") && !ids.contains(&"Normal"));
}

// ---------------------------------------------------------------------------
// Character styles
// ---------------------------------------------------------------------------

#[test]
fn a_character_style_is_applied_to_a_range_and_taken_away() {
    let mut doc = doc();
    assert_eq!(
        cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), Some("Strong")),
        Ok(true)
    );
    let runs = &p(&doc, 0).runs;
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].text, "Hello");
    assert_eq!(runs[0].style.as_deref(), Some("Strong"));
    assert!(runs[0].look.bold && !runs[1].look.bold && runs[1].style.is_none());
    assert_eq!(
        cs::character_style_at(&doc, &pos(0, 0), &pos(0, 5)).as_deref(),
        Some("Strong")
    );
    // Mixed, none, and a caret in the styled text.
    assert_eq!(cs::character_style_at(&doc, &pos(0, 0), &pos(0, 8)), None);
    assert_eq!(cs::character_style_at(&doc, &pos(0, 7), &pos(0, 9)), None);
    assert_eq!(
        cs::character_style_at(&doc, &pos(0, 2), &pos(0, 2)).as_deref(),
        Some("Strong")
    );
    // The same again changes nothing.
    assert_eq!(
        cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), Some("Strong")),
        Ok(false)
    );
    // Another style replaces it: bold goes, italic comes.
    assert_eq!(
        cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), Some("Emph")),
        Ok(true)
    );
    assert!(!bold_of(&doc, 0, 0) && p(&doc, 0).runs[0].look.italic);
    // None takes it away and the runs join again.
    assert_eq!(
        cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), None),
        Ok(true)
    );
    assert_eq!(p(&doc, 0).runs.len(), 1);
    assert_eq!(p(&doc, 0).runs[0].look, look());
    assert_eq!(
        cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), None),
        Ok(false)
    );
}

#[test]
fn applying_a_character_style_keeps_what_the_run_sets_itself() {
    let mut doc = doc();
    let mut para = doc.body.blocks[0].as_paragraph().unwrap().clone();
    para.runs[0].look.size = 20.0;
    para.runs[0].look.color = Some([1, 2, 3, 255]);
    doc.body.blocks[0] = Block::paragraph(para);
    cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), Some("Fancy")).unwrap();
    let run = &p(&doc, 0).runs[0];
    assert_eq!(run.look.size, 20.0);
    // The colour was set by hand and stays; the bold comes from the style
    // Fancy is based on.
    assert_eq!(run.look.color, Some([1, 2, 3, 255]));
    assert!(run.look.bold);
    // Taking the style away removes the bold only.
    cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), None).unwrap();
    let run = &p(&doc, 0).runs[0];
    assert!(!run.look.bold && run.look.size == 20.0);
    assert_eq!(run.look.color, Some([1, 2, 3, 255]));
}

#[test]
fn refused_character_style_commands_change_nothing() {
    let mut doc = doc();
    let before = doc.clone();
    assert_eq!(
        cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), Some("Nope")),
        Err(StyleError::UnknownStyle)
    );
    assert_eq!(
        cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), Some("Heading1")),
        Err(StyleError::NotCharacterStyle)
    );
    assert_eq!(
        cs::modify_character_style(&mut doc, "Nope", &CharPatch::default()),
        Err(StyleError::UnknownStyle)
    );
    assert!(matches!(
        cs::modify_character_style(
            &mut doc,
            "Strong",
            &CharPatch {
                size: Some(5000.0),
                ..CharPatch::default()
            }
        ),
        Err(StyleError::BadValue(_))
    ));
    assert_eq!(
        cs::add_character_style(&mut doc, " ", None, None),
        Err(StyleError::EmptyName)
    );
    assert_eq!(
        cs::add_character_style(&mut doc, &"x".repeat(101), None, None),
        Err(StyleError::NameTooLong)
    );
    assert_eq!(
        cs::add_character_style(&mut doc, "strong", None, None),
        Err(StyleError::NameTaken)
    );
    assert_eq!(
        cs::add_character_style(&mut doc, "New", Some("Nope"), None),
        Err(StyleError::UnknownBase)
    );
    assert_eq!(
        cs::add_character_style(&mut doc, "New", Some("Normal"), None),
        Err(StyleError::BasedOnWrongKind)
    );
    assert_eq!(
        cs::update_character_style_from(&mut doc, "Normal", &pos(0, 0)),
        Err(StyleError::NotCharacterStyle)
    );
    assert!(Arc::ptr_eq(&before.styles, &doc.styles));
    assert!(same_content(&before, &doc));
}

#[test]
fn editing_a_character_style_changes_the_text_that_has_it() {
    let mut doc = doc();
    cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), Some("Strong")).unwrap();
    // The text with the style follows a colour added to it; a run that set
    // its own colour does not.
    let mut para = doc.body.blocks[1].as_paragraph().unwrap().clone();
    para.runs[0].look.color = Some([9, 9, 9, 255]);
    doc.body.blocks[1] = Block::paragraph(para);
    cs::apply_character_style(&mut doc, &pos(1, 0), &pos(1, 6), Some("Strong")).unwrap();
    let patch = CharPatch {
        color: Some(Some([0, 0, 255, 255])),
        size: Some(14.0),
        ..CharPatch::default()
    };
    assert_eq!(
        cs::modify_character_style(&mut doc, "Strong", &patch),
        Ok(true)
    );
    assert_eq!(p(&doc, 0).runs[0].look.color, Some([0, 0, 255, 255]));
    assert_eq!(p(&doc, 0).runs[0].look.size, 14.0);
    assert_eq!(
        p(&doc, 0).runs[1].look.size,
        look().size,
        "the rest of the paragraph"
    );
    assert_eq!(p(&doc, 1).runs[0].look.color, Some([9, 9, 9, 255]));
    assert_eq!(p(&doc, 1).runs[0].look.size, 14.0);
    // A style based on it follows too.
    assert_eq!(doc.styles.get("Fancy").unwrap().run.size, 14.0);
    assert_eq!(
        cs::modify_character_style(&mut doc, "Strong", &patch),
        Ok(false)
    );
    let edit = doc
        .styles
        .edits
        .iter()
        .find(|e| &*e.id == "Strong")
        .unwrap();
    assert!(edit.run.contains(RunFields::COLOR) && edit.run.contains(RunFields::SIZE));
}

#[test]
fn editing_one_of_two_linked_styles_edits_the_other() {
    let mut doc = doc();
    // The paragraph style Quote is linked to QuoteChar.
    style::modify_style(
        &mut doc,
        "Quote",
        &StylePatch {
            bold: Some(true),
            color: Some(Some([5, 5, 5, 255])),
            space_after: Some(300),
            ..StylePatch::default()
        },
    )
    .unwrap();
    let c = doc.styles.get("QuoteChar").unwrap();
    assert!(c.run.bold);
    assert_eq!(c.run.color, Some([5, 5, 5, 255]));
    assert!(c.own_run.contains(RunFields::BOLD));
    assert!(doc.styles.edits.iter().any(|e| &*e.id == "QuoteChar"));
    // The other way round: the paragraph style gets the character style's
    // run properties; paragraph properties are not copied anywhere.
    cs::modify_character_style(
        &mut doc,
        "QuoteChar",
        &CharPatch {
            size: Some(13.0),
            ..CharPatch::default()
        },
    )
    .unwrap();
    assert_eq!(doc.styles.get("Quote").unwrap().run.size, 13.0);
    assert_eq!(doc.styles.get("Quote").unwrap().para.space_after, 300);
    assert_eq!(
        doc.styles.get("QuoteChar").unwrap().para,
        ParaProps::default()
    );
    // The link stays as it is.
    assert_eq!(doc.styles.links.len(), 1);
    let f = cs::character_style_format(&doc, "QuoteChar").unwrap();
    assert_eq!(f.linked.map(|r| r.id.to_string()), Some("Quote".to_owned()));
    // A style that is not linked has no partner.
    assert!(
        cs::character_style_format(&doc, "Strong")
            .unwrap()
            .linked
            .is_none()
    );
}

#[test]
fn a_character_style_is_made_from_the_formatting_at_the_caret() {
    let mut doc = doc();
    let mut para = doc.body.blocks[0].as_paragraph().unwrap().clone();
    para.runs[0].look.bold = true;
    para.runs[0].look.size = 18.0;
    doc.body.blocks[0] = Block::paragraph(para);
    let id = cs::add_character_style(&mut doc, "  Loud ", None, Some(&pos(0, 3))).unwrap();
    let made = doc.styles.get(&id).unwrap();
    assert_eq!(made.name, "Loud");
    assert_eq!(made.kind, StyleKind::Character);
    assert!(made.run.bold && made.run.size == 18.0);
    assert!(made.own_run.contains(RunFields::BOLD) && made.own_run.contains(RunFields::SIZE));
    assert!(!made.own_run.contains(RunFields::ITALIC));
    assert_eq!(p(&doc, 0).runs[0].style.as_deref(), Some(&*id));
    assert_eq!(
        p(&doc, 0).runs[0].look.size,
        18.0,
        "the look does not change"
    );
    assert!(doc.styles.edits.iter().any(|e| e.added && e.id == id));
    assert_eq!(
        doc.styles
            .character_styles()
            .iter()
            .filter(|s| s.id == id)
            .count(),
        1
    );
    // Updating from a run that sets something more.
    let mut para = doc.body.blocks[1].as_paragraph().unwrap().clone();
    para.runs[0].look.italic = true;
    doc.body.blocks[1] = Block::paragraph(para);
    assert_eq!(
        cs::update_character_style_from(&mut doc, &id, &pos(1, 2)),
        Ok(true)
    );
    assert!(doc.styles.get(&id).unwrap().run.italic);
    assert_eq!(
        cs::update_character_style_from(&mut doc, &id, &pos(1, 2)),
        Ok(false)
    );
    // A style made with a parent starts as the parent.
    let child = cs::add_character_style(&mut doc, "Child", Some("Strong"), None).unwrap();
    assert!(doc.styles.get(&child).unwrap().run.bold);
    assert_eq!(
        doc.styles.get(&child).unwrap().based_on.as_deref(),
        Some("Strong")
    );
}

#[test]
fn clearing_formatting_takes_the_character_style_off_too() {
    let mut doc = doc();
    cs::apply_character_style(&mut doc, &pos(0, 0), &pos(0, 5), Some("Strong")).unwrap();
    let mut para = doc.body.blocks[0].as_paragraph().unwrap().clone();
    para.runs[0].look.size = 30.0;
    doc.body.blocks[0] = Block::paragraph(para);
    assert!(clear_formatting(&mut doc, &pos(0, 0), &pos(0, 5)));
    let run = &p(&doc, 0).runs[0];
    assert_eq!(run.style, None);
    assert!(!run.look.bold && run.look.size == look().size);
}

#[test]
fn clearing_formatting_takes_the_style_off_the_selected_part_only() {
    let mut other = doc();
    cs::apply_character_style(&mut other, &pos(0, 0), &pos(0, 5), Some("Strong")).unwrap();
    assert!(clear_formatting(&mut other, &pos(0, 0), &pos(0, 2)));
    let runs = &p(&other, 0).runs;
    assert_eq!(runs[0].style, None);
    assert_eq!(runs[1].style.as_deref(), Some("Strong"));
    assert!(runs[1].look.bold);
    // Nothing to clear the second time.
    assert!(!clear_formatting(&mut other, &pos(0, 0), &pos(0, 2)));
}
