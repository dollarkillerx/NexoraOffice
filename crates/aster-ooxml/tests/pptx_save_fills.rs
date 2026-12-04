//! Gradient, picture and pattern fills, transparency, the size of
//! arrowheads, caps and joins, text directions and shadows: reading them,
//! and saving only what changed. A fill that was not touched keeps its
//! bytes whatever else changes in the shape.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{
    Arrow, ArrowKind, ArrowSize, Fill, Frame, Geometry, GradientPath, LineCap, LineJoin, Outline,
    PictureMode, Presentation, Role, Shadow, Shape, TextDirection,
};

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

/// The file with a part's text edited and parts added.
fn rebuilt(
    bytes: &[u8],
    part: &str,
    edit: impl Fn(String) -> String,
    add: &[(&str, &[u8])],
) -> Vec<u8> {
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
    for (name, data) in add {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// A deck whose first slide has a rectangle and, after it, a line, as this
/// program saves them.
fn deck() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let slide = &mut presentation.slides[0];
    let look = slide.look.clone();
    let mut rect = Shape::new(
        Frame::new(1_000_000, 2_000_000, 3_000_000, 1_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    rect.fill = Some(Fill::Solid(look.accent));
    rect.line = Some(Outline::new(look.accent_line, 12_700));
    slide.shapes.push(rect);
    let mut line = Shape::new(
        Frame::new(1_000_000, 4_000_000, 3_000_000, 0),
        Geometry::Line,
        Role::Shape,
    );
    line.line = Some(Outline::new(look.accent, 12_700));
    slide.shapes.push(line);
    save(source, &presentation).unwrap()
}

fn own(presentation: &Presentation, n: usize) -> usize {
    presentation.slides[0]
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited)
        .nth(n)
        .unwrap()
        .0
}

/// A file whose first own shape (the rectangle) has this `spPr` content and
/// this body properties.
fn with_sp_pr(properties: &str) -> Vec<u8> {
    let source = deck();
    rebuilt(
        &source,
        SLIDE,
        |xml| {
            let start = xml.find("<p:spPr>").unwrap();
            let end = start + xml[start..].find("</p:spPr>").unwrap() + "</p:spPr>".len();
            format!(
                "{}<p:spPr><a:xfrm><a:off x=\"10\" y=\"20\"/><a:ext cx=\"3000000\" cy=\"1000000\"/></a:xfrm>{properties}</p:spPr>{}",
                &xml[..start],
                &xml[end..]
            )
        },
        &[],
    )
}

const GRADIENT: &str = r#"<a:gradFill rotWithShape="0"><a:gsLst><a:gs pos="0"><a:schemeClr val="accent2"/></a:gs><a:gs pos="100000"><a:srgbClr val="00FF00"><a:alpha val="50000"/></a:srgbClr></a:gs></a:gsLst><a:lin ang="5400000" scaled="1"/></a:gradFill>"#;

#[test]
fn linear_and_path_gradients_are_read_with_all_their_details() {
    let source = with_sp_pr(&format!(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{GRADIENT}"#
    ));
    let presentation = read(&source);
    let shape = &presentation.slides[0].shapes[own(&presentation, 2)];
    let Some(Fill::Gradient(gradient)) = &shape.fill else {
        panic!("{:?}", shape.fill);
    };
    assert_eq!(gradient.path, None);
    assert!(gradient.scaled && !gradient.rotate_with_shape);
    assert_eq!(gradient.angle, 90.0);
    assert_eq!(gradient.stops.len(), 2);
    assert_eq!(gradient.stops[0].0, 0.0);
    assert_eq!(gradient.stops[1], (1.0, [0, 255, 0, 128]));

    let source = with_sp_pr(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="FFFFFF"/></a:gs><a:gs pos="100000"><a:srgbClr val="000000"/></a:gs></a:gsLst><a:path path="circle"><a:fillToRect l="100000" t="0" r="0" b="100000"/></a:path></a:gradFill>"#,
    );
    let presentation = read(&source);
    let shape = &presentation.slides[0].shapes[own(&presentation, 2)];
    let Some(Fill::Gradient(gradient)) = &shape.fill else {
        panic!("{:?}", shape.fill);
    };
    assert_eq!(gradient.path, Some(GradientPath::Circle));
    assert_eq!(gradient.focus, [1.0, 0.0, 0.0, 1.0]);
    assert!(gradient.rotate_with_shape);
    assert_eq!(gradient.focus_point(), (1.0, 0.0));
}

#[test]
fn an_untouched_gradient_keeps_its_bytes_when_the_outline_changes() {
    let source = with_sp_pr(&format!(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{GRADIENT}<a:ln w="12700"><a:solidFill><a:srgbClr val="112233"/></a:solidFill></a:ln>"#
    ));
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i]
        .line
        .as_mut()
        .unwrap()
        .width = 25_400;
    presentation.slides[0].shapes[i].frame.x += 1_000;
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(GRADIENT), "{xml}");
    assert!(xml.contains(r#"<a:ln w="25400">"#), "{xml}");
    // The same model back: the same file.
    let again = save(saved.clone(), &read(&saved)).unwrap();
    assert_eq!(changed(&saved, &again), Vec::<String>::new());
}

#[test]
fn a_gradient_set_here_is_written_as_a_gradient_and_read_back() {
    let source = deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let wanted = Fill::linear(
        vec![
            (0.0, [0xFF, 0, 0, 0xFF]),
            (0.25, [0, 0, 0xFF, 0x80]),
            (1.0, [0, 0xFF, 0, 0xFF]),
        ],
        45.0,
    );
    presentation.slides[0].shapes[i].fill = Some(wanted.clone());
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(r#"<a:gradFill rotWithShape="1">"#), "{xml}");
    assert!(
        xml.contains(r#"<a:lin ang="2700000" scaled="0"/>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<a:gs pos="25000"><a:srgbClr val="0000FF"><a:alpha val="50196"/>"#),
        "{xml}"
    );
    assert_eq!(read(&saved).slides[0].shapes[i].fill, Some(wanted));
    // The fill element is the only thing of the shape that changed.
    assert!(xml.contains("<p:style>"));
}

#[test]
fn only_a_changed_transparency_sets_the_alpha_and_keeps_the_scheme_colour() {
    let source = with_sp_pr(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val="accent2"><a:lumMod val="75000"/><a:alpha val="90000"/></a:schemeClr></a:solidFill>"#,
    );
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let Some(Fill::Solid(color)) = presentation.slides[0].shapes[i].fill else {
        panic!()
    };
    assert_eq!(color[3], 230);
    presentation.slides[0].shapes[i].fill = Some(Fill::Solid([color[0], color[1], color[2], 128]));
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:schemeClr val="accent2"><a:lumMod val="75000"/><a:alpha val="50196"/></a:schemeClr>"#),
        "{xml}"
    );
    let again = read(&saved);
    let Some(Fill::Solid(after)) = again.slides[0].shapes[i].fill else {
        panic!()
    };
    assert_eq!(after, [color[0], color[1], color[2], 128]);
    // Fully opaque again: the alpha element goes.
    let mut presentation = read(&saved);
    presentation.slides[0].shapes[i].fill = Some(Fill::Solid([color[0], color[1], color[2], 255]));
    let third = save(saved, &presentation).unwrap();
    let xml = text(&third, SLIDE);
    assert!(
        xml.contains(r#"<a:schemeClr val="accent2"><a:lumMod val="75000"/></a:schemeClr>"#),
        "{xml}"
    );
    // A gradient's stops keep their colour elements too.
    let source = with_sp_pr(&format!(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{GRADIENT}"#
    ));
    let mut presentation = read(&source);
    let Some(Fill::Gradient(gradient)) = presentation.slides[0].shapes[i].fill.as_mut() else {
        panic!()
    };
    for (_, color) in &mut gradient.stops {
        color[3] = 64;
    }
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(r#"<a:gs pos="0"><a:schemeClr val="accent2"><a:alpha val="25098"/></a:schemeClr></a:gs>"#), "{xml}");
    assert!(
        xml.contains(r#"<a:srgbClr val="00FF00"><a:alpha val="25098"/></a:srgbClr></a:gs>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"rotWithShape="0""#) && xml.contains(r#"scaled="1""#));
}

#[test]
fn the_transparency_of_an_outline_keeps_its_colour_element() {
    let source = with_sp_pr(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln w="12700"><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></a:ln>"#,
    );
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i]
        .line
        .as_mut()
        .unwrap()
        .color[3] = 100;
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:solidFill><a:schemeClr val="accent1"><a:alpha val="39216"/></a:schemeClr></a:solidFill>"#),
        "{xml}"
    );
}

#[test]
fn a_new_shape_with_a_gradient_and_a_shadow_is_written_whole() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let mut shape = Shape::new(
        Frame::new(500_000, 500_000, 2_000_000, 1_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(Fill::linear(
        vec![(0.0, [1, 2, 3, 255]), (1.0, [4, 5, 6, 255])],
        0.0,
    ));
    shape.line = Some(Outline::new([9, 9, 9, 255], 12_700));
    shape.shadow = Some(Shadow {
        color: [0, 0, 0, 102],
        blur: 50_800,
        distance: 38_100,
        direction: 45.0,
        rotate_with_shape: false,
    });
    presentation.slides[0].shapes.push(shape.clone());
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:effectLst><a:outerShdw blurRad="50800" dist="38100" dir="2700000" algn="ctr" rotWithShape="0">"#),
        "{xml}"
    );
    let again = read(&saved);
    let back = again.slides[0].shapes.last().unwrap();
    assert_eq!(back.fill, shape.fill);
    assert_eq!(back.shadow, shape.shadow);
}

#[test]
fn outer_shadows_are_read_from_the_shape_and_from_its_style() {
    let source = with_sp_pr(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:effectLst><a:outerShdw blurRad="63500" dist="25400" dir="5400000" algn="t" rotWithShape="0"><a:srgbClr val="102030"><a:alpha val="40000"/></a:srgbClr></a:outerShdw></a:effectLst>"#,
    );
    let presentation = read(&source);
    let shape = &presentation.slides[0].shapes[own(&presentation, 2)];
    let shadow = shape.shadow.unwrap();
    assert_eq!(shadow.color, [0x10, 0x20, 0x30, 102]);
    assert_eq!((shadow.blur, shadow.distance), (63_500, 25_400));
    assert_eq!(shadow.direction, 90.0);
    assert!(!shadow.rotate_with_shape);
    // An empty list says "no shadow".
    let source = with_sp_pr(r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:effectLst/>"#);
    let presentation = read(&source);
    assert_eq!(
        presentation.slides[0].shapes[own(&presentation, 2)].shadow,
        None
    );
    // Untouched, it is written back as it was.
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_shadow_from_the_themes_effect_styles_reaches_the_shape() {
    let source = deck();
    // Theme: the first effect style is a shadow; the rectangle's style asks
    // for it with its own colour.
    let theme = parts(&source)
        .keys()
        .find(|name| name.starts_with("ppt/theme/theme"))
        .cloned()
        .unwrap();
    let edited = rebuilt(
        &source,
        &theme,
        |xml| {
            let start = xml.find("<a:effectStyleLst>").unwrap();
            let end = xml.find("</a:effectStyleLst>").unwrap() + "</a:effectStyleLst>".len();
            format!(
                "{}<a:effectStyleLst><a:effectStyle><a:effectLst><a:outerShdw blurRad=\"57150\" dist=\"19050\" dir=\"5400000\"><a:schemeClr val=\"phClr\"><a:alpha val=\"63000\"/></a:schemeClr></a:outerShdw></a:effectLst></a:effectStyle></a:effectStyleLst>{}",
                &xml[..start],
                &xml[end..]
            )
        },
        &[],
    );
    let edited = rebuilt(
        &edited,
        SLIDE,
        |xml| xml.replacen(r#"<a:effectRef idx="0">"#, r#"<a:effectRef idx="1">"#, 1),
        &[],
    );
    let presentation = read(&edited);
    let shape = &presentation.slides[0].shapes[own(&presentation, 2)];
    let shadow = shape.shadow.expect("the style's shadow");
    assert_eq!((shadow.blur, shadow.distance), (57_150, 19_050));
    assert_eq!(shadow.color[3], 161);
    assert!(shadow.rotate_with_shape);
}

#[test]
fn caps_joins_and_text_directions_are_read() {
    let source = with_sp_pr(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln w="12700" cap="rnd" cmpd="dbl"><a:solidFill><a:srgbClr val="000000"/></a:solidFill><a:bevel/></a:ln>"#,
    );
    let presentation = read(&source);
    let line = presentation.slides[0].shapes[own(&presentation, 2)]
        .line
        .unwrap();
    assert_eq!((line.cap, line.join), (LineCap::Round, LineJoin::Bevel));
    let source = with_sp_pr(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln w="12700"><a:solidFill><a:srgbClr val="000000"/></a:solidFill><a:miter lim="800000"/></a:ln>"#,
    );
    let presentation = read(&source);
    let line = presentation.slides[0].shapes[own(&presentation, 2)]
        .line
        .unwrap();
    assert_eq!((line.cap, line.join), (LineCap::Flat, LineJoin::Miter));

    // Text directions of the body.
    for (name, wanted) in [
        ("vert", TextDirection::Down),
        ("vert270", TextDirection::Up),
        ("eaVert", TextDirection::EastAsian),
        ("wordArtVert", TextDirection::Stacked),
        ("horz", TextDirection::Horizontal),
    ] {
        let source = rebuilt(
            &deck(),
            SLIDE,
            |xml| {
                let at = xml.find("<a:bodyPr").unwrap();
                format!(
                    "{}<a:bodyPr vert=\"{name}\"{}",
                    &xml[..at],
                    &xml[at + "<a:bodyPr".len()..]
                )
            },
            &[],
        );
        let presentation = read(&source);
        let found = presentation.slides[0]
            .shapes
            .iter()
            .filter_map(|s| s.text.as_ref())
            .find(|body| body.direction == wanted);
        assert!(found.is_some(), "{name}");
    }
}

#[test]
fn patterns_are_a_mix_of_their_colours() {
    let source = with_sp_pr(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:pattFill prst="pct50"><a:fgClr><a:srgbClr val="000000"/></a:fgClr><a:bgClr><a:srgbClr val="FFFFFF"/></a:bgClr></a:pattFill>"#,
    );
    let presentation = read(&source);
    let shape = &presentation.slides[0].shapes[own(&presentation, 2)];
    assert_eq!(shape.fill, Some(Fill::Solid([128, 128, 128, 255])));
    let source = with_sp_pr(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:pattFill prst="pct10"><a:fgClr><a:srgbClr val="000000"/></a:fgClr><a:bgClr><a:srgbClr val="FFFFFF"/></a:bgClr></a:pattFill>"#,
    );
    let presentation = read(&source);
    let shape = &presentation.slides[0].shapes[own(&presentation, 2)];
    assert_eq!(shape.fill, Some(Fill::Solid([230, 230, 230, 255])));
}

/// A picture fill: stretched with offsets and a crop, then tiled; saved
/// with an outline change, its element is kept.
#[test]
fn picture_fills_are_read_and_kept_when_the_outline_changes() {
    // The reader keeps the bytes; they are decoded when drawn.
    let png = b"picture bytes".to_vec();
    let blip = |inner: &str| {
        format!(
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:blipFill dpi="0" rotWithShape="1"><a:blip r:embed="rIdFill" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><a:alphaModFix amt="40000"/></a:blip>{inner}</a:blipFill><a:ln w="12700"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln>"#
        )
    };
    let build = |inner: &str| {
        let base = with_sp_pr(&blip(inner));
        let rels = "ppt/slides/_rels/slide1.xml.rels";
        rebuilt(
            &base,
            rels,
            |xml| {
                xml.replacen(
                    "</Relationships>",
                    r#"<Relationship Id="rIdFill" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/fill1.png"/></Relationships>"#,
                    1,
                )
            },
            &[("ppt/media/fill1.png", &png)],
        )
    };
    let stretched = build(
        r#"<a:srcRect l="10000" t="20000"/><a:stretch><a:fillRect l="5000" t="-5000" r="0" b="10000"/></a:stretch>"#,
    );
    let presentation = read(&stretched);
    let i = own(&presentation, 2);
    let Some(Fill::Picture(fill)) = &presentation.slides[0].shapes[i].fill else {
        panic!("{:?}", presentation.slides[0].shapes[i].fill);
    };
    assert_eq!(fill.crop, [0.1, 0.2, 0.0, 0.0]);
    assert_eq!(fill.alpha, 0.4);
    assert_eq!(
        fill.mode,
        PictureMode::Stretch {
            insets: [0.05, -0.05, 0.0, 0.1]
        }
    );
    // The outline changes, the fill element stays.
    let mut edited = presentation.clone();
    edited.slides[0].shapes[i].line.as_mut().unwrap().width = 50_800;
    let saved = save(stretched.clone(), &edited).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(r#"<a:alphaModFix amt="40000"/>"#), "{xml}");
    assert!(
        xml.contains(r#"<a:fillRect l="5000" t="-5000" r="0" b="10000"/>"#),
        "{xml}"
    );
    assert_eq!(parts(&saved)["ppt/media/fill1.png"], png);

    let tiled = build(r#"<a:tile tx="95250" ty="0" sx="50000" sy="200000" flip="x" algn="ctr"/>"#);
    let presentation = read(&tiled);
    let Some(Fill::Picture(fill)) = &presentation.slides[0].shapes[i].fill else {
        panic!()
    };
    let PictureMode::Tile(tile) = &fill.mode else {
        panic!("{:?}", fill.mode)
    };
    assert_eq!(tile.offset, (95_250, 0));
    assert_eq!(tile.scale, (0.5, 2.0));
    assert_eq!(tile.flip, (true, false));
    assert_eq!(tile.align, (0.5, 0.5));
}

#[test]
fn the_size_of_an_arrowhead_writes_only_its_size_attributes() {
    let source = with_sp_pr(
        r#"<a:prstGeom prst="line"><a:avLst/></a:prstGeom><a:ln w="12700"><a:solidFill><a:srgbClr val="000000"/></a:solidFill><a:headEnd type="triangle" w="med" len="med" extra="1"/><a:tailEnd type="oval"/></a:ln>"#,
    );
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    {
        let line = presentation.slides[0].shapes[i].line.as_mut().unwrap();
        let head = line.head.as_mut().unwrap();
        head.width = ArrowSize::Large;
        head.length = ArrowSize::Small;
        line.tail = Some(Arrow {
            kind: ArrowKind::Oval,
            width: ArrowSize::Small,
            length: ArrowSize::Small,
        });
    }
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let xml = text(&saved, SLIDE);
    // The head keeps its unknown attribute, the tail (no size was written)
    // gets its sizes.
    assert!(
        xml.contains(r#"<a:headEnd type="triangle" w="lg" len="sm" extra="1"/>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<a:tailEnd type="oval" w="sm" len="sm"/>"#),
        "{xml}"
    );
    let again = read(&saved);
    let line = again.slides[0].shapes[i].line.unwrap();
    assert_eq!(line.head.unwrap().width, ArrowSize::Large);
    assert_eq!(line.tail.unwrap().length, ArrowSize::Small);
}
