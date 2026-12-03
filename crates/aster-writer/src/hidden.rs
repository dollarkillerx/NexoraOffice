//! Text as it is shown: hidden text (`RunLook::hidden`) is only there for
//! the reader while formatting marks are on. A search and a word count take
//! in what is shown.

use crate::{Document, Paragraph, StoryId, TextBoxHost};

impl Paragraph {
    /// The text, without the characters of hidden runs unless `show_hidden`.
    pub fn text_shown(&self, show_hidden: bool) -> String {
        self.runs
            .iter()
            .filter(|run| show_hidden || !run.look.hidden)
            .map(|run| run.text.as_str())
            .collect()
    }

    /// Whether the stretch `start..end` (bytes of the paragraph's text)
    /// shares a character with a hidden run.
    pub fn touches_hidden(&self, start: usize, end: usize) -> bool {
        let mut at = 0;
        for run in &self.runs {
            let stop = at + run.text.len();
            if run.look.hidden && !run.text.is_empty() && at < end && start < stop {
                return true;
            }
            at = stop;
        }
        false
    }

    /// The stretches of hidden text as byte ranges of the paragraph's text,
    /// in order; hidden runs that touch are one stretch.
    pub fn hidden_stretches(&self) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        let mut at = 0;
        for run in &self.runs {
            let stop = at + run.text.len();
            if run.look.hidden && !run.text.is_empty() {
                match out.last_mut() {
                    Some(last) if last.1 == at => last.1 = stop,
                    _ => out.push((at, stop)),
                }
            }
            at = stop;
        }
        out
    }

    /// Some run is hidden text.
    pub fn has_hidden(&self) -> bool {
        self.runs
            .iter()
            .any(|run| run.look.hidden && !run.text.is_empty())
    }
}

impl Document {
    /// [`Document::plain_text`] (`all` false) or [`Document::plain_text_all`]
    /// (`all` true) as it is shown: hidden text is left out unless
    /// `show_hidden`.
    pub fn plain_text_shown(&self, all: bool, show_hidden: bool) -> String {
        let stories = if all {
            self.all_stories()
        } else {
            vec![StoryId::Body]
        };
        let mut lines: Vec<String> = Vec::new();
        for story in stories {
            let in_marginal = match story {
                StoryId::Marginal(_) => true,
                StoryId::TextBox(id) => matches!(id.host, TextBoxHost::Marginal(_)),
                _ => false,
            };
            if in_marginal {
                continue;
            }
            lines.extend(
                self.paragraphs_in(story)
                    .iter()
                    .map(|(_, paragraph)| paragraph.text_shown(show_hidden)),
            );
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Run, RunLook};

    fn document() -> Document {
        let hidden = RunLook {
            hidden: true,
            ..RunLook::default()
        };
        let mut document = Document::default();
        document.body.blocks.push(Block::paragraph(Paragraph {
            runs: vec![
                Run::text("shown ", RunLook::default()),
                Run::text("secret ", hidden),
                Run::text("shown", RunLook::default()),
            ],
            ..Paragraph::default()
        }));
        document
    }

    #[test]
    fn hidden_text_is_left_out_unless_shown() {
        let document = document();
        assert_eq!(document.plain_text_shown(false, false), "shown shown");
        assert_eq!(document.plain_text_shown(true, false), "shown shown");
        assert_eq!(
            document.plain_text_shown(false, true),
            document.plain_text()
        );
        let p = document.paragraph(&crate::Path::body(0)).unwrap();
        assert!(p.has_hidden());
        assert!(p.touches_hidden(6, 8));
        assert!(!p.touches_hidden(0, 6));
        assert!(!p.touches_hidden(13, 18));
    }
}
