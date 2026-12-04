//! Tests of what the presentation tools say about the parts added after
//! they were first written: groups, links, transitions, animations and the
//! preset shapes.

use aster_slides::{
    Effect, EffectClass, Frame, Group, LinkKind, Pose, Start, Step, Transition, TransitionKind,
};
use serde_json::json;

use super::tests::{deck, fail, ok, read_all};
use super::*;

#[test]
fn read_slides_marks_groups_links_transitions_and_animations() {
    let mut tab = deck();
    let target = tab.view.presentation().slides[1].id;
    assert!(tab.view.edit_deck_with(|slides, _| {
        let slide = &mut slides[0];
        // Two shapes of the slide go into a group, and one is linked.
        let members: Vec<usize> = slide
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.inherited)
            .map(|(i, _)| i)
            .take(2)
            .collect();
        assert_eq!(members.len(), 2);
        slide.groups.push(Group {
            id: 7,
            parent: None,
            pose: Pose::new(Frame::new(0, 0, 100, 100)),
            child_space: Frame::new(0, 0, 100, 100),
            name: "Pair".into(),
            source: None,
        });
        for &m in &members {
            slide.shapes[m].group = Some(7);
        }
        slide.shapes[members[0]].link = Some(aster_slides::Link::new(LinkKind::Slide(target)));
        // A run with an address in the body.
        let body = slide.shapes[members[1]].text.as_mut().unwrap();
        body.paragraphs[0].runs[0].link = Some(aster_slides::Link::new(
            LinkKind::address("https://example.com/x").unwrap(),
        ));
        slide.shapes[members[1]]
            .source
            .get_or_insert_with(Default::default)
            .id = 40;
        slide.transition = Some(Transition::new(TransitionKind::Push));
        slide.animation = vec![Step {
            effects: vec![Effect {
                shape: 40,
                paragraphs: None,
                class: EffectClass::Entrance,
                preset: 10,
                subtype: 0,
                start: Start::OnClick,
                delay_ms: 0,
                duration_ms: 500,
                ..Default::default()
            }],
            auto: false,
        }];
        true
    }));
    let read = read_all(&mut tab);
    let slide = &read["slides"][0];
    assert_eq!(slide["transition"]["kind"], "push");
    assert_eq!(slide["animations"], 1);
    let groups = slide["groups"].as_array().expect("groups");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["handle"], "g7");
    assert_eq!(groups[0]["name"], "Pair");
    assert_eq!(groups[0]["members"].as_array().unwrap().len(), 2);
    let shapes = slide["shapes"].as_array().unwrap();
    assert_eq!(shapes.iter().filter(|s| s["group"] == "g7").count(), 2);
    let linked = shapes.iter().find(|s| s.get("link").is_some()).unwrap();
    assert_eq!(linked["link"]["kind"], "slide");
    assert_eq!(linked["link"]["slide"], 2);
    let texted = shapes.iter().find(|s| s.get("links").is_some()).unwrap();
    assert_eq!(texted["links"][0]["kind"], "address");
    assert_eq!(texted["links"][0]["address"], "https://example.com/x");
    assert!(texted["links"][0]["text"].as_str().is_some());
    // Slide 2 has none of these, and nothing was invented for it.
    let two = &read["slides"][1];
    assert!(two.get("groups").is_none() && two.get("transition").is_none());
    assert!(two.get("animations").is_none());
    // Hidden slides are still marked as before.
    assert_eq!(two["hidden"], true);
    // A link whose slide is gone says so; the address is only data.
    assert!(tab.view.edit_deck_with(|slides, _| {
        slides[0].shapes[0].link = Some(aster_slides::Link::new(LinkKind::Slide(9999)));
        true
    }));
    let read = read_all(&mut tab);
    let first = &read["slides"][0]["shapes"][0];
    assert!(first["link"]["slide"].is_null() || first.get("link").is_none());
}

#[test]
fn a_link_address_is_cut_and_never_followed() {
    let mut tab = deck();
    let long = format!("https://example.com/{}", "a".repeat(2000));
    assert!(tab.view.edit_deck_with(|slides, _| {
        let shape = slides[0].shapes.iter_mut().find(|s| !s.inherited).unwrap();
        shape.link = Some(aster_slides::Link::new(LinkKind::address(&long).unwrap()));
        true
    }));
    let read = read_all(&mut tab);
    let found = read["slides"][0]["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s.get("link").is_some())
        .unwrap();
    let address = found["link"]["address"].as_str().unwrap();
    assert!(
        address.chars().count() <= ADDRESS_READ + 1,
        "{}",
        address.len()
    );
}

#[test]
fn add_shape_takes_any_preset_the_program_draws() {
    let mut tab = deck();
    let steps = tab.view.depth();
    let made = ok(
        &mut tab,
        "add_shape",
        json!({ "slide": 1, "kind": "star5", "text": "Hi", "frame": {"x": 10, "y": 20, "width": 100, "height": 100} }),
    );
    assert_eq!(tab.view.depth(), steps + 1);
    let handle = made["handle"].as_str().unwrap().to_owned();
    let read = ok(&mut tab, "read_slides", json!({}));
    let star = read["slides"][0]["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["handle"] == handle.as_str())
        .unwrap();
    assert_eq!(star["geometry"], "star5");
    assert_eq!(star["text"][0], "Hi");
    // A connector takes no text and has no fill.
    let steps = tab.view.depth();
    let error = fail(
        &mut tab,
        "add_shape",
        json!({ "slide": 1, "kind": "bentConnector3", "text": "x" }),
    );
    assert!(error.contains("no text"), "{error}");
    assert_eq!(tab.view.depth(), steps);
    let made = ok(
        &mut tab,
        "add_shape",
        json!({ "slide": 1, "kind": "bentConnector3" }),
    );
    let handle = made["handle"].as_str().unwrap().to_owned();
    let slide = &tab.view.presentation().slides[0];
    let index = crate::slide_tools::shape_index(slide, &handle).unwrap();
    assert!(slide.shapes[index].fill.is_none() && slide.shapes[index].line.is_some());
    assert_eq!(
        slide.shapes[index].geometry.preset_name(),
        Some("bentConnector3")
    );
    // An unknown name is refused and nothing changes.
    let steps = tab.view.depth();
    let error = fail(
        &mut tab,
        "add_shape",
        json!({ "slide": 1, "kind": "notAShape" }),
    );
    assert!(error.contains("unknown kind"), "{error}");
    assert_eq!(tab.view.depth(), steps);
    // The old words still work and are not read as presets.
    ok(
        &mut tab,
        "add_shape",
        json!({ "slide": 1, "kind": "ellipse" }),
    );
    // Undo takes one back.
    assert!(tab.view.undo());
}
