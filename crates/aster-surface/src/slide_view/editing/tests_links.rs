//! Tests of links in the slide view: finding and following them, making and
//! taking them off, the address typed as text, and what deleting and
//! copying slides does to them.

use std::sync::Arc;

use aster_slides::edit::TextPos;
use aster_slides::link::links_of;
use aster_slides::{LinkKind, Presentation};

use super::*;
use crate::slide_view::SlideView;
use crate::text_surface::ImeEvent;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn presentation() -> Presentation {
    aster_ooxml::pptx::read(aster_ooxml::pptx_save::blank::presentation(&NAMES)).unwrap()
}

/// A view of three slides; the second (index 1) has a text box saying
/// "see the site now" with the caret at its end.
fn view() -> SlideView {
    let mut view = SlideView::new(Arc::new(presentation()));
    view.resize(1600, 1000, 1.0);
    view.render();
    view.add_slide(4);
    view.add_slide(4);
    view.add_slide(4);
    view.go_to(1);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("see the site now"));
    view
}

fn shape(view: &SlideView) -> usize {
    view.selection().shape().expect("a shape")
}

fn select(view: &mut SlideView, from: usize, to: usize) {
    let shape = shape(view);
    view.selection = Selection::Text {
        shape,
        cell: None,
        anchor: TextPos::new(0, from),
        caret: TextPos::new(0, to),
    };
}

/// The middle of the character at byte `offset` of the box's first paragraph.
fn point(view: &mut SlideView, offset: usize) -> (f64, f64) {
    let index = shape(view);
    let laid = view.text_layout(index, None).unwrap();
    let presentation = view.presentation.clone();
    let found = &presentation.slides[view.current].shapes[index];
    let (rect, _) = view.placed(found);
    let (x, top, height) = SlideView::caret_box(&laid.paras[0], offset);
    let (next, _, _) = SlideView::caret_box(&laid.paras[0], offset + 1);
    (rect.x0 + (x + next) / 2.0, rect.y0 + top + height / 2.0)
}

fn url() -> LinkKind {
    LinkKind::address("https://example.com/a").unwrap()
}

fn text_links(view: &SlideView) -> Vec<Option<aster_slides::Link>> {
    view.presentation().slides[view.current()].shapes[shape(view)]
        .text
        .as_ref()
        .unwrap()
        .paragraphs[0]
        .runs
        .iter()
        .map(|r| r.link.clone())
        .collect()
}

#[test]
fn a_link_on_a_selection_is_found_followed_and_undone() {
    let mut view = view();
    // "site" is bytes 8 to 12.
    select(&mut view, 8, 12);
    assert!(view.can_set_link());
    assert_eq!(view.link_state(), LinkState::None);
    assert!(view.set_link(Some(url()), Some("the tip".into())));
    assert_eq!(
        view.link_state(),
        LinkState::One {
            link: aster_slides::Link::new(url()).with_tooltip(Some("the tip".into())),
            text: "site".into()
        }
    );
    assert_eq!(text_links(&view).len(), 3);
    // On the linked word.
    let (x, y) = point(&mut view, 9);
    assert_eq!(
        view.link_at(x, y),
        Some(LinkTarget::Address("https://example.com/a".into()))
    );
    let hint = view.link_hint_at(x, y).unwrap();
    assert_eq!(hint.tooltip.as_deref(), Some("the tip"));
    // On other words of the same box, and away from the box, no link.
    let (x2, y2) = point(&mut view, 1);
    assert_eq!(view.link_at(x2, y2), None);
    assert_eq!(view.link_at(5.0, 5.0), None);
    // Following hands the address back; nothing changes in the view.
    let version = view.version();
    assert_eq!(
        view.follow_link_at(x, y),
        Some(LinkFollow::Open("https://example.com/a".into()))
    );
    assert_eq!(view.follow_link_at(x2, y2), None);
    assert_eq!(view.version(), version);
    // One undo takes it away and one redo brings it back.
    assert!(view.undo());
    assert_eq!(text_links(&view), vec![None]);
    assert!(view.redo());
    assert_eq!(text_links(&view).len(), 3);
    // Taking it off: a caret inside the link is the whole link.
    view.selection = Selection::Text {
        shape: shape(&view),
        cell: None,
        anchor: TextPos::new(0, 10),
        caret: TextPos::new(0, 10),
    };
    assert!(view.can_remove_link());
    assert!(view.set_link(None, None));
    assert_eq!(text_links(&view), vec![None]);
    assert!(!view.set_link(None, None));
}

#[test]
fn only_web_and_mail_addresses_can_be_set_and_nothing_else_is_opened() {
    let mut view = view();
    select(&mut view, 8, 12);
    assert!(!view.set_link(Some(LinkKind::Address("file:///etc/passwd".into())), None));
    assert!(!view.set_link(Some(LinkKind::Other("C:\\a.xlsx".into())), None));
    assert!(!view.set_link(Some(LinkKind::Slide(12345)), None));
    assert_eq!(text_links(&view), vec![None]);
    assert!(LinkKind::address("javascript:alert(1)").is_err());
    // A hostile link from a file is shown, and refused when followed.
    let index = shape(&view);
    let current = view.current;
    let slide = &mut Arc::make_mut(&mut view.presentation).slides[current];
    slide.shapes[index].text.as_mut().unwrap().paragraphs[0].runs[0].link = Some(
        aster_slides::Link::new(LinkKind::Other("file:///etc/passwd".into())),
    );
    view.forget(None);
    let (x, y) = point(&mut view, 2);
    assert_eq!(
        view.link_at(x, y),
        Some(LinkTarget::Other("file:///etc/passwd".into()))
    );
    assert_eq!(
        view.follow_link_at(x, y),
        Some(LinkFollow::NotFollowed("file:///etc/passwd".into()))
    );
    // Even an address-looking link with a bad character is not opened.
    assert_eq!(
        view.follow_link(&LinkTarget::Address("https://a.cn/\u{1}".into())),
        LinkFollow::NotFollowed("https://a.cn/\u{1}".into())
    );
}

#[test]
fn typing_at_the_ends_of_a_link_does_not_extend_it_and_inside_does() {
    let mut view = view();
    select(&mut view, 8, 12);
    assert!(view.set_link(Some(url()), None));
    let index = shape(&view);
    let caret = |view: &mut SlideView, at: usize| {
        view.selection = Selection::Text {
            shape: index,
            cell: None,
            anchor: TextPos::new(0, at),
            caret: TextPos::new(0, at),
        };
    };
    caret(&mut view, 12);
    assert!(view.type_text("!"));
    caret(&mut view, 8);
    assert!(view.type_text("<"));
    caret(&mut view, 11);
    assert!(view.type_text("-"));
    let body = view.presentation().slides[view.current()].shapes[index]
        .text
        .clone()
        .unwrap();
    assert_eq!(body.paragraphs[0].text(), "see the <si-te! now");
    let linked: String = body.paragraphs[0]
        .runs
        .iter()
        .filter(|r| r.link.is_some())
        .map(|r| r.text.as_str())
        .collect();
    assert_eq!(linked, "si-te");
}

#[test]
fn a_shape_with_a_link_follows_it_in_the_editor_and_the_show() {
    let mut view = view();
    view.go_to(1);
    // A rectangle over the text box's place, filled: it has the link.
    assert!(view.insert_shape(NewShape::Rect));
    let index = shape(&view);
    assert!(view.can_set_link());
    assert_eq!(view.link_state(), LinkState::None);
    assert!(view.set_link(Some(LinkKind::Next), None));
    let current = view.current;
    let rect = view.presentation().slides[current].shapes[index].frame;
    let (x, y) = at_slide(&view, rect.x + rect.width / 2, rect.y + rect.height / 2);
    assert_eq!(view.link_at(x, y), Some(LinkTarget::Next));
    assert_eq!(view.follow_link_at(x, y), Some(LinkFollow::Done));
    assert_eq!(view.current(), 2);
    // In the show the same link steps on, and "end show" ends it.
    view.go_to(1);
    view.start_show();
    let (x, y) = at_slide(&view, rect.x + rect.width / 2, rect.y + rect.height / 2);
    assert_eq!(
        view.follow_link_at(x, y),
        Some(LinkFollow::Done),
        "next from slide 2"
    );
    assert_eq!(view.current(), 2);
    assert_eq!(view.follow_link(&LinkTarget::EndShow), LinkFollow::Ended);
    assert!(!view.is_presenting());
    // The shape covering a linked one without a link takes the click.
    view.go_to(1);
    assert!(view.insert_shape(NewShape::Ellipse));
    let top = shape(&view);
    assert_ne!(top, index);
    let (x, y) = at_slide(&view, rect.x + rect.width / 2, rect.y + rect.height / 2);
    // Both are placed in the middle of the slide: the ellipse is on top.
    assert_eq!(view.link_at(x, y), None);
}

fn at_slide(view: &SlideView, x: i64, y: i64) -> (f64, f64) {
    let (page, per) = view.page();
    (page.x0 + x as f64 * per, page.y0 + y as f64 * per)
}

#[test]
fn slide_links_follow_the_slide_and_go_with_a_deleted_one() {
    let mut view = view();
    let third = view.presentation().slides[2].id;
    assert_ne!(third, 0);
    let ids: Vec<u64> = view.presentation().slides.iter().map(|s| s.id).collect();
    assert!(ids.iter().all(|&i| i != 0));
    assert_eq!(
        ids.iter().collect::<std::collections::HashSet<_>>().len(),
        ids.len()
    );
    let index = shape(&view);
    select(&mut view, 8, 12);
    assert!(view.set_link(Some(LinkKind::Slide(third)), None));
    let (x, y) = point(&mut view, 9);
    assert_eq!(view.link_at(x, y), Some(LinkTarget::Slide(2)));
    // Moving slides does not break it.
    assert!(view.move_slide(2, 0));
    view.go_to(2);
    view.select_shape(index);
    let (x, y) = point(&mut view, 9);
    assert_eq!(view.link_at(x, y), Some(LinkTarget::Slide(0)));
    assert_eq!(view.follow_link_at(x, y), Some(LinkFollow::Done));
    assert_eq!(view.current(), 0);
    // Deleting the slide takes the link, in the same step as the deletion.
    view.go_to(2);
    assert_eq!(links_of(&view.presentation().slides[2]).len(), 1);
    view.go_to(0);
    let depth = view.depth();
    assert!(view.delete_slide());
    assert_eq!(view.depth(), depth + 1);
    let all: usize = view
        .presentation()
        .slides
        .iter()
        .map(|s| links_of(s).len())
        .sum();
    assert_eq!(all, 0);
    // One undo brings back the slide and the link.
    assert!(view.undo());
    let all: usize = view
        .presentation()
        .slides
        .iter()
        .map(|s| links_of(s).len())
        .sum();
    assert_eq!(all, 1);
    assert_eq!(view.presentation().slides.len(), 4);
    // A copy of the slide is a slide of its own: the link stays with the
    // original.
    view.go_to(0);
    assert!(view.duplicate_slide());
    let ids: Vec<u64> = view.presentation().slides.iter().map(|s| s.id).collect();
    assert_eq!(
        ids.iter().collect::<std::collections::HashSet<_>>().len(),
        ids.len()
    );
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn a_missing_slide_is_reported_and_a_jump_goes_where_it_says() {
    let mut view = view();
    assert_eq!(
        view.follow_link(&LinkTarget::MissingSlide),
        LinkFollow::Missing
    );
    assert_eq!(
        view.follow_link(&LinkTarget::Slide(40)),
        LinkFollow::Missing
    );
    view.go_to(0);
    assert_eq!(view.follow_link(&LinkTarget::Last), LinkFollow::Done);
    assert_eq!(view.current(), view.count() - 1);
    assert_eq!(view.follow_link(&LinkTarget::First), LinkFollow::Done);
    assert_eq!(view.current(), 0);
    assert_eq!(view.follow_link(&LinkTarget::Next), LinkFollow::Done);
    assert_eq!(view.current(), 1);
    assert_eq!(view.follow_link(&LinkTarget::Previous), LinkFollow::Done);
    assert_eq!(view.current(), 0);
    // In the show, "next" past the last slide ends the show.
    view.go_to(view.count() - 1);
    view.start_show();
    assert_eq!(view.follow_link(&LinkTarget::Next), LinkFollow::Ended);
    assert!(!view.is_presenting());
}

#[test]
fn a_typed_address_becomes_a_link_in_a_step_of_its_own() {
    let mut view = view();
    let index = shape(&view);
    // Clear the box, then type an address and a space.
    view.selection = Selection::Text {
        shape: index,
        cell: None,
        anchor: TextPos::new(0, 0),
        caret: TextPos::new(0, 16),
    };
    assert!(view.delete(false));
    assert!(view.type_text("go to www.example.com"));
    // Not yet: no space after it.
    assert!(text_links(&view).iter().all(Option::is_none));
    let depth = view.depth();
    assert!(view.type_text(" "));
    let body = view.presentation().slides[view.current()].shapes[index]
        .text
        .clone()
        .unwrap();
    let linked: Vec<(&str, &Option<aster_slides::Link>)> = body.paragraphs[0]
        .runs
        .iter()
        .map(|r| (r.text.as_str(), &r.link))
        .collect();
    assert_eq!(linked.len(), 3, "{linked:?}");
    assert_eq!(linked[1].0, "www.example.com");
    assert_eq!(
        linked[1].1.as_ref().unwrap().kind,
        LinkKind::Address("http://www.example.com".into())
    );
    assert_eq!(linked[2].0, " ");
    // The link is a step of its own (the space joins the typing before it);
    // one undo takes the link away and leaves the text.
    assert_eq!(view.depth(), depth + 1);
    assert!(view.undo());
    let body = view.presentation().slides[view.current()].shapes[index]
        .text
        .clone()
        .unwrap();
    assert_eq!(body.paragraphs[0].text(), "go to www.example.com ");
    assert!(body.paragraphs[0].runs.iter().all(|r| r.link.is_none()));
    // Return does it too, and plain words do not.
    assert!(view.redo());
    let end = view.presentation().slides[view.current()].shapes[index]
        .text
        .as_ref()
        .unwrap()
        .end();
    view.selection = Selection::Text {
        shape: index,
        cell: None,
        anchor: end,
        caret: end,
    };
    assert!(view.type_text("then https://a.cn/x?y=1."));
    assert!(view.enter(false));
    let body = view.presentation().slides[view.current()].shapes[index]
        .text
        .clone()
        .unwrap();
    assert_eq!(body.paragraphs.len(), 2);
    let kinds: Vec<_> = body.paragraphs[0]
        .runs
        .iter()
        .filter_map(|r| r.link.as_ref().map(|l| (r.text.clone(), l.kind.clone())))
        .collect();
    assert_eq!(kinds.len(), 2, "{kinds:?}");
    assert_eq!(
        kinds[1],
        (
            "https://a.cn/x?y=1".to_owned(),
            LinkKind::Address("https://a.cn/x?y=1".into())
        )
    );
    assert!(view.type_text("plain words "));
    let body = view.presentation().slides[view.current()].shapes[index]
        .text
        .clone()
        .unwrap();
    assert!(body.paragraphs[1].runs.iter().all(|r| r.link.is_none()));
}

#[test]
fn nothing_is_followed_or_changed_while_composing() {
    let mut view = view();
    select(&mut view, 8, 12);
    assert!(view.set_link(Some(url()), None));
    let (x, y) = point(&mut view, 9);
    let index = shape(&view);
    view.selection = Selection::Text {
        shape: index,
        cell: None,
        anchor: TextPos::new(0, 0),
        caret: TextPos::new(0, 0),
    };
    assert!(view.ime(ImeEvent::Preedit {
        text: "ni".into(),
        cursor: None
    }));
    assert!(view.is_composing());
    assert_eq!(view.link_at(x, y), None);
    assert_eq!(view.follow_link_at(x, y), None);
    // A command ends the composition first, as the other commands do.
    select_text_all(&mut view);
    view.set_link(None, None);
    assert!(!view.is_composing());
}

fn select_text_all(view: &mut SlideView) {
    let index = shape(view);
    let end = view.presentation().slides[view.current()].shapes[index]
        .text
        .as_ref()
        .unwrap()
        .end();
    view.selection = Selection::Text {
        shape: index,
        cell: None,
        anchor: TextPos::new(0, 0),
        caret: end,
    };
}

#[test]
fn copied_shapes_keep_their_links_inside_a_presentation_and_lose_slide_links_elsewhere() {
    let mut view = view();
    let third = view.presentation().slides[2].id;
    assert!(view.insert_shape(NewShape::Rect));
    assert!(view.set_link(Some(LinkKind::Slide(third)), None));
    let clip = view.copy_shapes(false).unwrap();
    // Within this presentation, on another slide: the link stays.
    view.go_to(3);
    let outcome = view.paste_shapes(&clip);
    assert_eq!(outcome.pasted, 1);
    let pasted = view.presentation().slides[3]
        .shapes
        .last()
        .unwrap()
        .link
        .clone();
    assert_eq!(pasted.map(|l| l.kind), Some(LinkKind::Slide(third)));
    // In another presentation the link to a slide is dropped, a jump stays.
    let mut other = SlideView::new(Arc::new(presentation()));
    other.resize(1600, 1000, 1.0);
    other.render();
    other.add_slide(4);
    let outcome = other.paste_shapes(&clip);
    assert_eq!(outcome.pasted, 1);
    let pasted = other.presentation().slides[other.current()]
        .shapes
        .last()
        .unwrap();
    assert_eq!(pasted.link, None);
    let current = view.current();
    view.go_to(1);
    let index = shape_of_rect(&view);
    view.select_shape(index);
    assert!(view.set_link(Some(LinkKind::Next), None));
    let clip = view.copy_shapes(false).unwrap();
    let _ = current;
    other.paste_shapes(&clip);
    let pasted = other.presentation().slides[other.current()]
        .shapes
        .last()
        .unwrap();
    assert_eq!(
        pasted.link.as_ref().map(|l| l.kind.clone()),
        Some(LinkKind::Next)
    );
}

fn shape_of_rect(view: &SlideView) -> usize {
    view.presentation().slides[view.current()]
        .shapes
        .iter()
        .position(|s| {
            !s.inherited && s.geometry == aster_slides::Geometry::Rect && s.link.is_some()
        })
        .expect("the linked rectangle")
}

#[test]
fn linked_text_is_drawn_in_the_hyperlink_colour_and_underlined() {
    let mut view = view();
    // Make the text black and big so that its colour shows.
    select_text_all(&mut view);
    assert!(view.format(TextFormat::Size(40.0)));
    select(&mut view, 8, 12);
    assert!(view.set_link(Some(url()), None));
    view.forget(None);
    let pixmap = view.render().clone();
    // The default hyperlink blue (0563C1) shows, and without a link it
    // does not.
    let count_blue = |p: &vello_cpu::Pixmap| {
        p.data_as_u8_slice()
            .chunks(4)
            .filter(|px| {
                // Near 0563C1; the text's edge and the colour handling shift it a little.
                px[0] < 70 && (70..130).contains(&px[1]) && px[2] > 170 && px[3] > 200
            })
            .count()
    };
    let with = count_blue(&pixmap);
    assert!(with > 200, "{with}");
    assert!(view.set_link(None, None));
    view.forget(None);
    let without = count_blue(view.render());
    assert!(without < with / 4, "{without} {with}");
}
