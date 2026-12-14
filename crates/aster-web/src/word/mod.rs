//! Word documents: the wire shapes, the ids of blocks, how a change is
//! checked and applied, moved through earlier ones, undone, and shown.
//!
//! * [`wire`]: the types of `api/protocol.md`, "Word documents".
//! * [`ids`]: the ids of blocks, a tree beside the block tree.
//! * [`view`]: what a client draws of a block, `writer.info`, pictures.
//! * [`apply`]: every change, and what it did.
//! * [`moving`]: a change moved through those that came after its base.
//! * [`patch`]: what an applied change tells the others.
//! * [`undo`]: each caller's steps.
//! * [`content`]: the room's view of one document.
//! * [`file`], [`history`], [`tools`]: the file, `history.list`, MCP.

pub mod apply;
pub mod content;
pub mod file;
pub mod history;
pub mod ids;
pub mod moving;
pub mod patch;
pub mod tools;
pub mod undo;
pub mod view;
pub mod wire;

#[cfg(test)]
mod tests;
