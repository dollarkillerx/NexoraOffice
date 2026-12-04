//! Changing the case of text in a body, and moving paragraphs between
//! levels.

use crate::edit::TextPos;
use crate::{CaseChange, Levels, Paragraph, TextBody};

/// How far one step of level moves the left margin of text in a body whose
/// levels do not say (PowerPoint steps by half an inch).
pub const LEVEL_STEP: i64 = 457_200;

impl TextBody {
    /// Change the case of the text between two positions, letter by letter:
    /// runs keep their formats and their limits. A caret changes the word
    /// it is in. Returns whether any text changed.
    pub fn change_case(&mut self, start: TextPos, end: TextPos, change: CaseChange) -> bool {
        if self.paragraphs.is_empty() {
            return false;
        }
        let (mut start, mut end) = (self.clamp(start.min(end)), self.clamp(start.max(end)));
        if start == end {
            let word = self.word_for_caret(start);
            if word.0 == word.1 {
                return false;
            }
            (start, end) = word;
        }
        let mut changed = false;
        for para in start.para..=end.para.min(self.paragraphs.len() - 1) {
            let paragraph = &mut self.paragraphs[para];
            let text = paragraph.text();
            let from = if para == start.para { start.offset } else { 0 };
            let to = if para == end.para {
                end.offset.min(text.len())
            } else {
                text.len()
            };
            if from >= to {
                continue;
            }
            let mapped = change.map(&text[from..to], CaseChange::starts_sentence(&text[..from]));
            let mut taken = 0;
            let mut at = 0;
            for run in &mut paragraph.runs {
                let run_end = at + run.text.len();
                if run_end > from && at < to {
                    let mut new = String::with_capacity(run.text.len());
                    for (i, c) in run.text.char_indices() {
                        if at + i >= from && at + i < to {
                            match mapped.get(taken) {
                                Some(piece) => new.push_str(piece),
                                None => new.push(c),
                            }
                            taken += 1;
                        } else {
                            new.push(c);
                        }
                    }
                    if new != run.text {
                        run.text = new;
                        changed = true;
                    }
                }
                at = run_end;
            }
        }
        if changed {
            self.tidy();
        }
        changed
    }
}

impl Paragraph {
    /// Put the paragraph at `level`. What the level gives replaces what the
    /// old level gave; what the paragraph (or a run) has of its own, that
    /// is, what differs from the old level, stays. The left margin moves by
    /// what the levels differ in, or, where they do not differ, by half an
    /// inch a level, as PowerPoint's Tab does in a text box whose levels
    /// say nothing about it.
    pub fn move_to_level(&mut self, level: u8, levels: &Levels) {
        let level = level.min(8);
        let old = self.level;
        if level == old {
            return;
        }
        let (was, now) = (
            &levels[usize::from(old.min(8))],
            &levels[usize::from(level)],
        );
        let before = self.clone();
        let own_margin =
            self.source.as_ref().is_some_and(|s| s.own_margin) || self.margin != was.margin;
        self.set_level(level, levels);
        // Looks the paragraph had of its own stay.
        if before.align != was.align {
            self.align = before.align;
        }
        if before.list != was.list || before.bullet_look != was.bullet {
            self.list = before.list.clone();
            self.bullet_look = before.bullet_look.clone();
        }
        if before.indent != was.indent {
            self.indent = before.indent;
        }
        if before.line_spacing != was.line_spacing {
            self.line_spacing = before.line_spacing;
        }
        if before.space_before != was.space_before {
            self.space_before = before.space_before;
        }
        if before.space_after != was.space_after {
            self.space_after = before.space_after;
        }
        let keep = |run: &mut crate::Run, then: &crate::Run| {
            if then.size != was.size {
                run.size = then.size;
            }
            if then.bold != was.bold {
                run.bold = then.bold;
            }
            if then.italic != was.italic {
                run.italic = then.italic;
            }
            if then.color != was.color {
                run.color = then.color;
            }
        };
        for (run, then) in self.runs.iter_mut().zip(&before.runs) {
            keep(run, then);
        }
        keep(&mut self.end, &before.end);
        self.end_size = self.end.size;
        let step = if now.margin != was.margin {
            now.margin - was.margin
        } else {
            (i64::from(level) - i64::from(old)) * LEVEL_STEP
        };
        if own_margin {
            self.margin = (before.margin + step).max(0);
        } else if self.list.is_some() && now.margin == was.margin && now.indent == was.indent {
            // Bulleted text in a body with no levels: the bullet moves in.
            self.margin = (before.margin + step).max(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{List, Run, default_levels};

    fn body(texts: &[&[&str]]) -> TextBody {
        TextBody {
            paragraphs: texts
                .iter()
                .map(|runs| Paragraph {
                    runs: runs.iter().map(|t| Run::new(*t, 18.0)).collect(),
                    ..Paragraph::default()
                })
                .collect(),
            ..TextBody::default()
        }
    }

    #[test]
    fn case_changes_keep_the_runs_apart() {
        let mut b = body(&[&["hello ", "wor", "ld. next"]]);
        b.paragraphs[0].runs[1].bold = true;
        let end = b.end();
        assert!(b.change_case(TextPos::default(), end, CaseChange::Upper));
        let texts: Vec<&str> = b.paragraphs[0]
            .runs
            .iter()
            .map(|r| r.text.as_str())
            .collect();
        assert_eq!(texts, ["HELLO ", "WOR", "LD. NEXT"]);
        assert!(b.paragraphs[0].runs[1].bold);
        assert!(!b.change_case(TextPos::default(), end, CaseChange::Upper));
    }

    #[test]
    fn a_caret_changes_its_word_and_a_sentence_follows_the_text_before() {
        let mut b = body(&[&["one two three"]]);
        assert!(b.change_case(TextPos::new(0, 5), TextPos::new(0, 5), CaseChange::Title));
        assert_eq!(b.paragraphs[0].text(), "one Two three");
        let mut b = body(&[&["Done. WORDS HERE"]]);
        assert!(b.change_case(
            TextPos::new(0, 6),
            TextPos::new(0, 16),
            CaseChange::Sentence
        ));
        assert_eq!(b.paragraphs[0].text(), "Done. Words here");
        // A longer result moves nothing but the text.
        let mut b = body(&[&["straße"]]);
        let end = b.end();
        assert!(b.change_case(TextPos::default(), end, CaseChange::Upper));
        assert_eq!(b.paragraphs[0].text(), "STRASSE");
    }

    #[test]
    fn a_paragraph_without_levels_steps_in_by_half_an_inch() {
        let levels = default_levels();
        let mut p = Paragraph {
            list: Some(List::Char("•".into())),
            margin: 285_750,
            indent: -285_750,
            ..Paragraph::default()
        };
        p.move_to_level(1, &levels);
        assert_eq!(
            (p.level, p.margin, p.indent),
            (1, 285_750 + LEVEL_STEP, -285_750)
        );
        p.move_to_level(0, &levels);
        assert_eq!((p.level, p.margin), (0, 285_750));
        // Levels that differ give their own difference.
        let mut levels = default_levels();
        levels[1].margin = 600_000;
        let mut p = Paragraph {
            margin: 100_000,
            ..Paragraph::default()
        };
        p.move_to_level(1, &levels);
        assert_eq!(p.margin, 700_000);
    }
}
