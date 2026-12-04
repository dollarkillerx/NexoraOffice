//! The word a caret stands for ([`TextBody::word_for_caret`]): the word it
//! is inside of or touches, and what the commands do with it.

use std::sync::Arc;

use crate::edit::TextPos;
use crate::{CaseChange, Paragraph, Run, TextBody, default_levels};

fn body(lines: &[&str]) -> TextBody {
    let mut body = TextBody {
        levels: Some(Arc::new(default_levels())),
        ..TextBody::default()
    };
    for line in lines {
        let mut paragraph = Paragraph::new_at(0, &default_levels());
        if !line.is_empty() {
            paragraph.runs.push(Run::new(*line, 18.0));
        }
        body.paragraphs.push(paragraph);
    }
    body
}

/// The word for a caret at byte `offset` of the first line, as text.
fn word(text: &str, offset: usize) -> String {
    let b = body(&[text]);
    let (start, end) = b.word_for_caret(TextPos::new(0, offset));
    assert_eq!(start.para, end.para);
    text[start.offset..end.offset].to_owned()
}

#[test]
fn a_caret_stands_for_the_word_it_touches() {
    // Inside, at the start, at the end before a space, at the end of the text.
    assert_eq!(word("example more", 3), "example");
    assert_eq!(word("example more", 0), "example");
    assert_eq!(word("example more", 7), "example");
    assert_eq!(word("example more", 8), "more");
    assert_eq!(word("example more", 12), "more");
    // The word after the caret wins over the one before it.
    assert_eq!(word("ab+cd", 2), "ab");
    assert_eq!(word("你好abc", 6), "abc");
    assert_eq!(word("abc你好", 3), "你好");
}

#[test]
fn a_caret_without_a_word_stands_for_nothing() {
    // Between two spaces, after a full stop, nothing at all, a lone quote.
    assert_eq!(word("a  b", 2), "");
    assert_eq!(word("end. next", 3), "end");
    assert_eq!(word("end. next", 4), "");
    assert_eq!(word("end . next", 5), "");
    assert_eq!(word("end. ", 5), "");
    assert_eq!(word("", 0), "");
    assert_eq!(word("a ' b", 3), "");
    assert_eq!(word("  ", 1), "");
}

#[test]
fn chinese_next_to_latin_text() {
    let text = "你好 world 世界abc";
    assert_eq!(word(text, 3), "你好");
    assert_eq!(word(text, 6), "你好");
    assert_eq!(word(text, 7), "world");
    assert_eq!(word(text, 12), "world");
    assert_eq!(word(text, 13), "世界");
    assert_eq!(word(text, 19), "abc");
    assert_eq!(word(text, text.len()), "abc");
}

#[test]
fn double_click_keeps_its_own_rule() {
    let b = body(&["example more"]);
    // A caret at the end of the word, double-clicked, still takes the word;
    // between two spaces it takes the spaces.
    assert_eq!(b.word_at(TextPos::new(0, 7)).1, TextPos::new(0, 8));
    let b = body(&["a  b"]);
    assert_eq!(
        b.word_at(TextPos::new(0, 2)),
        (TextPos::new(0, 1), TextPos::new(0, 3))
    );
}

#[test]
fn formats_and_case_hit_the_word_not_the_space() {
    let mut b = body(&["example more"]);
    b.format(TextPos::new(0, 7), TextPos::new(0, 7), |r| r.bold = true);
    let bold: Vec<(&str, bool)> = b.paragraphs[0]
        .runs
        .iter()
        .map(|r| (r.text.as_str(), r.bold))
        .collect();
    assert_eq!(bold, [("example", true), (" more", false)]);

    let mut b = body(&["example more"]);
    assert!(b.change_case(TextPos::new(0, 7), TextPos::new(0, 7), CaseChange::Upper));
    assert_eq!(b.plain_text(), "EXAMPLE more");

    // Between two spaces nothing changes, and no run is split.
    let mut b = body(&["a  b"]);
    let before = b.clone();
    b.format(TextPos::new(0, 2), TextPos::new(0, 2), |r| r.bold = true);
    assert_eq!(b, before);
    assert!(!b.change_case(TextPos::new(0, 2), TextPos::new(0, 2), CaseChange::Upper));

    // An empty paragraph takes the format on its end mark.
    let mut b = body(&[""]);
    b.format(TextPos::default(), TextPos::default(), |r| r.bold = true);
    assert!(b.paragraphs[0].end.bold);
}
