//! A stretch of text with its looks on a clipboard.
//!
//! The view hands out a [`TextClip`] when text with a selection is copied
//! ([`TextBody::fragment`] makes the paragraphs of it), and puts it back in
//! with [`TextBody::insert_fragment`]. The paragraphs carry the runs with
//! their sizes, colours, typefaces, marks and links, and the properties of the
//! paragraphs (level, bullet or number, indents, alignment, spacing). Nothing
//! of where they were read from goes along (a clip is written as new text), so
//! a paste is written from the model, as typed text is.
//!
//! Single-paragraph clips go into the paragraph at the caret and leave that
//! paragraph's properties alone; clips of several paragraphs make new
//! paragraphs with the clip's properties for all but the last, whose text joins
//! the text that came after the caret.

use crate::clip::next_id;
use crate::edit::TextPos;
use crate::{Paragraph, Run, TextBody};

/// Text copied inside a text body.
#[derive(Clone, Debug, PartialEq)]
pub struct TextClip {
    /// Different for every copy.
    pub id: u64,
    /// The paragraphs of the range: the first and the last may be partial.
    pub paragraphs: Vec<Paragraph>,
    /// The text, paragraphs ending in `\n`: what goes on the system
    /// clipboard next to the clip.
    pub text: String,
    /// The presentation (view) it was copied in: slide links in it mean
    /// nothing in another one.
    pub from_view: u64,
}

impl TextClip {
    pub fn new(paragraphs: Vec<Paragraph>, text: String, from_view: u64) -> Self {
        Self {
            id: next_id(),
            paragraphs,
            text,
            from_view,
        }
    }

    /// Whether anything is in it.
    pub fn is_empty(&self) -> bool {
        self.paragraphs.iter().all(Paragraph::is_empty) && self.paragraphs.len() < 2
    }

    /// The clip with the links to slides taken out (the runs keep their
    /// look), for another presentation; with `keep`, only the links to
    /// slides it names are kept (a slide that is gone since).
    pub fn without_slide_links(mut self, keep: Option<&dyn Fn(u64) -> bool>) -> Self {
        for paragraph in &mut self.paragraphs {
            for run in paragraph.runs.iter_mut().chain([&mut paragraph.end]) {
                let drop = match run.link.as_ref().map(|l| &l.kind) {
                    Some(crate::LinkKind::Slide(id)) => keep.is_none_or(|keep| !keep(*id)),
                    _ => false,
                };
                if drop {
                    run.link = None;
                }
            }
        }
        self
    }
}

fn plain(run: &Run) -> Run {
    Run {
        source: None,
        ..run.clone()
    }
}

impl TextBody {
    /// The paragraphs between two positions, cut at them, without their
    /// sources.
    pub fn fragment(&self, start: TextPos, end: TextPos) -> Vec<Paragraph> {
        if self.paragraphs.is_empty() {
            return Vec::new();
        }
        let (start, end) = (self.clamp(start.min(end)), self.clamp(start.max(end)));
        let mut out = Vec::new();
        for (para, source) in self
            .paragraphs
            .iter()
            .enumerate()
            .take(end.para + 1)
            .skip(start.para)
        {
            let from = if para == start.para { start.offset } else { 0 };
            let to = if para == end.para {
                end.offset
            } else {
                source.len()
            };
            let mut runs = Vec::new();
            let mut at = 0;
            for run in &source.runs {
                let run_end = at + run.text.len();
                let (a, b) = (from.max(at), to.min(run_end));
                if a < b {
                    let mut piece = plain(run);
                    piece.text = run.text[a - at..b - at].to_owned();
                    runs.push(piece);
                }
                at = run_end;
            }
            out.push(Paragraph {
                runs,
                end: plain(&source.end),
                source: None,
                ..source.clone()
            });
        }
        out
    }

    /// Put the paragraphs of a fragment in at `at` (see the module doc).
    /// Returns the position after them.
    pub fn insert_fragment(&mut self, at: TextPos, fragment: &[Paragraph]) -> TextPos {
        self.ensure_paragraph();
        let pos = self.clamp(at);
        let Some((first, rest)) = fragment.split_first() else {
            return pos;
        };
        let mut pos = self.insert_runs(pos, &first.runs);
        if rest.is_empty() {
            self.tidy();
            return pos;
        }
        // The text after the caret goes to a paragraph of its own, behind
        // the paragraphs of the clip.
        let tail = self.split_at(pos);
        let (last, middle) = rest.split_last().expect("not empty");
        let mut at_para = pos.para;
        for paragraph in middle {
            at_para += 1;
            self.paragraphs.insert(at_para, plain_paragraph(paragraph));
        }
        let tail_para = tail.para + middle.len();
        let end = last.len();
        let runs: Vec<Run> = last.runs.iter().map(plain).collect();
        self.paragraphs[tail_para].runs.splice(0..0, runs);
        pos = TextPos::new(tail_para, end);
        self.tidy();
        pos
    }

    /// Insert runs into the paragraph at `at`, splitting the run there.
    fn insert_runs(&mut self, at: TextPos, runs: &[Run]) -> TextPos {
        let paragraph = &mut self.paragraphs[at.para];
        let mut start = 0;
        let mut place = paragraph.runs.len();
        for (i, run) in paragraph.runs.iter().enumerate() {
            let end = start + run.text.len();
            if at.offset <= start {
                place = i;
                break;
            }
            if at.offset < end {
                let tail = run.text[at.offset - start..].to_owned();
                let mut second = run.clone();
                second.text = tail;
                paragraph.runs[i].text.truncate(at.offset - start);
                paragraph.runs.insert(i + 1, second);
                place = i + 1;
                break;
            }
            start = end;
        }
        let added: usize = runs.iter().map(|run| run.text.len()).sum();
        paragraph.runs.splice(place..place, runs.iter().map(plain));
        TextPos::new(at.para, at.offset + added)
    }
}

fn plain_paragraph(paragraph: &Paragraph) -> Paragraph {
    Paragraph {
        runs: paragraph.runs.iter().map(plain).collect(),
        end: plain(&paragraph.end),
        source: None,
        ..paragraph.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LinkKind;

    fn body(lines: &[&str]) -> TextBody {
        let mut body = TextBody::default();
        for line in lines {
            body.paragraphs.push(Paragraph {
                runs: vec![Run::new(*line, 18.0)],
                ..Paragraph::default()
            });
        }
        body
    }

    #[test]
    fn a_fragment_is_cut_at_both_ends_and_keeps_the_looks() {
        let mut source = body(&["alpha beta", "gamma"]);
        source.paragraphs[0].runs[0].bold = true;
        source.paragraphs[0].runs.push(Run::new(" delta", 30.0));
        let fragment = source.fragment(TextPos::new(0, 6), TextPos::new(1, 3));
        assert_eq!(fragment.len(), 2);
        assert_eq!(fragment[0].text(), "beta delta");
        assert!(fragment[0].runs[0].bold);
        assert_eq!(fragment[0].runs[1].size, 30.0);
        assert_eq!(fragment[1].text(), "gam");
    }

    #[test]
    fn one_paragraph_goes_into_the_middle_of_another_with_its_looks() {
        let mut source = body(&["big"]);
        source.paragraphs[0].runs[0].size = 40.0;
        source.paragraphs[0].runs[0].link = Some(crate::Link::new(
            LinkKind::address("https://example.com").unwrap(),
        ));
        let fragment = source.fragment(TextPos::new(0, 0), TextPos::new(0, 3));
        let mut target = body(&["abcd"]);
        let after = target.insert_fragment(TextPos::new(0, 2), &fragment);
        assert_eq!(after, TextPos::new(0, 5));
        assert_eq!(target.plain_text(), "abbigcd");
        let runs = &target.paragraphs[0].runs;
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[1].size, 40.0);
        assert!(runs[1].link.is_some() && runs[0].link.is_none() && runs[2].link.is_none());
    }

    #[test]
    fn several_paragraphs_split_the_target_and_join_its_tail_to_the_last() {
        let mut source = body(&["one", "two", "three"]);
        source.paragraphs[1].level = 1;
        let fragment = source.fragment(TextPos::new(0, 1), TextPos::new(2, 2));
        let mut target = body(&["abcd"]);
        let after = target.insert_fragment(TextPos::new(0, 2), &fragment);
        let lines: Vec<String> = target.paragraphs.iter().map(Paragraph::text).collect();
        assert_eq!(lines, ["abne", "two", "thcd"]);
        assert_eq!(target.paragraphs[1].level, 1);
        assert_eq!(target.paragraphs[0].level, 0);
        assert_eq!(after, TextPos::new(2, 2));
    }

    #[test]
    fn slide_links_are_dropped_for_another_presentation() {
        let mut source = body(&["go"]);
        source.paragraphs[0].runs[0].link = Some(crate::Link::new(LinkKind::Slide(3)));
        let fragment = source.fragment(TextPos::new(0, 0), TextPos::new(0, 2));
        let clip = TextClip::new(fragment, "go".into(), 1);
        let gone = clip.clone().without_slide_links(None);
        assert!(gone.paragraphs[0].runs[0].link.is_none());
        let kept = clip.without_slide_links(Some(&|id| id == 3));
        assert!(kept.paragraphs[0].runs[0].link.is_some());
    }
}
