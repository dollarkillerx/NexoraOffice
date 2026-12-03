//! The view in text boxes: entering by a click, editing, leaving, pictures
//! in a box, and finding text in one.

use std::sync::Arc;

use aster_writer::{
    Block, Document, Drawing, DrawingContent, Float, FloatAt, FloatAxis, FloatFrom, Inline,
    Margins, Paragraph, Path, Picture, Pos, Run, RunLook, Section, Story, StoryId, TextBox,
    TextBoxHost, TextBoxId, Wrap,
};

use super::*;
use crate::text_surface::ImeEvent;

const PNG: [u8; 70] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64, 0x60, 0xf8, 0x5f,
    0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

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

/// A floating box 120 by 60 points holding `blocks`, anchored in a
/// paragraph that says `text`; the box is at x 100 from the margin and 5
/// points under the top of the paragraph.
fn anchor(text: &str, blocks: Vec<Block>, y: i64) -> Block {
    let drawing = Drawing {
        size: (120 * 12_700, 60 * 12_700),
        content: DrawingContent::TextBox(TextBox {
            blocks,
            fill: None,
            line: None,
            insets: [0; 4],
            autofit: false,
            shape: None,
            direction: Default::default(),
        }),
        float: Some(Float {
            wrap_text: aster_writer::WrapText::BothSides,
            x: FloatAxis {
                from: FloatFrom::Margin,
                at: FloatAt::Offset(100 * 12_700),
            },
            y: FloatAxis {
                from: FloatFrom::Paragraph,
                at: FloatAt::Offset(y * 12_700),
            },
            wrap: Wrap::None,
            behind: false,
            distance: [0; 4],
            polygon: None,
        }),
        alt: None,
        vml: false,
    };
    let mut p = paragraph(text);
    p.runs
        .push(Run::object(Inline::Drawing(Arc::new(drawing)), look()));
    Block::paragraph(p)
}

fn picture_run() -> Run {
    Run::object(
        Inline::Drawing(Arc::new(Drawing {
            size: (30 * 12_700, 20 * 12_700),
            content: DrawingContent::Picture(Picture {
                image: Arc::from(PNG.to_vec()),
                crop: [0.0; 4],
            }),
            float: None,
            alt: None,
            vml: false,
        })),
        look(),
    )
}

fn id(nth: u32) -> StoryId {
    StoryId::TextBox(TextBoxId {
        host: TextBoxHost::Body,
        nth,
    })
}

fn in_box(story: StoryId, block: usize, offset: usize) -> Pos {
    Pos::new(Path::in_story(story, block), offset)
}

fn body(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

/// Body: "first line", a paragraph anchoring box 0 ("alpha", "beta"), then
/// 5 lines; the box is under its anchor paragraph's line.
fn sample() -> Document {
    let mut blocks = vec![
        pb("first line"),
        anchor("anchor", vec![pb("alpha"), pb("beta")], 5),
    ];
    blocks.extend((0..5).map(|i| pb(&format!("tail {i}"))));
    Document {
        body: Story { blocks, part: None },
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

fn window_point(view: &DocView, page: usize, x: f32, y: f32) -> (f64, f64) {
    let rect = view.page_rect(page);
    let ppp = view.pixels_per_point();
    (rect.x0 + f64::from(x) * ppp, rect.y0 + f64::from(y) * ppp)
}

/// Where a place is in the window.
fn at(view: &DocView, pos: &Pos) -> (f64, f64) {
    let caret = view.layout().caret(pos).expect("a place on a page");
    window_point(
        view,
        caret.page,
        caret.x + 0.3,
        caret.top + caret.height / 2.0,
    )
}

fn click_at(view: &mut DocView, (x, y): (f64, f64), clicks: u8) -> bool {
    let changed = view.press(x, y, clicks, false);
    view.release();
    changed
}

fn box_texts(view: &DocView, story: StoryId) -> Vec<String> {
    view.document()
        .paragraphs_in(story)
        .iter()
        .map(|(_, p)| p.text())
        .collect()
}

#[test]
fn a_click_on_the_text_of_a_box_puts_the_caret_there_and_esc_goes_back() {
    let mut view = view_of(sample());
    let story = id(0);
    assert_eq!(view.in_text_box(), None);
    let point = at(&view, &in_box(story, 0, 3));
    click_at(&mut view, point, 1);
    assert_eq!(view.active_story(), story);
    assert_eq!(view.in_text_box(), Some(story));
    assert_eq!(view.caret().unwrap(), &in_box(story, 0, 3));
    let (page, frame) = view.text_box_frame().unwrap();
    assert_eq!(page, 0);
    assert!((frame.width() - 120.0).abs() < 0.01);
    // Typing and Enter go into the box.
    assert!(view.type_text("X"));
    assert!(view.enter());
    assert!(view.type_text("Y"));
    assert_eq!(box_texts(&view, story), ["alpX", "Yha", "beta"]);
    assert_eq!(
        view.document().paragraph(&Path::body(0)).unwrap().text(),
        "first line"
    );
    // Esc: back in the paragraph that anchors the box, after the anchor.
    assert!(view.leave_text_box());
    assert_eq!(view.in_text_box(), None);
    assert_eq!(view.caret().unwrap(), &body(1, "anchor\u{fffc}".len()));
    assert!(!view.leave_text_box());
    // Back in again, and a click in the body goes to the body.
    let point = at(&view, &in_box(story, 1, 1));
    click_at(&mut view, point, 1);
    assert_eq!(view.in_text_box(), Some(story));
    let point = at(&view, &body(4, 2));
    click_at(&mut view, point, 1);
    assert_eq!(view.in_text_box(), None);
    assert_eq!(view.caret().unwrap(), &body(4, 2));
}

#[test]
fn the_caret_keys_stay_in_the_box_and_a_selection_does_not_leave_it() {
    let mut view = view_of(sample());
    let story = id(0);
    let point = at(&view, &in_box(story, 0, 2));
    click_at(&mut view, point, 1);
    assert!(view.move_caret(Move::LineEnd, false));
    assert_eq!(view.caret().unwrap(), &in_box(story, 0, 5));
    assert!(view.move_caret(Move::Down, false));
    assert_eq!(view.caret().unwrap().path, Path::in_story(story, 1));
    // Down past the last line: the end of the box, not the next paragraph
    // of the body.
    view.move_caret(Move::Down, false);
    assert_eq!(view.caret().unwrap(), &in_box(story, 1, 4));
    view.move_caret(Move::Up, false);
    view.move_caret(Move::Up, false);
    assert_eq!(view.caret().unwrap(), &in_box(story, 0, 0));
    assert!(view.move_caret(Move::DocEnd, true));
    assert_eq!(view.selected_text(), "alpha\nbeta");
    assert!(!view.selection_rects().is_empty());
    view.select_all();
    assert_eq!(view.selected_text(), "alpha\nbeta");
    // Dragging from the box to a body line stays in the box.
    let from = at(&view, &in_box(story, 0, 1));
    let out = at(&view, &body(4, 3));
    view.press(from.0, from.1, 1, false);
    view.drag(out.0, out.1);
    view.release();
    let sel = view.caret().unwrap();
    assert_eq!(sel.path.story, story);
}

#[test]
fn formatting_lists_and_undo_work_in_a_box() {
    let mut view = view_of(sample());
    let story = id(0);
    let point = at(&view, &in_box(story, 0, 1));
    click_at(&mut view, point, 1);
    view.select_all();
    assert!(view.command(DocCommand::Bold));
    let bold = |view: &DocView| {
        view.document()
            .paragraphs_in(story)
            .iter()
            .all(|(_, p)| p.runs.iter().all(|r| r.look.bold))
    };
    assert!(bold(&view));
    assert!(view.command(DocCommand::Numbering));
    let labels: Vec<String> = view
        .document()
        .paragraphs_in(story)
        .iter()
        .map(|(_, p)| p.label.as_ref().map(|l| l.text.clone()).unwrap_or_default())
        .collect();
    assert_eq!(labels, ["1.", "2."]);
    // Undo takes the list away, then the bold; the selection is back in the
    // box each time.
    assert!(view.undo());
    assert_eq!(view.in_text_box(), Some(story));
    assert!(bold(&view));
    assert!(view.undo());
    assert!(!bold(&view));
    assert_eq!(view.in_text_box(), Some(story));
    assert!(view.redo());
    assert!(bold(&view));
    // Pasting text and a fragment with a text box in it.
    view.set_selection(in_box(story, 1, 4), in_box(story, 1, 4));
    assert!(view.paste_text("!\nnext"));
    assert_eq!(box_texts(&view, story), ["alpha", "beta!", "next"]);
    assert!(view.paste_fragment(&[anchor("x", vec![pb("deep")], 0)]));
    // A box is not pasted into a box (boxes in boxes come from files).
    assert!(view.document().text_box_sites_in(story).is_empty());
    assert!(view.undo());
    assert!(view.undo());
    assert_eq!(box_texts(&view, story), ["alpha", "beta"]);
}

#[test]
fn a_picture_in_a_box_is_selected_resized_and_deleted() {
    let mut text = paragraph("pic: ");
    text.runs.push(picture_run());
    let doc = Document {
        body: Story {
            blocks: vec![
                pb("first line"),
                anchor("anchor", vec![Block::paragraph(text), pb("beta")], 5),
            ],
            part: None,
        },
        last_section: Arc::new(small()),
        ..Document::default()
    };
    let mut view = view_of(doc);
    let story = id(0);
    let rect = view.layout().pages[0]
        .items
        .iter()
        .find_map(|item| match item {
            aster_layout::Item::Picture(p) => Some(p.rect),
            _ => None,
        })
        .expect("the picture is drawn");
    let centre = window_point(
        &view,
        0,
        (rect.x0 + rect.x1) / 2.0,
        (rect.y0 + rect.y1) / 2.0,
    );
    click_at(&mut view, centre, 1);
    let info = view.selected_object().expect("the picture is selected");
    assert_eq!(info.pos, in_box(story, 0, 5));
    assert!(info.inline);
    let size = info.size;
    // Resize by the bottom right corner.
    let corner = window_point(&view, 0, info.rect.x1, info.rect.y1);
    view.press(corner.0, corner.1, 1, false);
    assert!(view.is_resizing());
    view.drag(corner.0 + 10.0, corner.1 + 10.0);
    assert!(view.release());
    let after = view.selected_object().unwrap().size;
    assert!(after.0 > size.0, "{after:?} {size:?}");
    // Delete removes it and leaves the text.
    assert!(view.backspace(Unit::Cluster));
    assert_eq!(box_texts(&view, story), ["pic: ", "beta"]);
    assert!(view.undo());
    assert!(
        view.selected_object().is_some()
            || view
                .document()
                .paragraph(&in_box(story, 0, 0).path)
                .unwrap()
                .len()
                > 5
    );
}

#[test]
fn find_and_replace_reach_the_boxes_of_the_body() {
    let mut view = view_of(sample());
    let story = id(0);
    assert_eq!(
        view.set_find(DocQuery {
            pattern: "a".into(),
            case_sensitive: true,
            whole_word: false,
        }),
        9
    );
    // Every match is a place of the body or of the box; the box's come last.
    let last = view.hit(view.hit_count() - 1).unwrap();
    assert_eq!(last.0.path.story, story);
    // "alpha" is "a", "a" and "beta" has one; "anchor" and "tail" have one
    // each (five tails).
    let count = view.hit_count();
    assert_eq!(view.replace_all("o"), count);
    assert_eq!(box_texts(&view, story), ["olpho", "beto"]);
    assert!(view.undo());
    assert_eq!(box_texts(&view, story), ["alpha", "beta"]);
    // Stepping to a match in the box puts the caret in the box.
    view.set_find(DocQuery {
        pattern: "beta".into(),
        ..DocQuery::default()
    });
    assert!(view.find_step(true));
    assert_eq!(view.in_text_box(), Some(story));
    assert_eq!(view.selected_text(), "beta");
}

#[test]
fn a_box_in_a_header_is_entered_from_the_header_and_left_in_two_steps() {
    let mut document = sample();
    let header_box = anchor("head", vec![pb("in header")], 0);
    document.marginals = vec![Arc::new(Story {
        blocks: vec![header_box],
        part: None,
    })];
    let mut section = small();
    section.headers.default = Some(0);
    document.last_section = Arc::new(section);
    let mut view = view_of(document);
    let story = StoryId::TextBox(TextBoxId {
        host: TextBoxHost::Marginal(0),
        nth: 0,
    });
    // From the body a click on it is a click in the body.
    let (frame_page, frame) = (
        0,
        view.layout()
            .text_boxes(0)
            .into_iter()
            .find(|(s, _)| *s == story)
            .unwrap()
            .1,
    );
    let point = window_point(&view, frame_page, frame.x0 + 12.0, frame.y0 + 8.0);
    click_at(&mut view, point, 1);
    assert_eq!(view.in_text_box(), None);
    // Inside the header, it is entered.
    assert!(view.enter_header());
    let point = window_point(&view, 0, frame.x0 + 12.0, frame.y0 + 8.0);
    click_at(&mut view, point, 1);
    assert_eq!(view.in_text_box(), Some(story));
    assert!(view.in_marginal());
    assert_eq!(view.marginal_page(), Some(0));
    assert!(view.type_text("Z"));
    assert!(box_texts(&view, story)[0].contains('Z'));
    // Esc: to the header; Esc again: to the body.
    assert!(view.leave_marginal());
    assert_eq!(view.in_text_box(), None);
    assert!(view.in_marginal());
    assert!(view.leave_marginal());
    assert!(!view.in_marginal());
}

#[test]
fn nothing_happens_while_an_input_method_composes() {
    let mut view = view_of(sample());
    let story = id(0);
    let point = at(&view, &in_box(story, 0, 1));
    click_at(&mut view, point, 1);
    assert!(view.ime(ImeEvent::Preedit {
        text: "ni".into(),
        cursor: Some((2, 2)),
    }));
    assert!(!view.leave_text_box());
    let other = at(&view, &body(3, 1));
    assert!(!click_at(&mut view, other, 1));
    assert_eq!(view.in_text_box(), Some(story));
}

#[test]
fn typing_in_a_box_is_recorded_and_a_comment_can_be_made_there() {
    let mut view = view_of(sample());
    view.set_reviewer("Rae", "R");
    view.set_review_date(Some("2024-07-01T12:00:00Z"));
    assert!(view.set_tracking(true));
    let story = id(0);
    let point = at(&view, &in_box(story, 0, 3));
    click_at(&mut view, point, 1);
    assert_eq!(view.in_text_box(), Some(story));
    assert!(view.type_text("X"));
    assert!(view.enter());
    assert_eq!(box_texts(&view, story), ["alpX", "ha", "beta"]);
    let changes = view.changes();
    assert!(!changes.is_empty() && changes.iter().all(|c| c.author.as_deref() == Some("Rae")));
    // Deleting is recorded as well; the text stays as a deletion.
    assert!(view.backspace(super::modify::Unit::Cluster));
    assert!(view.has_tracked_changes());
    // A comment can be made in a box, and answered.
    view.set_selection(in_box(story, 0, 0), in_box(story, 0, 2));
    assert!(view.can_add_comment());
    let comment = view.add_comment("yes").unwrap();
    assert!(view.reply_comment(comment, "reply").is_some());
    assert!(view.delete_comment(comment));
    assert!(view.comments().is_empty());
    // Accepting everything leaves the document without changes; undo
    // brings them back.
    assert!(view.accept_all_changes());
    assert!(!view.has_tracked_changes());
    assert!(view.undo());
    assert!(view.has_tracked_changes());
}

#[test]
fn page_setup_breaks_and_endnotes_do_nothing_in_a_box_but_spacing_works() {
    let mut view = view_of(sample());
    let story = id(0);
    let point = at(&view, &in_box(story, 0, 2));
    click_at(&mut view, point, 1);
    assert_eq!(view.in_text_box(), Some(story));
    assert!(view.page_setup().is_none());
    assert!(view.current_section().is_none());
    assert!(!view.can_set_page_setup());
    assert!(!view.can_insert_section_break());
    assert!(!view.has_section_break());
    assert!(!view.can_insert_endnote());
    assert!(!view.insert_endnote());
    assert!(!view.insert_section_break(SectionBreak::NextPage));
    // A page break before has no meaning in a box; space does.
    assert!(!view.set_page_break_before(true));
    assert!(view.set_space_after(6.0));
    assert_eq!(view.paragraph_spacing().after, Some(6.0));
    assert!(view.undo());
    assert_eq!(view.paragraph_spacing().after, Some(0.0));
    // A column break has no meaning in a box: the text stays as it was.
    assert!(!view.insert_break(Break::Column));
    assert!(!view.can_style_cells());
    assert_eq!(box_texts(&view, story), ["alpha", "beta"]);
}

/// A box (in the body) that holds a box of its own.
fn nested_sample() -> Document {
    let mut blocks = vec![
        pb("first line"),
        anchor(
            "anchor",
            vec![pb("outer text"), anchor("inner", vec![pb("deep one")], 20)],
            5,
        ),
    ];
    blocks.extend((0..5).map(|i| pb(&format!("tail {i}"))));
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(small()),
        ..Document::default()
    }
}

#[test]
fn a_box_in_a_box_is_clicked_typed_in_formatted_and_undone() {
    let mut view = view_of(nested_sample());
    let inner = id(1);
    assert_eq!(view.document().text_box_sites().len(), 2);
    let point = at(&view, &in_box(inner, 0, 4));
    click_at(&mut view, point, 1);
    assert_eq!(view.in_text_box(), Some(inner));
    assert_eq!(view.caret().unwrap(), &in_box(inner, 0, 4));
    assert!(view.type_text("X"));
    assert_eq!(box_texts(&view, inner), ["deepX one"]);
    // The outer box has its own text, the box in it is one of its paragraphs.
    assert_eq!(
        view.document().text_box_texts(StoryId::Body)[0].text,
        "outer text\ninner\u{fffc}"
    );
    view.select_all();
    assert_eq!(view.selected_text(), "deepX one");
    assert!(view.command(DocCommand::Bold));
    assert!(
        view.document().paragraphs_in(inner)[0]
            .1
            .runs
            .iter()
            .all(|r| r.look.bold)
    );
    assert!(view.undo());
    assert!(view.undo());
    assert_eq!(box_texts(&view, inner), ["deep one"]);
    assert_eq!(view.in_text_box(), Some(inner));
    // A click in the outer box's own text goes to the outer box.
    let point = at(&view, &in_box(id(0), 0, 3));
    click_at(&mut view, point, 1);
    assert_eq!(view.in_text_box(), Some(id(0)));
}
