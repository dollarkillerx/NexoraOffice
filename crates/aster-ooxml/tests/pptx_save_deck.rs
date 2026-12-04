//! Saving what the deck commands change: a slide's own background, hidden
//! background graphics, the slide size, the date, footer and slide number,
//! and slides pasted from another presentation.

mod common;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::pptx_save::{blank, save};
use aster_slides::clip::ClipLayout;
use aster_slides::deck::{BackgroundFill, SizeScale, set_background, set_hide_background_graphics};
use aster_slides::fields::Date;
use aster_slides::footers::{DateOption, FooterOptions, apply, options_of};
use aster_slides::import::import_slide;
use aster_slides::{Fill, Frame, Presentation};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

const TODAY: Date = Date {
    year: 2026,
    month: 12,
    day: 4,
};

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        out.insert(entry.name().to_owned(), data);
    }
    out
}

fn text(bytes: &[u8], part: &str) -> String {
    String::from_utf8(parts(bytes)[part].clone()).unwrap()
}

fn changed(before: &[u8], after: &[u8]) -> Vec<String> {
    let (a, b) = (parts(before), parts(after));
    let mut out: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|n| a.get(*n) != b.get(*n))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

fn read(bytes: &[u8]) -> Presentation {
    aster_ooxml::pptx::read(bytes.to_vec()).unwrap()
}

/// The blank deck with its one slide on the "Title and Content" layout and
/// a second one on "Title Slide".
fn deck() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    let mut p = read(&source);
    let new = p.layouts[1].slide.clone();
    p.slides.push(new);
    let saved = save(source, &p).unwrap();
    let mut p = read(&saved);
    let title = p.layouts[0].slide.clone();
    p.slides.push(title);
    save(saved, &p).unwrap()
}

fn png() -> Vec<u8> {
    // The smallest PNG: one pixel.
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend_from_slice(&[
        0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15,
        0xc4, 0x89, 0, 0, 0, 10, b'I', b'D', b'A', b'T', 0x78, 0x9c, 0x63, 0, 1, 0, 0, 5, 0, 1,
        0x0d, 0x0a, 0x2d, 0xb4, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
    ]);
    out
}

fn layout_of(p: &Presentation, slide: usize) -> Option<aster_slides::Layout> {
    p.slides[slide]
        .layout
        .and_then(|l| p.layouts.get(l))
        .cloned()
}

#[test]
fn a_deck_that_was_not_touched_keeps_every_part() {
    let source = deck();
    let saved = save(source.clone(), &read(&source)).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn reading_the_deck_models_the_layouts_footers_and_backgrounds() {
    let p = read(&deck());
    assert_eq!(p.layouts[0].kind.as_deref(), Some("title"));
    let kinds: Vec<&str> = p.layouts[1]
        .footers
        .iter()
        .filter_map(|f| f.placeholder.as_ref().map(|ph| ph.kind.as_str()))
        .collect();
    assert_eq!(kinds, ["dt", "ftr", "sldNum"]);
    assert!(p.layouts[1].footers.iter().all(|f| f.frame.width > 0));
    assert!(!p.slides[0].background_own && !p.slides[0].hide_background_graphics);
    assert_eq!(p.first_slide_number, 1);
    assert!(p.show_special_on_title);
}

#[test]
fn a_slides_own_background_is_the_first_element_of_its_common_data() {
    let source = deck();
    let mut p = read(&source);
    let layout = layout_of(&p, 1);
    let red = BackgroundFill::Solid([0xFF, 0, 0, 0xFF]);
    assert!(set_background(&mut p.slides[1], layout.as_ref(), &red));
    let saved = save(source.clone(), &p).unwrap();
    assert_eq!(
        changed(&source, &saved),
        vec!["ppt/slides/slide2.xml".to_owned()]
    );
    let xml = text(&saved, "ppt/slides/slide2.xml");
    let at = xml.find("<p:cSld>").unwrap() + "<p:cSld>".len();
    assert!(
        xml[at..].starts_with("<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"FF0000\">"),
        "{xml}"
    );
    let again = read(&saved);
    assert!(again.slides[1].background_own);
    assert_eq!(
        again.slides[1].background,
        Some(Fill::Solid([0xFF, 0, 0, 0xFF]))
    );
    assert!(!again.slides[0].background_own);
    // Saving what was read keeps the bytes; going back to the layout's takes
    // the element out and gives the first file back.
    let same = save(saved.clone(), &again).unwrap();
    assert_eq!(changed(&saved, &same), Vec::<String>::new());
    let mut back = again.clone();
    let layout = layout_of(&back, 1);
    assert!(set_background(
        &mut back.slides[1],
        layout.as_ref(),
        &BackgroundFill::Layout
    ));
    let restored = save(saved, &back).unwrap();
    assert_eq!(
        text(&restored, "ppt/slides/slide2.xml"),
        text(&source, "ppt/slides/slide2.xml")
    );
}

#[test]
fn a_gradient_and_a_picture_background_are_written_and_read_back() {
    let source = deck();
    let mut p = read(&source);
    let layout = layout_of(&p, 0);
    let gradient = BackgroundFill::Gradient {
        stops: vec![(0.0, [0, 0, 0xFF, 0xFF]), (1.0, [0xFF, 0xFF, 0xFF, 0xFF])],
        angle: 90.0,
    };
    assert!(set_background(&mut p.slides[0], layout.as_ref(), &gradient));
    let image: std::sync::Arc<[u8]> = png().into();
    let layout = layout_of(&p, 2);
    assert!(set_background(
        &mut p.slides[2],
        layout.as_ref(),
        &BackgroundFill::Picture(image.clone())
    ));
    let saved = save(source.clone(), &p).unwrap();
    let xml = text(&saved, "ppt/slides/slide1.xml");
    assert!(xml.contains("<a:gradFill") && xml.contains("<a:lin ang=\"5400000\""));
    let xml = text(&saved, "ppt/slides/slide3.xml");
    assert!(xml.contains("<a:blipFill") && xml.contains("r:embed=\"rId"));
    assert!(parts(&saved).contains_key("ppt/media/image1.png"));
    let again = read(&saved);
    match &again.slides[0].background {
        Some(Fill::Gradient(gradient)) => {
            assert_eq!(gradient.stops.len(), 2);
            assert!((gradient.angle - 90.0).abs() < 1e-6);
        }
        other => panic!("{other:?}"),
    }
    match &again.slides[2].background {
        Some(Fill::Picture(picture)) => assert_eq!(&*picture.image, &*image),
        other => panic!("{other:?}"),
    }
    assert!(again.slides[2].background_own);
    // The slide in the middle is untouched.
    assert_eq!(
        changed(&source, &saved),
        vec![
            "ppt/media/image1.png".to_owned(),
            "ppt/slides/_rels/slide3.xml.rels".to_owned(),
            "ppt/slides/slide1.xml".to_owned(),
            "ppt/slides/slide3.xml".to_owned(),
        ]
    );
}

#[test]
fn hiding_the_background_graphics_is_an_attribute_of_the_slide() {
    let source = deck();
    let mut p = read(&source);
    let layout = layout_of(&p, 1);
    assert!(set_hide_background_graphics(
        &mut p.slides[1],
        layout.as_ref(),
        true
    ));
    let saved = save(source.clone(), &p).unwrap();
    assert_eq!(
        changed(&source, &saved),
        vec!["ppt/slides/slide2.xml".to_owned()]
    );
    assert!(text(&saved, "ppt/slides/slide2.xml").contains(" showMasterSp=\"0\""));
    let again = read(&saved);
    assert!(again.slides[1].hide_background_graphics);
    let layout = layout_of(&again, 1);
    let mut back = again.clone();
    assert!(set_hide_background_graphics(
        &mut back.slides[1],
        layout.as_ref(),
        false
    ));
    let restored = save(saved, &back).unwrap();
    assert_eq!(
        text(&restored, "ppt/slides/slide2.xml"),
        text(&source, "ppt/slides/slide2.xml")
    );
}

#[test]
fn a_new_slide_size_moves_the_frames_of_slides_layouts_and_masters() {
    let source = deck();
    let mut p = read(&source);
    let before_title = p.slides[1]
        .shapes
        .iter()
        .find(|s| !s.inherited)
        .unwrap()
        .frame;
    assert!(p.set_slide_size((9_144_000, 6_858_000), SizeScale::Fit));
    let saved = save(source.clone(), &p).unwrap();
    let pres = text(&saved, "ppt/presentation.xml");
    assert!(pres.contains("cx=\"9144000\"") && pres.contains("type=\"screen4x3\""));
    let again = read(&saved);
    assert_eq!(again.size, (9_144_000, 6_858_000));
    // The title of the second slide inherits its place from the layout and
    // the master: the file's frames are scaled by 3/4 about the centre.
    let after_title = again.slides[1]
        .shapes
        .iter()
        .find(|s| !s.inherited)
        .unwrap()
        .frame;
    let model_title = p.slides[1]
        .shapes
        .iter()
        .find(|s| !s.inherited)
        .unwrap()
        .frame;
    let close = |a: i64, b: i64| (a - b).abs() <= 1;
    assert!(close(after_title.x, model_title.x) && close(after_title.y, model_title.y));
    assert!(
        close(after_title.width, model_title.width)
            && close(after_title.height, model_title.height)
    );
    assert_ne!(after_title, before_title);
    assert_eq!(model_title.width, before_title.width * 3 / 4);
    // Layouts too.
    for (a, b) in p.layouts.iter().zip(&again.layouts) {
        for (x, y) in a.slide.shapes.iter().zip(&b.slide.shapes) {
            assert!(close(x.frame.x, y.frame.x) && close(x.frame.width, y.frame.width));
        }
    }
    // Only geometry changed in the parts: the text of a layout is the same
    // with the numbers taken out.
    let strip = |xml: String| -> String {
        let mut out = String::new();
        let mut in_number = false;
        for c in xml.chars() {
            if c.is_ascii_digit() {
                in_number = true;
            } else {
                if in_number {
                    out.push('#');
                }
                in_number = false;
                out.push(c);
            }
        }
        out
    };
    for part in [
        "ppt/slideLayouts/slideLayout2.xml",
        "ppt/slideMasters/slideMaster1.xml",
    ] {
        assert_eq!(strip(text(&saved, part)), strip(text(&source, part)));
    }
    // The same file read and saved again changes nothing.
    let same = save(saved.clone(), &again).unwrap();
    assert_eq!(changed(&saved, &same), Vec::<String>::new());
}

#[test]
fn a_shape_moved_after_a_size_change_is_written_at_its_new_place() {
    let source = deck();
    let mut p = read(&source);
    p.set_slide_size((12_192_000, 5_715_000), SizeScale::Keep);
    p.set_slide_size((9_144_000, 5_715_000), SizeScale::Fit);
    let index = p.slides[1]
        .shapes
        .iter()
        .position(|s| !s.inherited)
        .unwrap();
    p.slides[1].shapes[index].frame = Frame::new(1_000_000, 900_000, 2_000_000, 700_000);
    let saved = save(source, &p).unwrap();
    let again = read(&saved);
    let frame = again.slides[1]
        .shapes
        .iter()
        .find(|s| !s.inherited)
        .unwrap()
        .frame;
    assert_eq!(frame, Frame::new(1_000_000, 900_000, 2_000_000, 700_000));
    // The composition of the two changes is one transform.
    assert!((p.size_map.scale - 0.75).abs() < 1e-9);
    let layout_shape = &again.layouts[1].slide.shapes[0];
    let model_shape = &p.layouts[1].slide.shapes[0];
    assert!((layout_shape.frame.x - model_shape.frame.x).abs() <= 2);
}

#[test]
fn footers_are_placeholders_with_the_layouts_idx_and_fields() {
    let source = deck();
    let mut p = read(&source);
    let options = FooterOptions {
        date: DateOption::Auto(1),
        footer: Some("Confidential".into()),
        number: true,
        skip_title_slide: false,
    };
    let layouts = p.layouts.clone();
    let mut seed = 5;
    for i in 0..p.slides.len() {
        let layout = p.slides[i].layout.and_then(|l| layouts.get(l));
        apply(
            &mut p.slides[i],
            layout,
            &options,
            i as u32 + 1,
            TODAY,
            &mut seed,
        );
    }
    let saved = save(source.clone(), &p).unwrap();
    let xml = text(&saved, "ppt/slides/slide2.xml");
    assert!(xml.contains("<p:ph type=\"dt\" idx=\"10\"/>"), "{xml}");
    assert!(xml.contains("<p:ph type=\"ftr\" idx=\"11\"/>"));
    assert!(xml.contains("<p:ph type=\"sldNum\" idx=\"12\"/>"));
    assert!(xml.contains("<a:fld id=\"{") && xml.contains("type=\"slidenum\""));
    assert!(xml.contains("type=\"datetime1\"") && xml.contains("Confidential"));
    // They inherit their frames from the layout.
    assert!(!xml.contains("<a:xfrm><a:off x=\"838200\" y=\"6356350\""));
    let again = read(&saved);
    for slide in &again.slides {
        assert_eq!(options_of(slide, true), options);
    }
    // The frame is the layout's.
    let footer = again.slides[1]
        .shapes
        .iter()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "ftr"))
        .unwrap();
    let on_layout = again.layouts[1]
        .footers
        .iter()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "ftr"))
        .unwrap();
    assert_eq!(footer.frame, on_layout.frame);
    // Taking them away gives the first file back.
    let mut back = again.clone();
    let none = FooterOptions::default();
    for i in 0..back.slides.len() {
        let layout = layout_of(&back, i);
        apply(
            &mut back.slides[i],
            layout.as_ref(),
            &none,
            1,
            TODAY,
            &mut seed,
        );
    }
    let restored = save(saved, &back).unwrap();
    assert_eq!(
        text(&restored, "ppt/slides/slide2.xml"),
        text(&source, "ppt/slides/slide2.xml")
    );
}

#[test]
fn skipping_title_slides_is_a_switch_on_the_presentation() {
    let source = deck();
    let mut p = read(&source);
    p.show_special_on_title = false;
    let saved = save(source.clone(), &p).unwrap();
    assert!(text(&saved, "ppt/presentation.xml").contains("showSpecialPlsOnTitleSld=\"0\""));
    assert!(!read(&saved).show_special_on_title);
    let mut back = read(&saved);
    back.show_special_on_title = true;
    let restored = save(saved, &back).unwrap();
    assert_eq!(
        text(&restored, "ppt/presentation.xml"),
        text(&source, "ppt/presentation.xml")
    );
}

#[test]
fn a_slide_pasted_from_another_presentation_is_a_new_slide_on_a_matching_layout() {
    // The source: a slide with a title, a body, a rectangle, a note, hidden,
    // with a background of its own and the three footers.
    let from_bytes = deck();
    let mut from = read(&from_bytes);
    let layout = layout_of(&from, 1);
    let tmp = BackgroundFill::Solid([0, 0x80, 0, 0xFF]);
    set_background(&mut from.slides[1], layout.as_ref(), &tmp);
    from.slides[1].notes = Some("Remember".into());
    from.slides[1].hidden = true;
    for shape in from.slides[1].shapes.iter_mut().filter(|s| !s.inherited) {
        if let Some(body) = shape.text.as_mut() {
            let end = body.end();
            body.insert(end, "Words");
        }
    }
    let mut seed = 3;
    let options = FooterOptions {
        footer: Some("Footer".into()),
        number: true,
        ..Default::default()
    };
    apply(
        &mut from.slides[1],
        layout.as_ref(),
        &options,
        2,
        TODAY,
        &mut seed,
    );
    // The target: the blank deck.
    let target_bytes = blank::presentation(&NAMES);
    let mut target = read(&target_bytes);
    let clip_layout = ClipLayout::of(layout.as_ref().unwrap());
    let done = import_slide(
        &from.slides[1],
        Some(&clip_layout),
        from.size,
        &target,
        2,
        TODAY,
        &mut seed,
    )
    .unwrap();
    assert_eq!(done.left_out, 0);
    target.slides.push(done.slide);
    let saved = save(target_bytes.clone(), &target).unwrap();
    let again = read(&saved);
    assert_eq!(again.slides.len(), 2);
    let new = &again.slides[1];
    assert!(new.hidden && new.background_own);
    assert_eq!(new.background, Some(Fill::Solid([0, 0x80, 0, 0xFF])));
    assert_eq!(new.notes.as_deref(), Some("Remember"));
    assert_eq!(new.layout, Some(1));
    let texts: Vec<String> = new
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .filter_map(|s| s.text.as_ref().map(|t| t.plain_text()))
        .collect();
    assert!(texts.iter().any(|t| t.contains("Words")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Footer"));
    assert_eq!(options_of(new, true).footer.as_deref(), Some("Footer"));
    assert!(options_of(new, true).number);
    // The first slide of the target kept its bytes.
    assert_eq!(
        parts(&target_bytes)["ppt/slides/slide1.xml"],
        parts(&saved)["ppt/slides/slide1.xml"]
    );
}
