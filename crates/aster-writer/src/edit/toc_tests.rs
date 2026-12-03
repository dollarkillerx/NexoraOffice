//! Tables of contents: finding, entries, inserting, updating.

use std::sync::Arc;

use super::toc::DEFAULT_LEVELS;
use super::*;
use crate::track::Annotation;
use crate::{Cell, Label, Row, Story, Style, StyleKind, StyleSheet, TabAlign, TabLeader, Table};

fn look() -> RunLook {
    RunLook::default()
}

fn body_para(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, look())],
        ..Paragraph::default()
    }
}

fn heading(text: &str, level: u8) -> Paragraph {
    let mut p = body_para(text);
    p.props.outline_level = Some(level - 1);
    p
}

fn doc_of(paragraphs: Vec<Paragraph>) -> Document {
    Document {
        body: Story {
            blocks: paragraphs.into_iter().map(Block::paragraph).collect(),
            part: None,
        },
        ..Document::default()
    }
}

fn sample() -> Document {
    doc_of(vec![
        body_para("Title page"),
        heading("Intro", 1),
        body_para("text"),
        heading("Details", 2),
        heading("More", 3),
        heading("Deep", 4),
        heading("Outro", 1),
    ])
}

fn at(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn texts(doc: &Document) -> Vec<String> {
    doc.paragraphs().iter().map(|(_, p)| p.text()).collect()
}

fn pages(entries: &mut [TocEntry]) {
    for (i, entry) in entries.iter_mut().enumerate() {
        entry.page = (i + 1).to_string();
    }
}

fn entries(doc: &Document, levels: std::ops::RangeInclusive<u8>) -> Vec<TocEntry> {
    let mut list = toc_entries(doc, levels);
    pages(&mut list);
    list
}

fn toc_style(id: &str, name: &str, indent: i32) -> Style {
    Style {
        id: Arc::from(id),
        name: name.into(),
        kind: StyleKind::Paragraph,
        based_on: None,
        next: None,
        para: ParaProps {
            indent_left: indent,
            space_after: 100,
            ..ParaProps::default()
        },
        run: look(),
        own_para: Default::default(),
        own_run: Default::default(),
        hidden: false,
        quick: false,
        priority: 39,
    }
}

fn with_toc_styles(doc: &mut Document) {
    let mut sheet = StyleSheet::default();
    sheet.styles.push(toc_style("TOC1", "toc 1", 0));
    sheet.styles.push(toc_style("TOC2", "toc 2", 220));
    sheet.styles.push(toc_style("TOC3", "toc 3", 440));
    doc.styles = Arc::new(sheet);
}

#[test]
fn entries_are_the_headings_within_the_levels() {
    let doc = sample();
    let list = toc_entries(&doc, 1..=3);
    let got: Vec<(&str, u8)> = list.iter().map(|e| (e.text.as_str(), e.level)).collect();
    assert_eq!(
        got,
        [("Intro", 1), ("Details", 2), ("More", 3), ("Outro", 1)]
    );
    assert_eq!(toc_entries(&doc, 1..=1).len(), 2);
    assert_eq!(toc_entries(&doc, 1..=9).len(), 5);
    assert!(toc_entries(&doc, 4..=4).iter().all(|e| e.text == "Deep"));
    // The target is the heading's paragraph.
    assert_eq!(list[0].target, Path::body(1));
}

#[test]
fn an_entrys_text_is_what_is_visible() {
    let mut p = heading("Visible", 1);
    p.runs.push(Run::object(Inline::Footnote(1), look()));
    p.runs.push(Run::text(" tail", look()));
    let mut hidden = Run::text(" secret", look());
    hidden.look.hidden = true;
    p.runs.push(hidden);
    p.runs
        .push(Run::object(Inline::Break(crate::Break::Line), look()));
    p.runs.push(Run::text("more", look()));
    let doc = doc_of(vec![p, heading("   ", 1)]);
    let list = toc_entries(&doc, 1..=3);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].text, "Visible tail more");
}

#[test]
fn a_numbered_heading_has_its_label() {
    let mut p = heading("Numbered", 1);
    p.label = Some(Label {
        text: "1.".into(),
        look: look(),
        suffix: crate::Suffix::Tab,
        align: Align::Left,
    });
    let mut bullet = heading("Bullet", 1);
    bullet.label = Some(Label {
        text: "•".into(),
        look: look(),
        suffix: crate::Suffix::Tab,
        align: Align::Left,
    });
    let doc = doc_of(vec![p, bullet]);
    let list = toc_entries(&doc, 1..=3);
    assert_eq!(list[0].label.as_deref(), Some("1."));
    assert_eq!(list[1].label, None);
}

#[test]
fn headings_in_table_cells_are_entries() {
    let cell = Cell {
        blocks: vec![Block::paragraph(heading("In a cell", 1))],
        ..Cell::default()
    };
    let table = Table {
        rows: vec![Row {
            cells: vec![cell],
            ..Row::default()
        }],
        columns: vec![3000],
        ..Table::default()
    };
    let mut doc = doc_of(vec![heading("Before", 1)]);
    doc.body.blocks.push(Block::table(table));
    doc.body.blocks.push(Block::paragraph(heading("After", 1)));
    let got: Vec<String> = toc_entries(&doc, 1..=3)
        .into_iter()
        .map(|e| e.text)
        .collect();
    assert_eq!(got, ["Before", "In a cell", "After"]);
}

#[test]
fn inserting_writes_the_field_as_word_does() {
    let mut doc = sample();
    let list = entries(&doc, DEFAULT_LEVELS);
    let toc = insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    assert_eq!(toc.instruction, "TOC \\o \"1-3\" \\h \\z \\u");
    assert_eq!(toc.levels, 1..=3);
    assert!(toc.hyperlinks);
    assert_eq!(
        (toc.first.clone(), toc.last.clone()),
        (Path::body(0), Path::body(4))
    );
    // Four entries and the paragraph of the end, before the old first one.
    assert_eq!(
        texts(&doc)[..6],
        [
            "Intro\t1",
            "Details\t2",
            "More\t3",
            "Outro\t4",
            "",
            "Title page"
        ]
    );
    let first = doc.paragraph(&Path::body(0)).unwrap();
    let kinds: Vec<&Option<Annotation>> =
        first.runs.iter().take(3).map(|r| &r.annotation).collect();
    assert_eq!(kinds[0], &Some(Annotation::FieldBegin));
    assert!(matches!(kinds[1], Some(Annotation::FieldCode(code)) if code.contains("TOC")));
    assert_eq!(kinds[2], &Some(Annotation::FieldSeparate));
    let end = doc.paragraph(&Path::body(4)).unwrap();
    assert_eq!(end.runs.len(), 1);
    assert_eq!(end.runs[0].annotation, Some(Annotation::FieldEnd));
    // Each entry: a hyperlink to a hidden bookmark around its heading, the
    // text, a tab and a PAGEREF field.
    let second = doc.paragraph(&Path::body(1)).unwrap();
    let link = second.runs[0].link.as_ref().expect("a link").target.clone();
    assert!(link.starts_with("#_Toc"), "{link}");
    assert!(
        second
            .runs
            .iter()
            .all(|r| r.link.as_ref().is_some_and(|l| l.target == link))
    );
    assert!(second.runs.iter().any(|r| matches!(&r.annotation,
        Some(Annotation::FieldCode(code)) if code.contains("PAGEREF") && code.contains(&link[1..]) && code.contains("\\h"))));
    let name = &link[1..];
    let bookmark = doc.bookmark(name).expect("the heading is bookmarked");
    assert!(bookmark.hidden);
    // The bookmark is around the heading's text.
    let heading_at = Path::body(8);
    assert_eq!(doc.paragraph(&heading_at).unwrap().text(), "Details");
    assert_eq!(
        (bookmark.start.clone(), bookmark.end.clone()),
        (Pos::new(heading_at.clone(), 0), Pos::new(heading_at, 7))
    );
}

#[test]
fn entries_are_formatted_directly_without_toc_styles() {
    let mut doc = sample();
    let list = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    let width = 11_906 - 1_440 - 1_440;
    for (block, indent) in [(0, 0), (1, 220), (2, 440), (3, 0)] {
        let p = doc.paragraph(&Path::body(block)).unwrap();
        assert_eq!(p.props.indent_left, indent, "block {block}");
        assert_eq!(p.props.style, None);
        let last = p.props.tabs.last().unwrap();
        assert_eq!(
            (last.position, last.align, last.leader),
            (width, TabAlign::Right, TabLeader::Dots)
        );
    }
}

#[test]
fn toc_styles_are_used_when_the_document_has_them() {
    let mut doc = sample();
    with_toc_styles(&mut doc);
    let list = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    let style = |block| {
        doc.paragraph(&Path::body(block))
            .unwrap()
            .props
            .style
            .as_deref()
            .map(str::to_owned)
    };
    assert_eq!(style(0).as_deref(), Some("TOC1"));
    assert_eq!(style(1).as_deref(), Some("TOC2"));
    assert_eq!(style(2).as_deref(), Some("TOC3"));
    assert_eq!(
        doc.paragraph(&Path::body(1)).unwrap().props.indent_left,
        220
    );
    // The end paragraph is plain.
    assert_eq!(style(4), None);
}

#[test]
fn toc_styles_are_found_by_name_too() {
    let mut doc = sample();
    let mut sheet = StyleSheet::default();
    sheet.styles.push(toc_style("Verzeichnis1", "toc 1", 0));
    doc.styles = Arc::new(sheet);
    let list = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    assert_eq!(
        doc.paragraph(&Path::body(0))
            .unwrap()
            .props
            .style
            .as_deref(),
        Some("Verzeichnis1")
    );
}

#[test]
fn a_numbered_entry_has_the_label_a_tab_and_the_text() {
    let mut doc = sample();
    if let Some(p) = doc.paragraph_mut(&Path::body(1)) {
        p.label = Some(Label {
            text: "1.".into(),
            look: look(),
            suffix: crate::Suffix::Tab,
            align: Align::Left,
        });
    }
    let list = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    assert_eq!(texts(&doc)[0], "1.\tIntro\t1");
}

#[test]
fn no_headings_means_nothing_is_inserted() {
    let mut doc = doc_of(vec![body_para("just text")]);
    let before = doc.clone();
    let list = toc_entries(&doc, DEFAULT_LEVELS);
    assert_eq!(
        insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list),
        Err(TocError::NoHeadings)
    );
    assert_eq!(doc, before);
}

#[test]
fn it_goes_where_the_caret_is() {
    // In the middle of a paragraph: the paragraph is split.
    let mut doc = sample();
    let list = entries(&doc, DEFAULT_LEVELS);
    let toc = insert_toc(&mut doc, &at(0, 5), DEFAULT_LEVELS, &list).unwrap();
    assert_eq!(toc.first, Path::body(1));
    let all = texts(&doc);
    assert_eq!(all[0], "Title");
    assert_eq!(all[6], " page");
    // At the end: after.
    let mut doc = sample();
    let list = entries(&doc, DEFAULT_LEVELS);
    let toc = insert_toc(&mut doc, &at(0, 10), DEFAULT_LEVELS, &list).unwrap();
    assert_eq!(toc.first, Path::body(1));
    assert_eq!(texts(&doc)[0], "Title page");
    // In an empty paragraph: the paragraph ends the field.
    let mut doc = sample();
    doc.body.blocks.insert(1, Block::paragraph(body_para("")));
    let list = entries(&doc, DEFAULT_LEVELS);
    let toc = insert_toc(&mut doc, &at(1, 0), DEFAULT_LEVELS, &list).unwrap();
    assert_eq!((toc.first, toc.last), (Path::body(1), Path::body(5)));
    assert_eq!(texts(&doc)[5], "");
    assert_eq!(texts(&doc)[6], "Intro");
}

#[test]
fn it_is_not_put_into_a_table_of_contents_or_outside_the_body() {
    let mut doc = sample();
    let list = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    let list = entries(&doc, DEFAULT_LEVELS);
    assert_eq!(
        insert_toc(&mut doc, &at(2, 0), DEFAULT_LEVELS, &list),
        Err(TocError::InsideToc)
    );
    let mut doc = sample();
    doc.marginals.push(Arc::new(Story {
        blocks: vec![Block::paragraph(body_para("head"))],
        part: None,
    }));
    let there = Pos::new(Path::in_story(StoryId::Marginal(0), 0), 0);
    assert_eq!(
        insert_toc(&mut doc, &there, DEFAULT_LEVELS, &list),
        Err(TocError::NotInBody)
    );
}

#[test]
fn the_entries_of_a_table_are_not_headings_of_the_next_one() {
    let mut doc = sample();
    with_toc_styles(&mut doc);
    // A heading style on an entry would make it a heading: it is left out
    // because it is inside a table of contents.
    let list = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    if let Some(p) = doc.paragraph_mut(&Path::body(1)) {
        p.props.outline_level = Some(0);
    }
    assert_eq!(toc_entries(&doc, DEFAULT_LEVELS).len(), 4);
}

#[test]
fn updating_follows_renamed_and_added_headings() {
    let mut doc = sample();
    with_toc_styles(&mut doc);
    let list = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    // 5 paragraphs of table, then the body: find headings by text.
    let find = |doc: &Document, text: &str| {
        doc.paragraphs()
            .into_iter()
            .find(|(_, p)| p.text() == text)
            .map(|(path, _)| path)
            .unwrap()
    };
    // Rename "Details", add a heading "Extra".
    let path = find(&doc, "Details");
    let len = doc.paragraph(&path).unwrap().len();
    delete(
        &mut doc,
        &Pos::new(path.clone(), 0),
        &Pos::new(path.clone(), len),
    );
    insert_text(&mut doc, &Pos::new(path, 0), "Renamed", None);
    let more = find(&doc, "More");
    let after = Path::body(more.top() + 1);
    let mut extra = heading("Extra", 2);
    extra.props.outline_level = Some(1);
    doc.body.blocks.insert(after.top(), Block::paragraph(extra));
    doc.renumber();
    let toc = doc.tocs().remove(0);
    let list = entries(&doc, toc.levels.clone());
    let toc = update_toc(&mut doc, &toc, &list).unwrap();
    assert_eq!(toc.instruction, "TOC \\o \"1-3\" \\h \\z \\u");
    let all = texts(&doc);
    assert_eq!(
        all[..6],
        [
            "Intro\t1",
            "Renamed\t2",
            "More\t3",
            "Extra\t4",
            "Outro\t5",
            ""
        ]
    );
    // The styles of the entries stay, and the old bookmarks are reused: no
    // heading has two.
    assert_eq!(
        doc.paragraph(&Path::body(3))
            .unwrap()
            .props
            .style
            .as_deref(),
        Some("TOC2")
    );
    let toc_bookmarks = doc
        .bookmarks()
        .into_iter()
        .filter(|b| b.name.starts_with("_Toc"))
        .count();
    assert_eq!(toc_bookmarks, 5);
}

#[test]
fn updating_twice_changes_nothing() {
    let mut doc = sample();
    let list = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    let toc = doc.tocs().remove(0);
    let list = entries(&doc, toc.levels.clone());
    update_toc(&mut doc, &toc, &list).unwrap();
    let once = doc.clone();
    let toc = doc.tocs().remove(0);
    let list = entries(&doc, toc.levels.clone());
    update_toc(&mut doc, &toc, &list).unwrap();
    assert!(same_content(&once, &doc));
}

/// A table of contents as a file has it: the begin, the code and the
/// separate in the first entry, the end in a paragraph of its own.
fn file_toc(code: &str, style: Option<&str>) -> Vec<Paragraph> {
    let mark = |annotation| {
        let mut run = Run::object(Inline::Marker, look());
        run.annotation = Some(annotation);
        run
    };
    let mut first = body_para("Old entry\t1");
    first.props.style = style.map(Arc::from);
    first.runs.insert(0, mark(Annotation::FieldSeparate));
    first
        .runs
        .insert(0, mark(Annotation::FieldCode(code.into())));
    first.runs.insert(0, mark(Annotation::FieldBegin));
    let mut second = body_para("Gone\t2");
    second.props.style = style.map(Arc::from);
    let end = Paragraph {
        runs: vec![mark(Annotation::FieldEnd)],
        ..Paragraph::default()
    };
    vec![first, second, end]
}

fn doc_with_file_toc(code: &str) -> Document {
    let mut paragraphs = file_toc(code, Some("TOC1"));
    paragraphs.push(heading("Alpha", 1));
    paragraphs.push(heading("Beta", 2));
    paragraphs.push(body_para("text"));
    let mut doc = doc_of(paragraphs);
    with_toc_styles(&mut doc);
    doc
}

#[test]
fn a_toc_of_a_file_is_found() {
    let doc = doc_with_file_toc(" TOC \\o \"1-2\" \\h \\z \\u ");
    let tocs = doc.tocs();
    assert_eq!(tocs.len(), 1);
    assert_eq!(tocs[0].levels, 1..=2);
    assert_eq!(
        (tocs[0].first.clone(), tocs[0].last.clone()),
        (Path::body(0), Path::body(2))
    );
    assert!(tocs[0].hyperlinks);
    assert!(tocs[0].contains(&Path::body(1)));
    assert!(!tocs[0].contains(&Path::body(3)));
    assert!(doc.toc_at(&Path::body(1)).is_some());
    assert!(doc.toc_at(&Path::body(4)).is_none());
}

#[test]
fn the_levels_come_from_the_switches() {
    let levels = |code: &str| doc_with_file_toc(code).tocs()[0].levels.clone();
    assert_eq!(levels(" TOC \\o \"2-4\" "), 2..=4);
    assert_eq!(levels(" TOC \\o \"3\" "), 3..=3);
    assert_eq!(levels(" TOC \\u "), 1..=9);
    assert_eq!(levels(" TOC \\h "), 1..=3);
    assert_eq!(levels(" TOC \\o \"1-3\" \\u "), 1..=3);
}

#[test]
fn a_toc_of_a_file_is_rebuilt_and_keeps_its_code_and_styles() {
    let mut doc = doc_with_file_toc(" TOC \\o \"1-2\" \\h \\z \\u ");
    let toc = doc.tocs().remove(0);
    let list = entries(&doc, toc.levels.clone());
    let toc = update_toc(&mut doc, &toc, &list).unwrap();
    assert_eq!(toc.instruction, "TOC \\o \"1-2\" \\h \\z \\u");
    let all = texts(&doc);
    assert_eq!(all[..3], ["Alpha\t1", "Beta\t2", ""]);
    // The level 1 style was the file's; level 2 had no old entry and is
    // made from the document's style.
    assert_eq!(
        doc.paragraph(&Path::body(0))
            .unwrap()
            .props
            .style
            .as_deref(),
        Some("TOC1")
    );
    assert_eq!(
        doc.paragraph(&Path::body(1))
            .unwrap()
            .props
            .style
            .as_deref(),
        Some("TOC2")
    );
    // The old markers are the ones kept, in the first paragraph.
    let first = doc.paragraph(&Path::body(0)).unwrap();
    assert_eq!(first.runs[0].annotation, Some(Annotation::FieldBegin));
    assert!(
        matches!(&first.runs[1].annotation, Some(Annotation::FieldCode(c)) if &**c == " TOC \\o \"1-2\" \\h \\z \\u ")
    );
}

#[test]
fn switches_that_change_what_is_collected_refuse() {
    for switch in ['t', 'b', 'c', 'f', 'a', 'l'] {
        let code = format!(" TOC \\o \"1-3\" \\{switch} \"X\" ");
        let mut doc = doc_with_file_toc(&code);
        let before = doc.clone();
        let toc = doc.tocs().remove(0);
        let list = entries(&doc, toc.levels.clone());
        assert_eq!(
            update_toc(&mut doc, &toc, &list),
            Err(TocError::NotSupported(switch))
        );
        assert_eq!(doc, before);
    }
}

#[test]
fn without_h_the_entries_are_not_links() {
    let mut doc = doc_with_file_toc(" TOC \\o \"1-2\" \\z ");
    let toc = doc.tocs().remove(0);
    assert!(!toc.hyperlinks);
    let list = entries(&doc, toc.levels.clone());
    update_toc(&mut doc, &toc, &list).unwrap();
    let p = doc.paragraph(&Path::body(0)).unwrap();
    assert!(p.runs.iter().all(|r| r.link.is_none()));
    assert!(doc.bookmarks().is_empty());
    assert_eq!(texts(&doc)[0], "Alpha\t1");
}

#[test]
fn text_beside_the_field_is_not_rebuilt() {
    let mut paragraphs = file_toc(" TOC \\o \"1-3\" \\h ", None);
    paragraphs[0].runs.insert(0, Run::text("before ", look()));
    paragraphs.push(heading("Alpha", 1));
    let mut doc = doc_of(paragraphs);
    let before = doc.clone();
    let toc = doc.tocs().remove(0);
    let list = entries(&doc, toc.levels.clone());
    assert_eq!(
        update_toc(&mut doc, &toc, &list),
        Err(TocError::NotSupportedLayout)
    );
    assert_eq!(doc, before);
}

#[test]
fn an_empty_result_in_one_paragraph_is_rebuilt() {
    let mark = |annotation| {
        let mut run = Run::object(Inline::Marker, look());
        run.annotation = Some(annotation);
        run
    };
    let only = Paragraph {
        runs: vec![
            mark(Annotation::FieldBegin),
            mark(Annotation::FieldCode(" TOC \\o \"1-3\" \\h ".into())),
            mark(Annotation::FieldSeparate),
            Run::text("No table of contents entries found.", look()),
            mark(Annotation::FieldEnd),
        ],
        ..Paragraph::default()
    };
    let mut doc = doc_of(vec![only, heading("Alpha", 1)]);
    let toc = doc.tocs().remove(0);
    assert_eq!(
        (toc.first.clone(), toc.last.clone()),
        (Path::body(0), Path::body(0))
    );
    let list = entries(&doc, toc.levels.clone());
    update_toc(&mut doc, &toc, &list).unwrap();
    assert_eq!(texts(&doc)[..3], ["Alpha\t1", "", "Alpha"]);
}

#[test]
fn updating_without_headings_leaves_the_table() {
    let mut doc = doc_with_file_toc(" TOC \\o \"1-2\" \\h ");
    for index in [3, 4] {
        if let Some(p) = doc.paragraph_mut(&Path::body(index)) {
            p.props.outline_level = None;
        }
    }
    let before = doc.clone();
    let toc = doc.tocs().remove(0);
    let list = entries(&doc, toc.levels.clone());
    assert_eq!(update_toc(&mut doc, &toc, &list), Err(TocError::NoHeadings));
    assert_eq!(doc, before);
}

#[test]
fn two_tables_are_both_found_and_a_table_in_a_cell_too() {
    let mut paragraphs = file_toc(" TOC \\o \"1-3\" \\h ", None);
    paragraphs.extend(file_toc(" TOC \\o \"1-1\" ", None));
    let mut doc = doc_of(paragraphs);
    let cell = Cell {
        blocks: file_toc(" TOC ", None)
            .into_iter()
            .map(Block::paragraph)
            .collect(),
        ..Cell::default()
    };
    let table = Table {
        rows: vec![Row {
            cells: vec![cell],
            ..Row::default()
        }],
        columns: vec![3000],
        ..Table::default()
    };
    doc.body.blocks.push(Block::table(table));
    let tocs = doc.tocs();
    assert_eq!(tocs.len(), 3);
    assert_eq!(tocs[0].first, Path::body(0));
    assert_eq!(tocs[1].first, Path::body(3));
    assert_eq!(tocs[2].first.steps, vec![6, 0, 0, 0]);
    assert_eq!(tocs[1].levels, 1..=1);
}

fn heading_style(id: &str, name: &str, level: u8) -> Style {
    let mut style = toc_style(id, name, 0);
    style.para.outline_level = Some(level - 1);
    style.para.indent_left = 0;
    style.para.style = Some(Arc::from(id));
    style
}

#[test]
fn modifying_a_toc_style_shows_on_the_entries_and_an_update_keeps_it() {
    use super::style::{self, StylePatch};
    let mut doc = sample();
    with_toc_styles(&mut doc);
    let list = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    assert_eq!(
        doc.paragraph(&Path::body(1)).unwrap().props.indent_left,
        220
    );
    let patch = StylePatch {
        left_indent: Some(600),
        space_after: Some(40),
        ..StylePatch::default()
    };
    assert_eq!(style::modify_style(&mut doc, "TOC2", &patch), Ok(true));
    // The entry of level 2 follows its style and keeps it.
    let entry = doc.paragraph(&Path::body(1)).unwrap();
    assert_eq!(entry.props.style.as_deref(), Some("TOC2"));
    assert_eq!(entry.props.indent_left, 600);
    assert_eq!(entry.props.space_after, 40);
    // The entries of the other levels are as they were.
    assert_eq!(
        doc.paragraph(&Path::body(0)).unwrap().props.space_after,
        100
    );
    // An update rebuilds the entries in the style as it is now.
    let toc = doc.tocs().remove(0);
    let fresh = entries(&doc, toc.levels.clone());
    update_toc(&mut doc, &toc, &fresh).unwrap();
    let entry = doc.paragraph(&Path::body(1)).unwrap();
    assert_eq!(entry.props.style.as_deref(), Some("TOC2"));
    assert_eq!(entry.props.indent_left, 600);
    assert_eq!(entry.props.space_after, 40);
    assert_eq!(doc.tocs().len(), 1);
}

#[test]
fn a_style_made_from_a_heading_style_is_a_heading_for_the_table_of_contents() {
    use super::style;
    let mut doc = doc_of(vec![
        body_para("plain"),
        body_para("Chapter"),
        body_para("x"),
    ]);
    let mut sheet = StyleSheet::default();
    sheet.styles.push(heading_style("Heading1", "heading 1", 1));
    doc.styles = Arc::new(sheet);
    let id = style::add_style(&mut doc, "My heading", Some("Heading1"), None).unwrap();
    set_style(&mut doc, &at(1, 0), &at(1, 0), &id);
    // The outline level comes with the style, as it does in Word.
    assert_eq!(
        doc.paragraph(&Path::body(1)).unwrap().props.outline_level,
        Some(0)
    );
    let list = entries(&doc, DEFAULT_LEVELS);
    assert_eq!(
        list.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(),
        ["Chapter"]
    );
    // A style that is not based on a heading is not one.
    let plain = style::add_style(&mut doc, "Not a heading", None, None).unwrap();
    set_style(&mut doc, &at(2, 0), &at(2, 0), &plain);
    assert_eq!(entries(&doc, DEFAULT_LEVELS).len(), 1);
}

/// The markers of every paragraph, in order, as a list.
fn marker_list(doc: &Document) -> Vec<Vec<Annotation>> {
    doc.paragraphs()
        .iter()
        .map(|(_, p)| p.runs.iter().filter_map(|r| r.annotation.clone()).collect())
        .collect()
}

#[test]
fn clearing_formatting_and_list_and_tab_commands_leave_markers_and_fields_and_the_table_updates() {
    use super::list::{self, ListKind};
    let mut doc = sample();
    with_toc_styles(&mut doc);
    let list_of = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list_of).unwrap();
    // A bookmark and a comment over the text of a heading.
    let heading_at = doc
        .paragraphs()
        .iter()
        .position(|(_, p)| p.text() == "Outro")
        .unwrap();
    bookmark::add_bookmark(&mut doc, "Mine", &at(heading_at, 1), &at(heading_at, 4)).unwrap();
    add_comment(
        &mut doc,
        &at(heading_at, 0),
        &at(heading_at, 3),
        "Ann",
        "x",
        None,
        "A",
    )
    .unwrap();
    let before = marker_list(&doc);
    assert!(
        before
            .iter()
            .flatten()
            .any(|a| *a == Annotation::FieldBegin)
    );
    let last = doc.paragraphs().len() - 1;
    // Clear everything, the table of contents included.
    clear_formatting(&mut doc, &at(0, 0), &at(last, 0));
    assert_eq!(
        marker_list(&doc),
        before,
        "markers and field codes in place"
    );
    // List kinds and tab stops on the entries are allowed.
    let entry = at(0, 0);
    list::set_list_kind(&mut doc, &entry, &entry, ListKind::Bullet);
    let stops = vec![crate::TabStop {
        position: 5000,
        align: TabAlign::Right,
        leader: TabLeader::Dots,
    }];
    assert_eq!(
        super::tabs::set_tab_stops(&mut doc, &entry, &entry, &stops),
        Ok(true)
    );
    assert_eq!(doc.paragraph(&Path::body(0)).unwrap().props.tabs.len(), 1);
    assert_eq!(marker_list(&doc), before);
    // The table still updates and keeps its field whole and in order.
    let toc = doc.tocs().remove(0);
    let fresh = entries(&doc, toc.levels.clone());
    update_toc(&mut doc, &toc, &fresh).unwrap();
    assert_eq!(doc.tocs().len(), 1);
    let kinds: Vec<Annotation> = marker_list(&doc)
        .into_iter()
        .flatten()
        .filter(|a| {
            matches!(
                a,
                Annotation::FieldBegin | Annotation::FieldSeparate | Annotation::FieldEnd
            )
        })
        .collect();
    let mut depth = 0i32;
    for kind in &kinds {
        match kind {
            Annotation::FieldBegin => depth += 1,
            Annotation::FieldEnd => depth -= 1,
            _ => {}
        }
        assert!(depth >= 0, "{kinds:?}");
    }
    assert_eq!(depth, 0, "{kinds:?}");
    // The bookmark and the comment are where they were.
    assert!(doc.bookmark("Mine").is_some());
    assert_eq!(doc.comment_anchors().len(), 1);
}

#[test]
fn tab_stops_of_an_entry_show_the_right_tab_with_its_dotted_leader() {
    let mut doc = sample();
    let list = entries(&doc, DEFAULT_LEVELS);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    let stops = super::tabs::tab_stops(&doc, &at(0, 0), &at(0, 0)).unwrap();
    let last = stops.last().unwrap();
    assert_eq!(
        (last.align, last.leader),
        (TabAlign::Right, TabLeader::Dots)
    );
    // Over all the entries the stops are the same.
    assert_eq!(
        super::tabs::tab_stops(&doc, &at(0, 0), &at(3, 0)).unwrap(),
        stops
    );
}

// --- bookmarks and deleted columns ----------------------------------------

fn grid_doc(rows: usize, cols: usize) -> Document {
    let table = Table {
        columns: vec![1000; cols],
        rows: (0..rows)
            .map(|r| Row {
                cells: (0..cols)
                    .map(|c| Cell {
                        blocks: vec![Block::paragraph(body_para(&format!("r{r}c{c}")))],
                        ..Cell::default()
                    })
                    .collect(),
                ..Row::default()
            })
            .collect(),
        ..Table::default()
    };
    let mut doc = doc_of(vec![body_para("before")]);
    doc.body.blocks.push(Block::table(table));
    doc.body.blocks.push(Block::paragraph(body_para("after")));
    doc
}

fn cell_at(row: usize, cell: usize, offset: usize) -> Pos {
    Pos::new(Path::body(1).cell_block(row, cell, 0), offset)
}

/// Every bookmark is paired, in order, and no name is there twice.
fn assert_bookmarks_sound(doc: &Document) {
    use std::collections::HashSet;
    let mut starts: Vec<(i64, String)> = Vec::new();
    let mut ends: Vec<i64> = Vec::new();
    for (_, p) in doc.paragraphs() {
        for run in &p.runs {
            match &run.annotation {
                Some(Annotation::BookmarkStart { id, name }) => {
                    assert!(!ends.contains(id), "bookmark {name} ends before it starts");
                    starts.push((*id, name.to_string()));
                }
                Some(Annotation::BookmarkEnd(id)) => ends.push(*id),
                _ => {}
            }
        }
    }
    let names: HashSet<_> = starts.iter().map(|(_, n)| n.to_lowercase()).collect();
    assert_eq!(names.len(), starts.len(), "a name is there twice");
    let ids: HashSet<_> = starts.iter().map(|(i, _)| *i).collect();
    assert_eq!(ids.len(), starts.len(), "an id is there twice");
    for (id, name) in &starts {
        assert_eq!(
            ends.iter().filter(|e| *e == id).count(),
            1,
            "{name} has no end"
        );
    }
    assert_eq!(ends.len(), starts.len(), "an end without its start");
}

#[test]
fn a_bookmark_over_a_deleted_column_stays_paired_for_every_way_of_taking_it_out() {
    use crate::track::Reviewer;
    let who = Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    let build = || {
        let mut doc = grid_doc(2, 3);
        // Starts in the last column of row 0, ends in the column that goes.
        add_bookmark(&mut doc, "Span", &cell_at(0, 2, 1), &cell_at(1, 1, 2)).unwrap();
        // Starts in the column that goes, ends after the table.
        add_bookmark(&mut doc, "Out", &cell_at(0, 1, 0), &at(2, 3)).unwrap();
        // Both ends in it.
        add_bookmark(&mut doc, "Inside", &cell_at(1, 1, 0), &cell_at(1, 1, 2)).unwrap();
        assert_bookmarks_sound(&doc);
        doc
    };
    let one_column = |d: &Document| d.body.blocks[1].as_table().unwrap().columns.len();
    // Untracked.
    let mut plain = build();
    delete_columns(&mut plain, &cell_at(0, 1, 0), &cell_at(0, 1, 0));
    assert_eq!(one_column(&plain), 2);
    assert_bookmarks_sound(&plain);
    assert_eq!(plain.bookmarks().len(), 3);
    // Tracked: accept, reject.
    let mut tracked = build();
    record::delete_columns(
        &mut tracked,
        Some(&who),
        &cell_at(0, 1, 0),
        &cell_at(0, 1, 0),
    );
    assert_eq!(one_column(&tracked), 3);
    assert_bookmarks_sound(&tracked);
    let mut accepted = tracked.clone();
    accept_all(&mut accepted);
    assert_eq!(one_column(&accepted), 2);
    assert_bookmarks_sound(&accepted);
    assert_eq!(accepted.bookmarks().len(), 3);
    let mut rejected = tracked.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &build()));
    assert_bookmarks_sound(&rejected);
}

#[test]
fn a_toc_bookmark_of_a_heading_in_a_deleted_cell_does_not_break_the_update() {
    let mut doc = grid_doc(2, 2);
    doc.body
        .blocks
        .insert(0, Block::paragraph(body_para("Intro")));
    let mut head = doc
        .paragraph(&Path::body(2).cell_block(1, 1, 0))
        .unwrap()
        .clone();
    head.props.outline_level = Some(0);
    if let Some(p) = doc.paragraph_mut(&Path::body(2).cell_block(1, 1, 0)) {
        *p = head;
    }
    let mut top = doc.paragraph(&Path::body(0)).unwrap().clone();
    top.props.outline_level = Some(0);
    *doc.paragraph_mut(&Path::body(0)).unwrap() = top;
    let list = entries(&doc, DEFAULT_LEVELS);
    assert_eq!(list.len(), 2);
    insert_toc(&mut doc, &at(0, 0), DEFAULT_LEVELS, &list).unwrap();
    assert_bookmarks_sound(&doc);
    let names_before = doc.bookmarks().len();
    assert!(names_before >= 2);
    // Delete the column of the heading in the table, which is after the
    // table of contents now.
    let table = doc
        .body
        .blocks
        .iter()
        .position(|b| b.as_table().is_some())
        .unwrap();
    let cell = |r: usize, c: usize| Pos::new(Path::body(table).cell_block(r, c, 0), 0);
    delete_columns(&mut doc, &cell(1, 1), &cell(1, 1));
    assert_bookmarks_sound(&doc);
    let toc = doc.tocs().remove(0);
    let fresh = entries(&doc, toc.levels.clone());
    assert_eq!(fresh.len(), 1);
    update_toc(&mut doc, &toc, &fresh).unwrap();
    assert_bookmarks_sound(&doc);
    assert_eq!(doc.tocs().len(), 1);
}

/// The text of the entries a rebuilt table of contents has.
fn rebuilt_texts(code: &str) -> Vec<String> {
    let mut doc = doc_with_file_toc(code);
    let toc = doc.tocs().remove(0);
    let list = entries(&doc, toc.levels.clone());
    update_toc(&mut doc, &toc, &list).unwrap();
    texts(&doc)[..2].to_vec()
}

#[test]
fn the_n_switch_leaves_page_numbers_out_for_all_or_some_levels() {
    // `\n` alone: no page numbers.
    assert_eq!(
        rebuilt_texts(" TOC \\o \"1-2\" \\h \\n "),
        ["Alpha", "Beta"]
    );
    // For levels: the others keep theirs (the entries' pages are 1 and 2).
    assert_eq!(
        rebuilt_texts(" TOC \\o \"1-2\" \\h \\n 2-2 "),
        ["Alpha\t1", "Beta"]
    );
    assert_eq!(
        rebuilt_texts(" TOC \\o \"1-2\" \\h \\n \"1-1\" "),
        ["Alpha", "Beta\t2"]
    );
    // The argument written against the switch, and the switch in capitals.
    assert_eq!(
        rebuilt_texts(" TOC \\o\"1-2\" \\h \\n1-1 "),
        ["Alpha", "Beta\t2"]
    );
    assert_eq!(rebuilt_texts(" TOC \\O \"1-2\" \\N "), ["Alpha", "Beta"]);
    // A switch after it is not taken for its argument.
    assert_eq!(
        rebuilt_texts(" TOC \\o \"1-2\" \\n \\h "),
        ["Alpha", "Beta"]
    );
}

#[test]
fn a_table_without_page_numbers_has_no_page_fields_and_keeps_its_links() {
    let mut doc = doc_with_file_toc(" TOC \\o \"1-2\" \\h \\n ");
    let toc = doc.tocs().remove(0);
    let list = entries(&doc, toc.levels.clone());
    update_toc(&mut doc, &toc, &list).unwrap();
    let first = doc.paragraph(&Path::body(0)).unwrap();
    assert!(first.runs.iter().any(|r| r.link.is_some()));
    assert!(first.runs.iter().all(|r| {
        !matches!(&r.annotation, Some(Annotation::FieldCode(c)) if c.contains("PAGEREF"))
    }));
    assert!(first.runs.iter().all(|r| r.kind != Inline::Tab));
}
