//! What the assistant panel shows of a conversation, before any window: an
//! answer's Markdown as a short list of display blocks, and the one-line
//! words about a tool call.
//!
//! The Markdown is read with the workspace's own parser
//! (`aster_markdown::preview::outline`), the one the preview uses, and
//! flattened: a block carries how deep it sits in lists and quotes instead
//! of containing others, so the panel can draw a list of plain rows. The
//! text of a paragraph, heading or table cell is written out as *markup*
//! for Slint's styled text (bold, italic, inline code, links), with every
//! punctuation mark of the original escaped, so that nothing the model
//! wrote can become markup of its own (a test in the window's binary checks
//! that every block parses with Slint). Links are shown for what they are, and only `http`, `https` and
//! `mailto` addresses are links at all; opening one is the person's click
//! (see [`link_target`]).
//!
//! Everything is bounded: the source is read up to [`MAX_SOURCE_BYTES`], a
//! paragraph or cell shows at most [`MAX_TEXT_CHARS`] characters, a code
//! block [`MAX_CODE_SHOWN`] (its full text is kept for the copy button, up
//! to the source limit), a table [`MAX_TABLE_CELLS`] cells and the reply
//! [`MAX_BLOCKS`] blocks; [`Rendered::clipped`] says when any of it was cut.

use aster_markdown::preview::{self, Alignment, Block, BlockKind, Inline, Item};
use serde_json::Value;

/// The most of an answer that is read for display, in bytes.
pub const MAX_SOURCE_BYTES: usize = 200_000;
/// The most characters one paragraph, heading or table cell shows.
pub const MAX_TEXT_CHARS: usize = 8_000;
/// The most characters of a code block shown (all of it is copied).
pub const MAX_CODE_SHOWN: usize = 20_000;
/// The most cells of a table that are shown.
pub const MAX_TABLE_CELLS: usize = 600;
/// The most blocks of an answer.
pub const MAX_BLOCKS: usize = 1_500;

/// What a block is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Paragraph,
    /// 1 to 6.
    Heading(u8),
    Code,
    Table,
    Rule,
}

/// One row of the conversation's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayBlock {
    pub kind: Kind,
    /// How many lists deep the block sits (0 outside lists).
    pub indent: u8,
    /// How many quotes deep.
    pub quote: u8,
    /// The bullet or number in front of the first block of a list item.
    pub marker: String,
    /// A paragraph or heading as markup for styled text.
    pub markup: String,
    /// The same without markup, the fallback when markup does not parse.
    pub plain: String,
    /// A code block: its language (as written) and its whole text.
    pub language: String,
    pub code: String,
    /// What of the code is shown (the first [`MAX_CODE_SHOWN`] characters).
    pub shown: String,
    /// A table: the number of columns, and the cells row by row (the head
    /// row first) as `(markup, plain)`.
    pub columns: usize,
    pub cells: Vec<(String, String)>,
    /// A table: the head row is the first `columns` cells.
    pub right_aligned: Vec<bool>,
}

impl DisplayBlock {
    fn new(kind: Kind, context: &Context) -> Self {
        Self {
            kind,
            indent: context.indent,
            quote: context.quote,
            marker: String::new(),
            markup: String::new(),
            plain: String::new(),
            language: String::new(),
            code: String::new(),
            shown: String::new(),
            columns: 0,
            cells: Vec::new(),
            right_aligned: Vec::new(),
        }
    }
}

/// An answer, ready to draw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    pub blocks: Vec<DisplayBlock>,
    /// Some of the answer is not shown: it was longer than the limits.
    pub clipped: bool,
}

#[derive(Clone, Copy, Default)]
struct Context {
    indent: u8,
    quote: u8,
}

struct Run {
    blocks: Vec<DisplayBlock>,
    clipped: bool,
}

/// Read an answer's Markdown into blocks.
pub fn render_markdown(source: &str) -> Rendered {
    let (source, mut clipped) = clip_source(source);
    let tree = preview::outline(source);
    let mut run = Run {
        blocks: Vec::new(),
        clipped: false,
    };
    walk(&tree.blocks, Context::default(), &mut run);
    clipped |= run.clipped;
    Rendered {
        blocks: run.blocks,
        clipped,
    }
}

/// The part of `source` that is read: at most [`MAX_SOURCE_BYTES`], cut at
/// the last line break when that loses little, always on a character
/// boundary.
fn clip_source(source: &str) -> (&str, bool) {
    if source.len() <= MAX_SOURCE_BYTES {
        return (source, false);
    }
    let mut end = MAX_SOURCE_BYTES;
    while !source.is_char_boundary(end) {
        end -= 1;
    }
    if let Some(line) = source[..end].rfind('\n')
        && line > end / 2
    {
        end = line;
    }
    (&source[..end], true)
}

fn walk(blocks: &[Block], context: Context, run: &mut Run) {
    for block in blocks {
        if run.blocks.len() >= MAX_BLOCKS {
            run.clipped = true;
            return;
        }
        match &block.kind {
            BlockKind::Paragraph(inline) => {
                let mut out = DisplayBlock::new(Kind::Paragraph, &context);
                fill_text(&mut out, inline, false, run);
                run.blocks.push(out);
            }
            BlockKind::Heading { level, text } => {
                let mut out = DisplayBlock::new(Kind::Heading((*level).clamp(1, 6)), &context);
                fill_text(&mut out, text, true, run);
                run.blocks.push(out);
            }
            BlockKind::Code { language, text } => {
                let mut out = DisplayBlock::new(Kind::Code, &context);
                out.language = language.chars().take(32).collect();
                let text = text.strip_suffix('\n').unwrap_or(text);
                out.code = text.to_owned();
                let shown: String = text.chars().take(MAX_CODE_SHOWN).collect();
                if shown.len() < text.len() {
                    run.clipped = true;
                }
                out.shown = shown;
                run.blocks.push(out);
            }
            BlockKind::Quote(inner) => walk(
                inner,
                Context {
                    quote: context.quote.saturating_add(1).min(6),
                    ..context
                },
                run,
            ),
            BlockKind::Callout { blocks: inner, .. } => walk(
                inner,
                Context {
                    quote: context.quote.saturating_add(1).min(6),
                    ..context
                },
                run,
            ),
            BlockKind::List { start, items, .. } => {
                for (index, item) in items.iter().enumerate() {
                    if run.blocks.len() >= MAX_BLOCKS {
                        run.clipped = true;
                        return;
                    }
                    let marker = match (item.task, start) {
                        (Some(true), _) => "[x]".to_owned(),
                        (Some(false), _) => "[ ]".to_owned(),
                        (None, Some(first)) => format!("{}.", first + index as u64),
                        (None, None) if context.indent.is_multiple_of(2) => "•".to_owned(),
                        (None, None) => "–".to_owned(),
                    };
                    list_item(item, marker, context, run);
                }
            }
            BlockKind::Table {
                alignments,
                head,
                rows,
            } => table(alignments, head, rows, &context, run),
            BlockKind::Rule => run.blocks.push(DisplayBlock::new(Kind::Rule, &context)),
            BlockKind::Image { description, .. } => {
                let mut out = DisplayBlock::new(Kind::Paragraph, &context);
                let text = if description.trim().is_empty() {
                    "…"
                } else {
                    description.as_str()
                };
                let inline = Inline {
                    text: text.to_owned(),
                    runs: Vec::new(),
                };
                fill_text(&mut out, &inline, false, run);
                out.markup = format!("*{}*", out.markup);
                run.blocks.push(out);
            }
            BlockKind::Footnotes(notes) => {
                for note in notes {
                    let item = Item {
                        task: None,
                        blocks: note.blocks.clone(),
                        source: note.source.clone(),
                    };
                    list_item(&item, format!("{}.", note.number), context, run);
                }
            }
            BlockKind::FrontMatter(lines) => {
                let mut out = DisplayBlock::new(Kind::Code, &context);
                out.language = "yaml".to_owned();
                let text: Vec<String> = lines
                    .iter()
                    .map(|line| match line {
                        preview::FrontMatterLine::Field { key, value } => format!("{key}: {value}"),
                        preview::FrontMatterLine::Text(text) => text.clone(),
                    })
                    .collect();
                out.code = text.join("\n");
                out.shown = out.code.chars().take(MAX_CODE_SHOWN).collect();
                run.blocks.push(out);
            }
        }
    }
}

/// The blocks of one list item, one list deeper, the marker on the first.
fn list_item(item: &Item, marker: String, context: Context, run: &mut Run) {
    let inner = Context {
        indent: context.indent.saturating_add(1).min(8),
        ..context
    };
    let before = run.blocks.len();
    walk(&item.blocks, inner, run);
    match run.blocks.get_mut(before) {
        Some(first) if first.marker.is_empty() && first.indent == inner.indent => {
            first.marker = marker;
        }
        _ => {
            // An empty item, or one that starts with another list: the
            // marker stands in a row of its own.
            let mut empty = DisplayBlock::new(Kind::Paragraph, &inner);
            empty.marker = marker;
            run.blocks.insert(before.min(run.blocks.len()), empty);
        }
    }
}

fn table(
    alignments: &[Alignment],
    head: &[Inline],
    rows: &[Vec<Inline>],
    context: &Context,
    run: &mut Run,
) {
    let columns = head
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0))
        .clamp(1, 12);
    let mut out = DisplayBlock::new(Kind::Table, context);
    out.columns = columns;
    out.right_aligned = (0..columns)
        .map(|column| matches!(alignments.get(column), Some(Alignment::Right)))
        .collect();
    let cell = |inline: Option<&Inline>, bold: bool, run: &mut Run| {
        let mut block = DisplayBlock::new(Kind::Paragraph, context);
        if let Some(inline) = inline {
            fill_text(&mut block, inline, bold, run);
        }
        (block.markup, block.plain)
    };
    for column in 0..columns {
        let pair = cell(head.get(column), true, run);
        out.cells.push(pair);
    }
    for row in rows {
        if out.cells.len() + columns > MAX_TABLE_CELLS {
            run.clipped = true;
            break;
        }
        for column in 0..columns {
            let pair = cell(row.get(column), false, run);
            out.cells.push(pair);
        }
    }
    run.blocks.push(out);
}

/// The markup and plain text of an inline, into `block`.
fn fill_text(block: &mut DisplayBlock, inline: &Inline, bold: bool, run: &mut Run) {
    let (markup, plain, clipped) = inline_markup(inline, MAX_TEXT_CHARS);
    run.clipped |= clipped;
    block.markup = if bold && !markup.trim().is_empty() {
        format!("**{markup}**")
    } else {
        markup
    };
    block.plain = plain;
}

// --- Inline text as markup -------------------------------------------------------

/// Write an inline as markup for styled text. At most `limit` characters
/// of its text are used; the third value says whether it was cut.
pub fn inline_markup(inline: &Inline, limit: usize) -> (String, String, bool) {
    let mut markup = String::new();
    let mut plain = String::new();
    let mut left = limit;
    let mut clipped = false;
    let mut at = 0;
    let text = inline.text.as_str();
    let piece = |markup: &mut String,
                 plain: &mut String,
                 piece: &str,
                 run: Option<&preview::Run>,
                 left: &mut usize,
                 clipped: &mut bool| {
        if piece.is_empty() {
            return;
        }
        let mut taken: String = piece.chars().take(*left).collect();
        let cut = taken.len() < piece.len();
        *left -= taken.chars().count();
        if cut {
            *clipped = true;
            taken.push('…');
        }
        plain.push_str(&taken);
        markup.push_str(&styled(&taken, run));
    };
    for run in &inline.runs {
        if left == 0 {
            clipped = true;
            break;
        }
        let range = run.range.start.min(text.len())..run.range.end.min(text.len());
        if range.start < at || range.start > range.end {
            continue;
        }
        if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
            continue;
        }
        piece(
            &mut markup,
            &mut plain,
            &text[at..range.start],
            None,
            &mut left,
            &mut clipped,
        );
        piece(
            &mut markup,
            &mut plain,
            &text[range.clone()],
            Some(run),
            &mut left,
            &mut clipped,
        );
        at = range.end;
    }
    if left > 0 && at <= text.len() && text.is_char_boundary(at) {
        piece(
            &mut markup,
            &mut plain,
            &text[at..],
            None,
            &mut left,
            &mut clipped,
        );
    } else if at < text.len() {
        clipped = true;
    }
    (markup, plain, clipped)
}

/// One stretch of text in its style.
fn styled(text: &str, run: Option<&preview::Run>) -> String {
    let Some(run) = run else {
        return escape(text);
    };
    let style = run.style;
    if style.code {
        return code_span(text);
    }
    let (lead, core, trail) = split_space(text);
    if core.is_empty() {
        return escape(text);
    }
    let mut inner = escape(core);
    if style.strike {
        inner = format!("~~{inner}~~");
    }
    if style.emphasis || style.image {
        inner = format!("*{inner}*");
    }
    if style.strong {
        inner = format!("**{inner}**");
    }
    if let Some(destination) = run.link.as_deref().and_then(link_target) {
        inner = format!("[{inner}]({})", encode_destination(&destination));
    }
    format!("{}{inner}{}", escape(lead), escape(trail))
}

/// `text` as leading space, the rest, and trailing space.
fn split_space(text: &str) -> (&str, &str, &str) {
    let core = text.trim();
    if core.is_empty() {
        return (text, "", "");
    }
    let start = text.len() - text.trim_start().len();
    let end = text.trim_end().len();
    (&text[..start], &text[start..end], &text[end..])
}

/// Text that is shown as it is: every ASCII punctuation mark is escaped,
/// which Markdown always reads as the mark itself, and a line break is a
/// hard break.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\\n"),
            '\r' => {}
            c if c.is_ascii_punctuation() => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// Inline code: the fence is longer than any run of backticks inside.
fn code_span(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    let mut longest = 0;
    let mut current = 0;
    for c in text.chars() {
        if c == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    let fence = "`".repeat(longest + 1);
    if text.starts_with('`') || text.ends_with('`') {
        format!("{fence} {text} {fence}")
    } else {
        format!("{fence}{text}{fence}")
    }
}

/// The address of a link as the panel may open it: `http`, `https` or
/// `mailto`, as written (spaces and control characters make it not one).
/// Anything else (`file:`, `javascript:`, `tel:`, a relative path, an
/// anchor) is shown as text only.
pub fn link_target(address: &str) -> Option<String> {
    let address = address.trim();
    if address.len() > 2_000 || address.chars().any(|c| c.is_control() || c == ' ') {
        return None;
    }
    let lower = address.to_ascii_lowercase();
    let allowed = ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme));
    // Something must follow the scheme.
    let rest = address.split_once(':').map_or("", |(_, rest)| rest);
    (allowed && !rest.trim_start_matches('/').is_empty()).then(|| address.to_owned())
}

/// A link destination in markup: the characters that could end it early
/// are written as escapes.
fn encode_destination(address: &str) -> String {
    let mut out = String::with_capacity(address.len());
    for c in address.chars() {
        match c {
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '\\' => out.push_str("%5C"),
            '"' => out.push_str("%22"),
            '[' => out.push_str("%5B"),
            ']' => out.push_str("%5D"),
            c => out.push(c),
        }
    }
    out
}

// --- Tool rows -------------------------------------------------------------------

/// The longest summary of a call's arguments, in characters.
pub const MAX_SUMMARY_CHARS: usize = 60;
/// The longest result shown under a tool row, in characters and lines.
pub const MAX_RESULT_CHARS: usize = 700;
pub const MAX_RESULT_LINES: usize = 14;

/// `text` on one line (runs of white space become one space), at most `max`
/// characters, with `…` where it was cut.
pub fn one_line(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() {
            space = !out.is_empty();
            continue;
        }
        if space {
            if count + 1 >= max {
                out.push('…');
                return out;
            }
            out.push(' ');
            count += 1;
            space = false;
        }
        if count >= max {
            out.push('…');
            return out;
        }
        out.push(c);
        count += 1;
    }
    out
}

/// A result for the disclosure under a tool row: secrets masked as the
/// assistant masks what it sends, at most [`MAX_RESULT_LINES`] lines and
/// [`MAX_RESULT_CHARS`] characters, `…` where it was cut.
pub fn clip_result(text: &str) -> String {
    let masked = aster_ai::redact(text).text;
    let mut out = String::new();
    let mut count = 0;
    for (line_number, line) in masked.lines().enumerate() {
        if line_number >= MAX_RESULT_LINES {
            out.push('…');
            return out;
        }
        if line_number > 0 {
            out.push('\n');
        }
        for c in line.chars() {
            if count >= MAX_RESULT_CHARS {
                out.push('…');
                return out;
            }
            out.push(if c.is_control() { ' ' } else { c });
            count += 1;
        }
    }
    out
}

/// What a call is about, on one line: the document, a range, the first
/// words of the text it writes or looks for. Never longer than
/// [`MAX_SUMMARY_CHARS`] characters, secrets masked like the rest of what
/// the panel shows.
pub fn summarize_args(args: &Value, document: Option<&str>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(title) = document.filter(|title| !title.trim().is_empty()) {
        parts.push(one_line(title, 24));
    }
    let number = |name: &str| args.get(name).and_then(Value::as_u64);
    let text = |name: &str| {
        args.get(name)
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
    };
    if let Some(sheet) = text("sheet") {
        let range = text("range")
            .or_else(|| text("start"))
            .or_else(|| text("cell"));
        parts.push(match range {
            Some(range) => format!("{}!{}", one_line(sheet, 14), one_line(range, 14)),
            None => one_line(sheet, 20),
        });
    } else if let Some(range) = text("range").or_else(|| text("cell")) {
        parts.push(one_line(range, 20));
    }
    let span = |first: &str, last: &str| match (number(first), number(last)) {
        (Some(a), Some(b)) if a != b => Some(format!("{a}–{b}")),
        (Some(a), _) => Some(a.to_string()),
        _ => None,
    };
    if let Some(span) = span("start_line", "end_line")
        .or_else(|| span("start_block", "end_block"))
        .or_else(|| span("start_slide", "end_slide"))
        .or_else(|| span("block", "end_block"))
        .or_else(|| number("slide").map(|n| n.to_string()))
        .or_else(|| number("line").map(|n| n.to_string()))
        .or_else(|| number("page").map(|n| n.to_string()))
    {
        parts.push(format!("#{span}"));
    }
    let words = [
        "text", "replace", "find", "query", "phrase", "title", "path", "body",
    ]
    .iter()
    .find_map(|name| text(name))
    .or_else(|| {
        args.get("paragraphs")
            .and_then(Value::as_array)
            .and_then(|list| list.first())
            .and_then(Value::as_str)
    });
    if let Some(words) = words {
        parts.push(format!("“{}”", one_line(words, 28)));
    }
    let joined = parts.join(" · ");
    aster_ai::redact(&one_line(&joined, MAX_SUMMARY_CHARS)).text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn kinds(rendered: &Rendered) -> Vec<Kind> {
        rendered.blocks.iter().map(|b| b.kind).collect()
    }

    #[test]
    fn each_kind_of_block_becomes_a_display_block() {
        let source = "# Title\n\nA paragraph with **bold**, *italic* and `code`.\n\n\
                      - one\n- two\n  - nested\n\n1. first\n2. second\n\n> quoted\n\n\
                      | a | b |\n|---|--:|\n| 1 | 2 |\n\n---\n\n```rust\nfn main() {}\n```\n";
        let rendered = render_markdown(source);
        assert!(!rendered.clipped);
        assert_eq!(
            kinds(&rendered),
            vec![
                Kind::Heading(1),
                Kind::Paragraph,
                Kind::Paragraph,
                Kind::Paragraph,
                Kind::Paragraph,
                Kind::Paragraph,
                Kind::Paragraph,
                Kind::Paragraph,
                Kind::Table,
                Kind::Rule,
                Kind::Code,
            ]
        );
        let paragraph = &rendered.blocks[1];
        assert_eq!(paragraph.plain, "A paragraph with bold, italic and code.");
        assert!(paragraph.markup.contains("**bold**"));
        assert!(paragraph.markup.contains("*italic*"));
        assert!(paragraph.markup.contains("`code`"));
        // Lists: markers on the first block of an item, nesting by indent.
        let list: Vec<(&str, u8)> = rendered.blocks[2..7]
            .iter()
            .map(|b| (b.marker.as_str(), b.indent))
            .collect();
        assert_eq!(
            list,
            vec![("•", 1), ("•", 1), ("–", 2), ("1.", 1), ("2.", 1)]
        );
        assert_eq!(rendered.blocks[7].quote, 1);
        let table = &rendered.blocks[8];
        assert_eq!(table.columns, 2);
        assert_eq!(table.cells.len(), 4);
        assert_eq!(table.cells[3].1, "2");
        assert_eq!(table.right_aligned, vec![false, true]);
        let code = &rendered.blocks[10];
        assert_eq!(code.language, "rust");
        assert_eq!(code.code, "fn main() {}");
        assert_eq!(code.shown, "fn main() {}");
    }

    #[test]
    fn a_reply_that_ends_inside_a_code_fence_is_a_code_block() {
        let rendered = render_markdown("Here is code:\n\n```python\nprint('hi')\nfor x in");
        assert_eq!(kinds(&rendered), vec![Kind::Paragraph, Kind::Code]);
        assert_eq!(rendered.blocks[1].code, "print('hi')\nfor x in");
        assert_eq!(rendered.blocks[1].language, "python");
    }

    #[test]
    fn a_reply_that_ends_inside_a_table_shows_what_is_there() {
        let rendered = render_markdown("| name | size |\n|------|------|\n| a.md | 12");
        assert_eq!(kinds(&rendered), vec![Kind::Table]);
        let table = &rendered.blocks[0];
        assert_eq!(table.columns, 2);
        // The head and the half row, padded to the width of the table.
        assert_eq!(table.cells.len(), 4);
        assert_eq!(table.cells[2].1, "a.md");
        // Before the line under the head arrives, it is still text.
        let early = render_markdown("| name | size |\n");
        assert_eq!(kinds(&early), vec![Kind::Paragraph]);
        // An unfinished bold or link stays as written.
        let open = render_markdown("**not closed and [a link](http://exa");
        assert_eq!(kinds(&open), vec![Kind::Paragraph]);
        assert!(open.blocks[0].plain.contains("not closed"));
    }

    #[test]
    fn only_web_and_mail_addresses_are_links() {
        let rendered = render_markdown(
            "[web](https://example.com/a_b) [mail](mailto:a@example.com) [bad](javascript:alert(1)) \
             [file](file:///etc/passwd) [rel](../x.md) [tel](tel:123) [sp](http://a b)",
        );
        let markup = &rendered.blocks[0].markup;
        assert!(
            markup.contains("[web](https://example.com/a_b)"),
            "{markup}"
        );
        assert!(markup.contains("[mail](mailto:a@example.com)"), "{markup}");
        for gone in ["javascript", "file:", "../x.md", "tel:"] {
            assert!(!markup.contains(&format!("]({gone}")), "{gone}: {markup}");
            assert!(!markup.contains(&format!("]({gone}")), "{markup}");
        }
        // The words of a link that is not one stay.
        assert!(rendered.blocks[0].plain.contains("bad"));
        assert_eq!(
            link_target("https://example.com"),
            Some("https://example.com".into())
        );
        assert_eq!(
            link_target("HTTP://EXAMPLE.COM"),
            Some("HTTP://EXAMPLE.COM".into())
        );
        for no in [
            "javascript:alert(1)",
            "data:text/html,x",
            "file:///x",
            "ftp://x.org",
            "https://",
            "https://a b",
            "",
            "#anchor",
        ] {
            assert_eq!(link_target(no), None, "{no}");
        }
    }

    #[test]
    fn what_the_model_writes_cannot_become_markup() {
        let rendered = render_markdown(
            "1\\. not a list <u>x</u> <font color=\"red\">y</font> &amp; \\* \\_ \\[ ] # 1. a\\\nb",
        );
        let block = &rendered.blocks[0];
        // Raw tags are shown as code, never read as tags.
        assert!(block.markup.contains("`<u>`"), "{}", block.markup);
        assert!(
            block.markup.contains("`<font color=\"red\">`"),
            "{}",
            block.markup
        );
    }

    #[test]
    fn a_busy_reply_is_read_into_blocks() {
        let source = "# H1 `x`\n\n## **b** and *i* and ~~s~~ and `a``b` and ``` `edge` ```\n\n\
                      Line one  \nline two\\\nline three\n\n- [ ] todo **x**\n- [x] done\n\n\
                      > quote with [link](https://a.example/p(1)) and <b>html</b>\n\n\
                      | `a` | **b** |\n|:--|--:|\n| <i>x</i> | [m](mailto:a@b.c) |\n\n\
                      ![alt text](pic.png)\n\nfoot[^1]\n\n[^1]: the note\n\n\
                      $$x^2$$\n\n<div>raw html</div>\n\n中文**加粗**中文，*斜体*。\n";
        let rendered = render_markdown(source);
        assert!(rendered.blocks.len() > 8);
    }

    #[test]
    fn a_very_long_line_and_a_huge_reply_are_cut() {
        let long = "word ".repeat(100_000);
        let rendered = render_markdown(&long);
        assert!(rendered.clipped);
        let block = &rendered.blocks[0];
        assert!(block.plain.chars().count() <= MAX_TEXT_CHARS + 1);
        assert!(block.markup.len() <= 2 * MAX_TEXT_CHARS + 16);

        let megabyte = "A paragraph of some words in it.\n\n".repeat(30_000);
        assert!(megabyte.len() > 1_000_000);
        let started = std::time::Instant::now();
        let rendered = render_markdown(&megabyte);
        assert!(rendered.clipped);
        assert!(rendered.blocks.len() <= MAX_BLOCKS);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );

        let code = format!("```\n{}\n```", "x".repeat(150_000));
        let rendered = render_markdown(&code);
        let block = &rendered.blocks[0];
        assert_eq!(block.code.len(), 150_000);
        assert_eq!(block.shown.len(), MAX_CODE_SHOWN);
        assert!(rendered.clipped);

        let many: String = (0..2_000).map(|n| format!("- item {n}\n")).collect();
        let rendered = render_markdown(&many);
        assert!(rendered.blocks.len() <= MAX_BLOCKS);
        assert!(rendered.clipped);

        let wide: String = format!(
            "|{}|\n|{}|\n{}",
            "a|".repeat(9),
            "-|".repeat(9),
            (0..400)
                .map(|_| format!("|{}\n", "x|".repeat(9)))
                .collect::<String>()
        );
        let rendered = render_markdown(&wide);
        assert!(rendered.blocks[0].cells.len() <= MAX_TABLE_CELLS);
        assert!(rendered.clipped);
    }

    #[test]
    fn a_twenty_kilobyte_reply_is_read_quickly() {
        let reply = "Some **bold** text, a [link](https://example.com) and `code`.\n\n- item\n\n"
            .repeat(300);
        assert!(reply.len() > 20_000);
        let started = std::time::Instant::now();
        for _ in 0..4 {
            render_markdown(&reply);
        }
        // Four reads a second is the most the panel asks for.
        assert!(
            started.elapsed() < std::time::Duration::from_millis(1_500),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn one_line_never_exceeds_its_clip() {
        for max in [1, 5, 28, 60] {
            for text in [
                "short",
                "a longer text with many words in it, going on and on and on",
                "  spaced \n out \t text  ",
                "中文很长的一段文字，用来检查按字符计算而不是按字节计算。",
                "",
            ] {
                let line = one_line(text, max);
                assert!(line.chars().count() <= max + 1, "{max}: {line:?}");
                assert!(!line.contains('\n'));
            }
        }
        assert_eq!(one_line("  a \n b  ", 20), "a b");
    }

    #[test]
    fn a_summary_never_holds_more_than_its_clip() {
        let huge = "x".repeat(50_000);
        let calls = [
            json!({"document": "1", "start_line": 3, "end_line": 9, "text": huge}),
            json!({"sheet": "Sheet1", "start": "B2", "rows": [["a"]]}),
            json!({"find": huge, "replace": huge, "regex": false}),
            json!({"paragraphs": [huge], "block": 4}),
            json!({"path": format!("/very/long/{huge}")}),
            json!({"slide": 2, "text": "新的标题"}),
            json!({}),
        ];
        for call in &calls {
            let summary = one_summary(call, Some(&huge));
            assert!(
                summary.chars().count() <= MAX_SUMMARY_CHARS + 1,
                "{summary}"
            );
            assert!(!summary.contains('\n'));
        }
        assert_eq!(
            summarize_args(
                &json!({"start_line": 3, "end_line": 9, "text": "New heading here"}),
                Some("notes.md")
            ),
            "notes.md · #3–9 · “New heading here”"
        );
        assert_eq!(
            summarize_args(&json!({"sheet": "Budget", "start": "B2"}), Some("q3.xlsx")),
            "q3.xlsx · Budget!B2"
        );
        assert_eq!(summarize_args(&json!({"slide": 2}), None), "#2");
        assert_eq!(summarize_args(&json!({}), None), "");
        // A secret in the words is masked.
        let masked = summarize_args(&json!({"text": "password=hunter22 and more"}), None);
        assert!(!masked.contains("hunter22"), "{masked}");
    }

    fn one_summary(call: &Value, document: Option<&str>) -> String {
        summarize_args(call, document)
    }

    #[test]
    fn a_result_is_clipped_and_its_secrets_are_masked() {
        let long: String = (0..200)
            .map(|n| format!("line {n} of the result\n"))
            .collect();
        let shown = clip_result(&long);
        assert!(shown.lines().count() <= MAX_RESULT_LINES + 1);
        assert!(shown.chars().count() <= MAX_RESULT_CHARS + MAX_RESULT_LINES + 1);
        assert!(shown.ends_with('…'));
        let one_huge = "y".repeat(100_000);
        assert!(clip_result(&one_huge).chars().count() <= MAX_RESULT_CHARS + 1);
        let secret = clip_result("token: ghp_abcdefghijklmnopqrstuvwxyz0123456789 end");
        assert!(!secret.contains("ghp_abcdef"), "{secret}");
        assert_eq!(clip_result("short"), "short");
    }
}
