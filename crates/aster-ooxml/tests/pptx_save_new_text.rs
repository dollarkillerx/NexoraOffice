//! Text in shapes made here reads back with the looks it had: the faces of
//! East Asian text, and the paragraph of an empty autoshape.

use aster_ooxml::pptx_save::{blank, save};
use aster_slides::{Frame, Geometry, List, Presentation, Role, Shape, TextBody};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn read(bytes: &[u8]) -> Presentation {
    aster_ooxml::pptx::read(bytes.to_vec()).unwrap()
}

/// A shape made here on the first slide: a text box, or an autoshape with a
/// fill, taking its text levels from the slide.
fn new_shape(p: &mut Presentation, text_box: bool, edit: impl FnOnce(&mut TextBody)) {
    let look = p.slides[0].look.clone();
    let mut levels = (*look.text).clone();
    if text_box {
        for level in &mut levels {
            level.east_asian_font = Some("Test Face".into());
        }
    }
    let mut body = TextBody {
        levels: Some(std::sync::Arc::new(levels)),
        grow: text_box,
        ..TextBody::default()
    };
    body.ensure_paragraph();
    edit(&mut body);
    let mut shape = Shape::new(
        Frame::new(1_000_000, 1_000_000, 3_000_000, 1_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.uid = 77;
    if !text_box {
        shape.fill = Some(aster_slides::Fill::Solid(look.accent));
    }
    shape.text = Some(body);
    p.slides[0].shapes.push(shape);
}

fn last_body(p: &Presentation) -> &TextBody {
    p.slides[0]
        .shapes
        .iter()
        .rev()
        .find_map(|s| {
            s.text
                .as_ref()
                .filter(|_| !s.inherited && s.placeholder.is_none())
        })
        .unwrap()
}

/// Chinese text typed here is marked `zh-CN`, for which the theme has a face
/// of its own: the face the text had stays, written into the run.
#[test]
fn the_east_asian_face_of_new_text_survives_the_language_it_is_marked_with() {
    let source = blank::presentation(&NAMES);
    let mut p = read(&source);
    new_shape(&mut p, true, |body| {
        let end = body.end();
        body.insert(end, "你好 hello");
    });
    let face = last_body(&p).paragraphs[0].runs[0].east_asian_font.clone();
    assert_eq!(face.as_deref(), Some("Test Face"));
    let back = read(&save(source, &p).unwrap());
    assert_eq!(last_body(&back).paragraphs[0].runs[0].east_asian_font, face);
}

/// An autoshape's one empty paragraph with a bullet and an indent keeps them.
#[test]
fn an_empty_paragraph_of_a_new_autoshape_keeps_its_bullet() {
    let source = blank::presentation(&NAMES);
    let mut p = read(&source);
    new_shape(&mut p, false, |body| {
        let paragraph = &mut body.paragraphs[0];
        paragraph.list = Some(List::Char("\u{2022}".into()));
        paragraph.margin = 342_900;
        paragraph.indent = -342_900;
    });
    let back = read(&save(source, &p).unwrap());
    let paragraph = &last_body(&back).paragraphs[0];
    assert!(matches!(paragraph.list, Some(List::Char(_))));
    assert_eq!((paragraph.margin, paragraph.indent), (342_900, -342_900));
}
