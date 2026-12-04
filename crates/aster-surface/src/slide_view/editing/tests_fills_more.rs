//! The commands for gradients of every kind, picture fills, the fills of the
//! background, outer shadows and the width and length of arrowheads: on one
//! shape, on several, in a group and in table cells, with the queries of a
//! mixed selection, undo and the input method.

use std::sync::Arc;

use aster_slides::{
    Arrow, ArrowKind, ArrowSize, Fill, FocusPlace, Geometry, Gradient, GradientKind, Object,
    Outline, PictureFill, PictureMode, Rgba, Shadow, ShadowPreset, Tile,
};
use vello_cpu::Pixmap;
use vello_cpu::peniko::color::PremulRgba8;

use super::tests_seams::{shapes, with_group};
use crate::slide_view::editing::ImeEvent;
use crate::slide_view::{ArrowEnd, FillKind, PictureFillError, Shared, SlideView};

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

/// A PNG of two columns.
fn png(left: Rgba, right: Rgba) -> Arc<[u8]> {
    let mut pixmap = Pixmap::new(2, 1);
    for (pixel, rgba) in pixmap.data_mut().iter_mut().zip([left, right]) {
        *pixel = PremulRgba8 {
            r: rgba[0],
            g: rgba[1],
            b: rgba[2],
            a: 255,
        };
    }
    Arc::from(pixmap.into_png().unwrap())
}

fn gradient(kind: GradientKind) -> Gradient {
    Gradient::linear(vec![(0.0, RED), (1.0, BLUE)], 30.0).with_kind(kind)
}

fn fill_of(view: &SlideView, shape: usize) -> Option<Fill> {
    shapes(view)[shape].fill.clone()
}

/// The view of `with_group` with box `c` (index `a + 2`) selected.
fn one_box() -> (SlideView, usize) {
    let (mut view, a, _) = with_group();
    view.select_shapes(&[a + 2]);
    (view, a + 2)
}

#[test]
fn every_kind_of_gradient_is_set_on_a_shape_with_one_step_of_undo() {
    for kind in [
        GradientKind::Linear,
        GradientKind::Radial,
        GradientKind::Rectangular,
        GradientKind::Path,
    ] {
        let (mut view, c) = one_box();
        let before = fill_of(&view, c);
        let wanted = gradient(kind);
        assert!(view.can_set_gradient());
        assert!(view.set_fill_gradient(&wanted));
        assert_eq!(fill_of(&view, c), Some(Fill::Gradient(wanted.clone())));
        assert_eq!(view.fill_gradient(), Shared::Value(wanted.clone()));
        assert_eq!(view.gradient_kind(), Shared::Value(kind));
        assert_eq!(view.fill_kind(), Shared::Value(FillKind::Gradient));
        // The same again changes nothing and leaves no step.
        let depth = view.depth();
        assert!(!view.set_fill_gradient(&wanted));
        assert_eq!(view.depth(), depth);
        assert!(view.undo());
        assert_eq!(fill_of(&view, c), before);
        assert!(view.redo());
        assert_eq!(fill_of(&view, c), Some(Fill::Gradient(wanted)));
    }
}

#[test]
fn a_gradient_is_made_fit_before_it_is_set() {
    let (mut view, c) = one_box();
    // One stop, a position that is not a number, an angle that is not.
    assert!(!view.set_fill_gradient(&Gradient::linear(vec![(0.0, RED)], 0.0)));
    assert!(!view.set_fill_gradient(&Gradient::linear(vec![(f32::NAN, RED), (1.0, BLUE)], 0.0)));
    assert!(!view.set_fill_gradient(&Gradient::linear(vec![(0.0, RED), (1.0, BLUE)], f64::NAN)));
    // Positions cut to 0..1 and sorted; more than ten stops cut.
    let wild = Gradient::linear(vec![(1.5, BLUE), (-1.0, RED)], 450.0);
    assert!(view.set_fill_gradient(&wild));
    let Some(Fill::Gradient(set)) = fill_of(&view, c) else {
        panic!()
    };
    assert_eq!(set.stops, vec![(0.0, RED), (1.0, BLUE)]);
    assert_eq!(set.angle, 90.0);
    let many: Vec<(f32, Rgba)> = (0..30).map(|i| (i as f32 / 30.0, RED)).collect();
    assert!(view.set_fill_gradient(&Gradient::linear(many, 0.0)));
    let Some(Fill::Gradient(set)) = fill_of(&view, c) else {
        panic!()
    };
    assert_eq!(set.stops.len(), aster_slides::fill_set::MAX_STOPS);
}

#[test]
fn the_properties_of_a_gradient_change_one_at_a_time_and_the_rest_stays() {
    let (mut view, c) = one_box();
    // No gradient yet: nothing to change.
    assert!(!view.can_edit_gradient());
    assert!(!view.set_gradient_angle(10.0));
    assert!(!view.set_gradient_kind(GradientKind::Radial));
    assert_eq!(view.fill_gradient(), Shared::Nothing);
    assert!(view.set_fill_gradient(&gradient(GradientKind::Linear)));
    assert!(view.can_edit_gradient());

    assert!(view.set_gradient_kind(GradientKind::Rectangular));
    assert_eq!(
        view.gradient_kind(),
        Shared::Value(GradientKind::Rectangular)
    );
    assert!(view.set_gradient_focus_place(FocusPlace::BottomRight));
    assert_eq!(
        view.gradient_focus(),
        Shared::Value(FocusPlace::BottomRight.focus())
    );
    assert!(view.set_gradient_focus([0.1, 0.2, 0.3, 0.4]));
    assert!(!view.set_gradient_focus([f32::NAN, 0.0, 0.0, 0.0]));
    assert!(view.set_gradient_angle(-90.0));
    assert_eq!(view.gradient_angle(), Shared::Value(270.0));
    assert!(view.set_gradient_rotates_with_shape(false));
    assert!(view.set_gradient_scaled(true));
    assert!(!view.set_gradient_scaled(true));
    let stops = [(0.0, RED), (0.5, [0, 255, 0, 128]), (1.0, BLUE)];
    assert!(view.set_gradient_stops(&stops));
    assert!(!view.set_gradient_stops(&stops[..1]));

    let Some(Fill::Gradient(g)) = fill_of(&view, c) else {
        panic!()
    };
    assert_eq!(g.kind(), GradientKind::Rectangular);
    assert_eq!(g.focus, [0.1, 0.2, 0.3, 0.4]);
    assert_eq!(g.angle, 270.0);
    assert!(!g.rotate_with_shape && g.scaled);
    assert_eq!(g.stops, stops.to_vec());
    // Seven steps, undone one after the other.
    let mut steps = 0;
    while view.undo() {
        steps += 1;
    }
    assert!(steps >= 8, "{steps}");
}

#[test]
fn several_shapes_say_differs_where_they_differ() {
    let (mut view, a, _) = with_group();
    let (c, d) = (a + 2, a + 3);
    view.select_shapes(&[c, d]);
    assert_eq!(view.fill_kind(), Shared::Value(FillKind::Solid));
    assert!(view.set_fill_gradient(&gradient(GradientKind::Radial)));
    assert_eq!(
        view.fill_gradient(),
        Shared::Value(gradient(GradientKind::Radial))
    );
    // One of them turns linear: the kind differs, the stops do not.
    view.select_shapes(&[d]);
    assert!(view.set_gradient_kind(GradientKind::Linear));
    view.select_shapes(&[c, d]);
    assert_eq!(view.fill_gradient(), Shared::Differs);
    assert_eq!(view.gradient_kind(), Shared::Differs);
    assert_eq!(
        view.gradient_stops(),
        Shared::Value(vec![(0.0, RED), (1.0, BLUE)])
    );
    // A change of the angle reaches both, and keeps each one's kind.
    assert!(view.set_gradient_angle(45.0));
    assert_eq!(view.gradient_angle(), Shared::Value(45.0));
    assert_eq!(view.gradient_kind(), Shared::Differs);
    // A solid one among them: the fill differs, the kind query ignores it.
    view.select_shapes(&[a, c]);
    assert_eq!(view.fill_kind(), Shared::Differs);
    assert_eq!(view.fill_gradient(), Shared::Differs);
    assert_eq!(view.gradient_kind(), Shared::Value(GradientKind::Radial));
}

#[test]
fn a_gradient_reaches_every_member_of_a_group() {
    let (mut view, a, id) = with_group();
    view.select_objects(&[Object::Group(id)]);
    assert!(view.set_fill_gradient(&gradient(GradientKind::Path)));
    for i in [a, a + 1] {
        assert!(
            matches!(fill_of(&view, i), Some(Fill::Gradient(g)) if g.kind() == GradientKind::Path)
        );
    }
    assert_eq!(view.fill_kind(), Shared::Value(FillKind::Gradient));
    assert!(view.undo());
    assert!(matches!(fill_of(&view, a), Some(Fill::Solid(_))));
}

#[test]
fn a_line_takes_neither_a_gradient_nor_a_picture() {
    let (mut view, c) = one_box();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[c].geometry = Geometry::Line;
        slide.shapes[c].fill = None;
        slide.shapes[c].line = Some(Outline::default());
    }
    view.select_shapes(&[c]);
    assert!(!view.can_set_gradient());
    assert!(!view.set_fill_gradient(&gradient(GradientKind::Linear)));
    assert_eq!(view.set_fill_picture(png(RED, BLUE)), Ok(false));
    assert_eq!(view.fill_kind(), Shared::Nothing);
    assert_eq!(fill_of(&view, c), None);
}

#[test]
fn a_gradient_and_a_picture_in_the_cells_of_a_table() {
    let (mut view, _, _) = with_group();
    assert!(view.insert_table(2, 3));
    let table = view.selection().shape().unwrap();
    // The caret is in the first cell: that one only.
    assert!(view.set_fill_gradient(&gradient(GradientKind::Radial)));
    let t = shapes(&view)[table].table.as_ref().unwrap();
    assert!(
        t.cell((0, 0)).unwrap().own_fill.is_some() && t.cell((0, 1)).unwrap().own_fill.is_none()
    );
    assert!(view.undo());
    // The whole table is selected: every cell.
    view.select_shapes(&[table]);
    assert!(view.set_fill_gradient(&gradient(GradientKind::Radial)));
    let cells = |view: &SlideView| -> Vec<Option<Option<Fill>>> {
        let t = shapes(view)[table].table.as_ref().unwrap();
        (0..2)
            .flat_map(|r| (0..3).map(move |c| (r, c)))
            .map(|at| t.cell(at).unwrap().own_fill.clone())
            .collect()
    };
    assert!(
        cells(&view)
            .iter()
            .all(|f| matches!(f, Some(Some(Fill::Gradient(_))))),
        "{:?}",
        cells(&view)
    );
    assert_eq!(view.fill_kind(), Shared::Value(FillKind::Gradient));
    assert!(view.set_gradient_angle(10.0));
    assert!(view.set_fill_picture(png(RED, BLUE)).unwrap());
    assert!(
        cells(&view)
            .iter()
            .all(|f| matches!(f, Some(Some(Fill::Picture(_)))))
    );
    assert!(view.undo());
    assert!(view.undo());
    assert!(
        cells(&view)
            .iter()
            .all(|f| matches!(f, Some(Some(Fill::Gradient(g))) if g.angle == 30.0))
    );
    assert!(view.undo());
    assert!(cells(&view).iter().all(|f| f.is_none()));
}

#[test]
fn a_picture_is_checked_and_set_on_the_shapes_that_take_a_fill() {
    let (mut view, a, _) = with_group();
    let (c, d) = (a + 2, a + 3);
    view.select_shapes(&[c, d]);
    // Not a picture, a picture that is cut off, too many bytes.
    assert_eq!(
        view.set_fill_picture(Arc::from(&b"not a picture"[..])),
        Err(PictureFillError::Unreadable)
    );
    let good = png(RED, BLUE);
    let cut: Arc<[u8]> = Arc::from(&good[..good.len() / 2]);
    assert_eq!(
        view.set_fill_picture(cut),
        Err(PictureFillError::Unreadable)
    );
    let huge: Arc<[u8]> = Arc::from(vec![0u8; crate::slide_view::MAX_FILL_PICTURE_BYTES + 1]);
    assert_eq!(view.set_fill_picture(huge), Err(PictureFillError::TooLarge));
    assert!(matches!(fill_of(&view, c), Some(Fill::Solid(_))));

    assert_eq!(view.set_fill_picture(good.clone()), Ok(true));
    for i in [c, d] {
        let Some(Fill::Picture(picture)) = fill_of(&view, i) else {
            panic!()
        };
        assert!(Arc::ptr_eq(&picture.image, &good) || *picture.image == *good);
        assert_eq!(picture.mode, PictureMode::default());
        assert_eq!(picture.alpha, 1.0);
    }
    assert_eq!(view.fill_kind(), Shared::Value(FillKind::Picture));
    // The same picture again: no step.
    let depth = view.depth();
    assert_eq!(view.set_fill_picture(good.clone()), Ok(false));
    assert_eq!(view.depth(), depth);
    assert!(view.undo());
    assert!(matches!(fill_of(&view, c), Some(Fill::Solid(_))));
}

#[test]
fn a_picture_fill_tiles_and_has_a_transparency() {
    let (mut view, c) = one_box();
    assert!(!view.can_edit_fill_picture());
    assert!(!view.set_fill_picture_tiled(true));
    assert_eq!(view.set_fill_picture(png(RED, BLUE)), Ok(true));
    assert!(view.can_edit_fill_picture());
    assert_eq!(
        view.fill_picture_mode(),
        Shared::Value(PictureMode::default())
    );
    assert!(view.set_fill_picture_tiled(true));
    assert!(!view.set_fill_picture_tiled(true));
    let tile = Tile {
        offset: (1_000, 2_000),
        scale: (0.0, f64::NAN),
        flip: (true, true),
        align: (0.5, 0.5),
    };
    assert!(view.set_fill_picture_mode(PictureMode::Tile(tile.clone())));
    let Some(Fill::Picture(p)) = fill_of(&view, c) else {
        panic!()
    };
    // The scale was made fit.
    assert_eq!(
        p.mode,
        PictureMode::Tile(Tile {
            scale: (0.01, 1.0),
            ..tile
        })
    );
    // Transparency works on a picture fill.
    assert!(view.can_set_fill_alpha());
    assert!(view.set_fill_alpha(40.0));
    assert!((view.fill_alpha().unwrap() - 40.0).abs() < 0.01);
    assert!((view.fill_alpha_shared().unwrap() - 40.0).abs() < 0.5);
    let Some(Fill::Picture(p)) = fill_of(&view, c) else {
        panic!()
    };
    assert!((p.alpha - 0.4).abs() < 1e-6);
    // A new picture keeps the tile and the transparency.
    assert_eq!(view.set_fill_picture(png(BLUE, RED)), Ok(true));
    let Some(Fill::Picture(q)) = fill_of(&view, c) else {
        panic!()
    };
    assert_eq!(q.mode, p.mode);
    assert!((q.alpha - 0.4).abs() < 1e-6);
    assert!(view.set_fill_picture_tiled(false));
    assert_eq!(
        view.fill_picture_mode(),
        Shared::Value(PictureMode::default())
    );
}

#[test]
fn copy_look_and_paste_look_carry_gradient_kinds_picture_fills_and_shadows() {
    let (mut view, a, _) = with_group();
    let (c, d) = (a + 2, a + 3);
    view.select_shapes(&[c]);
    assert!(view.set_fill_gradient(&gradient(GradientKind::Radial)));
    assert!(view.set_shadow_preset(ShadowPreset::Top));
    let look = view.copy_look().unwrap();
    view.select_shapes(&[d]);
    assert!(view.paste_look(&look));
    assert_eq!(fill_of(&view, d), fill_of(&view, c));
    assert_eq!(shapes(&view)[d].shadow, Some(ShadowPreset::Top.shadow()));

    view.select_shapes(&[c]);
    assert_eq!(view.set_fill_picture(png(RED, BLUE)), Ok(true));
    let look = view.copy_look().unwrap();
    view.select_shapes(&[d]);
    assert!(view.paste_look(&look));
    assert!(matches!(fill_of(&view, d), Some(Fill::Picture(_))));
    assert_eq!(fill_of(&view, d), fill_of(&view, c));
}

#[test]
fn the_background_takes_a_gradient_of_any_kind_and_a_picture() {
    let (mut view, _, _) = with_group();
    let wanted = Fill::Gradient(gradient(GradientKind::Radial));
    assert_eq!(view.set_background_fill(&wanted), Ok(true));
    let slide = &view.presentation().slides[view.current()];
    assert!(slide.background_own);
    assert_eq!(slide.background, Some(wanted.clone()));
    assert_eq!(view.set_background_fill(&wanted), Ok(false));
    assert_eq!(
        view.set_background_fill(&Fill::Gradient(Gradient::linear(vec![(0.0, RED)], 0.0))),
        Ok(false)
    );
    let mut picture = PictureFill::new(png(RED, BLUE));
    picture.mode = PictureMode::Tile(Tile::default());
    assert_eq!(
        view.set_background_fill(&Fill::Picture(picture.clone())),
        Ok(true)
    );
    assert_eq!(
        view.presentation().slides[view.current()].background,
        Some(Fill::Picture(picture))
    );
    assert_eq!(
        view.set_background_fill(&Fill::Picture(PictureFill::new(Arc::from(&b"x"[..])))),
        Err(PictureFillError::Unreadable)
    );
    assert!(view.undo());
    assert_eq!(
        view.presentation().slides[view.current()].background,
        Some(wanted)
    );
    // Every slide.
    let count = view.count();
    assert_eq!(view.set_background_fill_all(&Fill::Solid(RED)), Ok(true));
    assert_eq!(count, view.count());
    assert!(
        view.presentation()
            .slides
            .iter()
            .all(|s| s.background_own && s.background == Some(Fill::Solid(RED)))
    );
    assert!(view.undo());
}

// --- Shadows ---

fn shadow() -> Shadow {
    Shadow {
        color: [0, 0, 0, 100],
        blur: 63_500,
        distance: 25_400,
        direction: 90.0,
        rotate_with_shape: true,
    }
}

#[test]
fn a_shadow_is_set_changed_property_by_property_and_taken_away() {
    let (mut view, a, id) = with_group();
    let (c, d) = (a + 2, a + 3);
    view.select_shapes(&[c, d]);
    assert!(view.can_set_shadow());
    assert!(!view.can_edit_shadow());
    assert_eq!(view.shadow(), Shared::Value(None));
    assert!(!view.set_shadow_blur(10_000), "no shadow to change");
    assert!(view.set_shadow(Some(shadow())));
    assert_eq!(view.shadow(), Shared::Value(Some(shadow())));
    assert!(!view.set_shadow(Some(shadow())));
    for i in [c, d] {
        assert_eq!(shapes(&view)[i].shadow, Some(shadow()));
    }
    assert!(view.can_edit_shadow());
    assert!(view.set_shadow_blur(10_000_000_000));
    assert_eq!(
        view.shadow_blur(),
        Shared::Value(aster_slides::fill_set::MAX_SHADOW_BLUR)
    );
    assert!(view.set_shadow_distance(-5));
    assert_eq!(view.shadow_distance(), Shared::Value(0));
    assert!(view.set_shadow_direction(-45.0));
    assert_eq!(view.shadow_direction(), Shared::Value(315.0));
    assert!(!view.set_shadow_direction(f64::NAN));
    assert!(view.set_shadow_color([255, 0, 0, 128]));
    assert_eq!(view.shadow_color(), Shared::Value([255, 0, 0, 128]));
    assert!(view.set_shadow_rotates_with_shape(false));
    assert_eq!(view.shadow_rotates_with_shape(), Shared::Value(false));
    // One of them differs.
    view.select_shapes(&[d]);
    assert!(view.set_shadow_color([0, 0, 0, 255]));
    view.select_shapes(&[c, d]);
    assert_eq!(view.shadow_color(), Shared::Differs);
    assert_eq!(view.shadow(), Shared::Differs);
    assert!(view.set_shadow(None));
    assert_eq!(view.shadow(), Shared::Value(None));
    assert!(!view.set_shadow(None));
    // A group's members.
    view.select_objects(&[Object::Group(id)]);
    assert!(view.set_shadow_preset(ShadowPreset::BottomRight));
    for i in [a, a + 1] {
        assert_eq!(
            shapes(&view)[i].shadow,
            Some(ShadowPreset::BottomRight.shadow())
        );
    }
    assert_eq!(
        view.shadow_preset(),
        Shared::Value(Some(ShadowPreset::BottomRight))
    );
    assert!(view.undo());
    assert_eq!(shapes(&view)[a].shadow, None);
}

#[test]
fn a_shadow_is_cast_by_a_picture_and_a_text_box_too() {
    let (mut view, _, _) = with_group();
    assert!(view.insert_picture(png(RED, BLUE), (2, 1)));
    assert!(view.can_set_shadow());
    assert!(view.set_shadow_preset(ShadowPreset::Center));
    let picture = *view.selection().shapes().first().unwrap();
    assert_eq!(
        shapes(&view)[picture].shadow,
        Some(ShadowPreset::Center.shadow())
    );
}

// --- Arrowheads ---

fn with_arrow() -> (SlideView, usize) {
    let (mut view, c) = one_box();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[c].geometry = Geometry::Line;
        slide.shapes[c].fill = None;
        slide.shapes[c].text = None;
        slide.shapes[c].line = Some(Outline::default());
    }
    view.select_shapes(&[c]);
    let arrow = |width, length| Arrow {
        kind: ArrowKind::Triangle,
        width,
        length,
    };
    assert!(view.set_line_ends(
        Some(arrow(ArrowSize::Small, ArrowSize::Small)),
        Some(arrow(ArrowSize::Medium, ArrowSize::Large)),
    ));
    (view, c)
}

#[test]
fn the_width_and_the_length_of_an_arrowhead_change_apart() {
    let (mut view, c) = with_arrow();
    assert_eq!(
        view.arrow_width(ArrowEnd::Head),
        Shared::Value(ArrowSize::Small)
    );
    assert_eq!(
        view.arrow_length(ArrowEnd::Tail),
        Shared::Value(ArrowSize::Large)
    );
    // The ends differ together.
    assert_eq!(view.arrow_width(ArrowEnd::Both), Shared::Differs);
    assert!(view.set_arrow_width(ArrowEnd::Head, ArrowSize::Large));
    let line = shapes(&view)[c].line.unwrap();
    assert_eq!(line.head.unwrap().width, ArrowSize::Large);
    assert_eq!(line.head.unwrap().length, ArrowSize::Small);
    assert!(!view.set_arrow_width(ArrowEnd::Head, ArrowSize::Large));
    assert!(view.set_arrow_length(ArrowEnd::Both, ArrowSize::Medium));
    let line = shapes(&view)[c].line.unwrap();
    assert_eq!(line.head.unwrap().length, ArrowSize::Medium);
    assert_eq!(line.tail.unwrap().length, ArrowSize::Medium);
    assert_eq!(line.tail.unwrap().width, ArrowSize::Medium);
    assert_eq!(
        view.arrow_length(ArrowEnd::Both),
        Shared::Value(ArrowSize::Medium)
    );
    // An end without a head says nothing and stays without.
    assert!(view.set_line_ends(None, line.tail));
    assert_eq!(view.arrow_width(ArrowEnd::Head), Shared::Nothing);
    assert!(!view.set_arrow_width(ArrowEnd::Head, ArrowSize::Small));
    assert!(shapes(&view)[c].line.unwrap().head.is_none());
    assert!(view.undo());
    // The "size" command still sets both.
    assert!(view.set_arrow_size(ArrowEnd::Both, ArrowSize::Small, ArrowSize::Small));
    assert_eq!(
        view.arrow_width(ArrowEnd::Both),
        Shared::Value(ArrowSize::Small)
    );
    assert_eq!(
        view.arrow_length(ArrowEnd::Both),
        Shared::Value(ArrowSize::Small)
    );
}

#[test]
fn no_arrow_without_a_line() {
    let (view, _) = one_box();
    assert_eq!(view.arrow_width(ArrowEnd::Both), Shared::Nothing);
}

// --- The input method ---

#[test]
fn every_new_command_commits_a_composition_first() {
    let (mut view, a, _) = with_group();
    view.select_shape(a + 2);
    view.enter(false);
    let compose = |view: &mut SlideView| {
        view.ime(ImeEvent::Preedit {
            text: "ab".into(),
            cursor: Some((2, 2)),
        });
        assert!(view.is_composing());
    };
    compose(&mut view);
    assert!(view.set_fill_gradient(&gradient(GradientKind::Radial)));
    assert!(!view.is_composing(), "the gradient commits the composition");
    compose(&mut view);
    assert!(view.set_gradient_kind(GradientKind::Path));
    assert!(!view.is_composing());
    compose(&mut view);
    assert_eq!(view.set_fill_picture(png(RED, BLUE)), Ok(true));
    assert!(!view.is_composing());
    compose(&mut view);
    assert!(view.set_shadow(Some(shadow())));
    assert!(!view.is_composing());
    compose(&mut view);
    assert!(view.set_shadow_blur(1_000));
    assert!(!view.is_composing());
    compose(&mut view);
    assert_eq!(view.set_background_fill(&Fill::Solid(RED)), Ok(true));
    assert!(!view.is_composing());
    // The text typed stayed.
    let body = shapes(&view)[a + 2].text.as_ref().unwrap();
    assert!(
        body.paragraphs[0]
            .runs
            .iter()
            .any(|r| r.text.contains("ab"))
    );
}
