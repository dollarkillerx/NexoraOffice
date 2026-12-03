//! Tab and Shift+Tab at the start of a list item against the menu commands,
//! in a list read from a file whose paragraphs carry a direct indent.

#[path = "../../../aster-ooxml/tests/common/mod.rs"]
mod common;
#[path = "../../../aster-ooxml/tests/common/docx_doc.rs"]
mod docx_doc;

use aster_ooxml::{Docx, FormatCodec};
use aster_writer::{Document, Path, Pos};

use super::{DocView, Zoom};

const NUMBERING: &str = concat!(
    r#"<w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="multilevel"/>"#,
    r#"<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="360" w:hanging="360"/></w:pPr></w:lvl>"#,
    r#"<w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="1080" w:hanging="720"/></w:pPr></w:lvl>"#,
    r#"<w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2.%3"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="1800" w:hanging="720"/></w:pPr></w:lvl>"#,
    r#"</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#,
);

fn item(text: &str, indent: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>{indent}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
    )
}

fn view(indent: &str) -> DocView {
    let body = format!(
        "{}{}{}",
        item("one", indent),
        item("two", indent),
        item("three", indent)
    );
    let bytes = docx_doc::doc(&body).numbering(NUMBERING).bytes();
    let document: Document = Docx.read(bytes).expect("reads");
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view.set_reviewer("Rae Reviewer", "RR");
    view
}

fn at(view: &mut DocView, block: usize) {
    let pos = Pos::new(Path::body(block), 0);
    view.set_selection(pos.clone(), pos);
}

/// The label and the indents of the item `block`.
fn state(view: &DocView, block: usize) -> (String, i32, i32) {
    let p = view.document().body.blocks[block].as_paragraph().unwrap();
    (
        p.label.as_ref().map(|l| l.text.clone()).unwrap_or_default(),
        p.props.indent_left,
        p.props.first_line,
    )
}

#[test]
fn the_tab_keys_do_what_the_menu_commands_do_with_a_direct_indent() {
    for indent in [
        "",
        r#"<w:ind w:firstLineChars="0" w:firstLine="0"/>"#,
        r#"<w:ind w:left="0" w:firstLine="0"/>"#,
    ] {
        for tracking in [false, true] {
            let mut by_key = view(indent);
            let mut by_menu = view(indent);
            if tracking {
                assert!(by_key.set_tracking(true));
                assert!(by_menu.set_tracking(true));
            }
            let start = state(&by_key, 1);
            at(&mut by_key, 1);
            at(&mut by_menu, 1);
            assert!(by_key.tab(false));
            assert!(by_menu.change_list_level(1));
            let (key, menu) = (state(&by_key, 1), state(&by_menu, 1));
            assert_eq!(key, menu, "deeper, indent {indent:?}, tracking {tracking}");
            assert_eq!(key.0, "1.1", "{indent:?}");
            if indent.is_empty() {
                assert_ne!((key.1, key.2), (start.1, start.2), "the indent moves");
            }
            // An indent of the item's own stays; the other one follows.
            assert!(key.1 == 1080 || indent.contains("left=\"0\""), "{key:?}");
            // And back: the paragraph is exactly as it was.
            assert!(by_key.tab(true));
            assert!(by_menu.change_list_level(-1));
            let (key, menu) = (state(&by_key, 1), state(&by_menu, 1));
            assert_eq!(key, menu, "shallower, indent {indent:?}");
            assert_eq!(
                key, start,
                "restored, indent {indent:?}, tracking {tracking}"
            );
        }
    }
}
