//! Saving pictures: the crop, the colour adjustments and a replaced image.
//! A picture read from the file keeps its element; only what changed is
//! written again, and the image bytes are never encoded again.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{Frame, Geometry, Picture, PictureLook, Presentation, Recolour, Role, Shape};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];
const SLIDE: &str = "ppt/slides/slide1.xml";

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

fn changed(before: &[u8], after: &[u8]) -> Vec<String> {
    let (a, b) = (parts(before), parts(after));
    let mut out: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|name| a.get(*name) != b.get(*name))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

fn text(bytes: &[u8], part: &str) -> String {
    String::from_utf8(parts(bytes)[part].clone()).unwrap()
}

fn read(bytes: &[u8]) -> Presentation {
    Pptx.read(bytes.to_vec()).unwrap()
}

fn with_part(bytes: &[u8], part: &str, edit: impl Fn(String) -> String) -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts(bytes) {
        let data = if name == part {
            edit(String::from_utf8(data).unwrap()).into_bytes()
        } else {
            data
        };
        writer.start_file(name, options).unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn png(tag: u8) -> Arc<[u8]> {
    Arc::from(&[&b"\x89PNG\r\n\x1a\nimage "[..], &[tag]].concat()[..])
}

/// The pictures of the first slide, in order.
fn pictures(presentation: &Presentation) -> Vec<&Shape> {
    presentation.slides[0]
        .shapes
        .iter()
        .filter(|s| !s.inherited && s.picture.is_some())
        .collect()
}

/// A deck saved by this program with two pictures on its first slide
/// (different images), and a third one that uses the first image again.
fn deck(look: PictureLook, crop: [f64; 4]) -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let slide = &mut presentation.slides[0];
    for (i, tag) in [1u8, 2, 1].into_iter().enumerate() {
        let mut shape = Shape::new(
            Frame::new(
                1_000_000 + i as i64 * 100_000,
                500_000,
                3_000_000,
                2_000_000,
            ),
            Geometry::Rect,
            Role::Picture,
        );
        let mut picture = Picture::new(png(tag));
        if i == 0 {
            picture.look = look;
            picture.crop = crop;
        }
        shape.picture = Some(picture);
        slide.shapes.push(shape);
    }
    save(source, &presentation).unwrap()
}

fn tinted() -> PictureLook {
    PictureLook {
        transparency: 0.25,
        brightness: 0.2,
        contrast: -0.4,
        recolour: Recolour::Duotone([0x10, 0x20, 0x30, 0xff], [0xf0, 0xe0, 0xd0, 0xff]),
        clear: Some([0xff, 0xff, 0xff, 0xff]),
    }
}

#[test]
fn crop_look_and_lock_survive_a_save_and_a_second_save_changes_nothing() {
    let saved = deck(tinted(), [0.1, 0.2, 0.0, 0.05]);
    let again = read(&saved);
    let all = pictures(&again);
    assert_eq!(all.len(), 3);
    let first = all[0].picture.as_ref().unwrap();
    assert_eq!(first.look, tinted());
    for (got, want) in first.crop.iter().zip([0.1, 0.2, 0.0, 0.05]) {
        assert!((got - want).abs() < 1e-6);
    }
    assert!(first.lock_aspect);
    assert_eq!(
        all[1].picture.as_ref().unwrap().look,
        PictureLook::default()
    );
    let xml = text(&saved, SLIDE);
    assert!(xml.contains("<a:alphaModFix amt=\"75000\"/>"), "{xml}");
    assert!(xml.contains("<a:lum bright=\"20000\" contrast=\"-40000\"/>"));
    assert!(xml.contains("<a:duotone><a:srgbClr val=\"102030\"/>"));
    assert!(xml.contains("<a:srcRect l=\"10000\" t=\"20000\" b=\"5000\"/>"));
    // Saving what was read, with no edit, writes every part as it was.
    let resaved = save(saved.clone(), &again).unwrap();
    assert!(
        changed(&saved, &resaved).is_empty(),
        "{:?}",
        changed(&saved, &resaved)
    );
}

#[test]
fn a_changed_crop_writes_the_source_rectangle_and_the_frame_only() {
    let saved = deck(PictureLook::default(), [0.0; 4]);
    let mut presentation = read(&saved);
    let shape = presentation.slides[0]
        .shapes
        .iter_mut()
        .find(|s| s.picture.is_some())
        .unwrap();
    assert!(aster_slides::picture::set_crop(
        shape,
        [0.25, 0.0, 0.0, 0.5]
    ));
    let frame = shape.frame;
    let out = save(saved.clone(), &presentation).unwrap();
    assert_eq!(changed(&saved, &out), vec![SLIDE.to_owned()]);
    let xml = text(&out, SLIDE);
    assert!(
        xml.contains("<a:srcRect l=\"25000\" b=\"50000\"/>"),
        "{xml}"
    );
    let again = read(&out);
    assert_eq!(pictures(&again)[0].frame, frame);
    assert_eq!(
        pictures(&again)[0].picture.as_ref().unwrap().crop,
        [0.25, 0.0, 0.0, 0.5]
    );
    // The other pictures keep their bytes.
    let (before, after) = (text(&saved, SLIDE), xml);
    let tail = |s: &str| s[s.rfind("<p:pic>").unwrap()..].to_owned();
    assert_eq!(tail(&before), tail(&after));
    // A crop of zero takes the element out.
    let mut back = read(&out);
    let shape = back.slides[0]
        .shapes
        .iter_mut()
        .find(|s| s.picture.is_some())
        .unwrap();
    assert!(aster_slides::picture::set_crop(shape, [0.0; 4]));
    let out2 = save(out.clone(), &back).unwrap();
    assert!(!text(&out2, SLIDE).contains("srcRect"));
    assert_eq!(
        pictures(&read(&out2))[0].frame,
        pictures(&read(&saved))[0].frame
    );
}

#[test]
fn changed_colours_write_their_own_children_and_keep_the_others() {
    let saved = deck(PictureLook::default(), [0.0; 4]);
    // The file has children of its own: an unknown effect, an extension.
    let edited = with_part(&saved, SLIDE, |xml| {
        xml.replacen(
            "<a:blip xmlns:r=",
            "<a:blip xmlns:a14=\"urn:a14\" xmlns:r=",
            1,
        )
        .replacen(
            "r:embed=\"rId2\"/>",
            "r:embed=\"rId2\"><a:hsl hue=\"100\" sat=\"0\" lum=\"0\"/><a:extLst><a:ext uri=\"{X}\"><a14:foo/></a:ext></a:extLst></a:blip>",
            1,
        )
    });
    // The replacement above was for the first picture's blip.
    let before = text(&edited, SLIDE);
    assert!(before.contains("<a:hsl"), "{before}");
    let mut presentation = read(&edited);
    let shape = presentation.slides[0]
        .shapes
        .iter_mut()
        .find(|s| s.picture.is_some())
        .unwrap();
    let picture = shape.picture.as_mut().unwrap();
    picture.look.brightness = 0.5;
    picture.look.recolour = Recolour::BlackAndWhite(0.3);
    let out = save(edited.clone(), &presentation).unwrap();
    assert_eq!(changed(&edited, &out), vec![SLIDE.to_owned()]);
    let xml = text(&out, SLIDE);
    assert!(xml.contains("<a:biLevel thresh=\"30000\"/>"), "{xml}");
    assert!(xml.contains("<a:lum bright=\"50000\"/>"));
    assert!(
        xml.contains("<a:hsl hue=\"100\" sat=\"0\" lum=\"0\"/>"),
        "{xml}"
    );
    // The adjustments go in front of the extension list.
    assert!(xml.find("<a:lum").unwrap() < xml.find("<a:extLst>").unwrap());
    assert!(xml.contains("<a14:foo/>"));
    let again = read(&out);
    let look = pictures(&again)[0].picture.as_ref().unwrap().look;
    assert_eq!(look.brightness, 0.5);
    assert_eq!(look.recolour, Recolour::BlackAndWhite(0.3));
    // Back to plain: the children of those kinds go, the others stay.
    let mut plain = read(&out);
    let shape = plain.slides[0]
        .shapes
        .iter_mut()
        .find(|s| s.picture.is_some())
        .unwrap();
    shape.picture.as_mut().unwrap().look = PictureLook::default();
    let out2 = save(out.clone(), &plain).unwrap();
    let xml = text(&out2, SLIDE);
    assert!(!xml.contains("<a:lum") && !xml.contains("biLevel"));
    assert!(xml.contains("<a:hsl") && xml.contains("<a14:foo/>"));
}

#[test]
fn colours_in_the_file_are_read_with_theme_colours_resolved() {
    let saved = deck(PictureLook::default(), [0.0; 4]);
    let edited = with_part(&saved, SLIDE, |xml| {
        xml.replacen(
            "<a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"rId2\"/>",
            "<a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"rId2\"><a:grayscl/><a:alphaModFix amt=\"40000\"/><a:clrChange><a:clrFrom><a:srgbClr val=\"00FF00\"/></a:clrFrom><a:clrTo><a:srgbClr val=\"00FF00\"><a:alpha val=\"0\"/></a:srgbClr></a:clrTo></a:clrChange></a:blip>",
            1,
        )
    });
    assert_ne!(
        text(&edited, SLIDE),
        text(&saved, SLIDE),
        "the test edit applied"
    );
    let presentation = read(&edited);
    let look = pictures(&presentation)[0].picture.as_ref().unwrap().look;
    assert_eq!(look.recolour, Recolour::Grayscale);
    assert!((look.transparency - 0.6).abs() < 1e-6);
    assert_eq!(look.clear, Some([0, 0xff, 0, 0xff]));
    // Read, not edited: nothing is rewritten.
    let out = save(edited.clone(), &presentation).unwrap();
    assert!(changed(&edited, &out).is_empty());
}

#[test]
fn a_replaced_image_keeps_the_shape_and_drops_the_old_media_when_unused() {
    let saved = deck(PictureLook::default(), [0.0; 4]);
    assert!(parts(&saved).contains_key("ppt/media/image1.png"));
    assert!(parts(&saved).contains_key("ppt/media/image2.png"));
    let mut presentation = read(&saved);
    // The second picture is the only user of its image.
    let index = presentation.slides[0]
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| s.picture.is_some())
        .nth(1)
        .unwrap()
        .0;
    let id = presentation.slides[0].shapes[index]
        .source
        .as_ref()
        .unwrap()
        .id;
    let new = png(9);
    {
        let shape = &mut presentation.slides[0].shapes[index];
        let picture = shape.picture.as_mut().unwrap();
        picture.image = new.clone();
        picture.crop = [0.0; 4];
        shape.frame.height = 1_234_567;
    }
    let out = save(saved.clone(), &presentation).unwrap();
    let names = parts(&out);
    assert!(
        !names.contains_key("ppt/media/image2.png"),
        "{:?}",
        names.keys().collect::<Vec<_>>()
    );
    // The first image is still used by two pictures.
    assert!(names.contains_key("ppt/media/image1.png"));
    assert!(names.values().any(|bytes| bytes[..] == new[..]));
    let again = read(&out);
    let shape = &again.slides[0].shapes[index];
    assert_eq!(shape.source.as_ref().unwrap().id, id);
    assert_eq!(shape.picture.as_ref().unwrap().image, new);
    assert_eq!(shape.frame.height, 1_234_567);
    // Only the slide, its relationships and the media changed.
    let diff = changed(&saved, &out);
    for name in &diff {
        assert!(
            name == SLIDE
                || name == "ppt/slides/_rels/slide1.xml.rels"
                || name.starts_with("ppt/media/")
                || name == "[Content_Types].xml",
            "{name}"
        );
    }
    // No relationship is left that points at nothing.
    let rels = text(&out, "ppt/slides/_rels/slide1.xml.rels");
    for target in rels.split("Target=\"").skip(1) {
        let target = &target[..target.find('"').unwrap()];
        if let Some(media) = target.strip_prefix("../media/") {
            assert!(
                names.contains_key(&format!("ppt/media/{media}")),
                "{target}"
            );
        }
    }
}

#[test]
fn a_replaced_image_of_a_picture_that_shares_it_keeps_the_part() {
    let saved = deck(PictureLook::default(), [0.0; 4]);
    let mut presentation = read(&saved);
    // The first picture shares image 1 with the third.
    let index = presentation.slides[0]
        .shapes
        .iter()
        .position(|s| s.picture.is_some())
        .unwrap();
    presentation.slides[0].shapes[index]
        .picture
        .as_mut()
        .unwrap()
        .image = png(7);
    let out = save(saved.clone(), &presentation).unwrap();
    assert!(parts(&out).contains_key("ppt/media/image1.png"));
    let again = read(&out);
    let all = pictures(&again);
    assert_eq!(all[0].picture.as_ref().unwrap().image, png(7));
    assert_eq!(all[2].picture.as_ref().unwrap().image, png(1));
}

#[test]
fn a_replaced_image_takes_the_effects_of_the_old_one_with_it() {
    let saved = deck(PictureLook::default(), [0.0; 4]);
    let edited = with_part(&saved, SLIDE, |xml| {
        xml.replacen("<a:blip xmlns:r=", "<a:blip xmlns:a14=\"urn:a14\" xmlns:r=", 1)
            .replacen(
                "r:embed=\"rId2\"/>",
                "r:embed=\"rId2\"><a:extLst><a:ext uri=\"{A}\"><a14:imgProps><a14:imgLayer r:embed=\"rId9\"/></a14:imgProps></a:ext><a:ext uri=\"{B}\"><a14:keep/></a:ext></a:extLst></a:blip>",
                1,
            )
    });
    let mut presentation = read(&edited);
    let shape = presentation.slides[0]
        .shapes
        .iter_mut()
        .find(|s| s.picture.is_some())
        .unwrap();
    shape.picture.as_mut().unwrap().image = png(5);
    let out = save(edited, &presentation).unwrap();
    let xml = text(&out, SLIDE);
    assert!(!xml.contains("imgProps"), "{xml}");
    assert!(xml.contains("<a14:keep/>"));
}

#[test]
fn deleting_a_picture_takes_its_media_part_when_nothing_else_uses_it() {
    let saved = deck(PictureLook::default(), [0.0; 4]);
    let mut presentation = read(&saved);
    let index = presentation.slides[0]
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| s.picture.is_some())
        .nth(1)
        .unwrap()
        .0;
    presentation.slides[0].shapes.remove(index);
    let out = save(saved.clone(), &presentation).unwrap();
    let names = parts(&out);
    assert!(!names.contains_key("ppt/media/image2.png"));
    assert!(names.contains_key("ppt/media/image1.png"));
    let rels = text(&out, "ppt/slides/_rels/slide1.xml.rels");
    assert!(!rels.contains("image2.png"));
    assert_eq!(pictures(&read(&out)).len(), 2);
}
