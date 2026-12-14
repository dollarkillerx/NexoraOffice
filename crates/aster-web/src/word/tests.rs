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
    pub(crate) fn do_op(&mut self, who: u32, base: u64, op: WriterOp) -> Result<crate::doc_room::Applied, crate::error::ApiError> {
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
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "a中😀b")])).unwrap();
    assert_eq!(c.texts(), vec!["a中😀b"]);
    // 😀 is two units: position 4 is after it, 3 is inside it.
    let inside = c.do_op(1, 1, text_op("b1", vec![edit(3, 0, "x")])).unwrap_err();
    assert_eq!(inside.reason, Some("out_of_range"));
    c.do_op(1, 1, text_op("b1", vec![edit(4, 0, "x")])).unwrap();
    c.do_op(1, 2, text_op("b1", vec![edit(2, 2, "")])).unwrap();
    assert_eq!(c.texts(), vec!["a中xb"]);
    let past = c.do_op(1, 3, text_op("b1", vec![edit(5, 0, "x")])).unwrap_err();
    assert_eq!(past.reason, Some("out_of_range"));
}

#[test]
fn tabs_and_line_breaks_count_one_unit_each() {
    let mut c = blank();
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "a\tb\nc")])).unwrap();
    assert_eq!(c.texts(), vec!["a\tb\nc"]);
    c.do_op(1, 1, text_op("b1", vec![edit(2, 2, "")])).unwrap();
    assert_eq!(c.texts(), vec!["a\tc"]);
    let bad = c.do_op(1, 2, text_op("b1", vec![edit(0, 0, "a\rb")])).unwrap_err();
    assert_eq!(bad.reason, Some("bad_text"));
    let bad = c.do_op(1, 2, text_op("b1", vec![edit(0, 0, "a\u{FFFC}")])).unwrap_err();
    assert_eq!(bad.reason, Some("bad_text"));
}

#[test]
fn add_split_join_and_remove_keep_ids_and_blocks_in_step() {
    let mut c = blank();
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "hello world")])).unwrap();
    c.do_op(1, 1, WriterOp::Split { block: "b1".into(), at: 5, id: nid(1) }).unwrap();
    assert_eq!(c.texts(), vec!["hello", " world"]);
    assert_eq!(c.work.ids.flat(), vec!["b1".to_owned(), nid(1)]);
    c.do_op(1, 2, add_para(&nid(1), &nid(2), "third")).unwrap();
    assert_eq!(c.texts(), vec!["hello", " world", "third"]);
    c.do_op(1, 3, WriterOp::Join { block: "b1".into(), next: nid(1) }).unwrap();
    assert_eq!(c.texts(), vec!["hello world", "third"]);
    c.do_op(1, 4, WriterOp::Remove { blocks: vec!["b1".into(), nid(2)] }).unwrap();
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
    let bad = c.do_op(1, 0, WriterOp::Split { block: "b1".into(), at: 0, id: "b99".into() });
    assert_eq!(bad.unwrap_err().reason, Some("bad_id"));
    let bad = c.do_op(1, 0, add_para("b1", "nshort", ""));
    assert_eq!(bad.unwrap_err().reason, Some("bad_id"));
    let taken = c.do_op(1, 0, WriterOp::Split { block: "b1".into(), at: 0, id: nid(1) });
    assert!(taken.is_ok());
    let again = c.do_op(1, 1, WriterOp::Split { block: "b1".into(), at: 0, id: nid(1) });
    assert_eq!(again.unwrap_err().reason, Some("id_taken"));
}

#[test]
fn a_missing_block_is_a_conflict_but_para_and_remove_leave_it_out() {
    let mut c = blank();
    let gone = c.do_op(1, 0, text_op("nNoSuchBlock0001", vec![edit(0, 0, "x")]));
    assert_eq!(gone.unwrap_err().kind, Kind::Conflict);
    let para = WriterOp::Para {
        blocks: vec!["nNoSuchBlock0001".into(), "b1".into()],
        set: ParaPatch { align: Some(ViewAlign::Center), ..ParaPatch::default() },
    };
    c.do_op(1, 0, para).unwrap();
    match &c.views()[0] {
        BlockView::Para(p) => assert_eq!(p.align, Some(ViewAlign::Center)),
        _ => panic!(),
    }
    c.do_op(1, 1, WriterOp::Remove { blocks: vec!["nNoSuchBlock0001".into()] }).unwrap();
}

#[test]
fn look_sets_spans_and_an_empty_set_is_a_params_error() {
    let mut c = blank();
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "bold plain")])).unwrap();
    let set = LookPatch { b: Some(true), ..LookPatch::default() };
    c.do_op(1, 1, WriterOp::Look { block: "b1".into(), from: 0, to: 4, set }).unwrap();
    match &c.views()[0] {
        BlockView::Para(p) => {
            assert_eq!(p.spans.len(), 2);
            assert_eq!(p.spans[0].t, "bold");
            assert_eq!(p.spans[0].look.b, Some(true));
            assert_eq!(p.spans[1].look.b, None);
        }
        _ => panic!(),
    }
    let empty = c.do_op(1, 2, WriterOp::Look { block: "b1".into(), from: 0, to: 4, set: LookPatch::default() });
    assert_eq!(empty.unwrap_err().kind, Kind::InvalidParams);
    let link = LookPatch { link: Some(Some("javascript:alert(1)".into())), ..LookPatch::default() };
    let bad = c.do_op(1, 2, WriterOp::Look { block: "b1".into(), from: 0, to: 4, set: link });
    assert_eq!(bad.unwrap_err().reason, Some("bad_link"));
    let link = LookPatch { link: Some(Some("https://example.org/".into())), ..LookPatch::default() };
    c.do_op(1, 2, WriterOp::Look { block: "b1".into(), from: 0, to: 4, set: link }).unwrap();
    match &c.views()[0] {
        BlockView::Para(p) => assert_eq!(p.spans[0].link.as_deref(), Some("https://example.org/")),
        _ => panic!(),
    }
}

#[test]
fn text_typed_at_the_end_of_a_link_is_not_part_of_it() {
    let mut c = blank();
    c.do_op(1, 0, text_op("b1", vec![edit(0, 0, "link tail")])).unwrap();
    let link = LookPatch { link: Some(Some("https://example.org/".into())), ..LookPatch::default() };
    c.do_op(1, 1, WriterOp::Look { block: "b1".into(), from: 0, to: 4, set: link }).unwrap();
    // Inside the link: part of it. At its end: not. In front of it: not.
    c.do_op(1, 2, text_op("b1", vec![edit(2, 0, "X")])).unwrap();
    c.do_op(1, 3, text_op("b1", vec![edit(5, 0, "Y")])).unwrap();
    c.do_op(1, 4, text_op("b1", vec![edit(0, 0, "Z")])).unwrap();
    match &c.views()[0] {
        BlockView::Para(p) => {
            let linked: String = p.spans.iter().filter(|s| s.link.is_some()).map(|s| s.t.as_str()).collect();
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
            WriterOp::Split { block: "b1".into(), at: 3, id: nid(1) },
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
    let nested = WriterOp::Batch { ops: vec![WriterOp::Batch { ops: vec![] }] };
    assert_eq!(c.do_op(1, 1, nested).unwrap_err().kind, Kind::InvalidParams);
}

#[test]
fn a_new_table_has_ids_in_every_cell_and_rows_and_columns_change_it() {
    let mut c = blank();
    let add = WriterOp::Add {
        at: Place::After("b1".into()),
        blocks: vec![NewBlock::Table { id: nid(1), rows: 2, cols: 3 }],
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
    c.do_op(1, 1, WriterOp::Rows { table: nid(1), at: 1, count: 2, action: TableDo::Insert }).unwrap();
    assert_eq!(rows(&c), (4, 3));
    c.do_op(1, 2, WriterOp::Columns { table: nid(1), at: 3, count: 1, action: TableDo::Insert }).unwrap();
    assert_eq!(rows(&c), (4, 4));
    c.do_op(1, 3, WriterOp::Columns { table: nid(1), at: 0, count: 1, action: TableDo::Delete }).unwrap();
    c.do_op(1, 4, WriterOp::Rows { table: nid(1), at: 0, count: 3, action: TableDo::Delete }).unwrap();
    assert_eq!(rows(&c), (1, 3));
    assert!(c.work.same_shape());
    let last = c.do_op(1, 5, WriterOp::Rows { table: nid(1), at: 0, count: 1, action: TableDo::Delete });
    assert_eq!(last.unwrap_err().reason, Some("last_cell"));
    let last = c.do_op(1, 5, WriterOp::Columns { table: nid(1), at: 0, count: 3, action: TableDo::Delete });
    assert_eq!(last.unwrap_err().reason, Some("last_cell"));
    let range = c.do_op(1, 5, WriterOp::Rows { table: nid(1), at: 2, count: 1, action: TableDo::Insert });
    assert_eq!(range.unwrap_err().reason, Some("out_of_range"));
    let wrong = c.do_op(1, 5, WriterOp::Rows { table: "b1".into(), at: 0, count: 1, action: TableDo::Insert });
    assert_eq!(wrong.unwrap_err().reason, Some("wrong_block"));
}
