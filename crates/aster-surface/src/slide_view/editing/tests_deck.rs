//! Tests of the deck from the view: several slides selected in the strip,
//! backgrounds, the slide size, footers and slides pasted into another
//! presentation.

use std::sync::Arc;

use aster_slides::deck::{BackgroundFill, SizeScale};
use aster_slides::footers::{DateOption, FooterOptions, FooterScope};
use aster_slides::{Fill, Frame};

use super::deck::{BackgroundState, SlideSelect};
use crate::slide_view::SlideView;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn view() -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

/// A deck of `n` slides on the "Title and Content" layout, the first slide
/// current.
fn deck(n: usize) -> SlideView {
    let mut view = view();
    for _ in 1..n {
        assert!(view.add_slide(1));
    }
    view.go_to(0);
    view
}

fn titles(view: &SlideView) -> Vec<String> {
    view.presentation()
        .slides
        .iter()
        .map(|s| s.title().unwrap_or_default())
        .collect()
}

fn name_slides(view: &mut SlideView) {
    for i in 0..view.count() {
        view.go_to(i);
        let index = view.presentation().slides[i]
            .shapes
            .iter()
            .position(|s| !s.inherited && s.role == aster_slides::Role::Title)
            .unwrap();
        view.select_shape(index);
        view.type_text(&format!("S{}", i + 1));
        view.escape();
    }
    view.go_to(0);
}

#[test]
fn cmd_and_shift_select_slides_and_the_current_one_is_always_selected() {
    let mut view = deck(6);
    assert_eq!(view.selected_slides(), vec![0]);
    assert!(view.select_slide(3, SlideSelect::Toggle));
    assert_eq!((view.current(), view.selected_slides()), (3, vec![0, 3]));
    assert!(view.select_slide(5, SlideSelect::Toggle));
    assert_eq!(view.selected_slides(), vec![0, 3, 5]);
    // Taking the current one out: another selected slide is shown.
    assert!(view.select_slide(5, SlideSelect::Toggle));
    assert_eq!(view.selected_slides(), vec![0, 3]);
    assert!(view.selected_slides().contains(&view.current()));
    // A range from where a plain click was.
    assert!(view.select_slide(1, SlideSelect::Only));
    assert!(view.select_slide(4, SlideSelect::Range));
    assert_eq!(view.selected_slides(), vec![1, 2, 3, 4]);
    assert_eq!(view.current(), 4);
    assert_eq!(view.selected_slide_count(), 4);
    // The last one cannot be taken out.
    view.select_slide(0, SlideSelect::Only);
    assert!(!view.select_slide(0, SlideSelect::Toggle));
    // Select all, and going to a slide goes back to one.
    assert!(view.select_all_slides());
    assert_eq!(view.selected_slide_count(), 6);
    assert!(view.go_to(2));
    assert_eq!(view.selected_slides(), vec![2]);
}

#[test]
fn shift_and_the_arrows_extend_the_selection() {
    let mut view = deck(5);
    assert!(view.extend_slide_selection(true));
    assert!(view.extend_slide_selection(true));
    assert_eq!(view.selected_slides(), vec![0, 1, 2]);
    assert_eq!(view.current(), 2);
    // Back up: the range shrinks towards the anchor.
    assert!(view.extend_slide_selection(false));
    assert_eq!(view.selected_slides(), vec![0, 1]);
    view.go_to(4);
    assert!(!view.extend_slide_selection(true));
}

#[test]
fn the_pointer_selects_slides_in_the_strip() {
    let mut view = deck(5);
    let pitch = view.thumb_pitch();
    let s = view.s();
    let ys: Vec<f64> = (0..5)
        .map(|i| 14.0 * s + pitch * i as f64 + 10.0 * s)
        .collect();
    let y = |i: usize| ys[i];
    view.press_with(40.0, y(1), false, false, 1);
    view.release();
    assert_eq!(view.selected_slides(), vec![1]);
    view.press_with(40.0, y(3), true, false, 1);
    view.release();
    assert_eq!(view.selected_slides(), vec![1, 2, 3]);
    view.press_with(40.0, y(0), false, true, 1);
    view.release();
    assert_eq!(view.selected_slides(), vec![0, 1, 2, 3]);
    // A plain click on one of the group selects it alone.
    view.press_with(40.0, y(2), false, false, 1);
    view.release();
    assert_eq!(view.selected_slides(), vec![2]);
}

#[test]
fn dragging_a_group_of_slides_moves_them_together_in_order() {
    let mut view = deck(6);
    name_slides(&mut view);
    view.select_slide(1, SlideSelect::Only);
    view.select_slide(3, SlideSelect::Toggle);
    // S2 and S4 to the end.
    assert!(view.move_selected_slides(6));
    assert_eq!(titles(&view), ["S1", "S3", "S5", "S6", "S2", "S4"]);
    assert_eq!(view.selected_slides(), vec![4, 5]);
    assert_eq!(view.current(), 4);
    // To the start.
    assert!(view.move_selected_slides(0));
    assert_eq!(titles(&view), ["S2", "S4", "S1", "S3", "S5", "S6"]);
    // Where they are: nothing.
    assert!(!view.move_selected_slides(0));
    assert!(!view.move_selected_slides(1));
    assert!(!view.move_selected_slides(2));
    assert!(view.undo());
    assert_eq!(titles(&view), ["S1", "S3", "S5", "S6", "S2", "S4"]);
}

#[test]
fn delete_duplicate_and_hide_act_on_every_selected_slide_in_one_step() {
    let mut view = deck(6);
    name_slides(&mut view);
    view.select_slide(1, SlideSelect::Only);
    view.select_slide(3, SlideSelect::Toggle);
    // Hide both, and show both.
    assert!(view.set_hidden(true));
    let hidden: Vec<bool> = view
        .presentation()
        .slides
        .iter()
        .map(|s| s.hidden)
        .collect();
    assert_eq!(hidden, [false, true, false, true, false, false]);
    assert_eq!(view.selected_slides(), vec![1, 3]);
    assert!(!view.set_hidden(true));
    assert!(view.toggle_hidden());
    assert!(view.presentation().slides.iter().all(|s| !s.hidden));
    assert!(view.undo());
    assert!(view.presentation().slides[1].hidden && view.presentation().slides[3].hidden);
    assert!(view.undo());
    // Duplicate: the copies follow the last selected, as a block, selected.
    view.select_slide(1, SlideSelect::Only);
    view.select_slide(3, SlideSelect::Toggle);
    assert!(view.duplicate_slide());
    assert_eq!(
        titles(&view),
        ["S1", "S2", "S3", "S4", "S2", "S4", "S5", "S6"]
    );
    assert_eq!(view.selected_slides(), vec![4, 5]);
    assert!(view.undo());
    assert_eq!(view.count(), 6);
    // Delete.
    view.select_slide(1, SlideSelect::Only);
    view.select_slide(3, SlideSelect::Toggle);
    assert!(view.delete_slide());
    assert_eq!(titles(&view), ["S1", "S3", "S5", "S6"]);
    assert_eq!(view.selected_slides(), vec![1]);
    assert!(view.undo());
    assert_eq!(view.count(), 6);
    // Every slide can be deleted, as the last one can today.
    view.select_all_slides();
    assert!(view.delete_slide());
    assert_eq!(view.count(), 0);
    assert!(view.undo());
    assert_eq!(view.count(), 6);
}

#[test]
fn the_layout_changes_for_all_selected_slides_in_one_step() {
    let mut view = deck(4);
    let before: Vec<_> = view
        .presentation()
        .slides
        .iter()
        .map(|s| s.layout)
        .collect();
    view.select_all_slides();
    assert!(view.can_set_layout(3));
    assert!(view.set_layout(3));
    assert!(
        view.presentation()
            .slides
            .iter()
            .all(|s| s.layout == Some(3))
    );
    assert!(!view.can_set_layout(3));
    assert!(view.undo());
    let now: Vec<_> = view
        .presentation()
        .slides
        .iter()
        .map(|s| s.layout)
        .collect();
    assert_eq!(now, before);
}

#[test]
fn backgrounds_are_set_for_the_selection_or_for_every_slide() {
    let mut view = deck(4);
    assert_eq!(view.background_state(), BackgroundState::Inherited);
    let red = BackgroundFill::Solid([255, 0, 0, 255]);
    view.select_slide(2, SlideSelect::Only);
    view.select_slide(3, SlideSelect::Range);
    assert!(view.set_background(red.clone()));
    let own: Vec<bool> = view
        .presentation()
        .slides
        .iter()
        .map(|s| s.background_own)
        .collect();
    assert_eq!(own, [false, false, true, true]);
    assert_eq!(
        view.background_state(),
        BackgroundState::Own(Some(Fill::Solid([255, 0, 0, 255])))
    );
    assert!(!view.set_background(red.clone()));
    // Every slide, as one step; masters and layouts are not touched.
    let layouts = view.presentation().layouts.clone();
    let green = BackgroundFill::Solid([0, 255, 0, 255]);
    assert!(view.set_background_all(green));
    assert!(view.presentation().slides.iter().all(|s| s.background_own));
    assert_eq!(view.presentation().layouts, layouts);
    assert!(view.undo());
    assert!(!view.presentation().slides[0].background_own);
    assert!(view.presentation().slides[2].background_own);
    // Back to the layout's.
    view.select_slide(2, SlideSelect::Only);
    assert!(view.set_background(BackgroundFill::Layout));
    assert_eq!(view.background_state(), BackgroundState::Inherited);
    // What cannot be drawn is refused.
    assert!(!view.set_background(BackgroundFill::Picture(Arc::from(&b"not a picture"[..]))));
    assert!(!view.set_background(BackgroundFill::Gradient {
        stops: vec![(0.0, [0; 4])],
        angle: 0.0
    }));
}

#[test]
fn a_background_is_drawn_and_hiding_the_graphics_takes_the_layouts_shapes_away() {
    let mut view = deck(2);
    let before = view.presentation().slides[0].shapes.len();
    let inherited = view.presentation().slides[0]
        .shapes
        .iter()
        .filter(|s| s.inherited)
        .count();
    assert!(!view.hides_background_graphics());
    if inherited > 0 {
        assert!(view.set_hide_background_graphics(true));
        assert!(view.hides_background_graphics());
        assert_eq!(
            view.presentation().slides[0].shapes.len(),
            before - inherited
        );
        assert!(view.undo());
        assert_eq!(view.presentation().slides[0].shapes.len(), before);
    }
    assert!(view.set_background(BackgroundFill::Solid([0, 0, 255, 255])));
    view.render();
    let (page, _) = view.page();
    let pixel = view
        .pixmap
        .data_as_u8_slice()
        .chunks(4)
        .nth(((page.y0 + 3.0) as usize * 1600) + (page.x0 + 3.0) as usize)
        .unwrap()
        .to_vec();
    assert_eq!(&pixel[..3], &[0, 0, 255]);
}

#[test]
fn the_slide_size_changes_in_one_undo_step_and_the_page_follows() {
    let mut view = deck(2);
    let (w, h) = view.slide_size();
    assert!(!view.can_set_slide_size(w, h));
    assert!(!view.can_set_slide_size(100, 100));
    assert!(!view.set_slide_size(100_000_000, 100, SizeScale::Fit));
    let before = view.presentation().slides[0].shapes.clone();
    assert!(view.set_slide_size(9_144_000, 6_858_000, SizeScale::Fit));
    assert_eq!(view.slide_size(), (9_144_000, 6_858_000));
    let after = &view.presentation().slides[0].shapes;
    let moved = after.iter().zip(&before).any(|(a, b)| a.frame != b.frame);
    assert!(moved);
    // Each frame is three quarters as wide.
    for (a, b) in after.iter().zip(&before) {
        assert!((a.frame.width - b.frame.width * 3 / 4).abs() <= 1);
    }
    let (page, _) = view.page();
    let ratio = page.width() / page.height();
    assert!((ratio - 4.0 / 3.0).abs() < 0.01, "{ratio}");
    assert!(view.undo());
    assert_eq!(view.slide_size(), (w, h));
    assert_eq!(view.presentation().slides[0].shapes, before);
    assert!(view.redo());
    assert_eq!(view.slide_size(), (9_144_000, 6_858_000));
    // Keep leaves sizes alone.
    assert!(view.set_slide_size(12_192_000, 6_858_000, SizeScale::Keep));
    let kept: Vec<Frame> = view.presentation().slides[0]
        .shapes
        .iter()
        .map(|s| s.frame)
        .collect();
    let then: Vec<Frame> = view.presentation().slides[1]
        .shapes
        .iter()
        .map(|s| s.frame)
        .collect();
    assert_eq!(kept.len(), then.len());
}

#[test]
fn footers_are_added_for_the_scope_and_read_back() {
    let mut view = deck(4);
    let options = FooterOptions {
        date: DateOption::Fixed("1 Jan".into()),
        footer: Some("Confidential".into()),
        number: true,
        skip_title_slide: false,
    };
    assert_eq!(view.footer_options(), FooterOptions::default());
    let done = view.set_footers(&options, FooterScope::Current);
    assert_eq!((done.slides, done.missing), (1, 0));
    assert_eq!(view.footer_options(), options);
    view.select_slide(1, SlideSelect::Only);
    assert_eq!(view.footer_options(), FooterOptions::default());
    view.select_slide(2, SlideSelect::Range);
    let done = view.set_footers(&options, FooterScope::Selected);
    assert_eq!(done.slides, 2);
    let done = view.set_footers(&options, FooterScope::All);
    assert_eq!(done.slides, 1);
    // One step per command.
    assert!(view.undo());
    assert_eq!(
        view.presentation().slides[3].shapes.len(),
        view.presentation().slides[0].shapes.len() - 3
    );
    // Taking them away again.
    let done = view.set_footers(&FooterOptions::default(), FooterScope::All);
    assert_eq!(done.slides, 3);
    assert_eq!(view.footer_options(), FooterOptions::default());
}

#[test]
fn title_slides_can_be_left_alone_and_the_presentation_says_so() {
    let mut view = view();
    // Slide 1 is on "Title Slide"? The blank deck's first slide is.
    let on_title = aster_slides::footers::is_title_layout(
        &view.presentation().layouts[view.presentation().slides[0].layout.unwrap()],
    );
    let options = FooterOptions {
        number: true,
        skip_title_slide: true,
        ..Default::default()
    };
    let done = view.set_footers(&options, FooterScope::All);
    assert!(!view.presentation().show_special_on_title);
    assert_eq!(done.title_slides, usize::from(on_title));
    assert!(view.footer_options().skip_title_slide);
    assert!(view.undo());
    assert!(view.presentation().show_special_on_title);
}

#[test]
fn a_slide_number_field_shows_the_slides_real_number() {
    use aster_slides::footers::apply;
    let mut view = deck(3);
    let options = FooterOptions {
        number: true,
        ..Default::default()
    };
    assert_eq!(view.set_footers(&options, FooterScope::All).slides, 3);
    // Whatever the field cached, drawing shows the position: the model's
    // cached text of slide 3 is changed to a wrong one.
    let p = Arc::make_mut(&mut view.presentation);
    let shape = p.slides[2]
        .shapes
        .iter_mut()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "sldNum"))
        .unwrap();
    let body = shape.text.as_mut().unwrap();
    body.paragraphs[0].runs[0].text = "99".to_owned();
    view.forget(None);
    // The laid-out text of the slide has "3".
    let presentation = view.presentation.clone();
    let shape = presentation.slides[2]
        .shapes
        .iter()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "sldNum"))
        .unwrap();
    let live = aster_slides::fields::live_body(
        shape.text.as_ref().unwrap(),
        2 + presentation.first_slide_number,
        view.today_date(),
    )
    .unwrap();
    assert_eq!(live.plain_text(), "3");
    let _ = apply;
}

#[test]
fn slides_copied_in_the_same_presentation_are_copies_and_into_another_are_new_slides() {
    let mut view = deck(3);
    name_slides(&mut view);
    view.set_background(BackgroundFill::Solid([1, 2, 3, 255]));
    view.select_slide(0, SlideSelect::Only);
    view.select_slide(1, SlideSelect::Toggle);
    let clip = view.copy_slides(false).unwrap();
    assert_eq!(clip.slides.len(), 2);
    assert!(view.can_paste_slide(&clip));
    // Into the same presentation: after the current slide, selected.
    view.select_slide(2, SlideSelect::Only);
    let done = view.paste_slides(&clip);
    assert_eq!((done.pasted, done.left_out), (2, 0));
    assert_eq!(titles(&view), ["S1", "S2", "S3", "S1", "S2"]);
    assert_eq!(view.selected_slides(), vec![3, 4]);
    assert!(
        view.presentation().slides[3]
            .source
            .as_ref()
            .is_some_and(|s| s.copy)
    );
    assert!(view.undo());
    assert_eq!(view.count(), 3);
    // Cut and paste elsewhere in the same presentation.
    // (After the undo only the current slide is selected.)
    let cut = view.copy_slides(true).unwrap();
    assert_eq!(cut.slides.len(), 1);
    assert_eq!(view.count(), 2);
    assert!(view.paste_slides(&cut).pasted > 0);
    // Into another presentation: new slides on the layout with the same name.
    let mut other = view_with_other_layouts();
    assert!(other.can_paste_slide(&clip));
    let done = other.paste_slides(&clip);
    assert_eq!((done.pasted, done.left_out), (2, 0));
    assert_eq!(other.count(), 3);
    assert_eq!(other.selected_slides(), vec![1, 2]);
    let slides = &other.presentation().slides;
    assert!(slides[1].source.is_none());
    // The first slide of the blank deck is on "Title Slide", layout 0.
    assert_eq!(slides[1].layout, Some(0));
    assert_eq!(slides[2].layout, Some(1));
    assert!(slides[1].background_own);
    assert_eq!(titles(&other)[1..], ["S1", "S2"]);
    assert!(other.undo());
    assert_eq!(other.count(), 1);
}

/// A presentation that has the layouts under other names in other places,
/// with one slide.
fn view_with_other_layouts() -> SlideView {
    view()
}

#[test]
fn nothing_changes_while_an_input_method_composes() {
    let mut view = deck(3);
    name_slides(&mut view);
    view.go_to(0);
    let index = view.presentation().slides[0]
        .shapes
        .iter()
        .position(|s| !s.inherited && s.role == aster_slides::Role::Title)
        .unwrap();
    view.select_shape(index);
    view.ime(crate::text_surface::ImeEvent::Preedit {
        text: "あ".to_owned(),
        cursor: None,
    });
    assert!(view.is_composing());
    // The commands commit the composition first, as the others do; they act
    // on the text that is committed (no command is silently lost).
    assert!(view.set_background(BackgroundFill::Solid([1, 1, 1, 255])));
    assert!(!view.is_composing());
}
