//! Multilevel lists in the model: levels, presets and moving items.

use super::list::{self, ListKind};
use super::list_levels::{
    self as lv, LevelPatch, ListLevelError, MAX_LEVEL_POSITION, MAX_LEVEL_START, MultilevelPreset,
};
use super::tests::{doc_of, p, pos, read, styles, text_para};
use super::*;
use crate::{NumberFormat, Suffix};

fn doc() -> Document {
    let mut doc = doc_of(vec![
        read(text_para("one")),
        read(text_para("two")),
        read(text_para("three")),
        read(text_para("four")),
    ]);
    doc.styles = styles();
    doc
}

fn label(doc: &Document, i: usize) -> String {
    p(doc, i)
        .label
        .as_ref()
        .map(|l| l.text.clone())
        .unwrap_or_default()
}

fn labels(doc: &Document) -> Vec<String> {
    (0..doc.body.blocks.len()).map(|i| label(doc, i)).collect()
}

fn legal(doc: &mut Document) {
    assert_eq!(
        lv::apply_preset(doc, &pos(0, 0), &pos(3, 0), MultilevelPreset::Legal),
        Ok(true)
    );
}

#[test]
fn the_legal_preset_numbers_1_then_1_1_and_moving_items_follows_at_once() {
    let mut doc = doc();
    legal(&mut doc);
    assert_eq!(labels(&doc), ["1", "2", "3", "4"]);
    // The second item one level in: 1.1; the third (still level 0) is 2.
    assert!(lv::can_change_level(&doc, &pos(1, 0), &pos(1, 0), 1));
    change_level(&mut doc, &pos(1, 0), &pos(1, 0), 1);
    assert_eq!(labels(&doc), ["1", "1.1", "2", "3"]);
    change_level(&mut doc, &pos(2, 0), &pos(2, 0), 1);
    assert_eq!(labels(&doc), ["1", "1.1", "1.2", "2"]);
    change_level(&mut doc, &pos(2, 0), &pos(2, 0), 1);
    assert_eq!(label(&doc, 2), "1.1.1");
    // Out again, and not past the top.
    change_level(&mut doc, &pos(2, 0), &pos(2, 0), -1);
    change_level(&mut doc, &pos(1, 0), &pos(1, 0), -1);
    assert!(!lv::can_change_level(&doc, &pos(1, 0), &pos(1, 0), -1));
    assert_eq!(labels(&doc), ["1", "2", "2.1", "3"]);
    // The indents follow the level.
    assert_eq!(p(&doc, 2).props.indent_left, 576);
    // Nine levels and no more.
    for _ in 0..12 {
        change_level(&mut doc, &pos(3, 0), &pos(3, 0), 1);
    }
    assert_eq!(p(&doc, 3).props.list.map(|r| r.level), Some(8));
    assert!(!lv::can_change_level(&doc, &pos(3, 0), &pos(3, 0), 1));
    // A paragraph that is no item moves nowhere.
    let plain = self::doc();
    assert!(!lv::can_change_level(&plain, &pos(0, 0), &pos(0, 0), 1));
}

#[test]
fn the_other_presets_have_their_own_shapes() {
    let go = |preset| {
        let mut d = doc();
        lv::apply_preset(&mut d, &pos(0, 0), &pos(2, 0), preset).unwrap();
        change_level(&mut d, &pos(1, 0), &pos(1, 0), 1);
        change_level(&mut d, &pos(2, 0), &pos(2, 0), 2);
        labels(&d)
    };
    assert_eq!(go(MultilevelPreset::Outline)[..3], ["1.", "a.", "i."]);
    assert_eq!(go(MultilevelPreset::ParenOutline)[..3], ["1)", "a)", "i)"]);
    assert_eq!(go(MultilevelPreset::Bullets)[..3], ["●", "○", "■"]);
    assert_eq!(go(MultilevelPreset::Legal)[..3], ["1", "1.1", "1.1.1"]);
    // The fourth bullet level starts the cycle again.
    let levels = lv::list_levels(
        &{
            let mut d = doc();
            lv::apply_preset(&mut d, &pos(0, 0), &pos(0, 0), MultilevelPreset::Bullets).unwrap();
            d
        },
        &pos(0, 0),
    )
    .unwrap();
    assert_eq!(levels.len(), 9);
    assert_eq!(levels[3].text, "●");
    assert_eq!(levels[3].format, NumberFormat::Bullet);
    // The same preset again on the same paragraphs is no change; the next
    // paragraph joins the list that is just before it.
    let mut d = doc();
    legal(&mut d);
    assert_eq!(
        lv::apply_preset(&mut d, &pos(0, 0), &pos(3, 0), MultilevelPreset::Legal),
        Ok(false)
    );
    assert_eq!(d.numbering.lists.len(), 1);
    // The existing one-level kinds stay as they are.
    let mut kinds = doc();
    assert!(list::set_list_kind(
        &mut kinds,
        &pos(0, 0),
        &pos(1, 0),
        ListKind::Number
    ));
    assert_eq!(labels(&kinds)[..2], ["1.", "2."]);
}

#[test]
fn the_levels_are_listed_with_samples() {
    let mut d = doc();
    legal(&mut d);
    let levels = lv::list_levels(&d, &pos(0, 0)).unwrap();
    assert_eq!(levels.len(), 9);
    let samples: Vec<&str> = levels.iter().take(3).map(|l| l.sample.as_str()).collect();
    assert_eq!(samples, ["1", "1.1", "1.1.1"]);
    assert_eq!(levels[1].text, "%1.%2");
    assert_eq!(levels[1].number_position, 0);
    assert_eq!(levels[1].text_indent, 576);
    assert!(levels[1].restart_after_higher);
    // A paragraph that is no item has no levels.
    assert!(lv::list_levels(&doc(), &pos(0, 0)).is_none());
}

#[test]
fn a_level_is_edited_and_every_item_follows() {
    let mut d = doc();
    legal(&mut d);
    change_level(&mut d, &pos(1, 0), &pos(1, 0), 1);
    let patch = LevelPatch {
        format: Some(NumberFormat::UpperLetter),
        text: Some("%1-%2)".to_owned()),
        start: Some(3),
        align: Some(Align::Right),
        suffix: Some(Suffix::Space),
        number_position: Some(200),
        text_indent: Some(900),
        ..LevelPatch::default()
    };
    assert_eq!(lv::set_list_level(&mut d, &pos(1, 0), 1, &patch), Ok(true));
    assert_eq!(label(&d, 1), "1-C)");
    let level = &d.numbering.lists[0].levels[1];
    assert_eq!(level.start, 3);
    assert_eq!((level.indent_left, level.first_line), (900, -700));
    assert_eq!(level.align, Align::Right);
    assert_eq!(level.suffix, Suffix::Space);
    // The item's indents followed the level.
    assert_eq!(p(&d, 1).props.indent_left, 900);
    assert_eq!(p(&d, 1).props.first_line, -700);
    assert_eq!(lv::set_list_level(&mut d, &pos(1, 0), 1, &patch), Ok(false));
    // A bullet and back: the text changes to a usual one.
    let bullet = LevelPatch {
        format: Some(NumberFormat::Bullet),
        ..LevelPatch::default()
    };
    assert_eq!(lv::set_list_level(&mut d, &pos(1, 0), 1, &bullet), Ok(true));
    assert_eq!(d.numbering.lists[0].levels[1].text, "◦");
    let number = LevelPatch {
        format: Some(NumberFormat::Decimal),
        ..LevelPatch::default()
    };
    assert_eq!(lv::set_list_level(&mut d, &pos(1, 0), 1, &number), Ok(true));
    assert_eq!(d.numbering.lists[0].levels[1].text, "%2.");
}

#[test]
fn bad_level_changes_are_refused_and_change_nothing() {
    let mut d = doc();
    legal(&mut d);
    change_level(&mut d, &pos(1, 0), &pos(1, 0), 1);
    let before = d.clone();
    let text = |t: &str| LevelPatch {
        text: Some(t.to_owned()),
        ..LevelPatch::default()
    };
    let at = pos(1, 0);
    // Level 1 shows %1 and %2 only.
    for bad in ["%3", "%", "abc%", "%x", "%0", "%1.%2.%3", "", "%%"] {
        assert_eq!(
            lv::set_list_level(&mut d, &at, 1, &text(bad)),
            Err(ListLevelError::BadPattern),
            "{bad:?}"
        );
    }
    assert_eq!(
        lv::set_list_level(&mut d, &at, 1, &text(&"x".repeat(65))),
        Err(ListLevelError::BadPattern)
    );
    assert_eq!(
        lv::set_list_level(&mut d, &at, 1, &text("%1.%2")),
        Ok(false)
    );
    assert_eq!(
        lv::set_list_level(&mut d, &at, 2, &text("%1.%2.%3")),
        Ok(false)
    );
    assert_eq!(
        lv::set_list_level(&mut d, &at, 9, &text("%1")),
        Err(ListLevelError::LevelOutOfRange)
    );
    assert_eq!(
        lv::set_list_level(
            &mut d,
            &at,
            1,
            &LevelPatch {
                start: Some(MAX_LEVEL_START + 1),
                ..LevelPatch::default()
            }
        ),
        Err(ListLevelError::StartOutOfRange)
    );
    for position in [-1, MAX_LEVEL_POSITION + 1] {
        for patch in [
            LevelPatch {
                number_position: Some(position),
                ..LevelPatch::default()
            },
            LevelPatch {
                text_indent: Some(position),
                ..LevelPatch::default()
            },
        ] {
            assert_eq!(
                lv::set_list_level(&mut d, &at, 1, &patch),
                Err(ListLevelError::PositionOutOfRange)
            );
        }
    }
    assert_eq!(
        lv::set_list_level(
            &mut d,
            &at,
            1,
            &LevelPatch {
                format: Some(NumberFormat::Other("weird".to_owned())),
                ..LevelPatch::default()
            }
        ),
        Err(ListLevelError::UnknownFormat)
    );
    // A paragraph that is no item.
    assert_eq!(
        lv::set_list_level(&mut doc(), &pos(0, 0), 0, &text("%1")),
        Err(ListLevelError::NotInList)
    );
    assert!(same_content(&before, &d));
}

#[test]
fn a_level_can_be_told_not_to_restart_after_a_higher_level() {
    let build = || {
        let mut d = doc();
        legal(&mut d);
        // 1, 1.1, 2, 2.1 -> level 1 restarts.
        change_level(&mut d, &pos(1, 0), &pos(1, 0), 1);
        change_level(&mut d, &pos(3, 0), &pos(3, 0), 1);
        d
    };
    let mut d = build();
    // Level 1 shows only its own number: 1, 1, 2 and then 1 again, because
    // the item before it was of level 0.
    Arc::make_mut(&mut d.numbering).lists[0].levels[1].text = "%2".to_owned();
    d.renumber();
    assert_eq!(labels(&d), ["1", "1", "2", "1"]);
    let off = LevelPatch {
        restart_after_higher: Some(false),
        ..LevelPatch::default()
    };
    assert_eq!(lv::set_list_level(&mut d, &pos(1, 0), 1, &off), Ok(true));
    assert_eq!(label(&d, 3), "2", "the sub-item went on counting");
    assert_eq!(d.numbering.lists[0].levels[1].restart_after, Some(0));
    assert!(!lv::list_levels(&d, &pos(1, 0)).unwrap()[1].restart_after_higher);
    let on = LevelPatch {
        restart_after_higher: Some(true),
        ..LevelPatch::default()
    };
    assert_eq!(lv::set_list_level(&mut d, &pos(1, 0), 1, &on), Ok(true));
    assert_eq!(d.numbering.lists[0].levels[1].restart_after, None);
    // Restarting only after level 1 means: not after a level 2 item either.
    Arc::make_mut(&mut d.numbering).lists[0].levels[2].restart_after = Some(1);
    assert!(crate::numbering::restarts_after(
        &d.numbering.lists[0].levels[2],
        0
    ));
    assert!(!crate::numbering::restarts_after(
        &d.numbering.lists[0].levels[2],
        1
    ));
}

#[test]
fn lists_of_one_definition_share_their_levels() {
    let mut d = doc();
    legal(&mut d);
    // Restarting the third item makes a second list on the same definition.
    assert!(list::restart_numbering(&mut d, &pos(2, 0)));
    assert_eq!(d.numbering.lists.len(), 2);
    assert_eq!(
        d.numbering.lists[0].definition,
        d.numbering.lists[1].definition
    );
    let patch = LevelPatch {
        text: Some("Part %1".to_owned()),
        ..LevelPatch::default()
    };
    assert_eq!(lv::set_list_level(&mut d, &pos(0, 0), 0, &patch), Ok(true));
    assert_eq!(d.numbering.lists[1].levels[0].text, "Part %1");
    assert_eq!(label(&d, 0), "Part 1");
    assert_eq!(label(&d, 2), "Part 1", "the restarted list is changed too");
    // But the restart stays the list's own.
    assert_eq!(d.numbering.lists[1].levels[0].restart, Some(1));
    assert_eq!(d.numbering.lists[0].levels[0].restart, None);
}

#[test]
fn the_chapter_preset_numbers_the_headings_and_links_their_styles() {
    let mut d = doc();
    // Two heading paragraphs among the others.
    let heading = d.styles.paragraph_look(Some("Heading1"));
    for i in [0, 2] {
        let mut para = d.body.blocks[i].as_paragraph().unwrap().clone();
        para.props = heading.0.clone();
        para.base = heading.1.clone();
        para.mark = heading.1.clone();
        para.runs[0].look = heading.1.clone();
        d.body.blocks[i] = Block::paragraph(read(para));
    }
    assert_eq!(
        lv::apply_preset(&mut d, &pos(1, 0), &pos(1, 0), MultilevelPreset::Chapter),
        Ok(true)
    );
    assert_eq!(labels(&d), ["1", "", "2", ""]);
    let style = d.styles.get("Heading1").unwrap();
    assert!(style.para.list.is_some());
    assert!(style.own_para.contains(crate::ParaFields::NUM));
    assert!(
        d.styles
            .edits
            .iter()
            .any(|e| &*e.id == "Heading1" && e.para.contains(crate::ParaFields::NUM))
    );
    let levels = lv::list_levels(&d, &pos(0, 0)).unwrap();
    assert_eq!(levels[0].linked_style.as_deref(), Some("Heading1"));
    assert_eq!(levels[1].linked_style, None, "no Heading 2 in this sheet");
    // The paragraph that is no heading is not an item.
    assert!(p(&d, 1).props.list.is_none());
    // The same again changes nothing.
    assert_eq!(
        lv::apply_preset(&mut d, &pos(1, 0), &pos(1, 0), MultilevelPreset::Chapter),
        Ok(false)
    );
    // A document with no heading styles refuses.
    let mut plain = doc_of(vec![read(text_para("x"))]);
    assert_eq!(
        lv::apply_preset(
            &mut plain,
            &pos(0, 0),
            &pos(0, 0),
            MultilevelPreset::Chapter
        ),
        Err(ListLevelError::NoHeadingStyles)
    );
}

fn make_heading(d: &mut Document, i: usize) {
    let heading = d.styles.paragraph_look(Some("Heading1"));
    let mut para = d.body.blocks[i].as_paragraph().unwrap().clone();
    para.props = heading.0.clone();
    para.props.outline_level = Some(0);
    para.base = heading.1.clone();
    para.mark = heading.1.clone();
    para.runs[0].look = heading.1.clone();
    d.body.blocks[i] = Block::paragraph(read(para));
}

#[test]
fn chapter_numbers_show_in_the_contents_and_an_update_keeps_them_and_the_bookmarks_right() {
    let mut d = doc();
    make_heading(&mut d, 1);
    make_heading(&mut d, 3);
    assert_eq!(
        lv::apply_preset(&mut d, &pos(1, 0), &pos(1, 0), MultilevelPreset::Chapter),
        Ok(true)
    );
    assert_eq!(labels(&d), ["", "1", "", "2"]);
    // The entries carry the numbers the headings show.
    let entries = toc_entries(&d, 1..=3);
    assert_eq!(
        entries
            .iter()
            .map(|e| e.label.as_deref())
            .collect::<Vec<_>>(),
        [Some("1"), Some("2")]
    );
    let toc = insert_toc(&mut d, &pos(0, 0), 1..=3, &entries).unwrap();
    let toc_names = |d: &Document| -> Vec<String> {
        d.bookmarks()
            .into_iter()
            .map(|b| b.name)
            .filter(|n| n.starts_with("_Toc"))
            .collect()
    };
    assert_eq!(toc_names(&d).len(), 2);
    // The contents lines start with the numbers; the headings keep theirs.
    let lines: Vec<String> = d
        .paragraphs()
        .iter()
        .filter(|(path, _)| toc.contains(path))
        .map(|(_, p)| p.text())
        .filter(|t| !t.is_empty())
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].starts_with('1') && lines[1].starts_with('2'),
        "{lines:?}"
    );
    // A heading is added in front, the numbers move up, the contents are
    // updated: three lines numbered 1 to 3, and a bookmark for each heading.
    let first_heading = d
        .body
        .blocks
        .iter()
        .position(|b| b.as_paragraph().is_some_and(|p| p.text() == "two"))
        .unwrap();
    let mut extra = d.body.blocks[first_heading].as_paragraph().unwrap().clone();
    extra.runs[0].text = "zero".to_owned();
    d.body
        .blocks
        .insert(first_heading, Block::paragraph(read(extra)));
    d.renumber();
    let entries = toc_entries(&d, 1..=3);
    assert_eq!(
        entries
            .iter()
            .map(|e| e.label.as_deref())
            .collect::<Vec<_>>(),
        [Some("1"), Some("2"), Some("3")]
    );
    let toc = d.tocs().pop().unwrap();
    update_toc(&mut d, &toc, &entries).unwrap();
    assert_eq!(toc_names(&d).len(), 3, "{:?}", d.bookmarks());
    let toc = d.tocs().pop().unwrap();
    let lines: Vec<String> = d
        .paragraphs()
        .iter()
        .filter(|(path, _)| toc.contains(path))
        .map(|(_, p)| p.text())
        .filter(|t| !t.is_empty())
        .collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    for (i, line) in lines.iter().enumerate() {
        assert!(line.starts_with(char::from(b'1' + i as u8)), "{lines:?}");
    }
}
