//! Presentations (kind `slides`): the room, every change and its refusals,
//! undo and redo, the file, and what a client that follows the patches sees.

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use aster_web::error::{ApiError, ApiResult, Kind, reason};
use aster_web::protocol::{DocKind, DocOp};
use aster_web::room::{Caller, Cmd, Hub, Outbox};
use aster_web::slides::wire::*;
use common::*;
use serde_json::{Value, json};

const BASE: u32 = 1_048_576;

fn op(value: Value) -> SlidesOp {
    serde_json::from_value(value).expect("a presentation change")
}

async fn new_deck(hub: &Arc<Hub>, bytes: Option<Vec<u8>>) -> String {
    let owner = account(hub, "slides-owner").await;
    hub.create_doc(Some(&owner), DocKind::Slides, Some("Deck".into()), bytes)
        .await
        .unwrap()
        .id
}

async fn all(hub: &Arc<Hub>, doc: &str) -> Vec<SlideView> {
    hub.slides_read(doc, None, Some(100), None)
        .await
        .unwrap()
        .slides
}

async fn slide(hub: &Arc<Hub>, doc: &str, id: u32) -> SlideView {
    all(hub, doc)
        .await
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("no slide {id}"))
}

fn shape_ids(slide: &SlideView) -> Vec<u32> {
    slide.shapes.iter().map(|s| s.id).collect()
}

fn text_of(shape: &ShapeView) -> String {
    shape
        .text
        .as_ref()
        .map(|t| {
            t.paras
                .iter()
                .map(|p| p.spans.iter().map(|s| s.t.as_str()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

async fn go(hub: &Arc<Hub>, doc: &str, who: &Caller, n: u64, change: Value) -> ApiResult<u64> {
    hub.apply(doc, who, &op_id(n), 0, DocOp::Slides(op(change)))
        .await
}

fn reason_of(error: &ApiError) -> &'static str {
    error.reason.unwrap_or("")
}

async fn drop_the_room(hub: &Arc<Hub>) {
    for _ in 0..100 {
        if hub.open_rooms() == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the room was not dropped");
}

/// A deck from the model; the first slide's id, and the ones of the second.
async fn model_deck(hub: &Arc<Hub>) -> String {
    new_deck(hub, Some(model_pptx())).await
}

// --- Reading ---

#[tokio::test]
async fn a_model_deck_is_read_with_every_kind_of_shape() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let info = hub.slides_info(&doc, None).await.unwrap();
    assert_eq!(info.slides.len(), 3);
    assert_eq!(info.size.width, 1280.0);
    assert_eq!(info.size.height, 720.0);
    assert_eq!(info.layouts.len(), 5);
    assert_eq!(info.layouts[0].id, 1);
    let slides = all(&hub, &doc).await;
    assert_eq!(slides[0].shapes.len(), 2);
    assert_eq!(
        text_of(&slides[0].shapes[0]),
        "Aster \u{4ea7}\u{54c1}\u{4ecb}\u{7ecd}"
    );
    assert_eq!(
        slides[0].shapes[0].placeholder,
        Some(PlaceholderKind::Title)
    );
    let second = &slides[1];
    assert_eq!(second.notes, "Speaker note one\nsecond paragraph");
    assert!(slides[2].hidden == Some(true));
    let kinds: Vec<ShapeKind> = second.shapes.iter().map(|s| s.kind).collect();
    assert_eq!(
        kinds,
        [
            ShapeKind::Shape,
            ShapeKind::Shape,
            ShapeKind::Shape,
            ShapeKind::Line,
            ShapeKind::Picture,
            ShapeKind::Table,
            ShapeKind::Shape,
            ShapeKind::Shape
        ]
    );
    // Ids are above 0 and unique on the slide.
    let mut ids = shape_ids(second);
    assert!(ids.iter().all(|id| *id > 0));
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), second.shapes.len());
    // The body keeps its bullets and the emoji.
    assert_eq!(
        text_of(&second.shapes[1]),
        "first point\nsecond point\n\u{1F600} third"
    );
    // A gradient, with its alpha.
    match &second.shapes[2].fill {
        Some(FillView::Gradient { angle, stops }) => {
            assert_eq!(*angle, 90.0);
            assert_eq!(stops[1].color, "#7c5ce080");
        }
        other => panic!("{other:?}"),
    }
    assert!(second.shapes[2].paths.is_some());
    // The line has arrowheads and no fill.
    let line = &second.shapes[3];
    let stroke = line.line.as_ref().unwrap();
    assert_eq!(stroke.head, Some(ArrowHead::Oval));
    assert_eq!(stroke.tail, Some(ArrowHead::Triangle));
    assert!(line.fill.is_none());
    // The picture is fetched by its key, as a PNG.
    let picture = second.shapes[4].picture.as_ref().unwrap();
    assert_eq!(picture.crop, Some([0.0, 0.1, 0.0, 0.1]));
    let (bytes, kind) = hub.writer_media(&doc, &picture.media, None).await.unwrap();
    assert_eq!(kind, "image/png");
    assert_eq!(bytes, PNG);
    assert!(
        hub.writer_media(&doc, "m_000000000000000000000000", None)
            .await
            .is_err()
    );
    // The table and its cell.
    let table = second.shapes[5].table.as_ref().unwrap();
    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.rows[1].cells[1].text.paras[0].spans[0].t, "135");
    // Two shapes of one group carry the same number.
    assert!(second.shapes[6].group.is_some());
    assert_eq!(second.shapes[6].group, second.shapes[7].group);
    // What the layout and master draw is shown with id 0.
    assert!(second.inherited.iter().all(|s| s.id == 0));
    // Reading pages.
    let page = hub.slides_read(&doc, Some(1), Some(1), None).await.unwrap();
    assert_eq!(
        (page.total, page.slides.len(), page.slides[0].id),
        (3, 1, slides[1].id)
    );
}

#[tokio::test]
async fn text_is_resolved_as_the_desktop_draws_it() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let second = &all(&hub, &doc).await[1];
    let body = second.shapes[1].text.as_ref().unwrap();
    assert_eq!(body.paras.len(), 3);
    for para in &body.paras {
        assert_eq!(para.list, Some(ListType::Bullet), "{para:?}");
        assert!(para.mark.is_some());
        assert!(para.spans[0].size > 0.0);
        assert!(para.spans[0].color.starts_with('#'));
    }
    assert!(body.insets.iter().all(|v| *v > 0.0));
}

// --- Ids ---

#[tokio::test]
async fn ids_of_slides_and_shapes_are_refused_when_wrong_or_taken() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let me = caller(1);
    let first = all(&hub, &doc).await[0].id;
    for (n, bad) in [0u32, 1, BASE - 1].into_iter().enumerate() {
        let e = go(
            &hub,
            &doc,
            &me,
            n as u64,
            json!({"type": "add_slide", "id": bad, "after": null}),
        )
        .await
        .unwrap_err();
        assert_eq!(reason_of(&e), reason::BAD_ID, "{e:?}");
    }
    let e = hub
        .apply(
            &doc,
            &me,
            &op_id(9),
            0,
            DocOp::Slides(op(json!({"type": "add_slide", "id": 1, "after": null}))),
        )
        .await;
    assert!(e.is_err());
    // A number past the range is not an id.
    let e = go(
        &hub,
        &doc,
        &me,
        8,
        json!({"type": "add_slide", "id": 2_147_483_648u64, "after": null}),
    )
    .await
    .unwrap_err();
    assert_eq!(reason_of(&e), reason::BAD_ID);
    go(
        &hub,
        &doc,
        &me,
        10,
        json!({"type": "add_slide", "id": 2_147_483_647u32, "after": null}),
    )
    .await
    .unwrap();
    go(
        &hub,
        &doc,
        &me,
        11,
        json!({"type": "add_slide", "id": BASE, "after": 2_147_483_647u32}),
    )
    .await
    .unwrap();
    // Taken: an id of a slide of the presentation.
    for taken in [BASE, first] {
        let e = go(
            &hub,
            &doc,
            &me,
            12,
            json!({"type": "add_slide", "id": taken, "after": null}),
        )
        .await
        .unwrap_err();
        assert!(
            reason_of(&e) == reason::ID_TAKEN || reason_of(&e) == reason::BAD_ID,
            "{e:?}"
        );
    }
    let e = go(
        &hub,
        &doc,
        &me,
        13,
        json!({"type": "duplicate_slide", "slide": BASE, "id": 2_147_483_647u32}),
    )
    .await
    .unwrap_err();
    assert_eq!(reason_of(&e), reason::ID_TAKEN);
    // Shapes: taken among the shapes of the slide, free on another one.
    go(&hub, &doc, &me, 14, json!({"type": "add_shape", "slide": BASE, "id": BASE + 7, "shape": {"kind": "rect", "x": 0, "y": 0, "w": 10, "h": 10}}))
        .await
        .unwrap();
    let e = go(&hub, &doc, &me, 15, json!({"type": "add_shape", "slide": BASE, "id": BASE + 7, "shape": {"kind": "rect", "x": 0, "y": 0, "w": 10, "h": 10}}))
        .await
        .unwrap_err();
    assert_eq!(reason_of(&e), reason::ID_TAKEN);
    go(&hub, &doc, &me, 16, json!({"type": "add_shape", "slide": 2_147_483_647u32, "id": BASE + 7, "shape": {"kind": "ellipse", "x": 0, "y": 0, "w": 10, "h": 10}}))
        .await
        .unwrap();
    let e = go(&hub, &doc, &me, 17, json!({"type": "add_shape", "slide": BASE, "id": 5, "shape": {"kind": "rect", "x": 0, "y": 0, "w": 10, "h": 10}}))
        .await
        .unwrap_err();
    assert_eq!(reason_of(&e), reason::BAD_ID);
}

#[tokio::test]
async fn ids_survive_saving_loading_a_restore_and_a_copy() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let me = caller(1);
    let before = all(&hub, &doc).await;
    let second = before[1].id;
    // Ids at both ends of the range, a copy of a slide and of its shapes.
    go(
        &hub,
        &doc,
        &me,
        1,
        json!({"type": "add_slide", "id": 2_147_483_647u32, "after": second, "layout": 2}),
    )
    .await
    .unwrap();
    go(&hub, &doc, &me, 2, json!({"type": "add_shape", "slide": 2_147_483_647u32, "id": 2_147_483_647u32, "shape": {"kind": "rect", "x": 5, "y": 6, "w": 70, "h": 80, "text": "x"}}))
        .await
        .unwrap();
    go(
        &hub,
        &doc,
        &me,
        3,
        json!({"type": "duplicate_slide", "slide": second, "id": BASE + 3}),
    )
    .await
    .unwrap();
    go(&hub, &doc, &me, 4, json!({"type": "add_shape", "slide": BASE + 3, "id": BASE + 4, "shape": {"kind": "line", "x": 1, "y": 2, "w": 30, "h": 0}}))
        .await
        .unwrap();
    let want = all(&hub, &doc).await;
    // The copy kept the ids of the shapes of the original.
    let original: Vec<u32> = shape_ids(want.iter().find(|s| s.id == second).unwrap());
    let copy: Vec<u32> = shape_ids(want.iter().find(|s| s.id == BASE + 3).unwrap());
    assert_eq!(copy[..original.len()], original[..]);
    // A version stores the file and the ids; the file read with them gives
    // the same views.
    hub.create_version(&doc, &me, "kept").await.unwrap();
    let rows = hub.store.all_versions(&doc).await.unwrap();
    let row = rows.iter().find(|r| r.name == "kept").unwrap();
    assert_eq!(row.slide_ids.len(), want.len());
    let bytes = hub
        .store
        .version_bytes(&doc, &row.id)
        .await
        .unwrap()
        .unwrap();
    let read = aster_web::slides::file::read(bytes.clone(), Some(row)).unwrap();
    let work = aster_web::slides::work::Work::new(read);
    let views: Vec<SlideView> = work
        .slides
        .iter()
        .map(|s| aster_web::slides::view::slide_view(0, s))
        .collect();
    assert_eq!(normal(&views), normal(&want));
    // Without the stored ids the file is counted: the slides are as many.
    let counted = aster_web::slides::file::read(bytes, None).unwrap();
    assert_eq!(counted.slides.len(), want.len());
    // A room loaded from the store has the same views.
    drop_the_room(&hub).await;
    assert_eq!(normal(&all(&hub, &doc).await), normal(&want));
}

/// Group numbers renumbered by first appearance: a saved file numbers its
/// groups its own way.
fn normal(slides: &[SlideView]) -> Vec<SlideView> {
    slides
        .iter()
        .cloned()
        .map(|mut slide| {
            let mut seen: Vec<u32> = Vec::new();
            for shape in slide.shapes.iter_mut().chain(slide.inherited.iter_mut()) {
                if let Some(g) = shape.group {
                    let at = seen.iter().position(|s| *s == g).unwrap_or_else(|| {
                        seen.push(g);
                        seen.len() - 1
                    });
                    shape.group = Some(at as u32 + 1);
                }
            }
            slide
        })
        .collect()
}

// --- Slides ---

#[tokio::test]
async fn slides_are_added_copied_moved_and_deleted() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let me = caller(1);
    let ids: Vec<u32> = all(&hub, &doc).await.iter().map(|s| s.id).collect();
    // A new slide takes the layout of the slide before it (or the first),
    // with the placeholders of the layout, empty, with ids the server made.
    go(
        &hub,
        &doc,
        &me,
        1,
        json!({"type": "add_slide", "id": BASE, "after": ids[1]}),
    )
    .await
    .unwrap();
    let added = slide(&hub, &doc, BASE).await;
    assert_eq!(added.layout, Some(2));
    assert_eq!(added.shapes.len(), 2);
    assert!(added.shapes.iter().all(|s| s.id > 0 && s.id < BASE));
    assert!(added.shapes.iter().all(|s| text_of(s).is_empty()));
    go(
        &hub,
        &doc,
        &me,
        2,
        json!({"type": "add_slide", "id": BASE + 1, "after": null}),
    )
    .await
    .unwrap();
    let first = hub.slides_info(&doc, None).await.unwrap().slides;
    assert_eq!(first[0], BASE + 1);
    assert_eq!(slide(&hub, &doc, BASE + 1).await.layout, Some(1));
    go(
        &hub,
        &doc,
        &me,
        3,
        json!({"type": "add_slide", "id": BASE + 2, "after": ids[0], "layout": 4}),
    )
    .await
    .unwrap();
    assert_eq!(slide(&hub, &doc, BASE + 2).await.layout, Some(4));
    for (n, bad) in [json!(0), json!(99)].into_iter().enumerate() {
        let e = go(
            &hub,
            &doc,
            &me,
            4 + n as u64,
            json!({"type": "add_slide", "id": BASE + 9, "after": null, "layout": bad}),
        )
        .await
        .unwrap_err();
        assert_eq!(reason_of(&e), reason::OUT_OF_RANGE);
    }
    // After a slide that is gone: a conflict.
    let e = go(
        &hub,
        &doc,
        &me,
        6,
        json!({"type": "add_slide", "id": BASE + 9, "after": 12345}),
    )
    .await
    .unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
    // Move: in their present order, after the slide named.
    go(
        &hub,
        &doc,
        &me,
        7,
        json!({"type": "move_slides", "slides": [ids[2], ids[0]], "after": ids[1]}),
    )
    .await
    .unwrap();
    let order = hub.slides_info(&doc, None).await.unwrap().slides;
    let at = |id| order.iter().position(|s| *s == id).unwrap();
    assert_eq!(at(ids[0]), at(ids[1]) + 1);
    assert_eq!(at(ids[2]), at(ids[1]) + 2);
    go(
        &hub,
        &doc,
        &me,
        8,
        json!({"type": "move_slides", "slides": [ids[2]], "after": null}),
    )
    .await
    .unwrap();
    assert_eq!(hub.slides_info(&doc, None).await.unwrap().slides[0], ids[2]);
    // A slide that is gone is left out; with none left it is still a change.
    let seq = go(
        &hub,
        &doc,
        &me,
        9,
        json!({"type": "move_slides", "slides": [777], "after": null}),
    )
    .await
    .unwrap();
    let seq2 = go(
        &hub,
        &doc,
        &me,
        10,
        json!({"type": "delete_slides", "slides": [777, 778]}),
    )
    .await
    .unwrap();
    assert_eq!(seq2, seq + 1);
    // Delete, including everything.
    go(
        &hub,
        &doc,
        &me,
        11,
        json!({"type": "delete_slides", "slides": [ids[0], BASE, 999]}),
    )
    .await
    .unwrap();
    let rest = hub.slides_info(&doc, None).await.unwrap().slides;
    assert!(!rest.contains(&ids[0]) && !rest.contains(&BASE));
    go(
        &hub,
        &doc,
        &me,
        12,
        json!({"type": "delete_slides", "slides": rest.clone()}),
    )
    .await
    .unwrap();
    assert_eq!(hub.slides_info(&doc, None).await.unwrap().slides.len(), 0);
    assert_eq!(
        hub.slides_read(&doc, None, None, None).await.unwrap().total,
        0
    );
    go(
        &hub,
        &doc,
        &me,
        13,
        json!({"type": "add_slide", "id": BASE + 5, "after": null}),
    )
    .await
    .unwrap();
    assert_eq!(slide(&hub, &doc, BASE + 5).await.layout, Some(1));
    // A copy goes right after the slide, its shapes keeping their ids.
    go(
        &hub,
        &doc,
        &me,
        14,
        json!({"type": "duplicate_slide", "slide": BASE + 5, "id": BASE + 6}),
    )
    .await
    .unwrap();
    let order = hub.slides_info(&doc, None).await.unwrap().slides;
    assert_eq!(order, [BASE + 5, BASE + 6]);
    let e = go(
        &hub,
        &doc,
        &me,
        15,
        json!({"type": "duplicate_slide", "slide": 4242, "id": BASE + 8}),
    )
    .await
    .unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
}

#[tokio::test]
async fn slide_settings_layout_and_background() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let me = caller(1);
    let slides = all(&hub, &doc).await;
    let second = slides[1].id;
    go(&hub, &doc, &me, 1, json!({"type": "set_slide", "slide": second, "hidden": true, "notes": "new\nnotes \u{1F600}"})).await.unwrap();
    let now = slide(&hub, &doc, second).await;
    assert_eq!(now.hidden, Some(true));
    assert_eq!(now.notes, "new\nnotes \u{1F600}");
    go(
        &hub,
        &doc,
        &me,
        2,
        json!({"type": "set_slide", "slide": second, "hidden": false, "notes": ""}),
    )
    .await
    .unwrap();
    let now = slide(&hub, &doc, second).await;
    assert_eq!(now.hidden, None);
    assert_eq!(now.notes, "");
    // A background of its own, and the layout's again.
    go(&hub, &doc, &me, 3, json!({"type": "set_slide", "slide": second, "background": {"type": "solid", "color": "#f4f1ff"}})).await.unwrap();
    assert_eq!(
        slide(&hub, &doc, second).await.background,
        Some(FillView::Solid {
            color: "#f4f1ff".into()
        })
    );
    go(
        &hub,
        &doc,
        &me,
        4,
        json!({"type": "set_slide", "slide": second, "background": null}),
    )
    .await
    .unwrap();
    assert_ne!(
        slide(&hub, &doc, second).await.background,
        Some(FillView::Solid {
            color: "#f4f1ff".into()
        })
    );
    // The layout changes the way the desktop does: placeholders are matched
    // and their text stays.
    let title_before = text_of(&slide(&hub, &doc, second).await.shapes[0]);
    go(
        &hub,
        &doc,
        &me,
        5,
        json!({"type": "set_slide", "slide": second, "layout": 4}),
    )
    .await
    .unwrap();
    let now = slide(&hub, &doc, second).await;
    assert_eq!(now.layout, Some(4));
    assert_eq!(text_of(&now.shapes[0]), title_before);
    let mut ids = shape_ids(&now);
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), now.shapes.len());
    let e = go(
        &hub,
        &doc,
        &me,
        6,
        json!({"type": "set_slide", "slide": second, "layout": 77}),
    )
    .await
    .unwrap_err();
    assert_eq!(reason_of(&e), reason::OUT_OF_RANGE);
    let e = go(
        &hub,
        &doc,
        &me,
        7,
        json!({"type": "set_slide", "slide": 31337, "hidden": true}),
    )
    .await
    .unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
}

// --- Shapes ---

#[tokio::test]
async fn shapes_are_added_in_every_kind_and_refused_when_wrong() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let me = caller(1);
    let target = all(&hub, &doc).await[2].id;
    let kinds = [
        "text",
        "rect",
        "round_rect",
        "ellipse",
        "triangle",
        "right_arrow",
        "line",
    ];
    for (i, kind) in kinds.iter().enumerate() {
        go(&hub, &doc, &me, i as u64, json!({"type": "add_shape", "slide": target, "id": BASE + i as u32, "shape": {"kind": kind, "x": 100, "y": 50, "w": 300, "h": if *kind == "line" { 0 } else { 60 }, "text": if *kind == "line" { Value::Null } else { json!("one\ntwo \u{4e2d}") }}}))
            .await
            .unwrap();
    }
    let now = slide(&hub, &doc, target).await;
    assert_eq!(now.shapes.len(), 7);
    // On top, in the order made.
    assert_eq!(
        shape_ids(&now),
        (0..7).map(|i| BASE + i).collect::<Vec<_>>()
    );
    let by = |i: usize| &now.shapes[i];
    assert_eq!(by(0).kind, ShapeKind::Shape);
    assert!(by(0).fill.is_none());
    assert_eq!(text_of(by(0)), "one\ntwo \u{4e2d}");
    assert!(by(1).fill.is_some() && by(1).line.is_some());
    assert!(by(3).paths.is_some());
    assert_eq!(by(6).kind, ShapeKind::Line);
    assert_eq!(
        (by(6).x, by(6).y, by(6).w, by(6).h),
        (100.0, 50.0, 300.0, 0.0)
    );
    // Refusals.
    let add = |n: u64, shape: Value| {
        let (hub, doc, me) = (hub.clone(), doc.clone(), me.clone());
        async move {
            go(&hub, &doc, &me, 100 + n, json!({"type": "add_shape", "slide": target, "id": BASE + 50 + n as u32, "shape": shape}))
                .await
        }
    };
    let e = add(
        1,
        json!({"kind": "rect", "x": 0, "y": 0, "w": 0.5, "h": 10}),
    )
    .await
    .unwrap_err();
    assert_eq!(reason_of(&e), reason::OUT_OF_RANGE);
    let e = add(
        2,
        json!({"kind": "rect", "x": 99999, "y": 0, "w": 10, "h": 10}),
    )
    .await
    .unwrap_err();
    assert_eq!(reason_of(&e), reason::OUT_OF_RANGE);
    let e = add(
        3,
        json!({"kind": "rect", "x": 0, "y": 0, "w": 10, "h": 10, "text": "a\rb"}),
    )
    .await
    .unwrap_err();
    assert_eq!(reason_of(&e), reason::BAD_TEXT);
    let e = add(
        4,
        json!({"kind": "rect", "x": 0, "y": 0, "w": 10, "h": 10, "text": "a\u{0}b"}),
    )
    .await
    .unwrap_err();
    assert_eq!(reason_of(&e), reason::BAD_TEXT);
    add(5, json!({"kind": "line", "x": 0, "y": 0, "w": 0, "h": 0}))
        .await
        .unwrap();
    let e = go(&hub, &doc, &me, 200, json!({"type": "add_shape", "slide": 4321, "id": BASE + 99, "shape": {"kind": "rect", "x": 0, "y": 0, "w": 10, "h": 10}}))
        .await
        .unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
}

#[tokio::test]
async fn shapes_are_moved_painted_ordered_copied_and_deleted() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let me = caller(1);
    let slides = all(&hub, &doc).await;
    let second = &slides[1];
    let ids = shape_ids(second);
    let (round, line, picture, table) = (ids[2], ids[3], ids[4], ids[5]);
    go(&hub, &doc, &me, 1, json!({"type": "set_shapes", "slide": second.id, "shapes": [
        {"id": round, "x": 720, "y": 210, "w": 220, "h": 130, "rot": 15, "flip_h": true, "flip_v": false,
         "fill": {"type": "solid", "color": "#7c5ce0"}, "line": {"color": "#000000", "width": 2}},
        {"id": 424242, "x": 1}
    ]})).await.unwrap();
    let now = slide(&hub, &doc, second.id).await;
    let moved = now.shapes.iter().find(|s| s.id == round).unwrap();
    assert_eq!(
        (moved.x, moved.y, moved.w, moved.h),
        (720.0, 210.0, 220.0, 130.0)
    );
    assert_eq!(moved.rot, Some(15.0));
    assert_eq!(moved.flip_h, Some(true));
    assert_eq!(
        moved.fill,
        Some(FillView::Solid {
            color: "#7c5ce0".into()
        })
    );
    assert_eq!(moved.line.as_ref().unwrap().width, 2.0);
    go(&hub, &doc, &me, 2, json!({"type": "set_shapes", "slide": second.id, "shapes": [{"id": round, "fill": null, "line": null}]})).await.unwrap();
    let moved = slide(&hub, &doc, second.id)
        .await
        .shapes
        .into_iter()
        .find(|s| s.id == round)
        .unwrap();
    assert!(moved.fill.is_none() && moved.line.is_none());
    // A picture or a table takes no fill or line.
    for (n, shape) in [picture, table].into_iter().enumerate() {
        let e = go(&hub, &doc, &me, 3 + n as u64, json!({"type": "set_shapes", "slide": second.id, "shapes": [{"id": shape, "fill": {"type": "solid", "color": "#ffffff"}}]}))
            .await
            .unwrap_err();
        assert_eq!(reason_of(&e), reason::WRONG_SHAPE);
        let e = go(&hub, &doc, &me, 5 + n as u64, json!({"type": "set_shapes", "slide": second.id, "shapes": [{"id": shape, "line": null}]}))
            .await
            .unwrap_err();
        assert_eq!(reason_of(&e), reason::WRONG_SHAPE);
    }
    // But they move.
    go(&hub, &doc, &me, 7, json!({"type": "set_shapes", "slide": second.id, "shapes": [{"id": picture, "x": 1000, "y": 20}]})).await.unwrap();
    // Order.
    go(
        &hub,
        &doc,
        &me,
        8,
        json!({"type": "order", "slide": second.id, "shapes": [round], "to": "back"}),
    )
    .await
    .unwrap();
    assert_eq!(shape_ids(&slide(&hub, &doc, second.id).await)[0], round);
    go(
        &hub,
        &doc,
        &me,
        9,
        json!({"type": "order", "slide": second.id, "shapes": [round, line], "to": "front"}),
    )
    .await
    .unwrap();
    let order = shape_ids(&slide(&hub, &doc, second.id).await);
    assert_eq!(order[order.len() - 2..], [round, line]);
    go(
        &hub,
        &doc,
        &me,
        10,
        json!({"type": "order", "slide": second.id, "shapes": [line], "to": "backward"}),
    )
    .await
    .unwrap();
    let order = shape_ids(&slide(&hub, &doc, second.id).await);
    assert_eq!(order[order.len() - 2..], [line, round]);
    go(
        &hub,
        &doc,
        &me,
        11,
        json!({"type": "order", "slide": second.id, "shapes": [line], "to": "forward"}),
    )
    .await
    .unwrap();
    // Copies: to another slide, moved, on top; the group stays a group.
    let (g1, g2) = (ids[6], ids[7]);
    go(&hub, &doc, &me, 12, json!({"type": "duplicate_shapes", "slide": second.id, "shapes": [g1, g2, round], "ids": [BASE, BASE + 1, BASE + 2], "to": slides[2].id, "dx": 20, "dy": 10})).await.unwrap();
    let there = slide(&hub, &doc, slides[2].id).await;
    assert_eq!(shape_ids(&there), [BASE, BASE + 1, BASE + 2]);
    assert!(there.shapes[0].group.is_some());
    assert_eq!(there.shapes[0].group, there.shapes[1].group);
    assert!(there.shapes[2].group.is_none());
    let original = now.shapes.iter().find(|s| s.id == g1).unwrap();
    assert_eq!(there.shapes[0].x, original.x + 20.0);
    assert_eq!(there.shapes[0].y, original.y + 10.0);
    // On the same slide; one of a group is no group.
    go(&hub, &doc, &me, 13, json!({"type": "duplicate_shapes", "slide": second.id, "shapes": [g1], "ids": [BASE + 10], "dx": 5, "dy": 5})).await.unwrap();
    let here = slide(&hub, &doc, second.id).await;
    assert_eq!(
        *here.shapes.last().unwrap().clone().id.to_string(),
        (BASE + 10).to_string()
    );
    // Refusals of a copy.
    let e = go(&hub, &doc, &me, 14, json!({"type": "duplicate_shapes", "slide": second.id, "shapes": [g1], "ids": [BASE + 10], "dx": 0, "dy": 0})).await.unwrap_err();
    assert_eq!(reason_of(&e), reason::ID_TAKEN);
    let e = go(&hub, &doc, &me, 15, json!({"type": "duplicate_shapes", "slide": second.id, "shapes": [9999], "ids": [BASE + 11], "dx": 0, "dy": 0})).await.unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
    let e = go(&hub, &doc, &me, 16, json!({"type": "duplicate_shapes", "slide": second.id, "shapes": [g1], "ids": [BASE + 11, BASE + 12], "dx": 0, "dy": 0})).await.unwrap_err();
    assert_eq!(e.kind, Kind::InvalidParams);
    // Delete: shapes that are gone are left out.
    go(
        &hub,
        &doc,
        &me,
        17,
        json!({"type": "delete_shapes", "slide": second.id, "shapes": [picture, 9999, table]}),
    )
    .await
    .unwrap();
    let after = shape_ids(&slide(&hub, &doc, second.id).await);
    assert!(!after.contains(&picture) && !after.contains(&table));
    go(
        &hub,
        &doc,
        &me,
        18,
        json!({"type": "delete_shapes", "slide": 8888, "shapes": [1]}),
    )
    .await
    .unwrap();
    go(
        &hub,
        &doc,
        &me,
        19,
        json!({"type": "order", "slide": 8888, "shapes": [1], "to": "front"}),
    )
    .await
    .unwrap();
    go(
        &hub,
        &doc,
        &me,
        20,
        json!({"type": "set_shapes", "slide": 8888, "shapes": [{"id": 1, "x": 1}]}),
    )
    .await
    .unwrap();
}

// --- Text ---

#[tokio::test]
async fn set_text_keeps_what_stayed_and_sets_what_is_named() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let me = caller(1);
    let second = all(&hub, &doc).await[1].clone();
    let (title, body) = (second.shapes[0].id, second.shapes[1].id);
    // Bold the middle of the body, then change the end only.
    go(
        &hub,
        &doc,
        &me,
        1,
        json!({"type": "set_text", "slide": second.id, "shape": body, "paras": [
        {"spans": [{"t": "first "}, {"t": "point", "b": true, "color": "#c00000"}]},
        {"spans": [{"t": "second point"}]},
        {"spans": [{"t": "\u{1F600} third"}]}]}),
    )
    .await
    .unwrap();
    let bolded = slide(&hub, &doc, second.id).await;
    let spans = &bolded.shapes[1].text.as_ref().unwrap().paras[0].spans;
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[1].b, Some(true));
    assert_eq!(spans[1].color, "#c00000");
    assert_eq!(
        bolded.shapes[1].text.as_ref().unwrap().paras[0].list,
        Some(ListType::Bullet)
    );
    // New text at the end: the common start stays as it is (the bold span is
    // kept), the end changes.
    go(
        &hub,
        &doc,
        &me,
        2,
        json!({"type": "set_text", "slide": second.id, "shape": body, "paras": [
        {"spans": [{"t": "first point"}]},
        {"spans": [{"t": "second point"}]},
        {"spans": [{"t": "\u{1F600} third \u{4e2d}\u{6587}"}]}]}),
    )
    .await
    .unwrap();
    let now = slide(&hub, &doc, second.id).await;
    let paras = &now.shapes[1].text.as_ref().unwrap().paras;
    assert_eq!(
        text_of(&now.shapes[1]),
        "first point\nsecond point\n\u{1F600} third \u{4e2d}\u{6587}"
    );
    assert_eq!(
        paras[0]
            .spans
            .iter()
            .find(|s| s.t.contains("point"))
            .unwrap()
            .b,
        Some(true)
    );
    assert_eq!(paras[2].list, Some(ListType::Bullet));
    // Fields present are set: level, alignment, a list, a link.
    go(&hub, &doc, &me, 3, json!({"type": "set_text", "slide": second.id, "shape": title, "paras": [
        {"align": "center", "level": 1, "list": "number", "spans": [{"t": "Features", "link": "https://example.com/a", "size": 30, "u": true, "va": "sup", "bg": "#ffff00", "font": "Consolas"}]}]})).await.unwrap();
    let now = slide(&hub, &doc, second.id).await;
    let para = &now.shapes[0].text.as_ref().unwrap().paras[0];
    assert_eq!(para.align, Align::Center);
    assert_eq!(para.level, 1);
    assert_eq!(para.list, Some(ListType::Number));
    assert_eq!(para.mark.as_deref(), Some("1."));
    let span = &para.spans[0];
    assert_eq!(span.link.as_deref(), Some("https://example.com/a"));
    assert_eq!(
        (span.size, span.u, span.va),
        (30.0, Some(true), Some(Va::Sup))
    );
    assert_eq!(span.bg.as_deref(), Some("#ffff00"));
    assert_eq!(span.font.as_deref(), Some("Consolas"));
    // Null takes them away again.
    go(&hub, &doc, &me, 4, json!({"type": "set_text", "slide": second.id, "shape": title, "paras": [
        {"list": null, "spans": [{"t": "Features", "link": null, "va": null, "bg": null, "u": false}]}]})).await.unwrap();
    let now = slide(&hub, &doc, second.id).await;
    let para = &now.shapes[0].text.as_ref().unwrap().paras[0];
    assert_eq!(para.list, None);
    let span = &para.spans[0];
    assert!(span.link.is_none() && span.va.is_none() && span.bg.is_none() && span.u.is_none());
    // A line break inside a paragraph.
    go(&hub, &doc, &me, 5, json!({"type": "set_text", "slide": second.id, "shape": title, "paras": [{"spans": [{"t": "a\nb"}]}, {"spans": []}]})).await.unwrap();
    let now = slide(&hub, &doc, second.id).await;
    let paras = &now.shapes[0].text.as_ref().unwrap().paras;
    assert_eq!(paras.len(), 2);
    // The break is a span of its own.
    assert_eq!(
        paras[0]
            .spans
            .iter()
            .map(|s| s.t.as_str())
            .collect::<String>(),
        "a\nb"
    );
    assert_eq!(paras[0].spans[1].t, "\n");
    assert!(paras[1].spans.is_empty());
    // A table cell, and the refusals.
    let table = second.shapes[5].id;
    go(&hub, &doc, &me, 6, json!({"type": "set_text", "slide": second.id, "shape": table, "cell": {"row": 0, "col": 1}, "paras": [{"spans": [{"t": "\u{1F600}\u{4e2d}", "b": true}]}]})).await.unwrap();
    let now = slide(&hub, &doc, second.id).await;
    let cell = &now.shapes[5].table.as_ref().unwrap().rows[0].cells[1];
    assert_eq!(cell.text.paras[0].spans[0].t, "\u{1F600}\u{4e2d}");
    let picture = second.shapes[4].id;
    for (n, change) in [
        json!({"type": "set_text", "slide": second.id, "shape": picture, "paras": [{"spans": []}]}),
        json!({"type": "set_text", "slide": second.id, "shape": table, "paras": [{"spans": []}]}),
        json!({"type": "set_text", "slide": second.id, "shape": second.shapes[3].id, "paras": [{"spans": []}]}),
        json!({"type": "set_text", "slide": second.id, "shape": title, "cell": {"row": 0, "col": 0}, "paras": [{"spans": []}]}),
    ]
    .into_iter()
    .enumerate()
    {
        let e = go(&hub, &doc, &me, 10 + n as u64, change).await.unwrap_err();
        assert_eq!(reason_of(&e), reason::WRONG_SHAPE, "{n}");
    }
    let bad = |text: &str| json!({"type": "set_text", "slide": second.id, "shape": title, "paras": [{"spans": [{"t": text}]}]});
    for (n, text) in ["a\rb", "\u{0}"].into_iter().enumerate() {
        let e = go(&hub, &doc, &me, 20 + n as u64, bad(text))
            .await
            .unwrap_err();
        assert_eq!(reason_of(&e), reason::BAD_TEXT);
    }
    let e = go(
        &hub,
        &doc,
        &me,
        22,
        json!({"type": "set_text", "slide": second.id, "shape": title, "paras": []}),
    )
    .await
    .unwrap_err();
    assert_eq!(e.kind, Kind::InvalidParams);
    let too_long = "x".repeat(100_001);
    let e = go(&hub, &doc, &me, 23, bad(&too_long)).await.unwrap_err();
    assert_eq!(e.kind, Kind::TooLarge);
    let e = go(&hub, &doc, &me, 24, json!({"type": "set_text", "slide": second.id, "shape": title, "paras": [{"spans": [{"t": "a", "link": "ftp://x"}]}]})).await.unwrap_err();
    assert_eq!(reason_of(&e), reason::BAD_LINK);
    // A shape or a slide that is gone is a conflict.
    let e = go(
        &hub,
        &doc,
        &me,
        25,
        json!({"type": "set_text", "slide": second.id, "shape": 31337, "paras": [{"spans": []}]}),
    )
    .await
    .unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
    let e = go(
        &hub,
        &doc,
        &me,
        26,
        json!({"type": "set_text", "slide": 31337, "shape": 1, "paras": [{"spans": []}]}),
    )
    .await
    .unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
    // 2,000 paragraphs are the most.
    let many = |n: usize| json!({"type": "set_text", "slide": second.id, "shape": body, "paras": vec![json!({"spans": [{"t": "p"}]}); n]});
    go(&hub, &doc, &me, 27, many(2000)).await.unwrap();
    let e = go(&hub, &doc, &me, 28, many(2001)).await.unwrap_err();
    assert_eq!(e.kind, Kind::InvalidParams);
}

#[tokio::test]
async fn text_goes_into_a_shape_that_has_none_yet() {
    let hub = hub();
    let doc = new_deck(&hub, None).await;
    let me = caller(1);
    let first = all(&hub, &doc).await[0].id;
    go(&hub, &doc, &me, 1, json!({"type": "add_shape", "slide": first, "id": BASE, "shape": {"kind": "rect", "x": 10, "y": 10, "w": 100, "h": 50}})).await.unwrap();
    go(&hub, &doc, &me, 2, json!({"type": "set_text", "slide": first, "shape": BASE, "paras": [{"spans": [{"t": "hello \u{1F600}"}]}]})).await.unwrap();
    let now = slide(&hub, &doc, first).await;
    assert_eq!(text_of(now.shapes.last().unwrap()), "hello \u{1F600}");
}

#[tokio::test]
async fn naming_the_level_a_paragraph_has_leaves_its_look_alone() {
    let hub = hub();
    let doc = new_deck(&hub, None).await;
    let me = caller(1);
    let first = all(&hub, &doc).await[0].id;
    go(&hub, &doc, &me, 1, json!({"type": "add_shape", "slide": first, "id": BASE, "shape": {"kind": "text", "x": 10, "y": 10, "w": 300, "h": 100, "text": "one"}})).await.unwrap();
    go(&hub, &doc, &me, 2, json!({"type": "set_text", "slide": first, "shape": BASE, "paras": [{"align": "center", "spans": [{"t": "one", "b": true, "color": "#c00000", "size": 30}]}]})).await.unwrap();
    // Two more paragraphs at the level the first has: they look like it.
    go(&hub, &doc, &me, 3, json!({"type": "set_text", "slide": first, "shape": BASE, "paras": [
        {"level": 0, "spans": [{"t": "uno"}]}, {"level": 0, "spans": [{"t": "dos"}]}, {"level": 0, "spans": [{"t": "tres"}]}]})).await.unwrap();
    let now = slide(&hub, &doc, first).await;
    let paras = &now.shapes.last().unwrap().text.as_ref().unwrap().paras;
    assert_eq!(paras.len(), 3);
    for para in paras {
        let value = serde_json::to_value(para).unwrap();
        assert_eq!(value["align"], "center", "{value}");
        assert_eq!(value["level"], 0);
        assert_eq!(value["spans"][0]["b"], true, "{value}");
        assert_eq!(value["spans"][0]["color"], "#c00000", "{value}");
        assert_eq!(value["spans"][0]["size"], 30.0, "{value}");
    }
    // Another level is set.
    go(&hub, &doc, &me, 4, json!({"type": "set_text", "slide": first, "shape": BASE, "paras": [
        {"spans": [{"t": "uno"}]}, {"level": 1, "spans": [{"t": "dos"}]}, {"spans": [{"t": "tres"}]}]})).await.unwrap();
    let now = slide(&hub, &doc, first).await;
    let paras = &now.shapes.last().unwrap().text.as_ref().unwrap().paras;
    let levels: Vec<u64> = paras
        .iter()
        .map(|p| serde_json::to_value(p).unwrap()["level"].as_u64().unwrap())
        .collect();
    assert_eq!(levels, [0, 1, 0]);
}

// --- Batches ---

#[tokio::test]
async fn a_batch_is_one_change_and_all_or_nothing() {
    let hub = hub();
    let doc = new_deck(&hub, Some(model_pptx())).await;
    let me = caller(1);
    let before = all(&hub, &doc).await;
    let seq = go(&hub, &doc, &me, 1, json!({"type": "batch", "ops": [
        {"type": "add_slide", "id": BASE, "after": null, "layout": 2},
        {"type": "add_shape", "slide": BASE, "id": BASE + 1, "shape": {"kind": "rect", "x": 10, "y": 10, "w": 100, "h": 50}},
        {"type": "set_text", "slide": BASE, "shape": BASE + 1, "paras": [{"spans": [{"t": "once"}]}]}]}))
        .await
        .unwrap();
    let after = all(&hub, &doc).await;
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(text_of(&after[0].shapes[2]), "once");
    // One undo step takes all of it.
    hub.undo(&doc, &me, &op_id(2), true).await.unwrap();
    assert_eq!(all(&hub, &doc).await, before);
    hub.undo(&doc, &me, &op_id(3), false).await.unwrap();
    assert_eq!(all(&hub, &doc).await, after);
    // A member that fails: nothing is applied, and the answer is its error.
    let e = go(&hub, &doc, &me, 4, json!({"type": "batch", "ops": [
        {"type": "set_slide", "slide": BASE, "hidden": true},
        {"type": "add_shape", "slide": BASE, "id": BASE + 1, "shape": {"kind": "rect", "x": 10, "y": 10, "w": 100, "h": 50}}]}))
        .await
        .unwrap_err();
    assert_eq!(reason_of(&e), reason::ID_TAKEN);
    assert_eq!(all(&hub, &doc).await, after);
    let again = go(
        &hub,
        &doc,
        &me,
        5,
        json!({"type": "set_slide", "slide": BASE, "hidden": true}),
    )
    .await
    .unwrap();
    assert_eq!(again, seq + 3);
    // No batch inside, 1 to 500.
    let e = go(&hub, &doc, &me, 6, json!({"type": "batch", "ops": [{"type": "batch", "ops": [{"type": "delete_slides", "slides": [1]}]}]})).await.unwrap_err();
    assert_eq!(e.kind, Kind::InvalidParams);
    let e = go(&hub, &doc, &me, 7, json!({"type": "batch", "ops": []}))
        .await
        .unwrap_err();
    assert_eq!(e.kind, Kind::InvalidParams);
    let many: Vec<Value> = (0..501)
        .map(|i| json!({"type": "delete_slides", "slides": [i + 1]}))
        .collect();
    let e = go(&hub, &doc, &me, 8, json!({"type": "batch", "ops": many}))
        .await
        .unwrap_err();
    assert_eq!(e.kind, Kind::InvalidParams);
}

// --- Undo and redo ---

#[tokio::test]
async fn undo_and_redo_are_per_caller_and_conflict_when_others_changed_the_shape() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let (ann, bob) = (caller(1), caller(2));
    let second = all(&hub, &doc).await[1].clone();
    let ids = shape_ids(&second);
    let (round, line) = (ids[2], ids[3]);
    let start = slide(&hub, &doc, second.id).await;
    go(&hub, &doc, &ann, 1, json!({"type": "set_shapes", "slide": second.id, "shapes": [{"id": round, "x": 11, "y": 12}]})).await.unwrap();
    go(
        &hub,
        &doc,
        &bob,
        2,
        json!({"type": "set_shapes", "slide": second.id, "shapes": [{"id": line, "x": 21}]}),
    )
    .await
    .unwrap();
    // Bob changed another shape: Ann's undo puts hers back and keeps his.
    hub.undo(&doc, &ann, &op_id(3), true).await.unwrap();
    let now = slide(&hub, &doc, second.id).await;
    assert_eq!(
        (now.shapes[2].x, now.shapes[2].y),
        (start.shapes[2].x, start.shapes[2].y)
    );
    assert_eq!(now.shapes[3].x, 21.0);
    // Ann redoes it; nothing left to redo.
    hub.undo(&doc, &ann, &op_id(4), false).await.unwrap();
    assert_eq!(slide(&hub, &doc, second.id).await.shapes[2].x, 11.0);
    let e = hub.undo(&doc, &ann, &op_id(5), false).await.unwrap_err();
    assert_eq!(reason_of(&e), reason::NOTHING_TO_REDO);
    // Bob changes Ann's shape: her undo is a conflict, and the step is gone.
    go(
        &hub,
        &doc,
        &bob,
        6,
        json!({"type": "set_shapes", "slide": second.id, "shapes": [{"id": round, "w": 99}]}),
    )
    .await
    .unwrap();
    let e = hub.undo(&doc, &ann, &op_id(7), true).await.unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
    let e = hub.undo(&doc, &ann, &op_id(8), true).await.unwrap_err();
    assert_eq!(reason_of(&e), reason::NOTHING_TO_UNDO);
    // Bob's own undo works: his newest step is the width.
    hub.undo(&doc, &bob, &op_id(9), true).await.unwrap();
    assert_eq!(
        slide(&hub, &doc, second.id).await.shapes[2].w,
        start.shapes[2].w
    );
    // A new change takes away what could be redone.
    go(
        &hub,
        &doc,
        &bob,
        10,
        json!({"type": "set_shapes", "slide": second.id, "shapes": [{"id": line, "y": 30}]}),
    )
    .await
    .unwrap();
    let e = hub.undo(&doc, &bob, &op_id(11), false).await.unwrap_err();
    assert_eq!(reason_of(&e), reason::NOTHING_TO_REDO);
}

#[tokio::test]
async fn undo_takes_away_what_a_step_made_and_puts_back_what_it_removed() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let me = caller(1);
    let start = all(&hub, &doc).await;
    let second = start[1].id;
    // Delete shapes and a slide, undo each.
    go(&hub, &doc, &me, 1, json!({"type": "delete_shapes", "slide": second, "shapes": [start[1].shapes[3].id, start[1].shapes[0].id]})).await.unwrap();
    hub.undo(&doc, &me, &op_id(2), true).await.unwrap();
    assert_eq!(all(&hub, &doc).await, start);
    go(
        &hub,
        &doc,
        &me,
        3,
        json!({"type": "delete_slides", "slides": [start[0].id, second]}),
    )
    .await
    .unwrap();
    hub.undo(&doc, &me, &op_id(4), true).await.unwrap();
    assert_eq!(all(&hub, &doc).await, start);
    // Added slides and shapes go; slides move back.
    go(
        &hub,
        &doc,
        &me,
        5,
        json!({"type": "add_slide", "id": BASE, "after": second}),
    )
    .await
    .unwrap();
    go(
        &hub,
        &doc,
        &me,
        6,
        json!({"type": "move_slides", "slides": [start[2].id], "after": null}),
    )
    .await
    .unwrap();
    go(
        &hub,
        &doc,
        &me,
        7,
        json!({"type": "order", "slide": second, "shapes": [start[1].shapes[0].id], "to": "front"}),
    )
    .await
    .unwrap();
    hub.undo(&doc, &me, &op_id(8), true).await.unwrap();
    hub.undo(&doc, &me, &op_id(9), true).await.unwrap();
    hub.undo(&doc, &me, &op_id(10), true).await.unwrap();
    assert_eq!(all(&hub, &doc).await, start);
    for n in 0..3 {
        hub.undo(&doc, &me, &op_id(20 + n), false).await.unwrap();
    }
    assert_eq!(hub.slides_info(&doc, None).await.unwrap().slides.len(), 4);
    // Someone moved slides since: a step that moved slides conflicts.
    let bob = caller(2);
    go(
        &hub,
        &doc,
        &bob,
        30,
        json!({"type": "move_slides", "slides": [second], "after": null}),
    )
    .await
    .unwrap();
    // The shape order of one slide does not depend on the list of slides.
    hub.undo(&doc, &me, &op_id(31), true).await.unwrap();
    let e = hub.undo(&doc, &me, &op_id(32), true).await.unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
    let e = hub.undo(&doc, &me, &op_id(33), true).await.unwrap_err();
    assert_eq!(e.kind, Kind::Conflict);
    // Slide settings.
    go(
        &hub,
        &doc,
        &me,
        40,
        json!({"type": "set_slide", "slide": second, "hidden": true, "notes": "n"}),
    )
    .await
    .unwrap();
    hub.undo(&doc, &me, &op_id(41), true).await.unwrap();
    let now = slide(&hub, &doc, second).await;
    assert_eq!(
        (now.hidden, now.notes.as_str()),
        (None, "Speaker note one\nsecond paragraph")
    );
}

#[tokio::test]
async fn a_text_change_joins_the_step_before_it_by_the_same_caller() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let (ann, bob) = (caller(1), caller(2));
    let second = all(&hub, &doc).await[1].clone();
    let (title, body) = (second.shapes[0].id, second.shapes[1].id);
    let text = |shape: u32, t: &str| json!({"type": "set_text", "slide": second.id, "shape": shape, "paras": [{"spans": [{"t": t}]}]});
    go(&hub, &doc, &ann, 1, text(title, "F")).await.unwrap();
    go(&hub, &doc, &ann, 2, text(title, "Fe")).await.unwrap();
    go(&hub, &doc, &ann, 3, text(title, "Fea")).await.unwrap();
    // Another shape is a step of its own.
    go(&hub, &doc, &ann, 4, text(body, "x")).await.unwrap();
    hub.undo(&doc, &ann, &op_id(5), true).await.unwrap();
    assert_eq!(
        text_of(&slide(&hub, &doc, second.id).await.shapes[1]),
        "first point\nsecond point\n\u{1F600} third"
    );
    hub.undo(&doc, &ann, &op_id(6), true).await.unwrap();
    assert_eq!(
        text_of(&slide(&hub, &doc, second.id).await.shapes[0]),
        "Features"
    );
    assert!(hub.undo(&doc, &ann, &op_id(7), true).await.is_err());
    // Someone else's change to the shape between: no joining.
    go(&hub, &doc, &ann, 10, text(title, "A")).await.unwrap();
    go(&hub, &doc, &bob, 11, text(title, "AB")).await.unwrap();
    go(&hub, &doc, &ann, 12, text(title, "ABC")).await.unwrap();
    hub.undo(&doc, &ann, &op_id(13), true).await.unwrap();
    assert_eq!(text_of(&slide(&hub, &doc, second.id).await.shapes[0]), "AB");
    // Waiting more than two seconds: a step of its own.
    go(&hub, &doc, &ann, 20, text(title, "one")).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    go(&hub, &doc, &ann, 21, text(title, "one two"))
        .await
        .unwrap();
    hub.undo(&doc, &ann, &op_id(22), true).await.unwrap();
    assert_eq!(
        text_of(&slide(&hub, &doc, second.id).await.shapes[0]),
        "one"
    );
}

// --- Versions, restore, replay ---

#[tokio::test]
async fn a_room_loaded_from_the_store_has_what_the_room_had_after_undo_redo_and_a_restore() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    replay_story(&hub, &doc).await;
}

/// The presentation after every stored change, replayed from the file the
/// document began as (a restore is the file of the version it names).
async fn replay_from_origin(
    hub: &Arc<Hub>,
    doc: &str,
) -> aster_web::slides::content::SlidesContent {
    use aster_web::doc_room::Content;
    use aster_web::store::{Record, StoredKind};
    let versions = hub.store.all_versions(doc).await.unwrap();
    let origin = versions
        .iter()
        .find(|v| v.kind == StoredKind::Origin)
        .unwrap();
    let bytes = hub
        .store
        .version_bytes(doc, &origin.id)
        .await
        .unwrap()
        .unwrap();
    let mut content = aster_web::slides::content::SlidesContent::open(bytes, origin).unwrap();
    loop {
        let rows = hub.store.ops_after(doc, content.seq(), 500).await.unwrap();
        if rows.is_empty() {
            return content;
        }
        for row in rows {
            if let Record::Restore { version } = &row.record {
                let bytes = hub
                    .store
                    .version_bytes(doc, version)
                    .await
                    .unwrap()
                    .unwrap();
                let target = hub.store.get_version(doc, version).await.unwrap().unwrap();
                content.restore(bytes, &target, row.seq).await.unwrap();
            } else {
                content.replay(&row).unwrap();
            }
        }
    }
}

async fn replay_story(hub: &Arc<Hub>, doc: &str) {
    let (ann, bob) = (caller(1), caller(2));
    let start = all(hub, doc).await;
    let second = start[1].id;
    let shapes = shape_ids(&start[1]);
    go(
        hub,
        doc,
        &ann,
        1,
        json!({"type": "add_slide", "id": BASE, "after": second, "layout": 2}),
    )
    .await
    .unwrap();
    go(hub, doc, &ann, 2, json!({"type": "set_text", "slide": BASE, "shape": 1, "paras": [{"spans": [{"t": "\u{1F600}\u{4e2d}"}]}]})).await.unwrap();
    go(hub, doc, &bob, 3, json!({"type": "set_shapes", "slide": second, "shapes": [{"id": shapes[2], "x": 5, "y": 6}]})).await.unwrap();
    hub.create_version(doc, &ann, "one").await.unwrap();
    go(
        hub,
        doc,
        &ann,
        4,
        json!({"type": "delete_slides", "slides": [start[0].id]}),
    )
    .await
    .unwrap();
    hub.undo(doc, &ann, &op_id(5), true).await.unwrap();
    hub.undo(doc, &ann, &op_id(6), true).await.unwrap();
    hub.undo(doc, &ann, &op_id(7), false).await.unwrap();
    go(hub, doc, &bob, 8, json!({"type": "duplicate_shapes", "slide": second, "shapes": [shapes[6], shapes[7]], "ids": [BASE + 40, BASE + 41], "dx": 3, "dy": 4})).await.unwrap();
    go(
        hub,
        doc,
        &bob,
        9,
        json!({"type": "order", "slide": second, "shapes": [shapes[2]], "to": "back"}),
    )
    .await
    .unwrap();
    let versions = hub.versions(doc).await.unwrap();
    let one = versions
        .iter()
        .find(|v| v.name == "one")
        .unwrap()
        .id
        .clone();
    hub.restore(doc, &ann, &one).await.unwrap();
    go(
        hub,
        doc,
        &ann,
        10,
        json!({"type": "set_slide", "slide": second, "hidden": true}),
    )
    .await
    .unwrap();
    hub.undo(doc, &ann, &op_id(11), true).await.unwrap();
    go(hub, doc, &ann, 12, json!({"type": "add_shape", "slide": second, "id": BASE + 50, "shape": {"kind": "ellipse", "x": 5, "y": 5, "w": 20, "h": 20}})).await.unwrap();
    let want = all(hub, doc).await;
    let want_info = hub.slides_info(doc, None).await.unwrap();
    // Every stored change replayed over the file the document began as.
    let replayed = replay_from_origin(hub, doc).await;
    assert_eq!(replayed.views(), want);
    // Loaded again from the store.
    drop_the_room(hub).await;
    assert_eq!(all(hub, doc).await, want);
    assert_eq!(
        hub.slides_info(doc, None).await.unwrap().slides,
        want_info.slides
    );
    // The saved file read with its ids gives the same views.
    hub.create_version(doc, &ann, "last").await.unwrap();
    let rows = hub.store.all_versions(doc).await.unwrap();
    let row = rows.iter().find(|r| r.name == "last").unwrap();
    let bytes = hub
        .store
        .version_bytes(doc, &row.id)
        .await
        .unwrap()
        .unwrap();
    let read = aster_web::slides::file::read(bytes, Some(row)).unwrap();
    let work = aster_web::slides::work::Work::new(read);
    let views: Vec<SlideView> = work
        .slides
        .iter()
        .map(|s| aster_web::slides::view::slide_view(0, s))
        .collect();
    assert_eq!(normal(&views), normal(&want));
    drop_the_room(hub).await;
    assert_eq!(all(hub, doc).await, want);
}

#[tokio::test]
async fn replay_equality_holds_on_postgresql_too() {
    let Some(test) = pg("slides_replay").await else {
        return;
    };
    let hub = test.hub();
    let doc = model_deck(&hub).await;
    replay_story(&hub, &doc).await;
    test.finish().await;
}

#[tokio::test]
async fn a_version_is_taken_every_two_hundred_changes_and_when_the_room_goes_quiet() {
    let hub = hub();
    let doc = new_deck(&hub, None).await;
    let me = caller(1);
    let first = all(&hub, &doc).await[0].id;
    go(&hub, &doc, &me, 0, json!({"type": "add_shape", "slide": first, "id": BASE, "shape": {"kind": "rect", "x": 1, "y": 1, "w": 10, "h": 10}})).await.unwrap();
    for n in 1..201u64 {
        go(
            &hub,
            &doc,
            &me,
            n,
            json!({"type": "set_shapes", "slide": first, "shapes": [{"id": BASE, "x": n as f64}]}),
        )
        .await
        .unwrap();
    }
    let versions = hub.versions(&doc).await.unwrap();
    assert!(versions.iter().any(|v| v.seq == 200), "{versions:?}");
    drop_the_room(&hub).await;
    let versions = hub.versions(&doc).await.unwrap();
    assert!(versions.iter().any(|v| v.seq == 201), "{versions:?}");
    let file = hub.download_version(&doc, &versions[0].id).await.unwrap();
    assert!(aster_ooxml::pptx::read(file.bytes).is_ok());
    assert_eq!(file.kind, DocKind::Slides);
}

#[tokio::test]
async fn versions_are_read_by_the_slides_methods_and_history_has_the_types() {
    let hub = hub();
    let doc = new_deck(&hub, None).await;
    let me = caller(1);
    let first = all(&hub, &doc).await[0].id;
    let v = hub.create_version(&doc, &me, "start").await.unwrap();
    go(
        &hub,
        &doc,
        &me,
        1,
        json!({"type": "add_slide", "id": BASE, "after": first}),
    )
    .await
    .unwrap();
    assert_eq!(hub.slides_info(&doc, None).await.unwrap().slides.len(), 2);
    let old = hub.slides_info(&doc, Some(v.id.clone())).await.unwrap();
    assert_eq!(old.slides, [first]);
    assert_eq!(old.seq, 0);
    let read = hub
        .slides_read(&doc, None, None, Some(v.id.clone()))
        .await
        .unwrap();
    assert_eq!((read.total, read.seq), (1, 0));
    assert!(hub.slides_info(&doc, Some("v_nope".into())).await.is_err());
    go(
        &hub,
        &doc,
        &me,
        2,
        json!({"type": "delete_slides", "slides": [BASE]}),
    )
    .await
    .unwrap();
    hub.undo(&doc, &me, &op_id(3), true).await.unwrap();
    let history = hub.history(&doc, None, Some(50)).await.unwrap();
    assert!(!history.entries.is_empty());
    assert!(
        history
            .entries
            .iter()
            .all(|e| e.added.is_none() && e.removed.is_none())
    );
    hub.restore(&doc, &me, &v.id).await.unwrap();
    let history = hub.history(&doc, None, Some(50)).await.unwrap();
    assert_eq!(
        history.entries[0].kind,
        aster_web::protocol::EntryType::Restore
    );
    assert_eq!(hub.slides_info(&doc, None).await.unwrap().slides, [first]);
}

// --- The file ---

#[tokio::test]
async fn a_model_file_is_uploaded_changed_downloaded_and_read_back_with_the_rest_intact() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let me = caller(1);
    let before = all(&hub, &doc).await;
    let second = before[1].clone();
    let ids = shape_ids(&second);
    go(&hub, &doc, &me, 1, json!({"type": "set_text", "slide": second.id, "shape": ids[0], "paras": [{"spans": [{"t": "Changed \u{1F600}"}]}]})).await.unwrap();
    go(&hub, &doc, &me, 2, json!({"type": "set_shapes", "slide": second.id, "shapes": [{"id": ids[2], "x": 100, "y": 100}]})).await.unwrap();
    go(&hub, &doc, &me, 3, json!({"type": "add_shape", "slide": second.id, "id": BASE, "shape": {"kind": "right_arrow", "x": 50, "y": 60, "w": 70, "h": 40, "text": "new"}})).await.unwrap();
    go(&hub, &doc, &me, 4, json!({"type": "set_text", "slide": second.id, "shape": ids[5], "cell": {"row": 0, "col": 0}, "paras": [{"spans": [{"t": "cell"}]}]})).await.unwrap();
    let file = hub.download(&doc).await.unwrap();
    assert_eq!(file.kind, DocKind::Slides);
    let back = aster_ooxml::pptx::read(file.bytes).unwrap();
    assert_eq!(back.slides.len(), 3);
    let s = &back.slides[1];
    let own: Vec<&aster_slides::Shape> = s.shapes.iter().filter(|x| !x.inherited).collect();
    assert_eq!(
        own[0].text.as_ref().unwrap().plain_text(),
        "Changed \u{1F600}"
    );
    assert_eq!(
        s.notes.as_deref(),
        Some("Speaker note one\nsecond paragraph")
    );
    assert!(back.slides[2].hidden);
    // What the web did not change is still there: the gradient, the
    // arrowheads, the picture and its crop, the table, the group.
    assert!(matches!(own[2].fill, Some(aster_slides::Fill::Gradient(_))));
    assert_eq!(own[2].frame.x, 100 * 9525);
    let outline = own[3].line.unwrap();
    assert!(outline.head.is_some() && outline.tail.is_some());
    let picture = own[4].picture.as_ref().unwrap();
    assert_eq!(&picture.image[..], PNG);
    assert_eq!(picture.crop, [0.0, 0.1, 0.0, 0.1]);
    let table = own[5].table.as_ref().unwrap();
    assert_eq!(
        table.rows[0].cells[0].text.as_ref().unwrap().plain_text(),
        "cell"
    );
    assert_eq!(
        table.rows[1].cells[1].text.as_ref().unwrap().plain_text(),
        "135"
    );
    assert!(own[6].group.is_some() && own[6].group == own[7].group);
    assert!(
        own.iter()
            .any(|x| x.geometry.preset_name() == Some("rightArrow"))
    );
    // Uploaded again: the same slides, shapes and text.
    let again = new_deck(&hub, Some(hub.download(&doc).await.unwrap().bytes)).await;
    let a = all(&hub, &again).await;
    let b = all(&hub, &doc).await;
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.shapes.len(), y.shapes.len());
        assert_eq!(
            x.shapes.iter().map(text_of).collect::<Vec<_>>(),
            y.shapes.iter().map(text_of).collect::<Vec<_>>()
        );
    }
}

#[tokio::test]
async fn a_file_that_does_not_read_is_a_bad_file() {
    let hub = hub();
    let owner = account(&hub, "slides-bad").await;
    for bytes in [b"not a zip".to_vec(), model_docx()] {
        let e = hub
            .create_doc(Some(&owner), DocKind::Slides, None, Some(bytes))
            .await
            .unwrap_err();
        assert_eq!(e.kind, Kind::BadFile, "{e:?}");
    }
}

#[tokio::test]
async fn a_new_presentation_is_one_title_slide() {
    let hub = hub();
    let doc = new_deck(&hub, None).await;
    let slides = all(&hub, &doc).await;
    assert_eq!(slides.len(), 1);
    assert_eq!(slides[0].shapes.len(), 2);
    assert_eq!(
        slides[0].shapes[0].placeholder,
        Some(PlaceholderKind::Title)
    );
    assert_eq!(hub.slides_info(&doc, None).await.unwrap().layouts.len(), 5);
}

// --- Presence, wrong kinds ---

#[tokio::test]
async fn presence_names_a_slide_and_shapes_that_are_there() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let (ann, bob) = (caller(1), caller(2));
    let slides = all(&hub, &doc).await;
    let (out_a, _rx_a) = Outbox::new();
    let (out_b, mut rx_b) = Outbox::new();
    for (conn, who, out) in [(1, &ann, out_a), (2, &bob, out_b)] {
        hub.ask(&doc, |reply| Cmd::Join {
            subject: aster_web::access::Subject::Granted(aster_web::protocol::Role::Owner),
            role: Default::default(),
            conn,
            user: who.user.clone(),
            out: out.clone(),
            reply,
        })
        .await
        .unwrap();
    }
    let place = |slide: Option<u32>, shapes: Vec<u32>, editing: Option<u32>| {
        aster_web::protocol::Where::Slides(SlidesPresence {
            slide,
            shapes,
            editing,
        })
    };
    let ids = shape_ids(&slides[1]);
    hub.tell_open(
        &doc,
        Cmd::Presence {
            conn: 1,
            at: place(Some(slides[1].id), vec![ids[0], ids[1]], Some(ids[1])),
        },
    )
    .await;
    hub.tell_open(
        &doc,
        Cmd::Presence {
            conn: 1,
            at: place(Some(99999), vec![], None),
        },
    )
    .await;
    hub.tell_open(
        &doc,
        Cmd::Presence {
            conn: 1,
            at: place(Some(slides[1].id), vec![424242], None),
        },
    )
    .await;
    // A sheet's or text place is not for a presentation.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let mut seen = Vec::new();
    while let Ok(text) = rx_b.try_recv() {
        let v: Value = serde_json::from_str(&text).unwrap();
        if v["method"] == "presence.changed" {
            seen.push(v["params"]["presence"].clone());
        }
    }
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0]["slide"], slides[1].id);
    assert_eq!(seen[0]["shapes"], json!([ids[0], ids[1]]));
    assert_eq!(seen[0]["editing"], ids[1]);
}

#[tokio::test]
async fn other_kinds_refuse_presentation_methods_and_the_reverse() {
    let hub = hub();
    let owner = account(&hub, "slides-kinds").await;
    let deck = new_deck(&hub, None).await;
    let book = hub
        .create_doc(Some(&owner), DocKind::Sheet, None, None)
        .await
        .unwrap()
        .id;
    let note = hub
        .create_doc(Some(&owner), DocKind::Markdown, None, None)
        .await
        .unwrap()
        .id;
    let word = hub
        .create_doc(Some(&owner), DocKind::Writer, None, None)
        .await
        .unwrap()
        .id;
    let me = caller(1);
    for other in [&book, &note, &word] {
        let e = hub.slides_info(other, None).await.unwrap_err();
        assert_eq!(reason_of(&e), reason::WRONG_KIND);
        let e = hub.slides_read(other, None, None, None).await.unwrap_err();
        assert_eq!(reason_of(&e), reason::WRONG_KIND);
        let e = go(
            &hub,
            other,
            &me,
            1,
            json!({"type": "add_slide", "id": BASE, "after": null}),
        )
        .await
        .unwrap_err();
        assert_eq!(reason_of(&e), reason::WRONG_KIND, "{e:?}");
    }
    let e = hub.writer_info(&deck, None).await.unwrap_err();
    assert_eq!(reason_of(&e), reason::WRONG_KIND);
    let e = hub.text_read(&deck, None).await.unwrap_err();
    assert_eq!(reason_of(&e), reason::WRONG_KIND);
    let e = hub.info(&deck, None).await.unwrap_err();
    assert_eq!(reason_of(&e), reason::WRONG_KIND);
    let e = hub
        .apply(&deck, &me, &op_id(1), 0, put(1, &[(0, 0, "x")]))
        .await
        .unwrap_err();
    assert_eq!(reason_of(&e), reason::WRONG_KIND);
    // A Word change is a Word change, whatever batch it holds.
    let e = hub
        .apply(
            &deck,
            &me,
            &op_id(2),
            0,
            serde_json::from_value::<DocOp>(
                json!({"type": "batch", "ops": [{"type": "join", "block": "b1", "next": "b2"}]}),
            )
            .unwrap(),
        )
        .await
        .unwrap_err();
    assert_eq!(reason_of(&e), reason::WRONG_KIND);
    // The same change in a batch of a presentation is one.
    let parsed = serde_json::from_value::<DocOp>(
        json!({"type": "batch", "ops": [{"type": "delete_slides", "slides": [1]}]}),
    )
    .unwrap();
    assert!(matches!(parsed, DocOp::Slides(_)));
    let _: HashMap<u8, u8> = HashMap::new();
}

// --- Over HTTP and WebSocket ---

#[tokio::test]
async fn a_presentation_is_uploaded_and_downloaded_over_http() {
    let server = server().await;
    let admin = &server.admin;
    let answer = http(
        &server,
        "POST",
        "/api/docs",
        &[
            ("Cookie", &admin.cookie),
            ("X-Aster-Kind", "slides"),
            ("X-Aster-Title", "Imported"),
        ],
        &model_pptx(),
    )
    .await;
    assert_eq!(
        answer.status,
        200,
        "{}",
        String::from_utf8_lossy(&answer.body)
    );
    let body = answer.json();
    assert_eq!(body["doc"]["kind"], "slides");
    let doc = body["doc"]["id"].as_str().unwrap().to_owned();
    let bad = http(
        &server,
        "POST",
        "/api/docs",
        &[("Cookie", &admin.cookie), ("X-Aster-Kind", "slides")],
        b"plain text",
    )
    .await;
    assert_eq!(bad.status, 400, "{}", String::from_utf8_lossy(&bad.body));
    let info = rpc_as(&server, admin, "slides.info", json!({ "doc": doc })).await;
    assert_eq!(ok(&info)["info"]["slides"].as_array().unwrap().len(), 3);
    let read = rpc_as(
        &server,
        admin,
        "slides.read",
        json!({ "doc": doc, "from": 1, "limit": 1 }),
    )
    .await;
    let slides = ok(&read)["slides"].as_array().unwrap().clone();
    assert_eq!(slides.len(), 1);
    assert_eq!(ok(&read)["total"], 3);
    // The picture is fetched by its key; a stranger may not.
    let shapes = slides[0]["shapes"].as_array().unwrap();
    let picture = shapes.iter().find(|s| s["kind"] == "picture").unwrap();
    let key = picture["picture"]["media"].as_str().unwrap();
    let url = format!("/api/docs/{doc}/media/{key}");
    let got = http(&server, "GET", &url, &[("Cookie", &admin.cookie)], b"").await;
    assert_eq!(got.status, 200);
    assert_eq!(got.body, PNG);
    let stranger = make_user(&server, "slidestranger").await;
    let denied = http(&server, "GET", &url, &[("Cookie", &stranger.cookie)], b"").await;
    assert_eq!(denied.status, 404);
    let file = http(
        &server,
        "GET",
        &format!("/api/docs/{doc}/download"),
        &[("Cookie", &admin.cookie)],
        b"",
    )
    .await;
    assert_eq!(file.status, 200);
    assert!(aster_ooxml::pptx::read(file.body.clone()).is_ok());
    assert!(
        file.headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("content-disposition") && v.contains(".pptx")),
        "{:?}",
        file.headers
    );
}

#[tokio::test]
async fn two_connections_changing_one_slide_end_with_the_same_slide() {
    let server = server().await;
    let owner = &server.admin;
    let friend = make_user(&server, "sfriend").await;
    let made = rpc_as(
        &server,
        owner,
        "doc.create",
        json!({ "title": "Shared", "kind": "slides" }),
    )
    .await;
    let doc = ok(&made)["doc"]["id"].as_str().unwrap().to_owned();
    ok(&rpc_as(
        &server,
        owner,
        "share.add",
        json!({ "doc": doc, "username": "sfriend", "role": "edit" }),
    )
    .await);
    let info = rpc_as(&server, owner, "slides.info", json!({ "doc": doc })).await;
    let first = ok(&info)["info"]["slides"][0].as_u64().unwrap();
    let read = rpc_as(&server, owner, "slides.read", json!({ "doc": doc })).await;
    let title = ok(&read)["slides"][0]["shapes"][0]["id"].as_u64().unwrap();
    let mut a = Client::connect(&server, owner).await;
    a.hello().await;
    let joined = a.ok("session.join", json!({ "doc": doc })).await;
    assert_eq!(joined["doc"]["kind"], "slides");
    let mut b = Client::connect(&server, &friend).await;
    b.hello().await;
    b.ok("session.join", json!({ "doc": doc })).await;
    // Both name the same slide with the same base: one moves the title, the
    // other types into it and adds a shape of its own.
    let ia = a
        .send(
            "op.apply",
            json!({ "doc": doc, "op_id": "op-slides-a-0000001", "base_seq": 0,
                "op": { "type": "set_shapes", "slide": first, "shapes": [{ "id": title, "x": 40, "y": 50 }] } }),
        )
        .await;
    let ib = b
        .send(
            "op.apply",
            json!({ "doc": doc, "op_id": "op-slides-b-0000001", "base_seq": 0,
                "op": { "type": "batch", "ops": [
                    { "type": "set_text", "slide": first, "shape": title, "paras": [{ "spans": [{ "t": "\u{4e2d}\u{1F600}" }] }] },
                    { "type": "add_shape", "slide": first, "id": 1_048_700, "shape": { "kind": "rect", "x": 1, "y": 2, "w": 30, "h": 40 } }
                ] } }),
        )
        .await;
    for (client, id) in [(&mut a, ia), (&mut b, ib)] {
        loop {
            let m = client.read().await;
            if m.get("id") == Some(&json!(id)) {
                assert!(m.get("error").is_none(), "{m}");
                break;
            }
            client.notes.push(m);
        }
    }
    let mut seen = Vec::new();
    for client in [&mut a, &mut b] {
        let mut one = Vec::new();
        for _ in 0..2 {
            let note = client.note("op.applied").await;
            assert!(note["params"]["patch"]["shapes"].is_array(), "{note}");
            one.push((
                note["params"]["seq"].clone(),
                note["params"]["op"].clone(),
                note["params"]["patch"].clone(),
            ));
        }
        seen.push(one);
    }
    assert_eq!(seen[0], seen[1]);
    let read = a.ok("slides.read", json!({ "doc": doc })).await;
    let shapes = read["slides"][0]["shapes"].as_array().unwrap();
    let moved = shapes.iter().find(|s| s["id"] == title).unwrap();
    assert_eq!(moved["x"], 40.0);
    assert_eq!(
        moved["text"]["paras"][0]["spans"][0]["t"],
        "\u{4e2d}\u{1F600}"
    );
    assert!(shapes.iter().any(|s| s["id"] == 1_048_700));
    // Presence: a slide and shapes of it; the shape of another kind is not one.
    a.ok(
        "session.presence",
        json!({ "slide": first, "shapes": [title], "editing": title }),
    )
    .await;
    let note = b.note("presence.changed").await;
    assert_eq!(note["params"]["presence"]["slide"], first);
    assert_eq!(note["params"]["presence"]["editing"], title);
}

/// What the saved file and a reloaded room show must be what the room
/// showed: text edited before its slide's layout changed, a placeholder
/// copied to a slide with another layout, a placeholder the new layout
/// adds, and a second placeholder of a kind the new layout has once.
#[tokio::test]
async fn edits_layout_changes_and_copies_between_layouts_survive_a_save() {
    let hub = hub();
    let doc = model_deck(&hub).await;
    let me = caller(1);
    let slides = all(&hub, &doc).await;
    let (first, second, third) = (slides[0].id, slides[1].id, slides[2].id);
    let title = slides[0].shapes[0].id;
    // The title of the first slide is edited, then its layout changes.
    go(&hub, &doc, &me, 1, json!({"type": "set_text", "slide": first, "shape": title, "paras": [{"spans": [{"t": "Edited title", "b": true}]}]})).await.unwrap();
    go(
        &hub,
        &doc,
        &me,
        2,
        json!({"type": "set_slide", "slide": first, "layout": 3}),
    )
    .await
    .unwrap();
    // The title is copied to a slide of another layout (and to its own).
    go(&hub, &doc, &me, 3, json!({"type": "duplicate_shapes", "slide": first, "shapes": [title], "ids": [BASE], "to": third, "dx": 5, "dy": 5})).await.unwrap();
    go(&hub, &doc, &me, 4, json!({"type": "duplicate_shapes", "slide": first, "shapes": [title], "ids": [BASE + 1], "dx": 5, "dy": 5})).await.unwrap();
    // Its layout changes again: the second title has no counterpart.
    go(
        &hub,
        &doc,
        &me,
        5,
        json!({"type": "set_slide", "slide": first, "layout": 1}),
    )
    .await
    .unwrap();
    // A slide's title deleted, then a layout that has one: a new, empty one.
    go(
        &hub,
        &doc,
        &me,
        6,
        json!({"type": "delete_shapes", "slide": second, "shapes": [slides[1].shapes[0].id]}),
    )
    .await
    .unwrap();
    go(
        &hub,
        &doc,
        &me,
        7,
        json!({"type": "set_slide", "slide": second, "layout": 3}),
    )
    .await
    .unwrap();
    let want = all(&hub, &doc).await;
    hub.create_version(&doc, &me, "kept").await.unwrap();
    let rows = hub.store.all_versions(&doc).await.unwrap();
    let row = rows.iter().find(|r| r.name == "kept").unwrap();
    let bytes = hub
        .store
        .version_bytes(&doc, &row.id)
        .await
        .unwrap()
        .unwrap();
    let read = aster_web::slides::file::read(bytes, Some(row)).unwrap();
    let work = aster_web::slides::work::Work::new(read);
    let views: Vec<SlideView> = work
        .slides
        .iter()
        .map(|s| aster_web::slides::view::slide_view(0, s))
        .collect();
    assert_eq!(normal(&views), normal(&want));
    drop_the_room(&hub).await;
    assert_eq!(normal(&all(&hub, &doc).await), normal(&want));
    assert_eq!(
        text_of(
            &all(&hub, &doc).await[0]
                .shapes
                .iter()
                .find(|s| s.id == title)
                .unwrap()
                .clone()
        ),
        "Edited title"
    );
}
