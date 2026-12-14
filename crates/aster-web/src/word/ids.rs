//! The ids of a document's blocks: a tree beside the block tree, changed
//! together with it.
//!
//! Every paragraph and every table has an id, a table's cells' blocks too.
//! The tree has the shape of the blocks: a table node holds, for each row,
//! for each cell, the nodes of the blocks in that cell. Ids are kept with
//! each stored version as a flat list in document order (a table, then its
//! rows, cells and blocks, depth first), and the number the next id comes
//! from.

use std::collections::HashSet;
use std::sync::Arc;

use aster_writer::Block;

pub type Id = Arc<str>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdNode {
    Para(Id),
    /// The table's id and, per row, per cell, the ids of the blocks in it.
    Table(Id, Vec<Vec<Vec<IdNode>>>),
}

impl IdNode {
    pub fn id(&self) -> &Id {
        match self {
            IdNode::Para(id) | IdNode::Table(id, _) => id,
        }
    }

    /// Every id in the node, the node's own first, in document order.
    pub fn each(&self, f: &mut dyn FnMut(&Id)) {
        match self {
            IdNode::Para(id) => f(id),
            IdNode::Table(id, rows) => {
                f(id);
                for node in rows.iter().flatten().flatten() {
                    node.each(f);
                }
            }
        }
    }

    pub fn ids(&self) -> Vec<Id> {
        let mut out = Vec::new();
        self.each(&mut |id| out.push(id.clone()));
        out
    }

    pub fn find(&self, wanted: &str) -> bool {
        let mut found = false;
        self.each(&mut |id| found |= &**id == wanted);
        found
    }
}

/// The ids of the blocks of a body, and the number to make the next from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ids {
    pub body: Vec<IdNode>,
    pub next: u32,
}

/// The node tree for `blocks`, ids made by counting from `next`.
fn counting(blocks: &[Block], next: &mut u32) -> Vec<IdNode> {
    blocks
        .iter()
        .map(|block| {
            let id: Id = Arc::from(format!("b{next}"));
            *next += 1;
            match block {
                Block::Paragraph(_) => IdNode::Para(id),
                Block::Table(table) => IdNode::Table(
                    id,
                    table
                        .rows
                        .iter()
                        .map(|row| {
                            row.cells
                                .iter()
                                .map(|cell| counting(&cell.blocks, next))
                                .collect()
                        })
                        .collect(),
                ),
            }
        })
        .collect()
}

/// A node tree from the flat list, taking ids as they come. `None` when the
/// list runs out.
fn build(blocks: &[Block], list: &mut std::slice::Iter<'_, String>) -> Option<Vec<IdNode>> {
    let mut out = Vec::with_capacity(blocks.len());
    for block in blocks {
        let id: Id = Arc::from(list.next()?.as_str());
        out.push(match block {
            Block::Paragraph(_) => IdNode::Para(id),
            Block::Table(table) => {
                let mut rows = Vec::with_capacity(table.rows.len());
                for row in &table.rows {
                    let mut cells = Vec::with_capacity(row.cells.len());
                    for cell in &row.cells {
                        cells.push(build(&cell.blocks, list)?);
                    }
                    rows.push(cells);
                }
                IdNode::Table(id, rows)
            }
        });
    }
    Some(out)
}

/// Whether the nodes have exactly the shape of the blocks.
fn same_shape(blocks: &[Block], nodes: &[IdNode]) -> bool {
    blocks.len() == nodes.len()
        && blocks.iter().zip(nodes).all(|pair| match pair {
            (Block::Paragraph(_), IdNode::Para(_)) => true,
            (Block::Table(table), IdNode::Table(_, rows)) => {
                table.rows.len() == rows.len()
                    && table.rows.iter().zip(rows).all(|(row, cells)| {
                        row.cells.len() == cells.len()
                            && row
                                .cells
                                .iter()
                                .zip(cells)
                                .all(|(cell, nodes)| same_shape(&cell.blocks, nodes))
                    })
            }
            _ => false,
        })
}

impl Ids {
    /// A file's blocks numbered in document order: `b1`, `b2`, ...
    pub fn counted(blocks: &[Block]) -> Self {
        let mut next = 1;
        let body = counting(blocks, &mut next);
        Self { body, next }
    }

    /// The ids a version stored, for the blocks of the file it holds.
    pub fn stored(blocks: &[Block], list: &[String], next: u32) -> Option<Self> {
        let mut iter = list.iter();
        let body = build(blocks, &mut iter)?;
        (iter.next().is_none()).then_some(Self { body, next })
    }

    /// The ids in document order, for storing.
    pub fn flat(&self) -> Vec<String> {
        let mut out = Vec::new();
        for node in &self.body {
            node.each(&mut |id| out.push(id.to_string()));
        }
        out
    }

    pub fn matches(&self, blocks: &[Block]) -> bool {
        same_shape(blocks, &self.body)
    }

    /// Every id, in document order.
    pub fn all(&self) -> Vec<Id> {
        let mut out = Vec::new();
        for node in &self.body {
            node.each(&mut |id| out.push(id.clone()));
        }
        out
    }

    pub fn set(&self) -> HashSet<Id> {
        self.all().into_iter().collect()
    }

    /// A new id for a block the server makes.
    pub fn make(&mut self) -> Id {
        let id: Id = Arc::from(format!("b{}", self.next));
        self.next += 1;
        id
    }

    /// The steps (as `aster_writer::Path` has them) of the block with `id`.
    pub fn find(&self, id: &str) -> Option<Vec<u32>> {
        fn go(nodes: &[IdNode], id: &str, steps: &mut Vec<u32>) -> bool {
            for (index, node) in nodes.iter().enumerate() {
                steps.push(index as u32);
                if &**node.id() == id {
                    return true;
                }
                if let IdNode::Table(_, rows) = node {
                    for (r, row) in rows.iter().enumerate() {
                        for (c, cell) in row.iter().enumerate() {
                            steps.extend([r as u32, c as u32]);
                            if go(cell, id, steps) {
                                return true;
                            }
                            steps.truncate(steps.len() - 2);
                        }
                    }
                }
                steps.pop();
            }
            false
        }
        let mut steps = Vec::new();
        go(&self.body, id, &mut steps).then_some(steps)
    }

    /// The node at `steps`.
    pub fn node(&self, steps: &[u32]) -> Option<&IdNode> {
        let (first, mut rest) = steps.split_first()?;
        let mut node = self.body.get(*first as usize)?;
        while !rest.is_empty() {
            let [r, c, k, tail @ ..] = rest else {
                return None;
            };
            let IdNode::Table(_, rows) = node else {
                return None;
            };
            node = rows.get(*r as usize)?.get(*c as usize)?.get(*k as usize)?;
            rest = tail;
        }
        Some(node)
    }

    /// The id of the top-level block that has `id` in it (or is it).
    pub fn top_of(&self, id: &str) -> Option<&Id> {
        self.body.iter().find(|node| node.find(id)).map(IdNode::id)
    }
}

/// The nodes and blocks of the container a block with `steps` is in, to
/// change together: the body, or a cell. `with` is given the blocks and the
/// nodes and the index of the block in them.
/// What `with_container` calls: the blocks, their id nodes and an index.
pub type ContainerFn<'a, R> = dyn FnMut(&mut Vec<Block>, &mut Vec<IdNode>, usize) -> R + 'a;

/// The container at the end of `steps`.
pub fn with_container<R>(
    blocks: &mut Vec<Block>,
    nodes: &mut Vec<IdNode>,
    steps: &[u32],
    f: &mut ContainerFn<'_, R>,
) -> Option<R> {
    match steps {
        [] => None,
        [index] => Some(f(blocks, nodes, *index as usize)),
        [b, r, c, rest @ ..] => {
            let (b, r, c) = (*b as usize, *r as usize, *c as usize);
            let Some(Block::Table(table)) = blocks.get_mut(b) else {
                return None;
            };
            let IdNode::Table(_, rows) = nodes.get_mut(b)? else {
                return None;
            };
            let table = Arc::make_mut(table);
            let cell = table.rows.get_mut(r)?.cells.get_mut(c)?;
            let cell_nodes = rows.get_mut(r)?.get_mut(c)?;
            with_container(&mut cell.blocks, cell_nodes, rest, f)
        }
        _ => None,
    }
}

/// The node list that holds the block at `steps` and its index in it.
pub fn nodes_at<'a>(
    nodes: &'a mut Vec<IdNode>,
    steps: &[u32],
) -> Option<(&'a mut Vec<IdNode>, usize)> {
    match steps {
        [] => None,
        [index] => Some((nodes, *index as usize)),
        [b, r, c, rest @ ..] => {
            let IdNode::Table(_, rows) = nodes.get_mut(*b as usize)? else {
                return None;
            };
            nodes_at(rows.get_mut(*r as usize)?.get_mut(*c as usize)?, rest)
        }
        _ => None,
    }
}

impl Ids {
    /// Put `node` in the place `steps` names (the blocks are changed by the
    /// caller).
    pub fn insert_at(&mut self, steps: &[u32], node: IdNode) -> bool {
        match nodes_at(&mut self.body, steps) {
            Some((list, index)) if index <= list.len() => {
                list.insert(index, node);
                true
            }
            _ => false,
        }
    }

    pub fn remove_at(&mut self, steps: &[u32]) -> Option<IdNode> {
        match nodes_at(&mut self.body, steps) {
            Some((list, index)) if index < list.len() => Some(list.remove(index)),
            _ => None,
        }
    }
}
