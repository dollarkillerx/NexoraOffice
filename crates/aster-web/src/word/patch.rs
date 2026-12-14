//! The patch an applied change carries: every block whose view changed.
//!
//! It is made by comparing the document before and after, block by block
//! (blocks the change did not touch are the same `Arc` and cost nothing), so
//! a block that only its list number changed in is in it, though the change
//! did not name it.

use std::collections::{HashMap, HashSet};

use aster_writer::{Block, Document, Table};

use super::apply::Work;
use super::ids::{Id, IdNode};
use super::view::{block_view, para_view, table_view};
use super::wire::{BlockView, Placed, WriterPatch};

struct Out<'a> {
    before: &'a Document,
    after: &'a Document,
    whole: &'a HashSet<Id>,
    patch: WriterPatch,
}

/// Whether two tables have the same grid, row heights and cell properties
/// (everything but what is in the cells).
fn same_skeleton(a: &Table, b: &Table, a_nodes: &[Vec<Vec<IdNode>>], b_nodes: &[Vec<Vec<IdNode>>]) -> bool {
    a.columns == b.columns
        && a.rows.len() == b.rows.len()
        && a_nodes.len() == b_nodes.len()
        && a.rows.iter().zip(&b.rows).zip(a_nodes.iter().zip(b_nodes)).all(
            |((ra, rb), (na, nb))| {
                ra.height == rb.height
                    && ra.cells.len() == rb.cells.len()
                    && na.len() == nb.len()
                    && ra.cells.iter().zip(&rb.cells).zip(na.iter().zip(nb)).all(
                        |((ca, cb), (xa, xb))| {
                            ca.span == cb.span
                                && ca.merge == cb.merge
                                && ca.borders == cb.borders
                                && ca.shading == cb.shading
                                && ca.align == cb.align
                                && xa.len() >= 1
                                && xb.len() >= 1
                        },
                    )
            },
        )
}

impl Out<'_> {
    fn container(
        &mut self,
        before_blocks: &[Block],
        before_nodes: &[IdNode],
        after_blocks: &[Block],
        after_nodes: &[IdNode],
    ) {
        let index: HashMap<&str, usize> = before_nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (&**n.id(), i))
            .collect();
        let mut present = HashSet::new();
        // Which of the blocks after are new.
        let mut fresh = vec![false; after_blocks.len()];
        for (i, (block, node)) in after_blocks.iter().zip(after_nodes).enumerate() {
            let id = node.id();
            present.insert(&**id);
            let Some(&j) = index.get(&**id) else {
                fresh[i] = true;
                self.patch
                    .blocks
                    .push(block_view(self.after, block, node));
                continue;
            };
            let was = &before_blocks[j];
            if was.is(block) {
                continue;
            }
            match (was, block, &before_nodes[j], node) {
                (Block::Paragraph(a), Block::Paragraph(b), _, _) => {
                    let (va, vb) = (
                        para_view(self.before, a, id),
                        para_view(self.after, b, id),
                    );
                    if va != vb {
                        self.patch.blocks.push(BlockView::Para(vb));
                    }
                }
                (
                    Block::Table(a),
                    Block::Table(b),
                    IdNode::Table(_, an),
                    IdNode::Table(_, bn),
                ) => {
                    if self.whole.contains(id) || !same_skeleton(a, b, an, bn) {
                        self.patch
                            .blocks
                            .push(BlockView::Table(table_view(self.after, b, node)));
                    } else {
                        for (((ra, rb), na), nb) in
                            a.rows.iter().zip(&b.rows).zip(an).zip(bn)
                        {
                            for (((ca, cb), xa), xb) in
                                ra.cells.iter().zip(&rb.cells).zip(na).zip(nb)
                            {
                                self.container(&ca.blocks, xa, &cb.blocks, xb);
                            }
                        }
                    }
                }
                _ => {
                    self.patch
                        .blocks
                        .push(block_view(self.after, block, node));
                }
            }
        }
        // Where the new blocks go.
        let mut i = 0;
        while i < after_blocks.len() {
            if !fresh[i] {
                i += 1;
                continue;
            }
            let start = i;
            while i < after_blocks.len() && fresh[i] {
                i += 1;
            }
            let end = i; // exclusive
            let id_at = |k: usize| after_nodes[k].id().to_string();
            if start > 0 {
                for k in start..end {
                    self.patch.placed.push(Placed {
                        id: id_at(k),
                        after: Some(id_at(k - 1)),
                        before: None,
                    });
                }
            } else if end < after_blocks.len() {
                for k in (start..end).rev() {
                    self.patch.placed.push(Placed {
                        id: id_at(k),
                        after: None,
                        before: Some(id_at(k + 1)),
                    });
                }
            } else if let Some(anchor) = before_nodes.last() {
                // Everything here is new: it goes after what was here,
                // which is taken away afterwards.
                for k in start..end {
                    let after = if k == start {
                        anchor.id().to_string()
                    } else {
                        id_at(k - 1)
                    };
                    self.patch.placed.push(Placed {
                        id: id_at(k),
                        after: Some(after),
                        before: None,
                    });
                }
            }
        }
        for node in before_nodes {
            if !present.contains(&**node.id()) {
                self.patch.removed.push(node.id().to_string());
            }
        }
    }
}

/// What changed between `before` and `after`. Tables in `whole` are sent
/// whole.
pub fn diff(before: &Work, after: &Work, whole: &HashSet<Id>) -> WriterPatch {
    let mut out = Out {
        before: &before.doc,
        after: &after.doc,
        whole,
        patch: WriterPatch::default(),
    };
    out.container(
        &before.doc.body.blocks,
        &before.ids.body,
        &after.doc.body.blocks,
        &after.ids.body,
    );
    out.patch
}
