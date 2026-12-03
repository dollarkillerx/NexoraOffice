//! Saving text boxes as objects and the picture features of Writer: a box
//! that is moved, resized, wrapped differently or fits its text, a new text
//! box, the side text goes on, and a cropped picture. What the model has no
//! field for stays the file's bytes.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;
#[path = "common/docx_sample.rs"]
mod docx_sample;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::*;
use aster_writer::{
    Document, DrawingContent, FloatAt, OBJECT, Path, Pos, StoryId, TextBox, Wrap, WrapText,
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

fn main_xml(bytes: &[u8]) -> String {
    String::from_utf8(parts(bytes)["word/document.xml"].clone()).unwrap()
}

fn read(bytes: &[u8]) -> Document {
    Docx.read(bytes.to_vec()).unwrap()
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

/// Save, and check what holds for every save here: the file reads back as
/// the model, only the main part changed, and saving what was read back
/// again gives the same bytes.
fn saved(source: &[u8], doc: &Document) -> (Vec<u8>, String) {
    let bytes = save(source.to_vec(), doc).expect("the document saves");
    let back = read(&bytes);
    assert!(same_content(doc, &back), "{}", main_xml(&bytes));
    assert_eq!(changed(source, &bytes), ["word/document.xml"]);
    assert_eq!(save(bytes.clone(), &back).unwrap(), bytes, "a second save");
    let xml = main_xml(&bytes);
    (bytes, xml)
}

fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";

/// A run with a text box in both forms. `fit` is the content of `bodyPr`.
fn boxed(fit: &str, inner: &str) -> String {
    format!(
        r##"<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="251659264" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>1200000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>50000</wp:posOffset></wp:positionV><wp:extent cx="2400000" cy="900000"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="3" name="Text Box 3"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="{WPS}"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2400000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>{inner}</w:txbxContent></wps:txbx><wps:bodyPr rot="0" vert="horz" wrap="square" lIns="91440" tIns="45720" rIns="91440" bIns="45720" anchor="t" anchorCtr="0">{fit}</wps:bodyPr></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape id="TextBox3" type="#_x0000_t202" style="position:absolute;margin-left:94.5pt;margin-top:3.9pt;width:189pt;height:70.9pt"><v:textbox><w:txbxContent>{inner}</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r>"##
    )
}

fn box_file(fit: &str) -> Vec<u8> {
    let body = format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">before </w:t></w:r>{}</w:p>{}",
        boxed(fit, &paragraph("Inside")),
        paragraph("last")
    );
    docx_doc::doc(&body).bytes()
}

fn box_at() -> Pos {
    Pos::new(Path::body(0), "before ".len())
}

fn the_box(doc: &Document) -> TextBox {
    match &drawing_at(doc, &box_at()).unwrap().content {
        DrawingContent::TextBox(text_box) => text_box.clone(),
        _ => panic!("a text box"),
    }
}

#[test]
fn the_reader_knows_a_box_that_fits_its_text() {
    let doc = read(&box_file("<a:spAutoFit/>"));
    assert!(the_box(&doc).autofit);
    assert!(!the_box(&read(&box_file("<a:noAutofit/>"))).autofit);
    assert!(!the_box(&read(&box_file("<a:normAutofit/>"))).autofit);
    assert!(!the_box(&read(&box_file(""))).autofit);
    assert!(drawing_at(&doc, &box_at()).is_some_and(drawing_editable));
}

#[test]
fn a_box_that_is_moved_and_resized_changes_only_its_numbers() {
    let source = box_file("<a:noAutofit/>");
    let mut doc = read(&source);
    assert!(move_floating_drawing(
        &mut doc,
        &box_at(),
        (100_000, -20_000),
        (0, 0)
    ));
    resize_drawing(&mut doc, &box_at(), (3_000_000, 1_000_000));
    let (_, xml) = saved(&source, &doc);
    let before = main_xml(&source);
    let expected = before
        .replace(
            "<wp:posOffset>1200000</wp:posOffset>",
            "<wp:posOffset>1300000</wp:posOffset>",
        )
        .replace(
            "<wp:posOffset>50000</wp:posOffset>",
            "<wp:posOffset>30000</wp:posOffset>",
        )
        .replace(
            "cx=\"2400000\" cy=\"900000\"",
            "cx=\"3000000\" cy=\"1000000\"",
        )
        .replace(
            "margin-left:94.5pt;margin-top:3.9pt;width:189pt;height:70.9pt",
            "margin-left:102.36pt;margin-top:2.36pt;width:236.22pt;height:78.74pt",
        );
    assert_eq!(xml, expected);
}

/// The old-format copy follows the place and the wrap of the box, and only
/// the declarations that changed are written again.
#[test]
fn the_old_format_copy_follows_the_place_and_the_wrap_of_a_moved_box() {
    let source = box_file("<a:noAutofit/>");
    let mut doc = read(&source);
    assert!(move_floating_drawing(
        &mut doc,
        &box_at(),
        (0, 100_000),
        (0, 0)
    ));
    let (bytes, xml) = saved(&source, &doc);
    // 50000 + 100000 EMU = 11.81pt; the left side stays as it was.
    assert!(xml.contains("margin-left:94.5pt;margin-top:11.81pt;width:189pt"));
    assert!(xml.contains("<wp:posOffset>150000</wp:posOffset>"));
    // Behind the text: the order against the text is in the copy too.
    let mut doc = read(&bytes);
    assert!(set_picture_layout(
        &mut doc,
        &box_at(),
        PictureLayout::BehindText
    ));
    let (bytes, xml) = saved(&bytes, &doc);
    assert!(xml.contains("behindDoc=\"1\""));
    assert!(xml.contains("z-index:-251657216"));
    // Into the line: the copy loses its position.
    let mut doc = read(&bytes);
    assert!(set_picture_layout(
        &mut doc,
        &box_at(),
        PictureLayout::Inline
    ));
    let (_, xml) = saved(&bytes, &doc);
    let fallback = &xml[xml.find("<mc:Fallback>").unwrap()..];
    assert!(!fallback.contains("position:absolute") && !fallback.contains("margin-left"));
    assert!(fallback.contains("width:189pt;height:70.9pt"));
}

#[test]
fn a_box_that_stops_fitting_gets_no_autofit() {
    let source = box_file("<a:spAutoFit/>");
    let mut doc = read(&source);
    resize_drawing(&mut doc, &box_at(), (2_400_000, 1_200_000));
    assert!(!the_box(&doc).autofit);
    let (_, xml) = saved(&source, &doc);
    assert_eq!(
        xml,
        main_xml(&source)
            .replace("<a:spAutoFit/>", "<a:noAutofit/>")
            .replace("cy=\"900000\"", "cy=\"1200000\"")
            .replace("height:70.9pt", "height:94.49pt")
    );
}

#[test]
fn a_box_that_fits_gets_the_height_its_text_needs_in_both_copies() {
    let source = box_file("<a:spAutoFit/>");
    let mut doc = read(&source);
    let story = doc.text_box_sites()[0].id;
    // What the view does after the text changed: the height the layout
    // measured goes into the drawing.
    let end = Pos::new(Path::in_story(story, 0), 6);
    insert_text(&mut doc, &end, " and more", None);
    let site = doc.text_box_site(story).unwrap();
    let p = doc.paragraph_mut(&site.host).unwrap();
    if let aster_writer::Inline::Drawing(d) = &mut p.runs[site.run].kind {
        std::sync::Arc::make_mut(d).size.1 = 1_234_567;
    }
    let (bytes, xml) = saved(&source, &doc);
    assert_eq!(xml.matches("cy=\"1234567\"").count(), 2, "{xml}");
    assert_eq!(xml.matches("Inside and more").count(), 2);
    assert!(xml.contains("height:97.21pt"), "{xml}");
    assert!(xml.contains("<a:spAutoFit/>"));
    assert_eq!(
        drawing_at(&read(&bytes), &box_at()).unwrap().size,
        (2_400_000, 1_234_567)
    );
}

#[test]
fn a_box_can_come_into_the_line_and_go_out_again() {
    let source = box_file("<a:noAutofit/>");
    let mut doc = read(&source);
    assert!(set_picture_layout(
        &mut doc,
        &box_at(),
        PictureLayout::Inline
    ));
    let (bytes, xml) = saved(&source, &doc);
    assert!(xml.contains("<wp:inline ") && !xml.contains("<wp:anchor"));
    assert!(xml.contains("Text Box 3") && xml.contains("<wps:wsp>"));
    assert!(xml.contains("Inside"));
    let mut doc = read(&bytes);
    assert_eq!(doc.text_box_sites().len(), 1);
    assert!(set_picture_layout(
        &mut doc,
        &box_at(),
        PictureLayout::TopAndBottom
    ));
    let (_, xml) = saved(&bytes, &doc);
    assert!(xml.contains("<wp:anchor ") && xml.contains("<wp:wrapTopAndBottom/>"));
}

#[test]
fn the_side_of_the_text_changes_only_the_wrap_text_attribute() {
    let source = box_file("<a:noAutofit/>");
    let mut doc = read(&source);
    assert!(set_wrap_side(&mut doc, &box_at(), WrapText::Left));
    let (bytes, xml) = saved(&source, &doc);
    assert_eq!(
        xml,
        main_xml(&source).replace(
            "<wp:wrapSquare wrapText=\"bothSides\"/>",
            "<wp:wrapSquare wrapText=\"left\"/>"
        )
    );
    assert_eq!(
        wrap_side(drawing_at(&read(&bytes), &box_at()).unwrap()),
        Some(WrapText::Left)
    );
}

const GRAPHIC: &str = r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="pic.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rIdImg"><a:lum bright="10"/></a:blip>SRC<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="457200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:effectLst><a:outerShdw blurRad="50800" dist="38100"/></a:effectLst></pic:spPr></pic:pic></a:graphicData></a:graphic>"#;

fn picture_file(src: &str) -> Vec<u8> {
    let graphic = GRAPHIC.replace("SRC", src);
    let body = format!(
        r#"<w:p><w:r><w:t xml:space="preserve">before </w:t></w:r><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="914400" cy="457200"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="1" name="Picture 1"/><wp:cNvGraphicFramePr/>{graphic}</wp:inline></w:drawing></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p>"#
    );
    let mut d = docx_doc::doc(&body).rel("rIdImg", "image", "media/pic.png");
    d.binary
        .push(("word/media/pic.png".to_owned(), docx_sample::png(24, 12)));
    d.bytes()
}

fn crop_of(doc: &Document) -> [f64; 4] {
    picture_crop(drawing_at(doc, &box_at()).unwrap()).unwrap()
}

#[test]
fn a_crop_is_put_in_after_the_blip_and_the_extent_follows() {
    let source = picture_file("");
    let mut doc = read(&source);
    assert!(set_picture_crop(
        &mut doc,
        &box_at(),
        [0.25, 0.0, 0.25, 0.1]
    ));
    let (bytes, xml) = saved(&source, &doc);
    let before = main_xml(&source);
    let expected = before
        .replace(
            "</a:blip><a:stretch>",
            "</a:blip><a:srcRect l=\"25000\" r=\"25000\" b=\"10000\"/><a:stretch>",
        )
        .replace("cx=\"914400\" cy=\"457200\"", "cx=\"457200\" cy=\"411480\"");
    assert_eq!(xml, expected);
    assert_eq!(crop_of(&read(&bytes)), [0.25, 0.0, 0.25, 0.1]);
}

#[test]
fn a_crop_that_was_there_is_rewritten_and_taken_out() {
    let source = picture_file(r#"<a:srcRect l="10000" t="5000"/>"#);
    let mut doc = read(&source);
    assert_eq!(crop_of(&doc), [0.1, 0.05, 0.0, 0.0]);
    assert!(set_picture_crop(&mut doc, &box_at(), [0.2, 0.05, 0.0, 0.0]));
    let (bytes, xml) = saved(&source, &doc);
    assert!(xml.contains(r#"<a:srcRect l="20000" t="5000"/>"#), "{xml}");
    // Half of what was left of the width: 0.8 over 0.9.
    assert!(xml.contains("cx=\"812800\""), "{xml}");
    assert_eq!(xml.matches("a:srcRect").count(), 1);
    // Taking it all away leaves no element, and the whole picture is shown
    // at the scale it had.
    let mut doc = read(&bytes);
    assert!(set_picture_crop(&mut doc, &box_at(), [0.0; 4]));
    let (bytes, xml) = saved(&bytes, &doc);
    assert!(!xml.contains("srcRect"));
    assert_eq!(
        drawing_at(&read(&bytes), &box_at()).unwrap().size,
        (1_016_000, 481_263)
    );
}

#[test]
fn a_picture_with_a_crop_that_is_not_edited_keeps_its_bytes() {
    let source = picture_file(r#"<a:srcRect l="10000" t="5000"/>"#);
    let doc = read(&source);
    assert_eq!(save(source.clone(), &doc).unwrap(), source);
}

// ---------------------------------------------------------------------------
// A new text box
// ---------------------------------------------------------------------------

/// A file whose root declares only the namespace of the text.
fn bare_file(paragraphs: &str) -> Vec<u8> {
    let source = docx_doc::doc(paragraphs).bytes();
    let mut all = parts(&source);
    let xml = String::from_utf8(all["word/document.xml"].clone()).unwrap();
    let start = xml.find("<w:document ").unwrap();
    let end = xml[start..].find('>').unwrap() + start;
    let root =
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    let stripped = format!("{}{root}{}", &xml[..start], &xml[end..]);
    all.insert("word/document.xml".to_owned(), stripped.into_bytes());
    let list: Vec<(String, Vec<u8>)> = all.into_iter().collect();
    docx_sample::zip(&list)
}

#[test]
fn a_new_text_box_declares_its_namespaces_on_itself_and_reads_back() {
    let source = bare_file(&format!(
        "{}{}",
        paragraph("first line"),
        paragraph("second")
    ));
    let mut doc = read(&source);
    let at = Pos::new(Path::body(0), 5);
    let story = insert_text_box(&mut doc, &at).expect("a box");
    let inside = Pos::new(Path::in_story(story, 0), 0);
    insert_text(&mut doc, &inside, "Hello", None);
    let (bytes, xml) = saved(&source, &doc);
    let before = main_xml(&source);
    // The root element and everything outside the new run stay as they were.
    let root_end = before.find("<w:body>").unwrap();
    assert_eq!(&xml[..root_end], &before[..root_end]);
    assert!(xml.contains("<mc:AlternateContent xmlns:mc="), "{xml}");
    for ns in ["xmlns:wps=", "xmlns:wp=", "xmlns:a="] {
        assert!(xml.contains(ns), "{ns}");
    }
    assert!(xml.contains(r#"Requires="wps""#));
    assert!(xml.contains("<wps:wsp>") && xml.contains("<wp:anchor "));
    assert!(xml.contains("<a:spAutoFit/>"));
    assert!(xml.contains(r#"<wp:wrapSquare wrapText="bothSides"/>"#));
    assert!(xml.contains(r#"<wp:extent cx="1800000" cy="900000"/>"#));
    assert!(xml.contains(r#"<a:ln w="9525">"#));
    assert!(xml.contains("<a:noFill/>"));
    // Read back as an editable text box with the properties it was given.
    let back = read(&bytes);
    assert_eq!(back.text_box_sites().len(), 1);
    let story = back.text_box_sites()[0].id;
    assert_eq!(
        back.paragraph(&Path::in_story(story, 0)).unwrap().text(),
        "Hello"
    );
    let d = drawing_at(&back, &at).unwrap();
    assert_eq!(d.size, (1_800_000, 900_000));
    assert!(!d.vml);
    let float = d.float.unwrap();
    assert_eq!(
        (float.wrap, float.wrap_text),
        (Wrap::Square, WrapText::BothSides)
    );
    let DrawingContent::TextBox(text_box) = &d.content else {
        panic!("a box");
    };
    assert!(text_box.autofit);
    assert_eq!(text_box.fill, None);
    let line = text_box.line.unwrap();
    assert_eq!((line.width, line.color), (0.75, Some([0, 0, 0, 255])));
    assert_eq!(text_box.insets, [91_440, 45_720, 91_440, 45_720]);
    assert_eq!(
        back.paragraph(&Path::body(0)).unwrap().text(),
        format!("first{OBJECT} line")
    );
}

#[test]
fn a_new_text_box_survives_editing_saving_and_reopening() {
    let source = bare_file(&paragraph("some text"));
    let mut doc = read(&source);
    let story = insert_text_box(&mut doc, &Pos::new(Path::body(0), 4)).unwrap();
    let (first, _) = saved(&source, &doc);
    // Reopen, edit the text of the box (the element is the file's now),
    // move it, save again.
    let mut doc = read(&first);
    let story2 = doc.text_box_sites()[0].id;
    assert_eq!(story, story2);
    let end = Pos::new(Path::in_story(story2, 0), 0);
    insert_text(&mut doc, &end, "Typed here", None);
    assert!(move_floating_drawing(
        &mut doc,
        &Pos::new(Path::body(0), 4),
        (500_000, 100_000),
        (0, 0)
    ));
    let (second, xml) = saved(&first, &doc);
    // In the DrawingML choice and in the old-format copy.
    assert_eq!(xml.matches("Typed here").count(), 2);
    assert!(xml.contains("<wp:posOffset>500000</wp:posOffset>"));
    assert_eq!(xml.matches("<wp:docPr id=").count(), 1);
    let back = read(&second);
    assert_eq!(
        back.text_box_texts(StoryId::Body)[0].text,
        "Typed here".to_owned()
    );
    let d = drawing_at(&back, &Pos::new(Path::body(0), 4)).unwrap();
    assert_eq!(d.float.unwrap().x.at, FloatAt::Offset(500_000));
}

#[test]
fn a_new_text_box_where_the_root_has_the_namespaces_declares_nothing() {
    let source = docx_doc::doc(&paragraph("some text")).bytes();
    let mut doc = read(&source);
    insert_text_box(&mut doc, &Pos::new(Path::body(0), 4)).unwrap();
    let (_, xml) = saved(&source, &doc);
    assert!(xml.contains("<mc:AlternateContent><mc:Choice"), "{xml}");
    assert_eq!(
        xml.matches("xmlns:").count(),
        main_xml(&source).matches("xmlns:").count()
    );
}

#[test]
fn two_new_boxes_get_two_ids_and_a_picture_next_to_them_keeps_its_own() {
    let source = box_file("<a:spAutoFit/>");
    let mut doc = read(&source);
    insert_text_box(&mut doc, &Pos::new(Path::body(1), 2)).unwrap();
    insert_text_box(&mut doc, &Pos::new(Path::body(1), 0)).unwrap();
    let (bytes, xml) = saved(&source, &doc);
    let mut ids: Vec<String> = xml
        .match_indices("<wp:docPr id=\"")
        .map(|(i, _)| xml[i + 14..].split('"').next().unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 3);
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 3, "{xml}");
    assert_eq!(read(&bytes).text_box_sites().len(), 3);
}

// ---------------------------------------------------------------------------
// VML
// ---------------------------------------------------------------------------

#[test]
fn drawings_read_from_vml_are_marked_and_refuse_changes() {
    let body = format!(
        r##"<w:p><w:r><w:t xml:space="preserve">x </w:t></w:r><w:r><w:pict><v:shape id="Old" type="#_x0000_t202" style="position:absolute;width:150pt;height:60pt"><v:textbox><w:txbxContent>{}</w:txbxContent></v:textbox></v:shape></w:pict></w:r><w:r><w:pict><v:shape id="P" style="width:100pt;height:50pt"><v:imagedata r:id="rIdImg"/></v:shape></w:pict></w:r></w:p>"##,
        paragraph("Old box")
    );
    let mut d = docx_doc::doc(&body).rel("rIdImg", "image", "media/pic.png");
    d.binary
        .push(("word/media/pic.png".to_owned(), docx_sample::png(24, 12)));
    let source = d.bytes();
    let mut doc = read(&source);
    let box_pos = Pos::new(Path::body(0), 2);
    let picture_pos = Pos::new(Path::body(0), 2 + OBJECT.len());
    let box_drawing = drawing_at(&doc, &box_pos).unwrap();
    let picture = drawing_at(&doc, &picture_pos).unwrap();
    assert!(box_drawing.vml && picture.vml);
    assert!(matches!(picture.content, DrawingContent::Picture(_)));
    // Their text stays editable; nothing else of them can be changed.
    assert_eq!(doc.text_box_sites().len(), 1);
    assert!(!can_select_text_box(&doc, &box_pos));
    assert!(!set_picture_crop(
        &mut doc,
        &picture_pos,
        [0.1, 0.0, 0.0, 0.0]
    ));
    assert!(!set_picture_layout(
        &mut doc,
        &picture_pos,
        PictureLayout::Square
    ));
    assert!(!set_wrap_side(&mut doc, &box_pos, WrapText::Left));
    resize_drawing(&mut doc, &picture_pos, (10, 10));
    assert_eq!(
        drawing_at(&doc, &picture_pos).unwrap().size,
        (1_270_000, 635_000)
    );
    assert_eq!(save(source.clone(), &doc).unwrap(), source);
}

#[test]
fn a_picture_in_the_fallback_of_a_chart_is_cropped_there_and_the_choice_is_untouched() {
    let graphic = GRAPHIC.replace("SRC", "");
    let chart = r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="914400" cy="457200"/><wp:docPr id="2" name="Chart 2"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/drawing/2014/chartex"/></a:graphic></wp:inline></w:drawing>"#;
    let picture = format!(
        r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="914400" cy="457200"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="2" name="Chart 2"/><wp:cNvGraphicFramePr/>{graphic}</wp:inline></w:drawing>"#
    );
    let body = format!(
        r#"<w:p><w:r><w:t xml:space="preserve">before </w:t></w:r><w:r><mc:AlternateContent><mc:Choice Requires="cx">{chart}</mc:Choice><mc:Fallback>{picture}</mc:Fallback></mc:AlternateContent></w:r></w:p>"#
    );
    let mut d = docx_doc::doc(&body).rel("rIdImg", "image", "media/pic.png");
    d.binary
        .push(("word/media/pic.png".to_owned(), docx_sample::png(24, 12)));
    let source = d.bytes();
    let mut doc = read(&source);
    assert!(set_picture_crop(&mut doc, &box_at(), [0.5, 0.0, 0.0, 0.0]));
    let (bytes, xml) = saved(&source, &doc);
    assert!(xml.contains(chart), "the choice is as it was");
    assert!(xml.contains("<a:srcRect l=\"50000\"/>"));
    assert_eq!(crop_of(&read(&bytes)), [0.5, 0.0, 0.0, 0.0]);
}
