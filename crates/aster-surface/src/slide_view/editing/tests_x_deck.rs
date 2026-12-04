//! Seam of everything saved at once: one slide with a feature of each area of
//! Slides batch 4 on it (an animated and glued shape, a cropped recoloured
//! picture, a picture fill, a path gradient, a shadow, a changed shape, a
//! vertical text box, columns, a turned cell, a guide, a refitted group),
//! saved, read back, saved again, and every part of the package looked at:
//! well-formed, the children of `p:spPr` and the other schema sequences in
//! order, ids unique.

use std::io::Read;

use aster_slides::{
    CellDirection, Fill, Gradient, GradientPath, GuideOrientation, Object, Recolour, ShadowPreset,
    TextDirection,
};

use super::tests_picture::png_of;
use super::tests_x_ids::deck;
use super::*;
use crate::slide_view::SlideView;

fn everything() -> SlideView {
    let (mut view, _) = deck();
    // A cropped, grey, half transparent picture.
    assert!(view.insert_picture(png_of(32, 16, [255, 0, 0, 255], None), (32, 16)));
    assert!(view.set_picture_crop([0.1, 0.1, 0.1, 0.0]));
    assert!(view.set_picture_recolour(Recolour::Grayscale));
    assert!(view.set_picture_transparency(30.0));
    // A box filled with a picture.
    assert!(view.insert_shape(NewShape::Rect));
    assert_eq!(
        view.set_fill_picture(png_of(8, 8, [0, 255, 0, 255], None)),
        Ok(true)
    );
    // A box with a path gradient and a shadow, changed into a star.
    assert!(view.insert_shape(NewShape::Rect));
    let mut gradient = Gradient::linear(
        vec![(0.0, [255, 255, 255, 255]), (1.0, [0, 0, 255, 255])],
        0.0,
    );
    gradient.path = Some(GradientPath::Circle);
    assert!(view.set_fill_gradient(&gradient));
    assert!(view.set_shadow_preset(ShadowPreset::BottomRight));
    assert!(view.change_shape("star5"));
    // A vertical text box and one in columns.
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("vertical"));
    view.escape();
    assert!(view.set_text_direction(TextDirection::EastAsian));
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("one two three four five six"));
    view.escape();
    assert!(view.set_columns(2, 200_000));
    // A table with a turned cell.
    assert!(view.insert_table(2, 2));
    assert!(view.set_cell_text_direction(CellDirection::Rotate270));
    // A guide.
    assert!(view.add_guide(GuideOrientation::Vertical).is_some());
    // Two boxes in a group, one of them moved.
    assert!(view.insert_shape(NewShape::Rect));
    let a = view.selection().shape().unwrap();
    assert!(view.insert_shape(NewShape::Ellipse));
    let b = view.selection().shape().unwrap();
    view.selection = Selection::of(vec![a, b]);
    assert!(view.group());
    assert!(view.edit(None, |slide, _, _| {
        slide.shapes[a].frame.x += 100_000;
        true
    }));
    view
}

fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).unwrap();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            (entry.name().to_owned(), data)
        })
        .collect()
}

/// A tag-balance check: every element closed by its own name, once.
fn assert_well_formed(name: &str, xml: &str) {
    let mut stack: Vec<String> = Vec::new();
    let mut rest = xml;
    while let Some(open) = rest.find('<') {
        rest = &rest[open..];
        if rest.starts_with("<?") {
            rest = &rest[rest.find("?>").expect(name) + 2..];
        } else if rest.starts_with("<!--") {
            rest = &rest[rest.find("-->").expect(name) + 3..];
        } else if rest.starts_with("<![CDATA[") {
            rest = &rest[rest.find("]]>").expect(name) + 3..];
        } else {
            let end = rest
                .find('>')
                .unwrap_or_else(|| panic!("{name}: unclosed tag"));
            let tag = &rest[1..end];
            let tag_name = |t: &str| {
                t.trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_owned()
            };
            if let Some(close) = tag.strip_prefix('/') {
                let top = stack
                    .pop()
                    .unwrap_or_else(|| panic!("{name}: extra </{close}>"));
                assert_eq!(top, tag_name(close), "{name}: mismatched close");
            } else if !tag.ends_with('/') {
                stack.push(tag_name(tag));
            }
            rest = &rest[end + 1..];
        }
    }
    assert!(stack.is_empty(), "{name}: unclosed {stack:?}");
}

/// The local names of the children of every element called `name` in `xml`.
fn child_lists(xml: &str, name: &str) -> Vec<Vec<String>> {
    aster_ooxml::xml_edit::find_all(xml, name)
        .iter()
        .map(|span| {
            let element = &xml[span.start..span.end];
            aster_ooxml::xml_edit::children(element)
                .into_iter()
                .map(|c| c.name)
                .collect()
        })
        .collect()
}

/// `names` is in the order `order` gives (names it does not list are
/// ignored; those in one entry, a choice, are equal).
fn assert_in_order(what: &str, names: &[String], order: &[&[&str]]) {
    let rank = |n: &str| order.iter().position(|group| group.contains(&n));
    let mut last = 0;
    for n in names {
        if let Some(r) = rank(n) {
            assert!(r >= last, "{what}: {n} out of order in {names:?}");
            last = r;
        }
    }
}

#[test]
fn a_slide_with_a_feature_of_every_area_is_saved_whole_read_back_and_saved_again_alike() {
    let view = everything();
    let base = aster_ooxml::pptx_save::blank::presentation(&[
        "Title Slide",
        "Title and Content",
        "Section Header",
        "Title Only",
        "Blank",
    ]);
    let saved = aster_ooxml::pptx_save::save(base, view.presentation()).unwrap();
    let read = aster_ooxml::pptx::read(saved.clone()).unwrap();
    let before = &view.presentation().slides[view.current()];
    let after = &read.slides[view.current()];
    // The same shapes (the file's own), in the same places and kinds.
    let own = |s: &aster_slides::Slide| {
        s.shapes
            .iter()
            .filter(|x| !x.inherited)
            .map(|x| {
                (
                    x.frame,
                    x.geometry.clone(),
                    x.picture.is_some(),
                    x.table.is_some(),
                    x.shadow.is_some(),
                    x.text
                        .as_ref()
                        .map(|t| (t.direction, t.columns))
                        .filter(|d| *d != (TextDirection::Horizontal, 1)),
                    matches!(x.fill, Some(Fill::Gradient(_))),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(own(before), own(after));
    assert_eq!(before.effects().count(), after.effects().count());
    assert_eq!(before.groups.len(), after.groups.len());
    assert_eq!(view.presentation().guides.len(), read.guides.len());
    // Saved again with nothing changed: the same bytes.
    let again = aster_ooxml::pptx_save::save(saved.clone(), &read).unwrap();
    assert_eq!(
        parts(&again)
            .into_iter()
            .filter(|(n, d)| parts(&saved).iter().any(|(m, e)| m == n && e != d))
            .map(|(n, _)| n)
            .collect::<Vec<_>>(),
        Vec::<String>::new(),
        "no part changed"
    );
    // Every part is well formed; the sequences of the schema are kept.
    let mut seen_slide = false;
    for (name, data) in parts(&saved) {
        if !(name.ends_with(".xml") || name.ends_with(".rels")) {
            continue;
        }
        let xml = String::from_utf8(data).unwrap_or_else(|_| panic!("{name} is utf-8"));
        assert_well_formed(&name, &xml);
        if name.starts_with("ppt/slides/slide") && xml.contains("<p:timing") {
            seen_slide = true;
            for list in child_lists(&xml, "spPr") {
                assert_in_order(
                    "spPr",
                    &list,
                    &[
                        &["xfrm"],
                        &["custGeom", "prstGeom"],
                        &[
                            "noFill",
                            "solidFill",
                            "gradFill",
                            "blipFill",
                            "pattFill",
                            "grpFill",
                        ],
                        &["ln"],
                        &["effectLst", "effectDag"],
                        &["scene3d"],
                        &["sp3d"],
                        &["extLst"],
                    ],
                );
            }
            for list in child_lists(&xml, "cNvCxnSpPr") {
                assert_in_order(
                    "cNvCxnSpPr",
                    &list,
                    &[&["cxnSpLocks"], &["stCxn"], &["endCxn"], &["extLst"]],
                );
            }
            for list in child_lists(&xml, "blip") {
                if let Some(at) = list.iter().position(|n| n == "extLst") {
                    assert_eq!(at, list.len() - 1, "extLst is last in a blip: {list:?}");
                }
            }
            for list in child_lists(&xml, "timing") {
                assert_in_order("timing", &list, &[&["tnLst"], &["bldLst"], &["extLst"]]);
            }
            for list in child_lists(&xml, "bodyPr") {
                assert!(list.len() <= 4, "{list:?}");
            }
            // Ids of the shapes are unique, and everything that names one
            // names a shape that is there.
            let ids = ids_after(&xml, "cNvPr id=\"");
            let mut unique = ids.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), ids.len(), "shape ids are unique");
            for key in ["spid=\"", "<a:stCxn id=\"", "<a:endCxn id=\""] {
                for id in ids_after(&xml, key) {
                    assert!(ids.contains(&id), "{key}{id} names nothing");
                }
            }
            let ctn = ids_after(&xml, "<p:cTn id=\"");
            let mut unique = ctn.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), ctn.len(), "cTn ids are unique");
        }
    }
    assert!(seen_slide, "the slide with the timing was checked");
}

fn ids_after(xml: &str, key: &str) -> Vec<String> {
    xml.match_indices(key)
        .map(|(i, m)| {
            let rest = &xml[i + m.len()..];
            rest[..rest.find('"').unwrap()].to_owned()
        })
        .collect()
}

#[test]
fn the_group_made_here_has_a_frame_that_fits_its_members() {
    let view = everything();
    let slide = &view.presentation().slides[view.current()];
    let group = &slide.groups[0];
    let members: Vec<usize> = slide.members(group.id);
    assert_eq!(members.len(), 2);
    let left = members
        .iter()
        .map(|&i| slide.shapes[i].frame.x)
        .min()
        .unwrap();
    assert_eq!(
        group.pose.frame.x, left,
        "the group starts where its first member does"
    );
    let _ = Object::Group(group.id);
}

fn geometry_free(xml: &str) -> Vec<Vec<(String, String)>> {
    aster_ooxml::xml_edit::find_all(xml, "spPr")
        .iter()
        .map(|span| {
            let element = &xml[span.start..span.end];
            aster_ooxml::xml_edit::children(element)
                .into_iter()
                .filter(|c| c.name != "prstGeom" && c.name != "custGeom")
                .map(|c| (c.name, element[c.start..c.end].to_owned()))
                .collect()
        })
        .collect()
}

fn geometries(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    for span in aster_ooxml::xml_edit::find_all(xml, "spPr") {
        let element = &xml[span.start..span.end];
        for c in aster_ooxml::xml_edit::children(element) {
            if c.name == "prstGeom" || c.name == "custGeom" {
                out.push(element[c.start..c.end].to_owned());
            }
        }
    }
    out
}

#[test]
fn changing_a_shape_rewrites_only_its_geometry_and_keeps_it_before_the_fill() {
    let view = everything();
    let blank = aster_ooxml::pptx_save::blank::presentation(&[
        "Title Slide",
        "Title and Content",
        "Section Header",
        "Title Only",
        "Blank",
    ]);
    let first = aster_ooxml::pptx_save::save(blank, view.presentation()).unwrap();
    let slide_name = format!("ppt/slides/slide{}.xml", view.current() + 1);
    let xml_of = |bytes: &[u8]| {
        let (_, data) = parts(bytes)
            .into_iter()
            .find(|(n, _)| *n == slide_name)
            .unwrap();
        String::from_utf8(data).unwrap()
    };
    let before = xml_of(&first);
    let mut view = SlideView::new(std::sync::Arc::new(
        aster_ooxml::pptx::read(first.clone()).unwrap(),
    ));
    view.resize(1600, 1000, 1.0);
    view.render();
    view.go_to(1);
    // The star with the gradient and the shadow, and the picture.
    let slide = &view.presentation().slides[view.current()];
    let star = slide
        .shapes
        .iter()
        .position(|s| s.shadow.is_some() && matches!(s.fill, Some(Fill::Gradient(_))))
        .expect("the shape with a gradient and a shadow");
    let picture = slide
        .shapes
        .iter()
        .position(|s| s.picture.is_some())
        .unwrap();
    view.selection = Selection::of(vec![star, picture]);
    assert!(view.can_change_shape("ellipse"));
    assert!(view.change_shape("ellipse"));
    let second = aster_ooxml::pptx_save::save(first.clone(), view.presentation()).unwrap();
    let after = xml_of(&second);
    // Only geometries differ; everything else of every spPr is the same
    // bytes; the geometry stays ahead of the fill.
    assert_eq!(geometry_free(&before), geometry_free(&after));
    let (g0, g1) = (geometries(&before), geometries(&after));
    assert_eq!(g0.len(), g1.len());
    assert_eq!(g0.iter().zip(&g1).filter(|(a, b)| a != b).count(), 2);
    for list in child_lists(&after, "spPr") {
        assert_in_order(
            "spPr",
            &list,
            &[
                &["xfrm"],
                &["custGeom", "prstGeom"],
                &[
                    "noFill",
                    "solidFill",
                    "gradFill",
                    "blipFill",
                    "pattFill",
                    "grpFill",
                ],
                &["ln"],
                &["effectLst"],
            ],
        );
    }
    // Nothing else of the package changed.
    let changed: Vec<String> = parts(&second)
        .into_iter()
        .filter(|(n, d)| parts(&first).iter().any(|(m, e)| m == n && e != d))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(changed, vec![slide_name]);
}
