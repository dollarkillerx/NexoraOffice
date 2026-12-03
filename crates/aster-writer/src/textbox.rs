//! Text boxes as stories.
//!
//! The text of a text box is a story of its own, [`StoryId::TextBox`]: a
//! [`Path`] into it is `{ story: TextBox(TextBoxId { host, nth }), steps }`
//! where `steps` number the blocks of the box as they do in any story
//! (`[k]` is block `k`; `[k, r, c, j]` goes into a table), and the box
//! itself is the `nth` text box, in reading order, that is anchored in the
//! paragraphs of the story `host` (the body, one header or footer, one
//! note), tables included. Everything that works on a story therefore works
//! in a text box: [`Document::story_blocks`], [`Document::paragraph_mut`],
//! the edit operations, undo. A selection lives in one story, so it never
//! goes from inside a text box to outside.
//!
//! A text box inside a text box has an id too, down to [`ID_DEPTH`] levels
//! (a box in the body, one in that box, one in that): it is the next number
//! after the box that holds it, so the boxes of a story are numbered in
//! pre-order (a box, the boxes in it, then the next box). A [`Path`] into it
//! has the story of the box that holds it as the story of the paragraph that
//! anchors it ([`TextBoxSite::host`]). Boxes deeper than that are drawn and
//! their text can be read ([`Document::text_box_texts`]) but not addressed.
//! Looking a box up walks the paragraphs of its host story up to the box.

use crate::{Block, Document, DrawingContent, Inline, Path, StoryId, TextBox, TextBoxHost};
use crate::{TextBoxId, block_at};

/// Where a text box is anchored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBoxSite {
    /// The story of the box's text ([`StoryId::TextBox`]).
    pub id: StoryId,
    /// The paragraph the box is anchored in, a path in the host story.
    pub host: Path,
    /// Which run of that paragraph holds the drawing.
    pub run: usize,
    /// The byte offset of the drawing's object character in the paragraph's
    /// text.
    pub offset: usize,
}

/// The text of one text box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBoxText {
    /// The story of the box, `None` for a box deeper than [`ID_DEPTH`].
    pub id: Option<StoryId>,
    /// 0 for a box anchored in a story of the document, 1 for one inside
    /// that, and so on.
    pub depth: u8,
    /// Its paragraphs, one per line (table cells in reading order).
    pub text: String,
}

/// How deep [`Document::text_box_texts`] goes into boxes in boxes.
const MAX_DEPTH: u8 = 4;

/// How many levels of text boxes have ids and are stories: a box anchored
/// in a story of the document, a box in that, and a box in that.
pub const ID_DEPTH: u8 = 3;

/// A text box found by [`walk`].
struct Found<'a, 's> {
    /// The story the paragraph that anchors it is in: a story of the
    /// document, or the box that holds it.
    story: StoryId,
    steps: &'s [u32],
    run: usize,
    offset: usize,
    /// `None` for a box deeper than [`ID_DEPTH`].
    id: Option<TextBoxId>,
    /// 0 for a box anchored in a story of the document.
    depth: u8,
    text_box: &'a TextBox,
}

/// Every text box under `blocks` (the blocks of `story`, whose host is
/// `host`), in pre-order: a box, those in it down to `limit` levels, then
/// the next box. `counter` numbers the boxes that have ids. Returns false
/// when `visit` stopped it.
fn walk<'a>(
    blocks: &'a [Block],
    story: StoryId,
    host: TextBoxHost,
    counter: &mut u32,
    depth: u8,
    limit: u8,
    visit: &mut dyn FnMut(&Found<'a, '_>) -> bool,
) -> bool {
    let mut level = Vec::new();
    scan(
        blocks,
        &mut Vec::new(),
        &mut |steps, run, offset, text_box| {
            level.push((steps.to_vec(), run, offset, text_box));
            true
        },
    );
    for (steps, run, offset, text_box) in level {
        let id = (depth < ID_DEPTH).then(|| {
            let id = TextBoxId {
                host,
                nth: *counter,
            };
            *counter += 1;
            id
        });
        let found = Found {
            story,
            steps: &steps,
            run,
            offset,
            id,
            depth,
            text_box,
        };
        if !visit(&found) {
            return false;
        }
        if depth + 1 < limit {
            let inner = id.map_or(story, StoryId::TextBox);
            if !walk(
                &text_box.blocks,
                inner,
                host,
                counter,
                depth + 1,
                limit,
                visit,
            ) {
                return false;
            }
        }
    }
    true
}

/// What `visit` is given for each text box: the steps of the paragraph that
/// holds it, the index and the byte offset of the run, the box. `visit`
/// returns false to stop.
type Visit<'a, 'v> = dyn FnMut(&[u32], usize, usize, &'a TextBox) -> bool + 'v;

/// Every text box anchored in the paragraphs under `blocks`, in reading
/// order, not those inside the boxes. Returns false when `visit` stopped
/// it.
fn scan<'a>(blocks: &'a [Block], prefix: &mut Vec<u32>, visit: &mut Visit<'a, '_>) -> bool {
    for (index, block) in blocks.iter().enumerate() {
        prefix.push(index as u32);
        let go_on = match block {
            Block::Paragraph(paragraph) => {
                let mut offset = 0;
                let mut go_on = true;
                for (run_index, run) in paragraph.runs.iter().enumerate() {
                    if let Inline::Drawing(drawing) = &run.kind
                        && let DrawingContent::TextBox(text_box) = &drawing.content
                        && !visit(prefix, run_index, offset, text_box)
                    {
                        go_on = false;
                        break;
                    }
                    offset += run.text.len();
                }
                go_on
            }
            Block::Table(table) => {
                let mut go_on = true;
                'rows: for (r, row) in table.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        prefix.extend([r as u32, c as u32]);
                        let more = scan(&cell.blocks, prefix, visit);
                        prefix.truncate(prefix.len() - 2);
                        if !more {
                            go_on = false;
                            break 'rows;
                        }
                    }
                }
                go_on
            }
        };
        prefix.pop();
        if !go_on {
            return false;
        }
    }
    true
}

fn text_of(blocks: &[Block]) -> String {
    let mut lines = Vec::new();
    for (_, paragraph) in crate::paragraphs_of(blocks) {
        lines.push(paragraph.text());
    }
    lines.join("\n")
}

impl Document {
    /// The text boxes anchored in the paragraphs of `story` (a story of the
    /// document or a text box), in reading order, tables included; not
    /// those inside the boxes. Empty for a story that does not exist.
    pub fn text_box_sites_in(&self, story: StoryId) -> Vec<TextBoxSite> {
        let host = match story {
            StoryId::TextBox(id) => id.host,
            other => match TextBoxHost::of(other) {
                Some(host) => host,
                None => return Vec::new(),
            },
        };
        self.sites_of_host(host)
            .into_iter()
            .filter(|site| site.host.story == story)
            .collect()
    }

    /// Every text box that has an id in the story `host`, those in boxes
    /// included, in numbering order.
    fn sites_of_host(&self, host: TextBoxHost) -> Vec<TextBoxSite> {
        let story = host.story();
        let Some(blocks) = self.story_blocks(story) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        walk(blocks, story, host, &mut 0, 0, ID_DEPTH, &mut |found| {
            if let Some(id) = found.id {
                out.push(TextBoxSite {
                    id: StoryId::TextBox(id),
                    host: Path {
                        story: found.story,
                        steps: found.steps.to_vec(),
                    },
                    run: found.run,
                    offset: found.offset,
                });
            }
            true
        });
        out
    }

    /// Every text box of the document that has an id: those of the body
    /// (and those in them), then of each header and footer, footnote and
    /// endnote, in the order of [`Document::all_stories`].
    pub fn text_box_sites(&self) -> Vec<TextBoxSite> {
        self.host_stories()
            .into_iter()
            .filter_map(TextBoxHost::of)
            .flat_map(|host| self.sites_of_host(host))
            .collect()
    }

    /// The stories that are not text boxes: the body, headers and footers,
    /// footnotes, endnotes.
    pub fn host_stories(&self) -> Vec<StoryId> {
        let mut out = vec![StoryId::Body];
        out.extend((0..self.marginals.len()).map(StoryId::Marginal));
        out.extend(self.footnotes.notes.iter().map(|n| StoryId::Footnote(n.id)));
        out.extend(self.endnotes.notes.iter().map(|n| StoryId::Endnote(n.id)));
        out
    }

    /// Every story of the document, the text boxes' last.
    pub fn all_stories(&self) -> Vec<StoryId> {
        let mut out = self.host_stories();
        out.extend(self.text_box_sites().into_iter().map(|site| site.id));
        out
    }

    /// Where the text box `id` is anchored. `None` for a story that is not
    /// a text box or one that is not there.
    pub fn text_box_site(&self, id: StoryId) -> Option<TextBoxSite> {
        let StoryId::TextBox(which) = id else {
            return None;
        };
        let story = which.host.story();
        let blocks = self.story_blocks(story)?;
        let mut found = None;
        walk(
            blocks,
            story,
            which.host,
            &mut 0,
            0,
            ID_DEPTH,
            &mut |at| match at.id {
                Some(this) if this == which => {
                    found = Some(TextBoxSite {
                        id,
                        host: Path {
                            story: at.story,
                            steps: at.steps.to_vec(),
                        },
                        run: at.run,
                        offset: at.offset,
                    });
                    false
                }
                _ => true,
            },
        );
        found
    }

    /// The text box that is the story `id`.
    pub fn text_box(&self, id: StoryId) -> Option<&TextBox> {
        let site = self.text_box_site(id)?;
        let blocks = self.story_blocks(site.host.story)?;
        let paragraph = block_at(blocks, &site.host.steps)?.as_paragraph()?;
        match &paragraph.runs.get(site.run)?.kind {
            Inline::Drawing(drawing) => match &drawing.content {
                DrawingContent::TextBox(text_box) => Some(text_box),
                _ => None,
            },
            _ => None,
        }
    }

    /// The same, to change: the paragraph that anchors it and its drawing
    /// are copied if they are shared.
    pub fn text_box_mut(&mut self, id: StoryId) -> Option<&mut TextBox> {
        let site = self.text_box_site(id)?;
        let paragraph = self.paragraph_mut(&site.host)?;
        match &mut paragraph.runs.get_mut(site.run)?.kind {
            Inline::Drawing(drawing) => match &mut std::sync::Arc::make_mut(drawing).content {
                DrawingContent::TextBox(text_box) => Some(text_box),
                _ => None,
            },
            _ => None,
        }
    }

    /// The text of the text boxes anchored in `story`, in reading order: for
    /// each box its paragraphs, one per line, and then, if it holds boxes
    /// itself, theirs. `story` may be a text box, which lists the boxes in
    /// it (their depth counted from it). What the assistant reads of a
    /// document's text boxes.
    pub fn text_box_texts(&self, story: StoryId) -> Vec<TextBoxText> {
        let host = match story {
            StoryId::TextBox(id) => id.host,
            other => match TextBoxHost::of(other) {
                Some(host) => host,
                None => return Vec::new(),
            },
        };
        let Some(blocks) = self.story_blocks(host.story()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        // For a box: its depth, once it is found; what is listed is what
        // comes after it and is deeper.
        let mut inside: Option<u8> = None;
        let whole = !story.is_text_box();
        walk(
            blocks,
            host.story(),
            host,
            &mut 0,
            0,
            MAX_DEPTH,
            &mut |found| {
                let this = found.id.map(StoryId::TextBox);
                if !whole {
                    match inside {
                        None => {
                            if this == Some(story) {
                                inside = Some(found.depth);
                            }
                            return true;
                        }
                        Some(depth) if found.depth <= depth => {
                            inside = None;
                            return true;
                        }
                        Some(_) => {}
                    }
                }
                out.push(TextBoxText {
                    id: this,
                    depth: found.depth - inside.map_or(0, |d| d + 1),
                    text: text_of(&found.text_box.blocks),
                });
                true
            },
        );
        out
    }
}

#[cfg(test)]
mod tests;
