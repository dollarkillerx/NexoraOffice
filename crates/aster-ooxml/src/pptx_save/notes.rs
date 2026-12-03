//! Writing changed speaker notes into the paragraphs the notes page already
//! has, so that what the notes model does not hold survives.
//!
//! The notes of a slide are plain text in the model, one paragraph per
//! line, but the notes page is a slide of its own with formatted
//! paragraphs: bold runs, bullet levels, fields. When the text changed, the
//! old lines (as the reader saw them) are lined up with the new ones by the
//! longest run of lines both have, and then:
//!
//! - a paragraph whose lines are all still there, in order, is written as
//!   it was, byte for byte;
//! - a line that took the place of another keeps that paragraph's
//!   properties (`a:pPr`) and the run properties of the first run it had;
//! - a line that was added takes the properties of the paragraph before it
//!   (of the one after, when it comes first);
//! - lines that went take their paragraphs with them;
//! - empty paragraphs at the end, which the reader does not count as notes,
//!   stay at the end.

use crate::xml_edit::{children, escape, inner, rename};

/// A paragraph of the notes body as written, taken apart.
struct Old {
    /// The whole `a:p` element.
    xml: String,
    /// Its text as the reader sees it: lines broken by `\n`.
    text: String,
    /// Its `a:pPr`, empty when missing.
    props: String,
    /// The `a:rPr` of its first run, or its end mark's properties made into
    /// one; empty when it has neither.
    run_props: String,
    /// Its `a:endParaRPr`, empty when missing.
    end: String,
}

impl Old {
    fn parse(xml: &str) -> Old {
        let mut old = Old {
            xml: xml.to_owned(),
            text: String::new(),
            props: String::new(),
            run_props: String::new(),
            end: String::new(),
        };
        let mut have_run = false;
        let mut end_as_run = String::new();
        for child in children(xml) {
            let piece = &xml[child.start..child.end];
            match child.name.as_str() {
                "pPr" => old.props = piece.to_owned(),
                "endParaRPr" => {
                    old.end = piece.to_owned();
                    end_as_run = rename(piece, "rPr");
                }
                "r" | "fld" | "br" => {
                    let is_break = child.name == "br";
                    let mut pieces = String::new();
                    for part in children(piece) {
                        let inside = &piece[part.start..part.end];
                        match part.name.as_str() {
                            "rPr" if !have_run => {
                                old.run_props = inside.to_owned();
                                have_run = true;
                            }
                            "t" => {
                                let (open, close) = inner(inside);
                                pieces.push_str(&unescape(&inside[open..close]));
                            }
                            _ => {}
                        }
                    }
                    if is_break {
                        old.text.push('\n');
                    } else {
                        old.text.push_str(&pieces.replace('\u{b}', "\n"));
                    }
                    have_run = true;
                }
                _ => {}
            }
        }
        if old.run_props.is_empty() {
            old.run_props = end_as_run;
        }
        old
    }

    /// The lines of its text.
    fn lines(&self) -> Vec<&str> {
        self.text.split('\n').collect()
    }
}

fn unescape(text: &str) -> String {
    match quick_xml::escape::unescape(text) {
        Ok(text) => text.into_owned(),
        Err(_) => text.to_owned(),
    }
}

/// Where a new line comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    /// The same line of old line `i`.
    Keep(usize),
    /// A line that replaced old line `i`.
    Changed(usize),
    Added,
}

/// The paragraph elements of a notes body (`a:p` as written), in order.
pub(super) fn paragraphs_of(text_body: &str) -> Vec<String> {
    children(text_body)
        .into_iter()
        .filter(|child| child.name == "p")
        .map(|child| text_body[child.start..child.end].to_owned())
        .collect()
}

/// The paragraphs for `lines`, given the old paragraphs of the body.
/// `a` is the DrawingML prefix with its colon, `language` the language a
/// paragraph made from nothing is marked with.
pub(super) fn rebuilt(old: &[String], lines: &[&str], a: &str, language: &str) -> String {
    let parsed: Vec<Old> = old.iter().map(|xml| Old::parse(xml)).collect();
    // What the reader counts: up to the last paragraph with text.
    let live = parsed
        .iter()
        .rposition(|p| !p.text.trim().is_empty())
        .map_or(0, |i| i + 1);
    let (body, tail) = parsed.split_at(live);
    let lines: Vec<&str> = if lines.is_empty() {
        vec![""]
    } else {
        lines.to_vec()
    };

    // Old lines, each with its paragraph and its place in it.
    let mut old_lines: Vec<(usize, usize, &str)> = Vec::new();
    for (p, paragraph) in body.iter().enumerate() {
        for (n, line) in paragraph.lines().into_iter().enumerate() {
            old_lines.push((p, n, line));
        }
    }
    let sources = line_up(&old_lines, &lines);

    let default_run = format!("<{a}rPr lang=\"{language}\" dirty=\"0\"/>");
    let default_end = format!("<{a}endParaRPr lang=\"{language}\"/>");
    // A paragraph for `line` with the properties of old paragraph `from`.
    let make = |from: Option<&Old>, line: &str| -> String {
        let (props, run, end) = match from {
            Some(p) => (p.props.as_str(), p.run_props.as_str(), p.end.as_str()),
            None => ("", "", ""),
        };
        let mut out = format!("<{a}p>{props}");
        if line.is_empty() {
            out.push_str(if end.is_empty() { &default_end } else { end });
        } else {
            let run = if run.is_empty() { &default_run } else { run };
            out.push_str(&format!(
                "<{a}r>{}<{a}t>{}</{a}t></{a}r>",
                rename(run, "rPr"),
                escape(line)
            ));
            out.push_str(end);
        }
        out.push_str(&format!("</{a}p>"));
        out
    };
    // With nothing to take properties from, a blank paragraph the body had
    // is as good a pattern as any.
    let fallback = parsed.first();

    let mut out = String::new();
    // The paragraph the last line was written with.
    let mut last: Option<usize> = None;
    let mut skip = 0;
    for (j, line) in lines.iter().enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        match sources[j] {
            Source::Keep(i) => {
                let (p, n, _) = old_lines[i];
                let whole = n == 0
                    && (0..body[p].lines().len())
                        .all(|t| sources.get(j + t) == Some(&Source::Keep(i + t)));
                if whole {
                    out.push_str(&body[p].xml);
                    skip = body[p].lines().len() - 1;
                } else {
                    out.push_str(&make(Some(&body[p]), line));
                }
                last = Some(p);
            }
            Source::Changed(i) => {
                let p = old_lines[i].0;
                out.push_str(&make(Some(&body[p]), line));
                last = Some(p);
            }
            Source::Added => {
                let from = last
                    .and_then(|p| body.get(p))
                    .or_else(|| body.first())
                    .or(fallback);
                // The paragraph before, but a new line is not a copy of an
                // empty end mark.
                out.push_str(&make(from, line));
            }
        }
    }
    if live > 0 {
        for paragraph in tail {
            out.push_str(&paragraph.xml);
        }
    }
    out
}

/// Line `new` up against `old` by their longest common run of lines; lines
/// of the new text between two common ones take the old lines between them
/// in turn as the lines they replaced.
fn line_up(old: &[(usize, usize, &str)], new: &[&str]) -> Vec<Source> {
    let (n, m) = (old.len(), new.len());
    let mut pair: Vec<Option<usize>> = vec![None; m];
    if n * m <= 4_000_000 {
        // Longest common subsequence, from the end.
        let mut table = vec![0u32; (n + 1) * (m + 1)];
        let at = |i: usize, j: usize| i * (m + 1) + j;
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                table[at(i, j)] = if old[i].2 == new[j] {
                    table[at(i + 1, j + 1)] + 1
                } else {
                    table[at(i + 1, j)].max(table[at(i, j + 1)])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if old[i].2 == new[j] {
                pair[j] = Some(i);
                i += 1;
                j += 1;
            } else if table[at(i + 1, j)] >= table[at(i, j + 1)] {
                i += 1;
            } else {
                j += 1;
            }
        }
    } else {
        // Too long to line up: by place.
        for (j, slot) in pair.iter_mut().enumerate() {
            if j < n && old[j].2 == new[j] {
                *slot = Some(j);
            }
        }
    }
    let mut out = Vec::with_capacity(m);
    // The old line after the last common one, and how many new lines since.
    let mut next_old = 0;
    let mut since = 0;
    for j in 0..m {
        match pair[j] {
            Some(i) => {
                out.push(Source::Keep(i));
                next_old = i + 1;
                since = 0;
            }
            None => {
                // The old lines up to the next common one are the ones that
                // can have been replaced.
                let limit = pair[j + 1..].iter().find_map(|p| *p).unwrap_or(n);
                let candidate = next_old + since;
                since += 1;
                if candidate < limit {
                    out.push(Source::Changed(candidate));
                } else {
                    out.push(Source::Added);
                }
            }
        }
    }
    out
}
