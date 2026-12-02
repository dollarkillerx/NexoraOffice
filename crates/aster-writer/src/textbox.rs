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
//! A text box inside a text box has no id: its text can be read
//! ([`Document::text_box_texts`]) but not addressed, so it is read-only.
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
    /// The story of the box, `None` for a box inside another text box.
    pub id: Option<StoryId>,
    /// 0 for a box anchored in a story of the document, 1 for one inside
    /// that, and so on.
    pub depth: u8,
    /// Its paragraphs, one per line (table cells in reading order).
    pub text: String,
}

/// How deep [`Document::text_box_texts`] goes into boxes in boxes.
const MAX_DEPTH: u8 = 4;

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
    /// The text boxes anchored in `story`, in reading order. Empty for a
    /// text box (boxes inside boxes have no ids) and for a story that does
    /// not exist.
    pub fn text_box_sites_in(&self, story: StoryId) -> Vec<TextBoxSite> {
        let Some(host) = TextBoxHost::of(story) else {
            return Vec::new();
        };
        let Some(blocks) = self.story_blocks(story) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        scan(blocks, &mut Vec::new(), &mut |steps, run, offset, _| {
            out.push(TextBoxSite {
                id: StoryId::TextBox(TextBoxId {
                    host,
                    nth: out.len() as u32,
                }),
                host: Path {
                    story,
                    steps: steps.to_vec(),
                },
                run,
                offset,
            });
            true
        });
        out
    }

    /// Every text box of the document that has an id: those of the body,
    /// then of each header and footer, footnote and endnote, in the order of
    /// [`Document::all_stories`].
    pub fn text_box_sites(&self) -> Vec<TextBoxSite> {
        self.host_stories()
            .into_iter()
            .flat_map(|story| self.text_box_sites_in(story))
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
        let mut seen = 0u32;
        let mut found = None;
        scan(blocks, &mut Vec::new(), &mut |steps, run, offset, _| {
            if seen == which.nth {
                found = Some(TextBoxSite {
                    id,
                    host: Path {
                        story,
                        steps: steps.to_vec(),
                    },
                    run,
                    offset,
                });
                return false;
            }
            seen += 1;
            true
        });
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
    /// it. What the assistant reads of a document's text boxes.
    pub fn text_box_texts(&self, story: StoryId) -> Vec<TextBoxText> {
        let mut out = Vec::new();
        if let Some(blocks) = self.story_blocks(story) {
            let top = TextBoxHost::of(story).is_some();
            self.collect_texts(blocks, story, top, 0, &mut out);
        }
        out
    }

    fn collect_texts(
        &self,
        blocks: &[Block],
        story: StoryId,
        addressable: bool,
        depth: u8,
        out: &mut Vec<TextBoxText>,
    ) {
        let host = TextBoxHost::of(story);
        let mut boxes: Vec<&TextBox> = Vec::new();
        scan(blocks, &mut Vec::new(), &mut |_, _, _, text_box| {
            boxes.push(text_box);
            true
        });
        for (nth, text_box) in boxes.into_iter().enumerate() {
            let id = host.filter(|_| addressable).map(|host| {
                StoryId::TextBox(TextBoxId {
                    host,
                    nth: nth as u32,
                })
            });
            out.push(TextBoxText {
                id,
                depth,
                text: text_of(&text_box.blocks),
            });
            if depth + 1 < MAX_DEPTH {
                self.collect_texts(&text_box.blocks, story, false, depth + 1, out);
            }
        }
    }
}

#[cfg(test)]
mod tests;
