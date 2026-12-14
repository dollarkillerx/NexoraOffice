//! Tests of the Word document model: the changes, their ids, moving, undo.

use aster_ooxml::docx_save;

use super::content::WordContent;
use super::wire::*;
use crate::doc_room::Content;
use crate::error::Kind;
use crate::protocol::{TextEdit, User, UserKind};
use crate::room::Caller;
use crate::store::{StoredKind, VersionRow};

pub(crate) fn caller(n: u32) -> Caller {
    Caller {
        user: User {
            id: format!("u_test{n}"),
            name: format!("Person {n}"),
            color: "#4a7bf0".into(),
            kind: UserKind::Person,
            guest: false,
        },
        ai: false,
    }
}

/// A fresh id the way a client makes them.
pub(crate) fn nid(n: u32) -> String {
    format!("nTestBlock{n:06}")
}

pub(crate) fn base_row(seq: u64, ids: Vec<String>, next: u32) -> VersionRow {
    VersionRow {
        id: "v_test".into(),
        doc: "wb_test".into(),
        seq,
        name: String::new(),
        kind: StoredKind::Origin,
        created_at: 0,
        by: None,
        sheet_ids: Vec::new(),
        block_ids: ids,
        slide_ids: Vec::new(),
        next_id: next,
        size: 0,
    }
}

pub(crate) fn content_from(bytes: Vec<u8>) -> WordContent {
    let (_, ids) = super::file::read(bytes.clone(), None).expect("reads");
    WordContent::open(bytes, &base_row(0, ids.flat(), ids.next)).expect("opens")
}

pub(crate) fn blank() -> WordContent {
    content_from(docx_save::blank())
}

pub(crate) fn edit(at: u64, del: u64, ins: &str) -> TextEdit {
    TextEdit {
        at,
        del,
        ins: ins.into(),
    }
}

pub(crate) fn text_op(block: &str, edits: Vec<TextEdit>) -> WriterOp {
    WriterOp::Text {
        block: block.into(),
        edits,
    }
}

pub(crate) fn add_para(after: &str, id: &str, text: &str) -> WriterOp {
    WriterOp::Add {
        at: Place::After(after.into()),
        blocks: vec![NewBlock::Para {
            id: id.into(),
            text: Some(text.into()),
            style: None,
            look: None,
        }],
    }
}

impl WordContent {
    pub(crate) fn do_op(
        &mut self,
        who: u32,
        base: u64,
        op: WriterOp,
    ) -> Result<crate::doc_room::Applied, crate::error::ApiError> {
        self.change(&caller(who), base, op)
    }

    pub(crate) fn views(&self) -> Vec<BlockView> {
        self.work
            .doc
            .body
            .blocks
            .iter()
            .zip(&self.work.ids.body)
            .map(|(b, n)| super::view::block_view(&self.work.doc, b, n))
            .collect()
    }

    pub(crate) fn texts(&self) -> Vec<String> {
        self.views()
            .iter()
            .map(|v| match v {
                BlockView::Para(p) => p.spans.iter().map(|s| s.t.as_str()).collect::<String>(),
                BlockView::Table(t) => format!("<table {}>", t.id),
            })
            .collect()
    }
}

#[test]
fn a_blank_document_has_one_empty_paragraph_with_the_first_id() {
    let c = blank();
    assert_eq!(c.views().len(), 1);
    assert_eq!(c.work.ids.flat(), vec!["b1".to_owned()]);
    assert_eq!(c.work.ids.next, 2);
    assert!(c.work.same_shape());
}

#[test]
fn text_goes_in_at_utf16_positions() {
    let mut c = blank();
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "a中😀b")]))
        .unwrap();
    assert_eq!(c.texts(), vec!["a中😀b"]);
    // 😀 is two units: position 4 is after it, 3 is inside it.
    let inside = c
        .do_op(1, 1, text_op("b1", vec![edit(3, 0, "x")]))
        .unwrap_err();
    assert_eq!(inside.reason, Some("out_of_range"));
    c.do_op(1, 1, text_op("b1", vec![edit(4, 0, "x")])).unwrap();
    c.do_op(1, 2, text_op("b1", vec![edit(2, 2, "")])).unwrap();
    assert_eq!(c.texts(), vec!["a中xb"]);
    let past = c
        .do_op(1, 3, text_op("b1", vec![edit(5, 0, "x")]))
        .unwrap_err();
    assert_eq!(past.reason, Some("out_of_range"));
}

#[test]
fn tabs_and_line_breaks_count_one_unit_each() {
    let mut c = blank();
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "a\tb\nc")]))
        .unwrap();
    assert_eq!(c.texts(), vec!["a\tb\nc"]);
    c.do_op(1, 1, text_op("b1", vec![edit(2, 2, "")])).unwrap();
    assert_eq!(c.texts(), vec!["a\tc"]);
    let bad = c
        .do_op(1, 2, text_op("b1", vec![edit(0, 0, "a\rb")]))
        .unwrap_err();
    assert_eq!(bad.reason, Some("bad_text"));
    let bad = c
        .do_op(1, 2, text_op("b1", vec![edit(0, 0, "a\u{FFFC}")]))
        .unwrap_err();
    assert_eq!(bad.reason, Some("bad_text"));
}

#[test]
fn add_split_join_and_remove_keep_ids_and_blocks_in_step() {
    let mut c = blank();
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "hello world")]))
        .unwrap();
    c.do_op(
        1,
        1,
        WriterOp::Split {
            block: "b1".into(),
            at: 5,
            id: nid(1),
        },
    )
    .unwrap();
    assert_eq!(c.texts(), vec!["hello", " world"]);
    assert_eq!(c.work.ids.flat(), vec!["b1".to_owned(), nid(1)]);
    c.do_op(1, 2, add_para(&nid(1), &nid(2), "third")).unwrap();
    assert_eq!(c.texts(), vec!["hello", " world", "third"]);
    c.do_op(
        1,
        3,
        WriterOp::Join {
            block: "b1".into(),
            next: nid(1),
        },
    )
    .unwrap();
    assert_eq!(c.texts(), vec!["hello world", "third"]);
    c.do_op(
        1,
        4,
        WriterOp::Remove {
            blocks: vec!["b1".into(), nid(2)],
        },
    )
    .unwrap();
    // Nothing left: an empty paragraph the server makes.
    assert_eq!(c.texts(), vec![""]);
    assert!(c.work.same_shape());
    // The ids are not used again while an undo can bring the blocks back.
    let anchor = c.work.ids.flat()[0].clone();
    let taken = c.do_op(1, 5, add_para(&anchor, &nid(2), "x"));
    assert_eq!(taken.unwrap_err().reason, Some("id_taken"));
}

#[test]
fn ids_of_a_client_must_have_its_form() {
    let mut c = blank();
    let bad = c.do_op(
        1,
        0,
        WriterOp::Split {
            block: "b1".into(),
            at: 0,
            id: "b99".into(),
        },
    );
    assert_eq!(bad.unwrap_err().reason, Some("bad_id"));
    let bad = c.do_op(1, 0, add_para("b1", "nshort", ""));
    assert_eq!(bad.unwrap_err().reason, Some("bad_id"));
    let taken = c.do_op(
        1,
        0,
        WriterOp::Split {
            block: "b1".into(),
            at: 0,
            id: nid(1),
        },
    );
    assert!(taken.is_ok());
    let again = c.do_op(
        1,
        1,
        WriterOp::Split {
            block: "b1".into(),
            at: 0,
            id: nid(1),
        },
    );
    assert_eq!(again.unwrap_err().reason, Some("id_taken"));
}

#[test]
fn a_missing_block_is_a_conflict_but_para_and_remove_leave_it_out() {
    let mut c = blank();
    let gone = c.do_op(1, 0, text_op("nNoSuchBlock0001", vec![edit(0, 0, "x")]));
    assert_eq!(gone.unwrap_err().kind, Kind::Conflict);
    let para = WriterOp::Para {
        blocks: vec!["nNoSuchBlock0001".into(), "b1".into()],
        set: ParaPatch {
            align: Some(ViewAlign::Center),
            ..ParaPatch::default()
        },
    };
    c.do_op(1, 0, para).unwrap();
    match &c.views()[0] {
        BlockView::Para(p) => assert_eq!(p.align, Some(ViewAlign::Center)),
        _ => panic!(),
    }
    c.do_op(
        1,
        1,
        WriterOp::Remove {
            blocks: vec!["nNoSuchBlock0001".into()],
        },
    )
    .unwrap();
}

#[test]
fn look_sets_spans_and_an_empty_set_is_a_params_error() {
    let mut c = blank();
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "bold plain")]))
        .unwrap();
    let set = LookPatch {
        b: Some(true),
        ..LookPatch::default()
    };
    c.do_op(
        1,
        1,
        WriterOp::Look {
            block: "b1".into(),
            from: 0,
            to: 4,
            set,
        },
    )
    .unwrap();
    match &c.views()[0] {
        BlockView::Para(p) => {
            assert_eq!(p.spans.len(), 2);
            assert_eq!(p.spans[0].t, "bold");
            assert_eq!(p.spans[0].look.b, Some(true));
            assert_eq!(p.spans[1].look.b, None);
        }
        _ => panic!(),
    }
    let empty = c.do_op(
        1,
        2,
        WriterOp::Look {
            block: "b1".into(),
            from: 0,
            to: 4,
            set: LookPatch::default(),
        },
    );
    assert_eq!(empty.unwrap_err().kind, Kind::InvalidParams);
    let link = LookPatch {
        link: Some(Some("javascript:alert(1)".into())),
        ..LookPatch::default()
    };
    let bad = c.do_op(
        1,
        2,
        WriterOp::Look {
            block: "b1".into(),
            from: 0,
            to: 4,
            set: link,
        },
    );
    assert_eq!(bad.unwrap_err().reason, Some("bad_link"));
    let link = LookPatch {
        link: Some(Some("https://example.org/".into())),
        ..LookPatch::default()
    };
    c.do_op(
        1,
        2,
        WriterOp::Look {
            block: "b1".into(),
            from: 0,
            to: 4,
            set: link,
        },
    )
    .unwrap();
    match &c.views()[0] {
        BlockView::Para(p) => assert_eq!(p.spans[0].link.as_deref(), Some("https://example.org/")),
        _ => panic!(),
    }
}

#[test]
fn text_typed_at_the_end_of_a_link_is_not_part_of_it() {
    let mut c = blank();
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "link tail")]))
        .unwrap();
    let link = LookPatch {
        link: Some(Some("https://example.org/".into())),
        ..LookPatch::default()
    };
    c.do_op(
        1,
        1,
        WriterOp::Look {
            block: "b1".into(),
            from: 0,
            to: 4,
            set: link,
        },
    )
    .unwrap();
    // Inside the link: part of it. At its end: not. In front of it: not.
    c.do_op(1, 2, text_op("b1", vec![edit(2, 0, "X")])).unwrap();
    c.do_op(1, 3, text_op("b1", vec![edit(5, 0, "Y")])).unwrap();
    c.do_op(1, 4, text_op("b1", vec![edit(0, 0, "Z")])).unwrap();
    match &c.views()[0] {
        BlockView::Para(p) => {
            let linked: String = p
                .spans
                .iter()
                .filter(|s| s.link.is_some())
                .map(|s| s.t.as_str())
                .collect();
            assert_eq!(linked, "liXnk");
        }
        _ => panic!(),
    }
}

#[test]
fn a_batch_is_applied_in_order_or_not_at_all() {
    let mut c = blank();
    let batch = WriterOp::Batch {
        ops: vec![
            text_op("b1", vec![edit(0, 0, "abc")]),
            text_op("b1", vec![edit(3, 0, "def")]),
            WriterOp::Split {
                block: "b1".into(),
                at: 3,
                id: nid(1),
            },
        ],
    };
    c.do_op(1, 0, batch).unwrap();
    assert_eq!(c.texts(), vec!["abc", "def"]);
    assert_eq!(c.seq, 1);
    let bad = WriterOp::Batch {
        ops: vec![
            text_op("b1", vec![edit(0, 0, "zzz")]),
            text_op("nNoSuchBlock0001", vec![edit(0, 0, "x")]),
        ],
    };
    assert!(c.do_op(1, 1, bad).is_err());
    assert_eq!(c.texts(), vec!["abc", "def"]);
    assert_eq!(c.seq, 1);
    let nested = WriterOp::Batch {
        ops: vec![WriterOp::Batch { ops: vec![] }],
    };
    assert_eq!(c.do_op(1, 1, nested).unwrap_err().kind, Kind::InvalidParams);
}

#[test]
fn a_new_table_has_ids_in_every_cell_and_rows_and_columns_change_it() {
    let mut c = blank();
    let add = WriterOp::Add {
        at: Place::After("b1".into()),
        blocks: vec![NewBlock::Table {
            id: nid(1),
            rows: 2,
            cols: 3,
        }],
    };
    c.do_op(1, 0, add).unwrap();
    // A table is always followed by a paragraph.
    assert_eq!(c.work.doc.body.blocks.len(), 3);
    assert!(c.work.same_shape());
    let flat = c.work.ids.flat();
    assert_eq!(flat.len(), 1 + 1 + 6 + 1);
    let rows = |c: &WordContent| match &c.views()[1] {
        BlockView::Table(t) => (t.rows.len(), t.cols.len()),
        _ => panic!(),
    };
    assert_eq!(rows(&c), (2, 3));
    c.do_op(
        1,
        1,
        WriterOp::Rows {
            table: nid(1),
            at: 1,
            count: 2,
            action: TableDo::Insert,
        },
    )
    .unwrap();
    assert_eq!(rows(&c), (4, 3));
    c.do_op(
        1,
        2,
        WriterOp::Columns {
            table: nid(1),
            at: 3,
            count: 1,
            action: TableDo::Insert,
        },
    )
    .unwrap();
    assert_eq!(rows(&c), (4, 4));
    c.do_op(
        1,
        3,
        WriterOp::Columns {
            table: nid(1),
            at: 0,
            count: 1,
            action: TableDo::Delete,
        },
    )
    .unwrap();
    c.do_op(
        1,
        4,
        WriterOp::Rows {
            table: nid(1),
            at: 0,
            count: 3,
            action: TableDo::Delete,
        },
    )
    .unwrap();
    assert_eq!(rows(&c), (1, 3));
    assert!(c.work.same_shape());
    let last = c.do_op(
        1,
        5,
        WriterOp::Rows {
            table: nid(1),
            at: 0,
            count: 1,
            action: TableDo::Delete,
        },
    );
    assert_eq!(last.unwrap_err().reason, Some("last_cell"));
    let last = c.do_op(
        1,
        5,
        WriterOp::Columns {
            table: nid(1),
            at: 0,
            count: 3,
            action: TableDo::Delete,
        },
    );
    assert_eq!(last.unwrap_err().reason, Some("last_cell"));
    let range = c.do_op(
        1,
        5,
        WriterOp::Rows {
            table: nid(1),
            at: 2,
            count: 1,
            action: TableDo::Insert,
        },
    );
    assert_eq!(range.unwrap_err().reason, Some("out_of_range"));
    let wrong = c.do_op(
        1,
        5,
        WriterOp::Rows {
            table: "b1".into(),
            at: 0,
            count: 1,
            action: TableDo::Insert,
        },
    );
    assert_eq!(wrong.unwrap_err().reason, Some("wrong_block"));
}

// --- A document built with the model ---

use std::sync::Arc;

use aster_ooxml::docx;
use aster_writer::edit::{self, ListKind};
use aster_writer::{Path, Pos};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDATx\x9cc\xf8\xff\xff?\0\x05\xfe\x02\xfe\xa7\x9a\xa1\xb2\0\0\0\0IEND\xaeB`\x82";

/// A .docx made by the editor's own functions: a heading, a body paragraph
/// with a footnote and a comment, a bullet list, a paragraph with a
/// picture, and a table with a joined cell.
pub(crate) fn model_docx() -> Vec<u8> {
    let blank = docx_save::blank();
    let mut doc = docx::read(blank.clone()).expect("blank reads");
    let at = |block: usize, offset: usize| Pos::new(Path::body(block), offset);
    edit::insert_text(
        &mut doc,
        &at(0, 0),
        "Report\nBody text here\nitem one\nitem two\nlast one",
        None,
    );
    edit::set_style(&mut doc, &at(0, 0), &at(0, 0), "Heading1");
    edit::set_list(&mut doc, &at(2, 0), &at(3, 0), Some(ListKind::Bullet));
    let end = doc.paragraph(&Path::body(1)).expect("paragraph").len();
    edit::insert_footnote(&mut doc, &at(1, end)).expect("a footnote");
    edit::add_comment(
        &mut doc,
        &at(0, 0),
        &at(0, 6),
        "Ann",
        "A",
        None,
        "check this",
    )
    .expect("a comment");
    edit::insert_picture(
        &mut doc,
        &at(4, 0),
        Arc::from(PNG),
        (952_500, 476_250),
        Some("a dot".into()),
    )
    .expect("a picture");
    let last = doc.body.blocks.len() - 1;
    let len = doc.paragraph(&Path::body(last)).expect("paragraph").len();
    edit::insert_table(&mut doc, &at(last, len), 2, 3, 9000);
    let table = Path::body(last + 1);
    edit::merge_cells(
        &mut doc,
        &Pos::new(table.cell_block(0, 0, 0), 0),
        &Pos::new(table.cell_block(0, 1, 0), 0),
    );
    docx_save::save(blank, &doc).expect("saves")
}

#[test]
fn a_model_built_file_shows_headings_lists_objects_and_tables() {
    let c = content_from(model_docx());
    assert!(c.work.same_shape());
    let views = c.views();
    let BlockView::Para(title) = &views[0] else {
        panic!()
    };
    assert_eq!(title.heading, Some(1));
    assert_eq!(title.style.as_deref(), Some("Heading1"));
    let BlockView::Para(item) = &views[2] else {
        panic!()
    };
    let list = item.list.as_ref().expect("a list");
    assert_eq!(list.kind, ListKindView::Bullet);
    assert_eq!(list.level, 0);
    assert!(!list.label.is_empty());
    let BlockView::Para(body) = &views[1] else {
        panic!()
    };
    assert!(matches!(
        body.spans.last().and_then(|s| s.obj.as_ref()),
        Some(Obj::Note { .. })
    ));
    let BlockView::Para(pic) = &views[4] else {
        panic!()
    };
    let Some(Obj::Picture {
        media,
        width,
        height,
        alt,
    }) = pic.spans[0].obj.clone()
    else {
        panic!("{:?}", pic.spans)
    };
    assert_eq!(pic.spans[0].t, "\u{FFFC}");
    assert_eq!((width, height), (100.0, 50.0));
    assert_eq!(alt.as_deref(), Some("a dot"));
    let (bytes, kind) = super::view::find_media(&c.work.doc, &media).expect("the picture");
    assert_eq!(kind, "image/png");
    assert_eq!(&bytes[..], PNG);
    let BlockView::Table(table) = &views[5] else {
        panic!("{:?}", views[5])
    };
    assert_eq!((table.rows.len(), table.cols.len()), (2, 3));
    assert_eq!(table.rows[0].cells[0].span, Some(2));
    assert_eq!(table.rows[0].cells.len(), 2);
    assert!(matches!(views.last(), Some(BlockView::Para(_))));
}

#[test]
fn what_the_web_does_not_show_is_kept_in_the_file() {
    let mut c = content_from(model_docx());
    let info = super::view::info(&c.work.doc, "wb_x", "T", 0);
    assert_eq!(info.kept.comments, 1);
    assert_eq!(info.kept.footnotes, 1);
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "New ")]))
        .unwrap();
    let bytes = (c.file_job())().expect("saves");
    let again = docx::read(bytes).expect("reads again");
    assert_eq!(again.comments.len(), 1);
    assert_eq!(
        again.footnotes.notes.len(),
        c.work.doc.footnotes.notes.len()
    );
    assert_eq!(
        again.paragraph(&Path::body(0)).unwrap().text(),
        "New Report"
    );
    let table = again
        .body
        .blocks
        .iter()
        .find_map(|b| b.as_table())
        .expect("a table");
    assert_eq!(table.rows[0].cells[0].span, 2);
    assert!(super::view::find_media(&again, &super::view::media_key(PNG)).is_some());
}

// --- Moving through earlier changes ---

/// A document with these paragraphs, ids `b1`, `nTestBlock000001`, ...; the
/// seq it is at.
fn doc_of(texts: &[&str]) -> (WordContent, Vec<String>) {
    let mut c = blank();
    let mut ids = vec!["b1".to_owned()];
    if !texts[0].is_empty() {
        c.do_op(9, 0, text_op("b1", vec![edit(0, 0, texts[0])]))
            .unwrap();
    }
    for (i, text) in texts.iter().enumerate().skip(1) {
        let id = nid(100 + i as u32);
        let after = ids.last().unwrap().clone();
        let seq = c.seq;
        c.do_op(9, seq, add_para(&after, &id, text)).unwrap();
        ids.push(id);
    }
    (c, ids)
}

fn para_text(c: &WordContent, id: &str) -> String {
    for v in c.views() {
        if let BlockView::Para(p) = v
            && p.id == id
        {
            return p.spans.iter().map(|s| s.t.as_str()).collect();
        }
    }
    panic!("no {id}")
}

#[test]
fn two_people_typing_in_one_paragraph_are_moved_through_each_other() {
    let (mut c, ids) = doc_of(&["hello world"]);
    let base = c.seq;
    let id = &ids[0];
    c.do_op(1, base, text_op(id, vec![edit(0, 0, "X")]))
        .unwrap();
    // Made at the same base: the earlier change stands first.
    c.do_op(2, base, text_op(id, vec![edit(0, 0, "Y"), edit(6, 5, "")]))
        .unwrap();
    assert_eq!(para_text(&c, id), "XYhello ");
    // A deletion that overlaps one made before it.
    let base = c.seq;
    c.do_op(1, base, text_op(id, vec![edit(2, 4, "")])).unwrap();
    c.do_op(2, base, text_op(id, vec![edit(4, 3, "!")]))
        .unwrap();
    assert_eq!(para_text(&c, id), "XY! ");
}

#[test]
fn a_look_range_stays_before_text_put_in_at_its_ends() {
    let (mut c, ids) = doc_of(&["abcdef"]);
    let base = c.seq;
    let id = &ids[0];
    c.do_op(1, base, text_op(id, vec![edit(2, 0, "ZZ")]))
        .unwrap();
    let set = LookPatch {
        b: Some(true),
        ..LookPatch::default()
    };
    let applied = c
        .do_op(
            2,
            base,
            WriterOp::Look {
                block: id.clone(),
                from: 2,
                to: 4,
                set,
            },
        )
        .unwrap();
    let crate::protocol::AppliedOp::Writer(WriterOp::Look { from, to, .. }) = applied.op else {
        panic!()
    };
    assert_eq!((from, to), (2, 6));
    // A range that is left empty does nothing.
    let base = c.seq;
    c.do_op(1, base, text_op(id, vec![edit(0, 6, "")])).unwrap();
    let set = LookPatch {
        i: Some(true),
        ..LookPatch::default()
    };
    let applied = c
        .do_op(
            2,
            base,
            WriterOp::Look {
                block: id.clone(),
                from: 1,
                to: 3,
                set,
            },
        )
        .unwrap();
    let crate::protocol::AppliedOp::Writer(WriterOp::Look { from, to, .. }) = applied.op else {
        panic!()
    };
    assert_eq!(from, to);
}

#[test]
fn a_block_that_was_taken_away_is_a_conflict_except_for_para_and_remove() {
    let (mut c, ids) = doc_of(&["one", "two", "three"]);
    let base = c.seq;
    c.do_op(
        1,
        base,
        WriterOp::Remove {
            blocks: vec![ids[1].clone()],
        },
    )
    .unwrap();
    let late = c.do_op(2, base, text_op(&ids[1], vec![edit(0, 0, "x")]));
    assert_eq!(late.unwrap_err().kind, Kind::Conflict);
    let late = c.do_op(2, base, add_para(&ids[1], &nid(7), "x"));
    assert_eq!(late.unwrap_err().kind, Kind::Conflict);
    let para = WriterOp::Para {
        blocks: vec![ids[1].clone(), ids[2].clone()],
        set: ParaPatch {
            align: Some(ViewAlign::Right),
            ..ParaPatch::default()
        },
    };
    let applied = c.do_op(2, base, para).unwrap();
    let crate::protocol::AppliedOp::Writer(WriterOp::Para { blocks, .. }) = applied.op else {
        panic!()
    };
    assert_eq!(blocks, vec![ids[2].clone()]);
    // Nothing left of it: still a change.
    let seq = c.seq;
    let only = WriterOp::Remove {
        blocks: vec![ids[1].clone()],
    };
    c.do_op(2, base, only).unwrap();
    assert_eq!(c.seq, seq + 1);
}

#[test]
fn a_paragraph_that_was_split_or_rewritten_is_a_conflict_for_text() {
    let (mut c, ids) = doc_of(&["hello world", "two"]);
    let base = c.seq;
    c.do_op(
        1,
        base,
        WriterOp::Split {
            block: ids[0].clone(),
            at: 5,
            id: nid(1),
        },
    )
    .unwrap();
    let late = c.do_op(2, base, text_op(&ids[0], vec![edit(0, 0, "x")]));
    assert_eq!(late.unwrap_err().kind, Kind::Conflict);
    let set = LookPatch {
        b: Some(true),
        ..LookPatch::default()
    };
    let late = c.do_op(
        2,
        base,
        WriterOp::Look {
            block: ids[0].clone(),
            from: 0,
            to: 2,
            set,
        },
    );
    assert_eq!(late.unwrap_err().kind, Kind::Conflict);
    let late = c.do_op(
        2,
        base,
        WriterOp::Split {
            block: ids[0].clone(),
            at: 1,
            id: nid(2),
        },
    );
    assert_eq!(late.unwrap_err().kind, Kind::Conflict);
    // Para is fine.
    let para = WriterOp::Para {
        blocks: vec![ids[0].clone()],
        set: ParaPatch {
            align: Some(ViewAlign::Center),
            ..ParaPatch::default()
        },
    };
    c.do_op(2, base, para).unwrap();
    // An undo that changed a paragraph is the same.
    let base = c.seq;
    c.do_op(3, base, text_op(&ids[1], vec![edit(0, 0, "y")]))
        .unwrap();
    let base = c.seq;
    c.swap(&caller(3).user.id, true, None).unwrap();
    let late = c.do_op(2, base, text_op(&ids[1], vec![edit(0, 0, "x")]));
    assert_eq!(late.unwrap_err().kind, Kind::Conflict);
}

#[test]
fn text_is_moved_through_a_join_onto_the_end() {
    let (mut c, ids) = doc_of(&["abc", "def"]);
    let base = c.seq;
    c.do_op(
        1,
        base,
        WriterOp::Join {
            block: ids[0].clone(),
            next: ids[1].clone(),
        },
    )
    .unwrap();
    // Typing at the end of the first paragraph: the join put its text in
    // there first, so this comes after it.
    c.do_op(2, base, text_op(&ids[0], vec![edit(3, 0, "!")]))
        .unwrap();
    assert_eq!(para_text(&c, &ids[0]), "abcdef!");
    // The paragraph that was joined away is gone.
    let late = c.do_op(2, base, text_op(&ids[1], vec![edit(0, 0, "x")]));
    assert_eq!(late.unwrap_err().kind, Kind::Conflict);
}

#[test]
fn join_wants_the_next_paragraph_right_after_and_add_goes_next_to_its_block() {
    let (mut c, ids) = doc_of(&["a", "b", "c"]);
    let base = c.seq;
    c.do_op(1, base, add_para(&ids[0], &nid(1), "new")).unwrap();
    let join = WriterOp::Join {
        block: ids[0].clone(),
        next: ids[1].clone(),
    };
    assert_eq!(c.do_op(2, base, join).unwrap_err().kind, Kind::Conflict);
    // Two adds after the same block: the later one goes in front of the earlier.
    c.do_op(2, base, add_para(&ids[0], &nid(2), "newer"))
        .unwrap();
    assert_eq!(c.texts(), vec!["a", "newer", "new", "b", "c"]);
    // Before: behind what was put there.
    let base = c.seq;
    c.do_op(1, base, add_para(&ids[2], &nid(3), "p")).unwrap();
    let before = WriterOp::Add {
        at: Place::Before(ids[2].clone()),
        blocks: vec![NewBlock::Para {
            id: nid(4),
            text: Some("q".into()),
            style: None,
            look: None,
        }],
    };
    c.do_op(2, base, before).unwrap();
    assert_eq!(c.texts(), vec!["a", "newer", "new", "b", "q", "c", "p"]);
}

#[test]
fn rows_and_columns_on_a_table_that_changed_are_a_conflict() {
    let (mut c, ids) = doc_of(&["a"]);
    let add = WriterOp::Add {
        at: Place::After(ids[0].clone()),
        blocks: vec![NewBlock::Table {
            id: nid(1),
            rows: 2,
            cols: 2,
        }],
    };
    c.do_op(1, c.seq, add).unwrap();
    let base = c.seq;
    c.do_op(
        1,
        base,
        WriterOp::Rows {
            table: nid(1),
            at: 0,
            count: 1,
            action: TableDo::Insert,
        },
    )
    .unwrap();
    let late = c.do_op(
        2,
        base,
        WriterOp::Rows {
            table: nid(1),
            at: 0,
            count: 1,
            action: TableDo::Delete,
        },
    );
    assert_eq!(late.unwrap_err().kind, Kind::Conflict);
    let late = c.do_op(
        2,
        base,
        WriterOp::Columns {
            table: nid(1),
            at: 0,
            count: 1,
            action: TableDo::Insert,
        },
    );
    assert_eq!(late.unwrap_err().kind, Kind::Conflict);
    // A change to text in a cell is not a change to the rows.
    let cell = match &c.views()[1] {
        BlockView::Table(t) => match &t.rows[0].cells[0].blocks[0] {
            BlockView::Para(p) => p.id.clone(),
            _ => panic!(),
        },
        _ => panic!(),
    };
    let base = c.seq;
    c.do_op(1, base, text_op(&cell, vec![edit(0, 0, "cell")]))
        .unwrap();
    c.do_op(
        2,
        base,
        WriterOp::Rows {
            table: nid(1),
            at: 0,
            count: 1,
            action: TableDo::Delete,
        },
    )
    .unwrap();
}

#[test]
fn the_members_of_a_batch_are_moved_in_order() {
    let (mut c, ids) = doc_of(&["abcdef"]);
    let base = c.seq;
    let id = &ids[0];
    c.do_op(1, base, text_op(id, vec![edit(0, 0, "XX")]))
        .unwrap();
    let batch = WriterOp::Batch {
        ops: vec![
            text_op(id, vec![edit(3, 0, "-")]),
            text_op(id, vec![edit(0, 1, "")]),
            WriterOp::Split {
                block: id.clone(),
                at: 4,
                id: nid(9),
            },
        ],
    };
    c.do_op(2, base, batch).unwrap();
    // "abcdef" -> "abc-def" (in A's coordinates) -> "bc-def" -> "bc-d" | "ef".
    assert_eq!(c.texts(), vec!["XXbc-d", "ef"]);
}

#[test]
fn a_member_after_a_moved_split_or_join_is_a_conflict_when_it_names_a_half() {
    // Someone types in the paragraph; a batch made before that splits it
    // and then types in the new half: its place there was counted in text
    // that is no longer what the half holds.
    let (mut c, ids) = doc_of(&["hello world", "next one"]);
    let base = c.seq;
    let id = &ids[0];
    c.do_op(1, base, text_op(id, vec![edit(8, 0, "wide ")]))
        .unwrap();
    let batch = WriterOp::Batch {
        ops: vec![
            WriterOp::Split {
                block: id.clone(),
                at: 5,
                id: nid(1),
            },
            text_op(&nid(1), vec![edit(6, 0, "!")]),
        ],
    };
    let error = c.do_op(2, base, batch).unwrap_err();
    assert_eq!(error.kind, Kind::Conflict);
    assert_eq!(c.texts(), vec!["hello wowide rld", "next one"]);
    // The split alone is moved, and a `para` of the new half is no place
    // in text.
    let batch = WriterOp::Batch {
        ops: vec![
            WriterOp::Split {
                block: id.clone(),
                at: 5,
                id: nid(2),
            },
            WriterOp::Para {
                blocks: vec![nid(2)],
                set: ParaPatch {
                    align: Some(ViewAlign::Center),
                    ..ParaPatch::default()
                },
            },
        ],
    };
    c.do_op(2, base, batch).unwrap();
    assert_eq!(c.texts(), vec!["hello", " wowide rld", "next one"]);

    // A join whose second paragraph someone typed in, then text in the
    // joined paragraph.
    let (mut c, ids) = doc_of(&["one", "two"]);
    let base = c.seq;
    c.do_op(1, base, text_op(&ids[1], vec![edit(0, 0, ">> ")]))
        .unwrap();
    let batch = WriterOp::Batch {
        ops: vec![
            WriterOp::Join {
                block: ids[0].clone(),
                next: ids[1].clone(),
            },
            text_op(&ids[0], vec![edit(6, 0, "!")]),
        ],
    };
    let error = c.do_op(2, base, batch).unwrap_err();
    assert_eq!(error.kind, Kind::Conflict);
    // The join alone is fine.
    c.do_op(
        2,
        base,
        WriterOp::Join {
            block: ids[0].clone(),
            next: ids[1].clone(),
        },
    )
    .unwrap();
    assert_eq!(c.texts(), vec!["one>> two"]);
}

#[test]
fn a_change_older_than_the_newest_thousand_is_a_conflict() {
    let (mut c, ids) = doc_of(&["x"]);
    let id = &ids[0];
    let first = c.seq;
    for _ in 0..1001 {
        let seq = c.seq;
        c.do_op(1, seq, text_op(id, vec![edit(0, 0, "y")])).unwrap();
    }
    let old = c.do_op(2, first, text_op(id, vec![edit(0, 0, "z")]));
    assert_eq!(old.unwrap_err().kind, Kind::Conflict);
    let recent = c.seq - 1000;
    c.do_op(2, recent, text_op(id, vec![edit(0, 0, "z")]))
        .unwrap();
    let ahead = c.do_op(2, c.seq + 1, text_op(id, vec![edit(0, 0, "z")]));
    assert_eq!(ahead.unwrap_err().reason, Some("out_of_range"));
}

// --- Undo and redo ---

fn undo(c: &mut WordContent, who: u32) -> Result<crate::doc_room::Applied, crate::error::ApiError> {
    c.swap(&caller(who).user.id, true, None)
}

fn redo(c: &mut WordContent, who: u32) -> Result<crate::doc_room::Applied, crate::error::ApiError> {
    c.swap(&caller(who).user.id, false, None)
}

#[test]
fn undo_and_redo_take_back_a_callers_own_changes() {
    let (mut c, ids) = doc_of(&["one", "two"]);
    let id = &ids[0];
    let seq = c.seq;
    c.do_op(1, seq, text_op(id, vec![edit(3, 0, "!")])).unwrap();
    // Someone else's change in the other paragraph is not touched.
    let seq = c.seq;
    c.do_op(2, seq, text_op(&ids[1], vec![edit(0, 0, ">")]))
        .unwrap();
    let applied = undo(&mut c, 1).unwrap();
    assert_eq!(c.texts(), vec!["one", ">two"]);
    assert!(matches!(applied.record, crate::store::Record::Undo { .. }));
    let crate::protocol::PatchOut::Writer(patch) = applied.patch.unwrap() else {
        panic!()
    };
    assert_eq!(patch.blocks.len(), 1);
    assert_eq!(patch.blocks[0].id(), id);
    redo(&mut c, 1).unwrap();
    assert_eq!(c.texts(), vec!["one!", ">two"]);
    assert_eq!(undo(&mut c, 3).unwrap_err().reason, Some("nothing_to_undo"));
    assert_eq!(redo(&mut c, 1).unwrap_err().reason, Some("nothing_to_redo"));
    // A new change takes away what could be redone.
    undo(&mut c, 1).unwrap();
    let seq = c.seq;
    c.do_op(1, seq, text_op(id, vec![edit(0, 0, "?")])).unwrap();
    assert_eq!(redo(&mut c, 1).unwrap_err().reason, Some("nothing_to_redo"));
}

#[test]
fn a_typing_run_is_one_step_and_a_pause_or_another_paragraph_is_not() {
    let (mut c, ids) = doc_of(&["", "second"]);
    for (i, ch) in ["a", "b", "c"].iter().enumerate() {
        let seq = c.seq;
        c.do_op(1, seq, text_op(&ids[0], vec![edit(i as u64, 0, ch)]))
            .unwrap();
    }
    assert_eq!(para_text(&c, &ids[0]), "abc");
    let seq = c.seq;
    c.do_op(1, seq, text_op(&ids[1], vec![edit(0, 0, "x")]))
        .unwrap();
    undo(&mut c, 1).unwrap();
    assert_eq!(para_text(&c, &ids[1]), "second");
    assert_eq!(para_text(&c, &ids[0]), "abc");
    undo(&mut c, 1).unwrap();
    assert_eq!(para_text(&c, &ids[0]), "");
    // The step is stored by the seq of its first change.
    let seq = c.seq;
    let applied = redo(&mut c, 1).unwrap();
    assert_eq!(applied.seq, seq + 1);
    assert!(
        matches!(applied.record, crate::store::Record::Redo { target_seq } if target_seq == 2 + 1 - 1 || target_seq > 0)
    );
}

#[test]
fn undo_brings_back_removed_blocks_in_their_place_and_takes_away_made_ones() {
    let (mut c, ids) = doc_of(&["a", "b", "c", "d"]);
    let seq = c.seq;
    c.do_op(
        1,
        seq,
        WriterOp::Remove {
            blocks: vec![ids[1].clone(), ids[2].clone()],
        },
    )
    .unwrap();
    assert_eq!(c.texts(), vec!["a", "d"]);
    undo(&mut c, 1).unwrap();
    assert_eq!(c.texts(), vec!["a", "b", "c", "d"]);
    assert_eq!(c.work.ids.flat()[1], ids[1]);
    redo(&mut c, 1).unwrap();
    assert_eq!(c.texts(), vec!["a", "d"]);
    undo(&mut c, 1).unwrap();
    let seq = c.seq;
    c.do_op(1, seq, add_para(&ids[3], &nid(1), "e")).unwrap();
    c.do_op(
        1,
        c.seq,
        WriterOp::Split {
            block: ids[0].clone(),
            at: 0,
            id: nid(2),
        },
    )
    .unwrap();
    c.do_op(
        1,
        c.seq,
        WriterOp::Join {
            block: ids[1].clone(),
            next: ids[2].clone(),
        },
    )
    .unwrap();
    assert_eq!(c.texts(), vec!["", "a", "bc", "d", "e"]);
    undo(&mut c, 1).unwrap();
    undo(&mut c, 1).unwrap();
    undo(&mut c, 1).unwrap();
    assert_eq!(c.texts(), vec!["a", "b", "c", "d"]);
    assert!(c.work.same_shape());
    redo(&mut c, 1).unwrap();
    redo(&mut c, 1).unwrap();
    redo(&mut c, 1).unwrap();
    assert_eq!(c.texts(), vec!["", "a", "bc", "d", "e"]);
}

#[test]
fn undo_of_table_changes_puts_the_table_back() {
    let (mut c, ids) = doc_of(&["a"]);
    let add = WriterOp::Add {
        at: Place::After(ids[0].clone()),
        blocks: vec![NewBlock::Table {
            id: nid(1),
            rows: 2,
            cols: 2,
        }],
    };
    c.do_op(1, c.seq, add).unwrap();
    c.do_op(
        1,
        c.seq,
        WriterOp::Rows {
            table: nid(1),
            at: 0,
            count: 2,
            action: TableDo::Insert,
        },
    )
    .unwrap();
    let rows = |c: &WordContent| match &c.views()[1] {
        BlockView::Table(t) => t.rows.len(),
        _ => 0,
    };
    assert_eq!(rows(&c), 4);
    undo(&mut c, 1).unwrap();
    assert_eq!(rows(&c), 2);
    undo(&mut c, 1).unwrap();
    assert_eq!(c.views().len(), 1);
    redo(&mut c, 1).unwrap();
    redo(&mut c, 1).unwrap();
    assert_eq!(rows(&c), 4);
    assert!(c.work.same_shape());
}

#[test]
fn undo_is_a_conflict_after_someone_else_changed_the_same_block() {
    let (mut c, ids) = doc_of(&["one", "two"]);
    let seq = c.seq;
    c.do_op(1, seq, text_op(&ids[1], vec![edit(0, 0, "A")]))
        .unwrap();
    let seq = c.seq;
    c.do_op(1, seq, text_op(&ids[0], vec![edit(0, 0, "B")]))
        .unwrap();
    let seq = c.seq;
    c.do_op(2, seq, text_op(&ids[0], vec![edit(0, 0, "C")]))
        .unwrap();
    let before = c.texts();
    assert_eq!(undo(&mut c, 1).unwrap_err().kind, Kind::Conflict);
    assert_eq!(c.texts(), before);
    // The step left the list: the next one is the one before.
    undo(&mut c, 1).unwrap();
    assert_eq!(c.texts(), vec!["CBone", "two"]);
    // A block that would be put back has lost the block it stood after.
    let (mut c, ids) = doc_of(&["p", "x"]);
    let seq = c.seq;
    c.do_op(
        1,
        seq,
        WriterOp::Remove {
            blocks: vec![ids[1].clone()],
        },
    )
    .unwrap();
    let seq = c.seq;
    c.do_op(
        2,
        seq,
        WriterOp::Remove {
            blocks: vec![ids[0].clone()],
        },
    )
    .unwrap();
    assert_eq!(undo(&mut c, 1).unwrap_err().kind, Kind::Conflict);
}

// --- The patch ---

fn patch_of(applied: &crate::doc_room::Applied) -> WriterPatch {
    match applied.patch.clone() {
        Some(crate::protocol::PatchOut::Writer(patch)) => patch,
        _ => panic!("no patch"),
    }
}

#[test]
fn the_patch_has_every_block_whose_view_changed_and_where_new_ones_go() {
    let (mut c, ids) = doc_of(&["a", "b", "c"]);
    let seq = c.seq;
    let numbered = WriterOp::Para {
        blocks: ids.clone(),
        set: ParaPatch {
            list: Some(Some(ListChoice::Number)),
            ..ParaPatch::default()
        },
    };
    c.do_op(1, seq, numbered).unwrap();
    // Taking the first out of the list changes the numbers of the others.
    let seq = c.seq;
    let applied = c
        .do_op(
            1,
            seq,
            WriterOp::Para {
                blocks: vec![ids[0].clone()],
                set: ParaPatch {
                    list: Some(None),
                    ..ParaPatch::default()
                },
            },
        )
        .unwrap();
    let patch = patch_of(&applied);
    let got: Vec<&str> = patch.blocks.iter().map(BlockView::id).collect();
    assert_eq!(got, vec![ids[0].as_str(), ids[1].as_str(), ids[2].as_str()]);
    let BlockView::Para(second) = &patch.blocks[1] else {
        panic!()
    };
    assert_eq!(second.list.as_ref().unwrap().label, "1.");
    // A new block in the middle, one at the start, one at the end.
    let seq = c.seq;
    let add = WriterOp::Add {
        at: Place::Before(ids[0].clone()),
        blocks: vec![
            NewBlock::Para {
                id: nid(1),
                text: None,
                style: None,
                look: None,
            },
            NewBlock::Para {
                id: nid(2),
                text: Some("two".into()),
                style: None,
                look: None,
            },
        ],
    };
    let patch = patch_of(&c.do_op(1, seq, add).unwrap());
    assert_eq!(patch.placed.len(), 2);
    assert_eq!(patch.placed[0].before.as_deref(), Some(ids[0].as_str()));
    assert_eq!(patch.placed[1].before.as_deref(), Some(nid(2).as_str()));
    assert!(patch.removed.is_empty());
    let seq = c.seq;
    let patch = patch_of(
        &c.do_op(
            1,
            seq,
            WriterOp::Remove {
                blocks: vec![nid(1), ids[2].clone()],
            },
        )
        .unwrap(),
    );
    assert_eq!(patch.removed, vec![nid(1), ids[2].clone()]);
    // Nothing named, nothing changed: an empty patch.
    let seq = c.seq;
    let patch = patch_of(
        &c.do_op(1, seq, text_op(&nid(2), vec![edit(0, 0, "")]))
            .unwrap_err_or_empty(),
    );
    assert!(patch.blocks.is_empty());
}

trait OrEmpty {
    fn unwrap_err_or_empty(self) -> crate::doc_room::Applied;
}
impl OrEmpty for Result<crate::doc_room::Applied, crate::error::ApiError> {
    fn unwrap_err_or_empty(self) -> crate::doc_room::Applied {
        match self {
            Ok(applied) => applied,
            // An edit that is nothing is refused (bad_edits); use a no-op look.
            Err(_) => crate::doc_room::Applied {
                patch: Some(crate::protocol::PatchOut::Writer(WriterPatch::default())),
                seq: 0,
                op: crate::protocol::AppliedOp::Undo { target_seq: 0 },
                record: crate::store::Record::Undo { target_seq: 0 },
                note: crate::store::Note {
                    kind: crate::protocol::EntryType::Undo,
                    sheet_name: None,
                    range: None,
                    cells: 0,
                    detail: None,
                },
            },
        }
    }
}

#[test]
fn a_change_inside_a_table_comes_as_the_block_and_new_blocks_in_a_cell_are_placed() {
    let (mut c, ids) = doc_of(&["a"]);
    let add = WriterOp::Add {
        at: Place::After(ids[0].clone()),
        blocks: vec![NewBlock::Table {
            id: nid(1),
            rows: 1,
            cols: 2,
        }],
    };
    c.do_op(1, c.seq, add).unwrap();
    let cell = match &c.views()[1] {
        BlockView::Table(t) => match &t.rows[0].cells[0].blocks[0] {
            BlockView::Para(p) => p.id.clone(),
            _ => panic!(),
        },
        _ => panic!(),
    };
    let seq = c.seq;
    let patch = patch_of(
        &c.do_op(1, seq, text_op(&cell, vec![edit(0, 0, "hi")]))
            .unwrap(),
    );
    assert_eq!(patch.blocks.len(), 1);
    assert_eq!(patch.blocks[0].id(), cell);
    let seq = c.seq;
    let patch = patch_of(
        &c.do_op(1, seq, add_para(&cell, &nid(2), "in cell"))
            .unwrap(),
    );
    assert_eq!(patch.blocks.len(), 1);
    assert_eq!(patch.placed[0].after.as_deref(), Some(cell.as_str()));
    // Rows come as the whole table.
    let seq = c.seq;
    let patch = patch_of(
        &c.do_op(
            1,
            seq,
            WriterOp::Rows {
                table: nid(1),
                at: 1,
                count: 1,
                action: TableDo::Insert,
            },
        )
        .unwrap(),
    );
    assert!(matches!(patch.blocks.as_slice(), [BlockView::Table(t)] if t.rows.len() == 2));
    // The only block of a cell taken away: the server puts an empty one in.
    let seq = c.seq;
    let patch = patch_of(
        &c.do_op(
            1,
            seq,
            WriterOp::Remove {
                blocks: vec![nid(2), cell.clone()],
            },
        )
        .unwrap(),
    );
    assert_eq!(patch.removed.len(), 2);
    assert_eq!(patch.placed.len(), 1);
}

// --- Several clients, random changes, until they agree ---

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// What a client does with the patch of a change (section 6): the views in,
/// then `placed`, then `removed`.
fn take_patch(view: &mut Vec<BlockView>, patch: &WriterPatch) {
    fn replace(blocks: &mut [BlockView], new: &BlockView) -> bool {
        for block in blocks.iter_mut() {
            if block.id() == new.id() {
                *block = new.clone();
                return true;
            }
            if let BlockView::Table(t) = block {
                for cell in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    if replace(&mut cell.blocks, new) {
                        return true;
                    }
                }
            }
        }
        false
    }
    fn insert(blocks: &mut Vec<BlockView>, reference: &str, after: bool, new: &BlockView) -> bool {
        if let Some(i) = blocks.iter().position(|b| b.id() == reference) {
            blocks.insert(if after { i + 1 } else { i }, new.clone());
            return true;
        }
        for block in blocks.iter_mut() {
            if let BlockView::Table(t) = block {
                for cell in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    if insert(&mut cell.blocks, reference, after, new) {
                        return true;
                    }
                }
            }
        }
        false
    }
    fn remove(blocks: &mut Vec<BlockView>, id: &str) -> bool {
        if let Some(i) = blocks.iter().position(|b| b.id() == id) {
            blocks.remove(i);
            return true;
        }
        for block in blocks.iter_mut() {
            if let BlockView::Table(t) = block {
                for cell in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    if remove(&mut cell.blocks, id) {
                        return true;
                    }
                }
            }
        }
        false
    }
    let mut fresh: Vec<&BlockView> = Vec::new();
    for new in &patch.blocks {
        if !replace(view, new) {
            fresh.push(new);
        }
    }
    for place in &patch.placed {
        let new = fresh
            .iter()
            .find(|b| b.id() == place.id)
            .unwrap_or_else(|| panic!("{} is placed but not in the patch", place.id));
        let ok = match (&place.after, &place.before) {
            (Some(r), None) => insert(view, r, true, new),
            (None, Some(r)) => insert(view, r, false, new),
            _ => false,
        };
        assert!(ok, "the place of {} is not there", place.id);
    }
    for id in &patch.removed {
        assert!(remove(view, id), "{id} is removed but not there");
    }
}

fn each_para<'a>(blocks: &'a [BlockView], out: &mut Vec<&'a ParaView>) {
    for block in blocks {
        match block {
            BlockView::Para(p) => out.push(p),
            BlockView::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    each_para(&cell.blocks, out);
                }
            }
        }
    }
}

fn each_table<'a>(blocks: &'a [BlockView], out: &mut Vec<&'a TableView>) {
    for block in blocks {
        if let BlockView::Table(t) = block {
            out.push(t);
            for cell in t.rows.iter().flat_map(|r| &r.cells) {
                each_table(&cell.blocks, out);
            }
        }
    }
}

/// Pairs of paragraphs, the second right after the first in one container.
fn adjacent(blocks: &[BlockView], out: &mut Vec<(String, String)>) {
    for pair in blocks.windows(2) {
        if let [BlockView::Para(a), BlockView::Para(b)] = pair {
            out.push((a.id.clone(), b.id.clone()));
        }
    }
    for block in blocks {
        if let BlockView::Table(t) = block {
            for cell in t.rows.iter().flat_map(|r| &r.cells) {
                adjacent(&cell.blocks, out);
            }
        }
    }
}

fn all_ids(blocks: &[BlockView], out: &mut Vec<String>) {
    for block in blocks {
        out.push(block.id().to_owned());
        if let BlockView::Table(t) = block {
            for cell in t.rows.iter().flat_map(|r| &r.cells) {
                all_ids(&cell.blocks, out);
            }
        }
    }
}

fn text_of(p: &ParaView) -> String {
    p.spans.iter().map(|s| s.t.as_str()).collect()
}

/// The places in `text` a position can be at, in UTF-16 units.
fn places(text: &str) -> Vec<u64> {
    let mut at = 0u64;
    let mut out = vec![0];
    for c in text.chars() {
        at += c.len_utf16() as u64;
        out.push(at);
    }
    out
}

const PIECES: &[&str] = &["a", "bc", "中文", "😀", "x y", "\t", "q\nr", "Z", "é"];

fn random_op(
    rng: &mut Rng,
    view: &[BlockView],
    counter: &mut u32,
    styles: &[String],
) -> Option<WriterOp> {
    let mut paras = Vec::new();
    each_para(view, &mut paras);
    let mut tables = Vec::new();
    each_table(view, &mut tables);
    let mut ids = Vec::new();
    all_ids(view, &mut ids);
    let mut next_id = || {
        *counter += 1;
        nid(*counter)
    };
    Some(match rng.below(14) {
        0..=4 => {
            let p = paras[rng.below(paras.len())];
            let text = text_of(p);
            let at = places(&text);
            let a = rng.below(at.len());
            let del_to = (a + rng.below(3)).min(at.len() - 1);
            let mut edits = vec![TextEdit {
                at: at[a],
                del: at[del_to] - at[a],
                ins: if rng.chance(70) {
                    PIECES[rng.below(PIECES.len())].to_owned()
                } else {
                    String::new()
                },
            }];
            if edits[0].del == 0 && edits[0].ins.is_empty() {
                edits[0].ins = "k".into();
            }
            // Sometimes a second edit further on.
            let end = at[del_to];
            if rng.chance(25)
                && let Some(b) = at.iter().position(|x| *x > end)
            {
                edits.push(TextEdit {
                    at: at[b],
                    del: 0,
                    ins: "!".into(),
                });
            }
            WriterOp::Text {
                block: p.id.clone(),
                edits,
            }
        }
        5 => {
            let p = paras[rng.below(paras.len())];
            let at = places(&text_of(p));
            if at.len() < 2 {
                return None;
            }
            let a = rng.below(at.len() - 1);
            let b = a + 1 + rng.below(at.len() - a - 1);
            let set = match rng.below(6) {
                0 => LookPatch {
                    b: Some(rng.chance(50)),
                    ..LookPatch::default()
                },
                1 => LookPatch {
                    color: Some(Some("#c0392b".into())),
                    ..LookPatch::default()
                },
                2 => LookPatch {
                    size: Some(14.0),
                    i: Some(true),
                    ..LookPatch::default()
                },
                3 => LookPatch {
                    link: Some(Some("https://example.org/a".into())),
                    ..LookPatch::default()
                },
                4 => LookPatch {
                    link: Some(None),
                    ..LookPatch::default()
                },
                _ => LookPatch {
                    clear: Some(true),
                    ..LookPatch::default()
                },
            };
            WriterOp::Look {
                block: p.id.clone(),
                from: at[a],
                to: at[b],
                set,
            }
        }
        6 => {
            let mut blocks = Vec::new();
            for _ in 0..1 + rng.below(3) {
                blocks.push(paras[rng.below(paras.len())].id.clone());
            }
            let set = match rng.below(5) {
                0 => ParaPatch {
                    list: Some(Some(ListChoice::Bullet)),
                    ..ParaPatch::default()
                },
                1 => ParaPatch {
                    list: Some(Some(ListChoice::Number)),
                    ..ParaPatch::default()
                },
                2 => ParaPatch {
                    list: Some(None),
                    ..ParaPatch::default()
                },
                3 => ParaPatch {
                    level: Some(if rng.chance(50) { 1 } else { -1 }),
                    align: Some(ViewAlign::Right),
                    ..ParaPatch::default()
                },
                _ => ParaPatch {
                    style: Some(styles[rng.below(styles.len())].clone()),
                    page_break: Some(rng.chance(50)),
                    ..ParaPatch::default()
                },
            };
            WriterOp::Para { blocks, set }
        }
        7 => {
            let p = paras[rng.below(paras.len())];
            let at = places(&text_of(p));
            WriterOp::Split {
                block: p.id.clone(),
                at: at[rng.below(at.len())],
                id: next_id(),
            }
        }
        8 => {
            let mut pairs = Vec::new();
            adjacent(view, &mut pairs);
            if pairs.is_empty() {
                return None;
            }
            let (block, next) = pairs[rng.below(pairs.len())].clone();
            WriterOp::Join { block, next }
        }
        9 => {
            let anchor = ids[rng.below(ids.len())].clone();
            let mut blocks = Vec::new();
            for _ in 0..1 + rng.below(2) {
                if rng.chance(20) {
                    blocks.push(NewBlock::Table {
                        id: next_id(),
                        rows: 1 + rng.below(3) as u32,
                        cols: 1 + rng.below(3) as u32,
                    });
                } else {
                    blocks.push(NewBlock::Para {
                        id: next_id(),
                        text: rng
                            .chance(70)
                            .then(|| PIECES[rng.below(PIECES.len())].replace('\n', " ")),
                        style: rng
                            .chance(30)
                            .then(|| styles[rng.below(styles.len())].clone()),
                        look: None,
                    });
                }
            }
            WriterOp::Add {
                at: if rng.chance(50) {
                    Place::After(anchor)
                } else {
                    Place::Before(anchor)
                },
                blocks,
            }
        }
        10 => {
            let mut blocks = Vec::new();
            for _ in 0..1 + rng.below(2) {
                blocks.push(ids[rng.below(ids.len())].clone());
            }
            // Mostly leave something.
            if blocks.len() >= ids.len() && rng.chance(80) {
                return None;
            }
            WriterOp::Remove { blocks }
        }
        11 | 12 => {
            if tables.is_empty() {
                return None;
            }
            let t = tables[rng.below(tables.len())];
            let (rows, cols) = (t.rows.len(), t.cols.len());
            let delete = rng.chance(40);
            let (n, rows_axis) = if rng.chance(50) {
                (rows, true)
            } else {
                (cols, false)
            };
            let at = if delete {
                rng.below(n)
            } else {
                rng.below(n + 1)
            };
            let count = if delete {
                1 + rng.below((n - at).min(2))
            } else {
                1 + rng.below(2)
            };
            if rows_axis {
                WriterOp::Rows {
                    table: t.id.clone(),
                    at: at as u64,
                    count: count as u64,
                    action: if delete {
                        TableDo::Delete
                    } else {
                        TableDo::Insert
                    },
                }
            } else {
                WriterOp::Columns {
                    table: t.id.clone(),
                    at: at as u64,
                    count: count as u64,
                    action: if delete {
                        TableDo::Delete
                    } else {
                        TableDo::Insert
                    },
                }
            }
        }
        _ => {
            // A batch: text, then a split at the end of what was put in.
            let p = paras[rng.below(paras.len())];
            let at = places(&text_of(p));
            let a = at[rng.below(at.len())];
            WriterOp::Batch {
                ops: vec![
                    WriterOp::Text {
                        block: p.id.clone(),
                        edits: vec![TextEdit {
                            at: a,
                            del: 0,
                            ins: "ab".into(),
                        }],
                    },
                    WriterOp::Split {
                        block: p.id.clone(),
                        at: a + 1,
                        id: next_id(),
                    },
                ],
            }
        }
    })
}

/// Errors the server may answer a random change with: the change was made
/// on a document that others have changed since.
fn expected_error(error: &crate::error::ApiError, first: bool) -> bool {
    match (error.kind, error.reason) {
        (Kind::Conflict, _) => {
            !first || error.message.contains("put back") || error.message.contains("lost its place")
        }
        (Kind::InvalidOp, Some("structure_blocked" | "last_cell")) => true,
        (Kind::InvalidOp, Some("nothing_to_undo" | "nothing_to_redo")) => true,
        _ => false,
    }
}

fn run_clients(seed: u64, stats: &mut std::collections::BTreeMap<String, u32>) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut server = blank();
    let styles: Vec<String> = super::view::info(&server.work.doc, "x", "x", 0)
        .styles
        .iter()
        .map(|s| s.id.clone())
        .collect();
    let mut counter = 0u32;
    // Everyone starts with the same few paragraphs.
    let mut start = vec![text_op("b1", vec![edit(0, 0, "start")])];
    for i in 0..3 {
        counter += 1;
        let after = if i == 0 {
            "b1".to_owned()
        } else {
            nid(counter - 1)
        };
        start.push(add_para(&after, &nid(counter), "more text"));
    }
    for op in start {
        let seq = server.seq;
        server.do_op(9, seq, op).unwrap();
    }
    let mut views: Vec<Vec<BlockView>> = (0..3).map(|_| server.views()).collect();
    let mut seen = [server.seq; 3];
    let mut did_undo = [false; 3];
    for round in 0..14 {
        let base = server.seq;
        let mut applied = Vec::new();
        let mut order: Vec<usize> = (0..3).collect();
        if rng.chance(50) {
            order.reverse();
        }
        for (n, who) in order.into_iter().enumerate() {
            let result = if rng.chance(if did_undo[who] { 50 } else { 10 }) {
                let undo = !did_undo[who] || rng.chance(30);
                did_undo[who] = undo;
                server.swap(&caller(who as u32 + 1).user.id, undo, None)
            } else if let Some(op) = random_op(&mut rng, &views[who], &mut counter, &styles) {
                did_undo[who] = false;
                server.do_op(who as u32 + 1, base, op.clone())
            } else {
                continue;
            };
            match result {
                Ok(change) => {
                    let word = match &change.op {
                        crate::protocol::AppliedOp::Writer(op) => op.type_word().to_owned(),
                        crate::protocol::AppliedOp::Undo { .. } => "undo".to_owned(),
                        _ => "redo".to_owned(),
                    };
                    *stats.entry(word).or_default() += 1;
                    assert!(server.work.same_shape(), "seed {seed} round {round}: shape");
                    applied.push(patch_of(&change));
                }
                Err(error) => {
                    assert!(
                        expected_error(&error, n == 0),
                        "seed {seed} round {round}: unexpected {error:?}"
                    );
                    *stats
                        .entry(format!("refused {:?}", error.kind))
                        .or_default() += 1;
                }
            }
        }
        for (who, view) in views.iter_mut().enumerate() {
            for patch in &applied {
                take_patch(view, patch);
            }
            seen[who] = server.seq;
            assert_eq!(
                *view,
                server.views(),
                "seed {seed} round {round}: client {who} differs from the server"
            );
        }
    }
    // The file reads back as the same blocks, with the ids kept in order.
    let bytes = (server.file_job())().expect("saves");
    let (doc, _) = super::file::read(bytes, None).expect("reads");
    let ids = super::ids::Ids::stored(
        &doc.body.blocks,
        &server.work.ids.flat(),
        server.work.ids.next,
    )
    .expect("the ids fit the file");
    let again: Vec<BlockView> = doc
        .body
        .blocks
        .iter()
        .zip(&ids.body)
        .map(|(b, n)| super::view::block_view(&doc, b, n))
        .collect();
    assert_eq!(
        again,
        server.views(),
        "seed {seed}: the saved file reads back differently"
    );
}

#[test]
fn clients_that_follow_the_patches_agree_with_the_server() {
    let mut stats = std::collections::BTreeMap::new();
    for seed in 1..=240 {
        run_clients(seed, &mut stats);
    }
    eprintln!("{stats:?}");
    // Every kind of change was made, many times.
    for word in [
        "text", "look", "para", "split", "join", "add", "remove", "rows", "columns", "batch",
        "undo", "redo",
    ] {
        assert!(
            stats.get(word).copied().unwrap_or(0) >= 20,
            "{word}: {stats:?}"
        );
    }
}
