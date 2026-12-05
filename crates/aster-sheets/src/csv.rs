//! Comma-, semicolon-, tab- and pipe-separated text as a sheet, and a sheet
//! as such text.
//!
//! This module works on text that is already decoded (the application reads
//! the bytes and picks the encoding) and knows nothing of files.
//!
//! # Reading
//!
//! [`detect_delimiter`] looks at the first records of the text, with quotes
//! taken into account, and picks the delimiter that splits them into the same
//! number of fields most consistently. [`parse`] reads RFC 4180: a field may
//! be quoted, a doubled quote inside is one quote, and a quoted field may hold
//! the delimiter and line breaks. A quote in the middle of an unquoted field
//! is part of it; text after the closing quote of a quoted field joins it;
//! an unterminated quote runs to the end of the text. Records end with CRLF,
//! LF or CR, whichever the file uses (a file may mix them).
//!
//! A field becomes a value by these rules, which differ from Excel's on
//! purpose, so that nothing is lost and no file can run a formula the person
//! did not write:
//!
//! - a **quoted** field is always text (Excel reads `"12"` as a number);
//! - an unquoted field is a **number** only if it is plain decimal digits with
//!   an optional minus sign and an optional fraction, no leading zero before
//!   other digits (`007` is text), at most 15 significant digits, and no
//!   exponent (`1e5` is text), no thousands separators, no sign other than
//!   minus, no spaces around it; `-0` is text. In a file whose delimiter is
//!   `;` and whose numbers use a decimal comma, the comma is the decimal mark
//!   (and a dot is not);
//! - `TRUE` and `FALSE` in any case are logical values;
//! - everything else is text, a field starting with `=` too (it stays a text
//!   cell: it is never calculated), and so are dates and percentages (Excel
//!   converts them);
//! - an empty field is no cell.
//!
//! A field of more than 32,767 characters, a record past row 1,048,576, a
//! field past column 16,384 or a cell past [`MAX_CELLS`] does not fit Excel's
//! sheet; [`Report`] counts what was left out.
//!
//! # Writing
//!
//! [`write`] puts one sheet back as text with the [`Layout`] the file had:
//! delimiter, line ending, a final line break or not, every field quoted or
//! only those that need it, the decimal mark. Fields are quoted only when they
//! hold the delimiter, a quote or a line break, or when they are text that
//! would read back as a number or a logical value. Numbers are written as
//! Excel's General format writes them in a file, to 15 significant digits
//! (not as the cell's number format shows them, which Excel does); a cell with
//! a date or time format is written as the text it shows, so it does not
//! become 45292. Formula cells are written as their values. Rows are padded to
//! the width of the sheet, as Excel does, unless the file read was ragged.
//!
//! What a file in this format cannot hold is [`Loss`].

use std::sync::Arc;

use crate::address::{MAX_COLUMNS, MAX_ROWS};
use crate::model::{Cell, Sheet, SheetBuilder, SheetKind, Value, Workbook};

/// The delimiters that are looked for, in the order that wins a tie.
pub const DELIMITERS: [char; 4] = [',', ';', '\t', '|'];
/// What Excel allows in a cell.
pub const MAX_FIELD_CHARS: usize = 32_767;
/// Cells with something in them that are read; the rest is left out. The
/// memory of a sheet is its cells, so this keeps a hostile file from using
/// all of it.
pub const MAX_CELLS: usize = 10_000_000;
/// How much of the start of the text [`detect_delimiter`] looks at.
const SAMPLE_BYTES: usize = 64 * 1024;
const SAMPLE_RECORDS: usize = 40;

/// The line break that ends records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Eol {
    #[default]
    Lf,
    CrLf,
    Cr,
}

impl Eol {
    pub fn as_str(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::CrLf => "\r\n",
            Eol::Cr => "\r",
        }
    }
}

/// How a file was laid out, to write it the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub delimiter: char,
    /// The most common record ending.
    pub eol: Eol,
    /// The text ends with a record ending.
    pub final_eol: bool,
    /// Every field was quoted, the empty ones too.
    pub quote_all: bool,
    /// The records did not all have the same number of fields: they are
    /// written without padding.
    pub ragged: bool,
    /// Numbers use a comma for the decimal point.
    pub decimal_comma: bool,
    /// More than one style of record ending was used; one is written.
    pub mixed_eol: bool,
}

impl Default for Layout {
    /// What a new file gets: comma, CRLF as Excel writes it, a final line
    /// break, quotes where needed.
    fn default() -> Self {
        Self {
            delimiter: ',',
            eol: Eol::CrLf,
            final_eol: true,
            quote_all: false,
            ragged: false,
            decimal_comma: false,
            mixed_eol: false,
        }
    }
}

/// What did not fit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub rows: u64,
    pub cells: u64,
    /// Records past the last row of a sheet, not read.
    pub rows_left_out: u64,
    /// The most fields of any record past the last column.
    pub columns_left_out: u64,
    /// Fields cut to the length of a cell.
    pub fields_cut: u64,
    /// Cells past [`MAX_CELLS`], not read.
    pub cells_left_out: u64,
    /// The quote of a field was never closed.
    pub unterminated: bool,
}

impl Report {
    /// Something of the file is not in the sheet.
    pub fn left_out(&self) -> bool {
        self.rows_left_out > 0
            || self.columns_left_out > 0
            || self.fields_cut > 0
            || self.cells_left_out > 0
    }
}

/// A sheet read from text.
#[derive(Debug)]
pub struct Parsed {
    pub sheet: Sheet,
    pub layout: Layout,
    pub report: Report,
}

/// The delimiter the first records of `text` are split into fields best by:
/// the one that gives most records the same number of fields, more than one.
/// A text with none of them is comma. A tie goes to the earlier of
/// [`DELIMITERS`].
pub fn detect_delimiter(text: &str) -> char {
    let sample = sample_of(text);
    let mut best: Option<(usize, usize, char)> = None;
    for delimiter in DELIMITERS {
        let counts = field_counts(sample, delimiter);
        // The most common count above one, and how many records have it.
        let mut modal: Option<(usize, usize)> = None;
        for &count in counts.iter().filter(|c| **c > 1) {
            let same = counts.iter().filter(|c| **c == count).count();
            if modal.is_none_or(|(n, c)| same > n || (same == n && count > c)) {
                modal = Some((same, count));
            }
        }
        if let Some((same, count)) = modal
            && best.is_none_or(|(n, c, _)| same > n || (same == n && count > c))
        {
            best = Some((same, count, delimiter));
        }
    }
    best.map_or(',', |(_, _, delimiter)| delimiter)
}

/// The start of `text`, cut at a char boundary.
fn sample_of(text: &str) -> &str {
    let mut end = text.len().min(SAMPLE_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// How many fields each of the first records of `sample` has.
fn field_counts(sample: &str, delimiter: char) -> Vec<usize> {
    let mut counts = Vec::new();
    let mut scanner = Scanner::new(sample, delimiter);
    while counts.len() < SAMPLE_RECORDS {
        let mut fields = 0;
        let mut seen_any = false;
        loop {
            let Some(end) = scanner.field(|_, _| {}) else {
                break;
            };
            fields += 1;
            seen_any = true;
            if end != Stop::Delimiter {
                break;
            }
        }
        if !seen_any {
            break;
        }
        counts.push(fields);
    }
    // A last record cut off by the end of the sample may be short.
    if sample.len() >= SAMPLE_BYTES && counts.len() > 1 {
        counts.pop();
    }
    counts
}

/// Whether a file with `;` as its delimiter writes its numbers with a decimal
/// comma: some field looks like `1,5`, none like `1.5`.
fn detect_decimal_comma(text: &str, delimiter: char) -> bool {
    if delimiter == ',' {
        return false;
    }
    let sample = sample_of(text);
    let (mut comma, mut dot) = (0, 0);
    for field in sample
        .split(['\n', '\r', delimiter])
        .take(SAMPLE_RECORDS * 64)
    {
        match plain_decimal(field.trim_matches('"')) {
            Some(Mark::Comma) => comma += 1,
            Some(Mark::Dot) => dot += 1,
            None => {}
        }
    }
    comma > 0 && dot == 0
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Dot,
    Comma,
}

/// A number with a fraction, and which mark it uses.
fn plain_decimal(field: &str) -> Option<Mark> {
    let body = field.strip_prefix('-').unwrap_or(field);
    let (int, frac, mark) = if let Some((i, f)) = body.split_once('.') {
        (i, f, Mark::Dot)
    } else {
        let (i, f) = body.split_once(',')?;
        (i, f, Mark::Comma)
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(int) && digits(frac)).then_some(mark)
}

/// Why a field ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stop {
    Delimiter,
    /// A record ending, which it is.
    Eol(Eol),
    /// The end of the text.
    End,
}

/// Walks the fields of a text.
struct Scanner<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    delimiter: u8,
    /// A multi-byte delimiter is not supported: the four are ASCII.
    done: bool,
    unterminated: bool,
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str, delimiter: char) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            at: 0,
            delimiter: delimiter as u8,
            done: text.is_empty(),
            unterminated: false,
        }
    }

    /// The next field: its text and whether it was quoted go to `emit`,
    /// borrowed from the text when nothing had to be unescaped. `None` when
    /// the text is used up.
    fn field(&mut self, mut emit: impl FnMut(std::borrow::Cow<'a, str>, bool)) -> Option<Stop> {
        if self.done {
            return None;
        }
        let bytes = self.bytes;
        let start = self.at;
        let quoted = bytes.get(start) == Some(&b'"');
        let (content, quoted) = if quoted {
            let mut out = String::new();
            let mut at = start + 1;
            loop {
                match memchr(b'"', &bytes[at..]) {
                    None => {
                        out.push_str(&self.text[at..]);
                        at = bytes.len();
                        self.unterminated = true;
                        break;
                    }
                    Some(found) => {
                        out.push_str(&self.text[at..at + found]);
                        at += found + 1;
                        if bytes.get(at) == Some(&b'"') {
                            out.push('"');
                            at += 1;
                        } else {
                            break;
                        }
                    }
                }
            }
            // Whatever follows the closing quote up to the delimiter joins
            // the field.
            let tail = at;
            while at < bytes.len()
                && bytes[at] != self.delimiter
                && bytes[at] != b'\n'
                && bytes[at] != b'\r'
            {
                at += 1;
            }
            out.push_str(&self.text[tail..at]);
            self.at = at;
            (std::borrow::Cow::Owned(out), true)
        } else {
            let mut at = start;
            while at < bytes.len()
                && bytes[at] != self.delimiter
                && bytes[at] != b'\n'
                && bytes[at] != b'\r'
            {
                at += 1;
            }
            self.at = at;
            (std::borrow::Cow::Borrowed(&self.text[start..at]), false)
        };
        emit(content, quoted);
        let stop = match bytes.get(self.at) {
            None => {
                self.done = true;
                Stop::End
            }
            Some(&b) if b == self.delimiter => {
                self.at += 1;
                Stop::Delimiter
            }
            Some(b'\r') => {
                if bytes.get(self.at + 1) == Some(&b'\n') {
                    self.at += 2;
                    self.after_eol();
                    Stop::Eol(Eol::CrLf)
                } else {
                    self.at += 1;
                    self.after_eol();
                    Stop::Eol(Eol::Cr)
                }
            }
            Some(_) => {
                self.at += 1;
                self.after_eol();
                Stop::Eol(Eol::Lf)
            }
        };
        // A delimiter at the very end leaves one more, empty field.
        if stop == Stop::Delimiter && self.at >= bytes.len() {
            // The empty field after it is read by the next call.
        }
        Some(stop)
    }

    /// After a record ending: the text may be used up, with no empty record
    /// after it.
    fn after_eol(&mut self) {
        if self.at >= self.bytes.len() {
            self.done = true;
        }
    }
}

fn memchr(needle: u8, haystack: &[u8]) -> Option<usize> {
    haystack.iter().position(|b| *b == needle)
}

/// What a field of a file is, by the rules in the module's documentation.
pub fn value_of(field: &str, decimal_comma: bool) -> Value {
    if let Some(number) = number_of(field, decimal_comma) {
        return Value::Number(number);
    }
    if field.eq_ignore_ascii_case("true") {
        return Value::Bool(true);
    }
    if field.eq_ignore_ascii_case("false") {
        return Value::Bool(false);
    }
    Value::Text(Arc::from(field))
}

/// The number a field is, if it is one that loses nothing as a number.
pub fn number_of(field: &str, decimal_comma: bool) -> Option<f64> {
    let bytes = field.as_bytes();
    let body = bytes.strip_prefix(b"-").unwrap_or(bytes);
    let mark = if decimal_comma { b',' } else { b'.' };
    let (int, frac) = match body.iter().position(|b| *b == mark) {
        Some(at) => (&body[..at], Some(&body[at + 1..])),
        None => (body, None),
    };
    let digits = |s: &[u8]| !s.is_empty() && s.iter().all(u8::is_ascii_digit);
    if !digits(int) || frac.is_some_and(|f| !digits(f)) {
        return None;
    }
    if int.len() > 1 && int[0] == b'0' {
        return None;
    }
    let frac = frac.unwrap_or(&[]);
    let frac = &frac[..frac.iter().rposition(|b| *b != b'0').map_or(0, |i| i + 1)];
    // Significant digits: the integer part unless it is just 0, then the
    // fraction without its leading zeros.
    let significant = if int == b"0" {
        frac.len() - frac.iter().take_while(|b| **b == b'0').count()
    } else {
        int.len() + frac.len()
    };
    if significant > 15 {
        return None;
    }
    let negative = bytes.first() == Some(&b'-');
    let mut text = String::with_capacity(field.len());
    if negative {
        text.push('-');
    }
    text.push_str(std::str::from_utf8(int).ok()?);
    if !frac.is_empty() {
        text.push('.');
        text.push_str(std::str::from_utf8(frac).ok()?);
    }
    let value: f64 = text.parse().ok()?;
    // -0 and a zero with a minus keep their text.
    if value == 0.0 && negative {
        return None;
    }
    Some(value)
}

/// Read `text` as a sheet called `name`, with fields separated by
/// `delimiter` (see [`detect_delimiter`]).
pub fn parse(text: &str, name: &str, delimiter: char) -> Parsed {
    parse_in(text, name, delimiter, None)
}

/// Like [`parse`], for a workbook whose default column width and row height
/// are `sizes` (logical pixels) instead of Excel's.
pub fn parse_in(text: &str, name: &str, delimiter: char, sizes: Option<(f64, f64)>) -> Parsed {
    let decimal_comma = detect_decimal_comma(text, delimiter);
    let mut scanner = Scanner::new(text, delimiter);
    let mut builder = SheetBuilder::new(name, SheetKind::Worksheet);
    if let Some((column, row)) = sizes {
        builder.columns = crate::axis::Axis::new(column, MAX_COLUMNS);
        builder.row_sizes = crate::axis::Axis::new(row, MAX_ROWS);
    }
    let default_column = sizes.map_or(crate::model::DEFAULT_COLUMN_WIDTH, |(column, _)| column);
    let mut report = Report::default();
    let (mut lf, mut crlf, mut cr) = (0u64, 0u64, 0u64);
    let mut fields_total = 0u64;
    let mut fields_quoted = 0u64;
    let mut first_width: Option<u64> = None;
    let mut ragged = false;
    let mut row = 0u32;
    let mut cells = 0usize;
    let mut final_eol = false;
    let mut widest = 0u32;
    // Widths of the first rows, to fit the columns to them.
    let mut fit = Fit::default();
    loop {
        let mut col = 0u64;
        let mut any = false;
        let mut last_stop = Stop::End;
        let mut only_empty = true;
        loop {
            let row_now = row;
            let col_now = col;
            let stop = scanner.field(|content, quoted| {
                fields_total += 1;
                if quoted {
                    fields_quoted += 1;
                }
                if content.is_empty() {
                    return;
                }
                only_empty = false;
                if row_now >= MAX_ROWS {
                    return;
                }
                if col_now >= u64::from(MAX_COLUMNS) {
                    report.columns_left_out = report
                        .columns_left_out
                        .max(col_now + 1 - u64::from(MAX_COLUMNS));
                    return;
                }
                if cells >= MAX_CELLS {
                    report.cells_left_out += 1;
                    return;
                }
                let mut content = content;
                if content.chars().count() > MAX_FIELD_CHARS {
                    let cut: String = content.chars().take(MAX_FIELD_CHARS).collect();
                    content = std::borrow::Cow::Owned(cut);
                    report.fields_cut += 1;
                }
                let value = if quoted {
                    Value::Text(Arc::from(&*content))
                } else {
                    value_of(&content, decimal_comma)
                };
                if row_now < Fit::ROWS {
                    fit.add(col_now as u32, &content);
                }
                builder.push(row_now, Cell::new(col_now as u32, value));
                cells += 1;
                widest = widest.max(col_now as u32 + 1);
            });
            let Some(stop) = stop else {
                break;
            };
            any = true;
            last_stop = stop;
            col += 1;
            if stop != Stop::Delimiter {
                break;
            }
        }
        if !any {
            break;
        }
        // A record that is one empty field is a blank line: it counts as a
        // row, and as no width.
        let blank = col == 1 && only_empty;
        if !blank {
            match first_width {
                None => first_width = Some(col),
                Some(first) if first != col => ragged = true,
                _ => {}
            }
        }
        if row < MAX_ROWS {
            report.rows += 1;
        } else {
            report.rows_left_out += 1;
        }
        row = row.saturating_add(1);
        match last_stop {
            Stop::Eol(Eol::Lf) => lf += 1,
            Stop::Eol(Eol::CrLf) => crlf += 1,
            Stop::Eol(Eol::Cr) => cr += 1,
            _ => {}
        }
        final_eol = matches!(last_stop, Stop::Eol(_));
        if last_stop == Stop::End {
            break;
        }
    }
    report.cells = cells as u64;
    report.unterminated = scanner.unterminated;
    let eol = [(lf, Eol::Lf), (crlf, Eol::CrLf), (cr, Eol::Cr)]
        .into_iter()
        .rev()
        .max_by_key(|(n, _)| *n)
        .map_or(Eol::Lf, |(_, eol)| eol);
    let styles = [lf, crlf, cr].into_iter().filter(|n| *n > 0).count();
    for (col, width) in fit.widths(default_column) {
        builder.columns.set(col, col + 1, width);
    }
    let layout = Layout {
        delimiter,
        eol,
        final_eol,
        quote_all: fields_total > 0 && fields_quoted == fields_total,
        ragged,
        decimal_comma,
        mixed_eol: styles > 1,
    };
    Parsed {
        sheet: builder.finish(),
        layout,
        report,
    }
}

/// Column widths for the first rows of a file, so that a column shows what
/// it holds (Excel leaves every column at the default; here, the way the
/// window shows a table, columns grow to their content up to a limit).
#[derive(Default)]
struct Fit {
    chars: std::collections::BTreeMap<u32, f64>,
}

impl Fit {
    const ROWS: u32 = 200;
    const MAX: f64 = 320.0;

    fn add(&mut self, col: u32, text: &str) {
        let first_line = text.split(['\n', '\r']).next().unwrap_or("");
        let width: f64 = first_line
            .chars()
            .take(80)
            .map(|c| if c.is_ascii() { 1.0 } else { 2.0 })
            .sum();
        let entry = self.chars.entry(col).or_insert(0.0);
        *entry = entry.max(width);
    }

    /// Only columns that need more than the default.
    fn widths(&self, default: f64) -> impl Iterator<Item = (u32, f64)> + '_ {
        self.chars.iter().filter_map(move |(col, chars)| {
            let width = (chars * 7.2 + 14.0).min(Self::MAX).round();
            (width > default).then_some((*col, width))
        })
    }
}

/// How a number is written: 15 significant digits, no trailing zeros, plain
/// when it fits in 15 digits either way, else as `1.5E+20`.
pub fn number_text(value: f64, decimal_comma: bool) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    if !value.is_finite() {
        return "#NUM!".to_owned();
    }
    let negative = value < 0.0;
    let shown = format!("{:.14e}", value.abs());
    let (mantissa, exp) = shown.split_once('e').unwrap_or((&shown, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let mark = if decimal_comma { ',' } else { '.' };
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if (0..=14).contains(&exp) {
        let int_len = exp as usize + 1;
        if digits.len() <= int_len {
            out.push_str(digits);
            out.extend(std::iter::repeat_n('0', int_len - digits.len()));
        } else {
            out.push_str(&digits[..int_len]);
            out.push(mark);
            out.push_str(&digits[int_len..]);
        }
    } else if (-9..0).contains(&exp) {
        out.push('0');
        out.push(mark);
        out.extend(std::iter::repeat_n('0', (-exp - 1) as usize));
        out.push_str(digits);
    } else {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push(mark);
            out.push_str(&digits[1..]);
        }
        out.push_str(&format!(
            "E{}{:02}",
            if exp < 0 { '-' } else { '+' },
            exp.abs()
        ));
    }
    out
}

/// What a cell is written as, before quoting; `quote_text` is set for text
/// that must be quoted to read back as text.
fn field_of(workbook: &Workbook, cell: &Cell, layout: &Layout) -> (String, bool) {
    match &cell.value {
        Value::Empty => (String::new(), false),
        Value::Number(n) => {
            if workbook.style(cell.style).format.is_date() {
                let shown = workbook.display(cell).map(|d| d.text).unwrap_or_default();
                // Text that reads as something else is quoted in the
                // caller; a date shown with only digits stays unquoted.
                (shown, false)
            } else {
                (number_text(*n, layout.decimal_comma), false)
            }
        }
        Value::Bool(b) => ((if *b { "TRUE" } else { "FALSE" }).to_owned(), false),
        Value::Error(e) => (e.to_string(), false),
        Value::Text(text) => {
            let text = text.replace("\r\n", "\n").replace('\r', "\n");
            let as_other = !matches!(value_of(&text, layout.decimal_comma), Value::Text(_));
            (text, as_other)
        }
    }
}

fn push_field(out: &mut String, text: &str, force: bool, layout: &Layout) {
    let delimiter = layout.delimiter;
    let needs = force
        || layout.quote_all
        || text.contains(|c| c == delimiter || c == '"' || c == '\n' || c == '\r');
    if !needs {
        out.push_str(text);
        return;
    }
    out.push('"');
    for c in text.chars() {
        if c == '"' {
            out.push('"');
        }
        out.push(c);
    }
    out.push('"');
}

/// The rows to write: the first to the last that has something.
fn content_extent(sheet: &Sheet) -> Option<(u32, u32)> {
    let mut last_row = None;
    let mut width = 0;
    for row in sheet.rows() {
        let mut has = false;
        for cell in &row.cells {
            if !matches!(cell.value, Value::Empty) {
                has = true;
                width = width.max(cell.col + 1);
            }
        }
        if has {
            last_row = Some(row.index);
        }
    }
    last_row.map(|row| (row, width))
}

/// Sheet `index` of the workbook as text in `layout`. Line breaks inside
/// fields are `\n`; records end as the layout says. Hidden rows and columns
/// are written, as Excel does.
pub fn write(workbook: &Workbook, index: usize, layout: &Layout) -> String {
    let Some(sheet) = workbook.sheets.get(index) else {
        return String::new();
    };
    let Some((last_row, width)) = content_extent(sheet) else {
        return String::new();
    };
    let mut out = String::new();
    let eol = layout.eol.as_str();
    let mut rows = sheet.rows().iter().peekable();
    for row_index in 0..=last_row {
        let cells: &[Cell] = match rows.peek() {
            Some(row) if row.index == row_index => rows.next().map_or(&[], |row| &row.cells[..]),
            _ => &[],
        };
        let mut col = 0u32;
        let limit = if layout.ragged {
            cells
                .iter()
                .rposition(|c| !matches!(c.value, Value::Empty))
                .map_or(0, |i| cells[i].col + 1)
        } else {
            width
        };
        let mut cursor = cells.iter().peekable();
        while col < limit {
            if col > 0 {
                out.push(layout.delimiter);
            }
            match cursor.peek() {
                Some(cell) if cell.col == col => {
                    let cell = cursor.next().expect("peeked");
                    let (text, force) = field_of(workbook, cell, layout);
                    if text.is_empty() {
                        if layout.quote_all {
                            out.push_str("\"\"");
                        }
                    } else {
                        push_field(&mut out, &text, force, layout);
                    }
                }
                _ => {
                    if layout.quote_all {
                        out.push_str("\"\"");
                    }
                }
            }
            col += 1;
        }
        if row_index < last_row || layout.final_eol {
            out.push_str(eol);
        }
    }
    out
}

/// What a text file of fields cannot keep of a workbook.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loss {
    /// More than one sheet: only the active one is written.
    pub sheets: bool,
    /// Fonts, colours, number formats, borders and so on.
    pub formats: bool,
    pub merges: bool,
    pub formulas: bool,
    pub comments: bool,
    /// Pictures and charts.
    pub pictures: bool,
    /// Rules, filters, frozen panes, validation, conditional formats.
    pub other: bool,
}

impl Loss {
    pub fn any(&self) -> bool {
        self.sheets
            || self.formats
            || self.merges
            || self.formulas
            || self.comments
            || self.pictures
            || self.other
    }
}

/// What writing sheet `index` as text would lose.
pub fn loss_of(workbook: &Workbook, index: usize) -> Loss {
    let mut loss = Loss {
        sheets: workbook.sheets.len() > 1,
        ..Loss::default()
    };
    let plain = workbook.style(0);
    for (at, sheet) in workbook.sheets.iter().enumerate() {
        let active = at == index;
        if sheet.kind != SheetKind::Worksheet {
            loss.other = true;
            continue;
        }
        if !active {
            // Only what the sheets hold counts for the note on them; the
            // sheet count says it.
            continue;
        }
        loss.merges |= !sheet.merges.is_empty();
        loss.comments |= !sheet.comments.is_empty();
        loss.pictures |= !sheet.pictures.is_empty();
        loss.other |= !sheet.cond_formats.is_empty()
            || !sheet.validations.is_empty()
            || sheet.auto_filter.is_some()
            || sheet.frozen != (0, 0);
        loss.formats |= !sheet.column_styles.is_empty() || !sheet.row_styles.is_empty();
        for row in sheet.rows() {
            for cell in &row.cells {
                loss.formulas |= cell.formula.is_some();
                if cell.style != 0
                    && !workbook
                        .styles
                        .get(cell.style as usize)
                        .is_none_or(|style| style.looks_like(&plain))
                {
                    loss.formats = true;
                }
            }
            if loss.formulas && loss.formats {
                break;
            }
        }
    }
    loss
}

/// The first fields of the first records of `text` split at `delimiter`, for
/// showing what a delimiter does to a file.
pub fn preview(text: &str, delimiter: char, records: usize, fields: usize) -> Vec<Vec<String>> {
    let mut scanner = Scanner::new(sample_of(text), delimiter);
    let mut rows = Vec::new();
    while rows.len() < records {
        let mut row: Vec<String> = Vec::new();
        let mut any = false;
        loop {
            let stop = scanner.field(|content, _| {
                if row.len() < fields {
                    row.push(content.chars().take(40).collect());
                }
            });
            let Some(stop) = stop else { break };
            any = true;
            if stop != Stop::Delimiter {
                break;
            }
        }
        if !any {
            break;
        }
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::CellRange;
    use crate::address::CellRef;
    use crate::style::CellStyle;

    fn sheet_of(text: &str) -> Parsed {
        parse(text, "S", detect_delimiter(text))
    }

    fn value(sheet: &Sheet, row: u32, col: u32) -> Option<Value> {
        sheet.cell(CellRef::new(row, col)).map(|c| c.value.clone())
    }

    fn text(s: &str) -> Value {
        Value::Text(Arc::from(s))
    }

    fn workbook_of(parsed: &Parsed) -> Workbook {
        Workbook {
            sheets: vec![parsed.sheet.clone()],
            styles: vec![CellStyle::default()],
            ..Workbook::default()
        }
    }

    #[test]
    fn delimiters_are_detected_with_quotes_taken_into_account() {
        assert_eq!(detect_delimiter("a,b,c\n1,2,3\n"), ',');
        assert_eq!(detect_delimiter("a;b;c\n1;2;3\n"), ';');
        assert_eq!(detect_delimiter("a\tb\tc\n1\t2\t3\n"), '\t');
        assert_eq!(detect_delimiter("a|b|c\n1|2|3\n"), '|');
        // Commas inside quotes and in prose do not count.
        assert_eq!(
            detect_delimiter("名称;说明\n\"a, b, c\";\"x, y\"\n\"d, e\";f\n"),
            ';'
        );
        // One column, or nothing: comma.
        assert_eq!(detect_delimiter("abc\ndef\n"), ',');
        assert_eq!(detect_delimiter(""), ',');
        // A comma-separated file whose first line is a title.
        assert_eq!(detect_delimiter("Report\na,b,c\n1,2,3\n4,5,6\n"), ',');
    }

    #[test]
    fn quoting_follows_rfc_4180() {
        let parsed = sheet_of("a,\"b,c\",\"d\"\"e\"\n\"line\nbreak\",x,\n");
        let sheet = &parsed.sheet;
        assert_eq!(value(sheet, 0, 1), Some(text("b,c")));
        assert_eq!(value(sheet, 0, 2), Some(text("d\"e")));
        assert_eq!(value(sheet, 1, 0), Some(text("line\nbreak")));
        assert_eq!(value(sheet, 1, 2), None);
        assert!(!parsed.report.unterminated);
    }

    #[test]
    fn odd_quotes_are_read_without_losing_text() {
        let parsed = sheet_of("ab\"cd,\"ef\"gh,\"open\nnever closed");
        assert_eq!(value(&parsed.sheet, 0, 0), Some(text("ab\"cd")));
        assert_eq!(value(&parsed.sheet, 0, 1), Some(text("efgh")));
        assert_eq!(value(&parsed.sheet, 0, 2), Some(text("open\nnever closed")));
        assert!(parsed.report.unterminated);
    }

    #[test]
    fn line_endings_are_counted_and_the_commonest_kept() {
        for (raw, eol) in [
            ("a,b\r\n1,2\r\n", Eol::CrLf),
            ("a,b\n1,2\n", Eol::Lf),
            ("a,b\r1,2\r", Eol::Cr),
        ] {
            let parsed = sheet_of(raw);
            assert_eq!(parsed.layout.eol, eol, "{raw:?}");
            assert!(parsed.layout.final_eol);
            assert!(!parsed.layout.mixed_eol);
            assert_eq!(parsed.report.rows, 2);
        }
        let mixed = sheet_of("a,b\r\n1,2\n3,4\r\n");
        assert_eq!(mixed.layout.eol, Eol::CrLf);
        assert!(mixed.layout.mixed_eol);
        let no_end = sheet_of("a,b\n1,2");
        assert!(!no_end.layout.final_eol);
    }

    #[test]
    fn values_are_typed_by_the_documented_rules() {
        let parsed = sheet_of(
            "12,-3.5,007,1e5,+4,1 000,0.10,-0,TRUE,false,=1+1,2024-01-05,12%,.5,1234567890123456,\"12\"\n",
        );
        let sheet = &parsed.sheet;
        let want = [
            Value::Number(12.0),
            Value::Number(-3.5),
            text("007"),
            text("1e5"),
            text("+4"),
            text("1 000"),
            Value::Number(0.1),
            text("-0"),
            Value::Bool(true),
            Value::Bool(false),
            text("=1+1"),
            text("2024-01-05"),
            text("12%"),
            text(".5"),
            text("1234567890123456"),
            text("12"),
        ];
        for (col, want) in want.into_iter().enumerate() {
            assert_eq!(value(sheet, 0, col as u32), Some(want), "column {col}");
        }
        // Fifteen digits are fine; so is 0.000…1 within them.
        assert_eq!(number_of("123456789012345", false), Some(123456789012345.0));
        assert_eq!(
            number_of("0.123456789012345", false),
            Some(0.123456789012345)
        );
        assert_eq!(number_of("0.1234567890123456", false), None);
        assert_eq!(number_of("0", false), Some(0.0));
        assert_eq!(number_of("", false), None);
        assert_eq!(number_of("-", false), None);
        assert_eq!(number_of("1.", false), None);
    }

    #[test]
    fn a_decimal_comma_is_read_in_a_semicolon_file() {
        let parsed = sheet_of("名;价格\nA;1,5\nB;20\nC;3,25\n");
        assert!(parsed.layout.decimal_comma);
        assert_eq!(value(&parsed.sheet, 1, 1), Some(Value::Number(1.5)));
        assert_eq!(value(&parsed.sheet, 3, 1), Some(Value::Number(3.25)));
        let book = workbook_of(&parsed);
        assert_eq!(
            write(&book, 0, &parsed.layout),
            "名;价格\nA;1,5\nB;20\nC;3,25\n"
        );
        // A comma-separated file never has one.
        assert!(!sheet_of("a,b\n1,5\n").layout.decimal_comma);
        // Dots in a semicolon file: ordinary numbers.
        let dots = sheet_of("a;b\n1.5;2\n");
        assert!(!dots.layout.decimal_comma);
        assert_eq!(value(&dots.sheet, 1, 0), Some(Value::Number(1.5)));
    }

    #[test]
    fn ragged_rows_blank_lines_and_trailing_delimiters() {
        let parsed = sheet_of("a,b,c\n1\n\n4,5,6,7\n");
        assert!(parsed.layout.ragged);
        assert_eq!(parsed.report.rows, 4);
        assert_eq!(value(&parsed.sheet, 1, 0), Some(Value::Number(1.0)));
        assert_eq!(value(&parsed.sheet, 2, 0), None);
        assert_eq!(value(&parsed.sheet, 3, 3), Some(Value::Number(7.0)));
        let book = workbook_of(&parsed);
        assert_eq!(write(&book, 0, &parsed.layout), "a,b,c\n1\n\n4,5,6,7\n");
        // Rectangular files are padded.
        let even = sheet_of("a,b,c\n1,,\n,,3\n");
        assert!(!even.layout.ragged);
        assert_eq!(
            write(&workbook_of(&even), 0, &even.layout),
            "a,b,c\n1,,\n,,3\n"
        );
    }

    #[test]
    fn what_was_read_is_written_back_byte_for_byte() {
        let samples = [
            "a,b,c\r\n1,2,3\r\n",
            "名前;値\n\"x;y\";\"say \"\"hi\"\"\"\n",
            "a\tb\n\"line\nbreak\"\tz\n",
            "x|y\n1|2",
            "\"a\",\"b\"\r\n\"1\",\"\"\r\n",
            "a,b\r\n\"multi\nline\",2\r\n",
            "id,code\n1,007\n2,\"123\"\n3,TRUE\n",
            "a,b\n1.5,-2\n0.25,100\n",
        ];
        for raw in samples {
            let parsed = sheet_of(raw);
            let book = workbook_of(&parsed);
            assert_eq!(write(&book, 0, &parsed.layout), raw, "{raw:?}");
        }
    }

    #[test]
    fn text_that_would_read_back_as_something_else_is_quoted() {
        let parsed = sheet_of("\"12\",\"TRUE\",ab\n");
        let book = workbook_of(&parsed);
        let out = write(&book, 0, &parsed.layout);
        assert_eq!(out, "\"12\",\"TRUE\",ab\n");
        let again = sheet_of(&out);
        assert_eq!(value(&again.sheet, 0, 0), Some(text("12")));
    }

    #[test]
    fn numbers_are_written_to_fifteen_digits() {
        for (n, want) in [
            (0.1 + 0.2, "0.3"),
            (1.0 / 3.0, "0.333333333333333"),
            (100.0, "100"),
            (-2.5, "-2.5"),
            (1234567.891, "1234567.891"),
        ] {
            assert_eq!(number_text(n, false), want, "{n}");
        }
        assert_eq!(number_text(1e20, false), "1E+20");
        assert_eq!(number_text(1.5e-12, false), "1.5E-12");
        assert_eq!(number_text(0.000001, false), "0.000001");
        assert_eq!(number_text(2.5, true), "2,5");
        assert_eq!(number_text(0.0, false), "0");
        assert_eq!(number_text(f64::NAN, false), "#NUM!");
    }

    #[test]
    fn limits_leave_out_what_does_not_fit() {
        // A field longer than a cell.
        let long = "x".repeat(MAX_FIELD_CHARS + 10);
        let parsed = sheet_of(&format!("{long},b\n"));
        assert_eq!(parsed.report.fields_cut, 1);
        assert!(parsed.report.left_out());
        match value(&parsed.sheet, 0, 0) {
            Some(Value::Text(t)) => assert_eq!(t.chars().count(), MAX_FIELD_CHARS),
            other => panic!("{other:?}"),
        }
        // More columns than a sheet has.
        let wide = vec!["1"; MAX_COLUMNS as usize + 5].join(",");
        let parsed = sheet_of(&format!("{wide}\n"));
        assert_eq!(parsed.report.columns_left_out, 5);
        assert_eq!(parsed.report.cells, u64::from(MAX_COLUMNS));
        // More rows than a sheet has.
        let tall = "1\n".repeat(MAX_ROWS as usize + 3);
        let parsed = parse(&tall, "S", ',');
        assert_eq!(parsed.report.rows, u64::from(MAX_ROWS));
        assert_eq!(parsed.report.rows_left_out, 3);
    }

    #[test]
    fn a_million_tiny_rows_read_quickly() {
        let text = "1,2\n".repeat(1_000_000);
        let started = std::time::Instant::now();
        let parsed = parse(&text, "S", ',');
        let took = started.elapsed();
        eprintln!("1,000,000 rows of two fields read in {took:?}");
        assert_eq!(parsed.report.rows, 1_000_000);
        assert_eq!(parsed.report.cells, 2_000_000);
        // Generous: debug builds, loaded machines.
        assert!(took.as_secs() < 30, "took {took:?}");
    }

    #[test]
    fn hostile_text_neither_panics_nor_hangs() {
        let samples = [
            "\"",
            "\"\"\"",
            ",,,,,,",
            "\r\r\r\n\n",
            "\"a\"\"b\"\"",
            "\u{feff}a,b",
            "a,\"b\u{0}c\",d",
            &"\"".repeat(10_001),
            &",".repeat(100_000),
            &"\n".repeat(100_000),
        ];
        for sample in samples {
            let parsed = parse(sample, "S", ',');
            let _ = write(&workbook_of(&parsed), 0, &parsed.layout);
            let _ = detect_delimiter(sample);
        }
        // The empty text is no rows at all.
        let nothing = parse("", "S", ',');
        assert_eq!(nothing.report.rows, 0);
        assert_eq!(write(&workbook_of(&nothing), 0, &nothing.layout), "");
    }

    #[test]
    fn what_a_sheet_holds_that_a_text_file_cannot() {
        let parsed = sheet_of("a,b\n1,2\n");
        let mut book = workbook_of(&parsed);
        assert!(!loss_of(&book, 0).any());
        book.sheets.push(Sheet::empty("T", SheetKind::Worksheet));
        assert!(loss_of(&book, 0).sheets);
        book.sheets.pop();
        book.sheets[0]
            .merges
            .push(CellRange::parse("A1:B1").unwrap());
        assert!(loss_of(&book, 0).merges);
    }

    #[test]
    fn dates_are_written_as_shown_and_other_numbers_in_general() {
        use crate::format::Format;
        use crate::style::CellStyle;
        let mut builder = SheetBuilder::new("S", SheetKind::Worksheet);
        let mut date = Cell::new(0, Value::Number(45292.0));
        date.style = 1;
        builder.push(0, date);
        let mut money = Cell::new(1, Value::Number(1234.5));
        money.style = 2;
        builder.push(0, money);
        builder.push(0, Cell::new(2, Value::Number(0.5)));
        let book = Workbook {
            sheets: vec![builder.finish()],
            styles: vec![
                CellStyle::default(),
                CellStyle {
                    format: Arc::new(Format::builtin(14)),
                    ..CellStyle::default()
                },
                CellStyle {
                    format: Arc::new(Format::parse("\"$\"#,##0.00")),
                    ..CellStyle::default()
                },
            ],
            ..Workbook::default()
        };
        let out = write(&book, 0, &Layout::default());
        assert_eq!(out, "2024/1/1,1234.5,0.5\r\n");
    }
}
