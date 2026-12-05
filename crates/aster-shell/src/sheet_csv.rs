//! CSV and TSV files in Sheets tabs: reading a file into a one-sheet
//! workbook, writing a sheet back with the encoding, delimiter and line
//! endings the file had, and exporting any sheet as text.
//!
//! The text rules (quoting, value typing, layout) are `aster_sheets::csv`; the
//! encodings are the Markdown tab's (`aster_markdown`): UTF-8 with or without a
//! byte-order mark, UTF-16 with one, GB18030, Big5, Shift_JIS, EUC-JP, EUC-KR
//! and Windows-1252. A file that is valid UTF-8 (or has a UTF-16 mark) is read
//! so; any other is read in the first legacy encoding that reads it without an
//! error, most plausible first, and the tab says so ([`CsvState::guessed`]);
//! the import settings can pick another.
//!
//! A tab holds the workbook and, in [`CsvState`], what a CSV save needs. The
//! workbook's `source` is an empty workbook of ours: it is what the xlsx
//! parts of saving (the recovery record, "save as Excel workbook") start from,
//! with every cell written ([`full_changes`]).
//!
//! A file larger than [`MAX_BYTES`] opens with its first part (up to a line
//! break); a record or field past the limits of a sheet is left out
//! ([`aster_sheets::csv::Report`]). A tab with something left out never saves
//! over its file without asking where to: it would lose the rest.

use std::io::{self, Read};
use std::path::Path;

use aster_markdown::{DecodeError, EncodeError, Encoding, LineEnding, TextFormat};
use aster_ooxml::xlsx_save::Changes;
use aster_sheets::csv::{self, Eol, Layout, Report};
use aster_sheets::{CellRef, Workbook};

/// Files over this size open with their first part only.
pub const MAX_BYTES: u64 = 200 * 1024 * 1024;
pub const CSV_EXTENSIONS: &[&str] = &["csv", "tsv"];

/// Whether `path` names a file of fields (by its extension).
pub fn is_csv_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| CSV_EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

fn is_tsv_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("tsv"))
}

/// What a CSV tab remembers about its file.
#[derive(Clone, Debug, PartialEq)]
pub struct CsvState {
    pub layout: Layout,
    pub encoding: Encoding,
    /// The file started with a byte-order mark.
    pub bom: bool,
    /// The encoding was found by trying, not given by a mark or UTF-8.
    pub guessed: bool,
    pub report: Report,
    /// The file was larger than [`MAX_BYTES`]; this much was not read.
    pub bytes_left_out: u64,
    /// The person said to keep the file CSV although the workbook holds more
    /// than it can: not asked again for this tab.
    pub asked: bool,
}

impl CsvState {
    /// Something of the file is not in the workbook.
    pub fn partial(&self) -> bool {
        self.report.left_out() || self.bytes_left_out > 0
    }

    /// The layout as a line of words for a recovery record (the encoding
    /// and the mark go in the record's format).
    pub fn to_record(&self) -> String {
        let flag = |on: bool| u8::from(on);
        let layout = &self.layout;
        format!(
            "{} {} {}{}{}{}{}{}{}",
            u32::from(layout.delimiter),
            match layout.eol {
                Eol::Lf => "lf",
                Eol::CrLf => "crlf",
                Eol::Cr => "cr",
            },
            flag(layout.final_eol),
            flag(layout.quote_all),
            flag(layout.ragged),
            flag(layout.decimal_comma),
            flag(layout.mixed_eol),
            flag(self.partial()),
            flag(self.asked),
        )
    }

    /// What [`CsvState::to_record`] wrote, with the record's format. A tab
    /// restored from a partial file stays partial (`bytes_left_out` is a
    /// stand-in: the real count is not kept).
    pub fn from_record(text: &str, format: &TextFormat) -> Option<CsvState> {
        let mut words = text.split(' ');
        let delimiter = char::from_u32(words.next()?.parse().ok()?)?;
        let eol = match words.next()? {
            "lf" => Eol::Lf,
            "crlf" => Eol::CrLf,
            "cr" => Eol::Cr,
            _ => return None,
        };
        let flags: Vec<bool> = words.next()?.bytes().map(|b| b == b'1').collect();
        let [
            final_eol,
            quote_all,
            ragged,
            decimal_comma,
            mixed_eol,
            partial,
            asked,
        ] = flags.try_into().ok()?;
        Some(CsvState {
            layout: Layout {
                delimiter,
                eol,
                final_eol,
                quote_all,
                ragged,
                decimal_comma,
                mixed_eol,
            },
            encoding: format.encoding,
            bom: format.bom,
            guessed: false,
            report: Report::default(),
            bytes_left_out: u64::from(partial),
            asked,
        })
    }

    pub fn format(&self) -> TextFormat {
        TextFormat {
            // Line breaks are written by the CSV writer, which knows which
            // are records' and which are inside a field.
            line_ending: LineEnding::Lf,
            encoding: self.encoding,
            bom: self.bom,
            mixed_line_endings: false,
        }
    }
}

/// Why a file was not read.
#[derive(Debug)]
pub enum Problem {
    Io(io::Error),
    /// The bytes are not text in the encoding asked for, or in any.
    NotText,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::Io(err) => err.fmt(f),
            Problem::NotText => f.write_str("the file is not text"),
        }
    }
}

/// What the person chose in the import settings; `None` is "detect".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub delimiter: Option<char>,
    pub encoding: Option<Encoding>,
}

/// A file read.
pub struct Opened {
    pub workbook: Workbook,
    /// The empty workbook the xlsx parts of saving start from.
    pub source: Vec<u8>,
    pub state: CsvState,
    /// What the file held, to tell later whether it changed.
    pub fingerprint: Option<aster_storage::Fingerprint>,
}

/// The first `MAX_BYTES` of a file, cut after a line break, and how many
/// bytes were left.
fn read_bytes(path: &Path) -> io::Result<(Vec<u8>, u64)> {
    let size = std::fs::metadata(path)?.len();
    if size <= MAX_BYTES {
        return Ok((aster_storage::read(path)?, 0));
    }
    let mut bytes = Vec::with_capacity(MAX_BYTES as usize);
    std::fs::File::open(path)?
        .take(MAX_BYTES)
        .read_to_end(&mut bytes)?;
    if let Some(at) = bytes.iter().rposition(|b| *b == b'\n' || *b == b'\r') {
        bytes.truncate(at + 1);
    }
    let left = size - bytes.len() as u64;
    Ok((bytes, left))
}

/// A sheet's name from a file's: what Excel allows (31 characters, none of
/// `[]:*?/\`).
pub fn sheet_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let clean: String = stem
        .chars()
        .map(|c| {
            if matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .take(31)
        .collect();
    let clean = clean.trim().trim_matches('\'').to_owned();
    if clean.is_empty() {
        "Sheet1".to_owned()
    } else {
        clean
    }
}

/// Turn bytes into text: the encoding asked for, or UTF-8 / UTF-16 by the
/// file's own marks, or else the first legacy encoding that reads it.
fn decode(
    bytes: &[u8],
    asked: Option<Encoding>,
) -> Result<(String, Encoding, bool, bool), Problem> {
    let done = |decoded: aster_markdown::Decoded, guessed: bool| {
        (
            decoded.text,
            decoded.format.encoding,
            decoded.format.bom,
            guessed,
        )
    };
    match asked {
        Some(Encoding::Utf8) | None => match aster_markdown::decode(bytes) {
            Ok(decoded) => return Ok(done(decoded, false)),
            Err(_) if asked.is_some() => return Err(Problem::NotText),
            Err(_) => {}
        },
        Some(encoding) => {
            return aster_markdown::decode_as(bytes, encoding)
                .map(|decoded| done(decoded, false))
                .map_err(|_: DecodeError| Problem::NotText);
        }
    }
    for encoding in aster_markdown::guess_encodings(bytes) {
        if let Ok(decoded) = aster_markdown::decode_as(bytes, encoding) {
            return Ok(done(decoded, true));
        }
    }
    Err(Problem::NotText)
}

/// Read `path` as a one-sheet workbook. `language` picks the workbook's
/// default font, as for a new workbook.
pub fn read(path: &Path, settings: Settings, language: &str) -> Result<Opened, Problem> {
    let (bytes, bytes_left_out) = read_bytes(path).map_err(Problem::Io)?;
    let fingerprint = if bytes_left_out == 0 {
        Some(aster_storage::Fingerprint::of(path, &bytes))
    } else {
        aster_storage::Fingerprint::read(path).ok()
    };
    let (text, encoding, bom, guessed) = decode(&bytes, settings.encoding)?;
    drop(bytes);
    let delimiter = settings.delimiter.unwrap_or_else(|| {
        if is_tsv_path(path) {
            '\t'
        } else {
            csv::detect_delimiter(&text)
        }
    });
    let source = crate::office::blank_workbook(language);
    // Our own template: it always reads.
    let mut workbook = aster_ooxml::xlsx::read(source.clone()).map_err(|_| Problem::NotText)?;
    let sizes = workbook
        .sheets
        .first()
        .map(|sheet| (sheet.columns.default_size(), sheet.row_sizes.default_size()));
    let parsed = csv::parse_in(&text, &sheet_name(path), delimiter, sizes);
    drop(text);
    if let Some(first) = workbook.sheets.first_mut() {
        *first = parsed.sheet;
    }
    let mut layout = parsed.layout;
    // A file read without a line break: Windows habits, as Excel writes.
    if layout.eol == Eol::Lf && !layout.final_eol && parsed.report.rows <= 1 {
        layout.eol = Eol::CrLf;
    }
    Ok(Opened {
        workbook,
        source,
        state: CsvState {
            layout,
            encoding,
            bom,
            guessed,
            report: parsed.report,
            bytes_left_out,
            asked: false,
        },
        fingerprint,
    })
}

/// The bytes of sheet `sheet` as the file said it was written.
pub fn encode(workbook: &Workbook, sheet: usize, state: &CsvState) -> Result<Vec<u8>, EncodeError> {
    let text = csv::write(workbook, sheet, &state.layout);
    aster_markdown::encode(&text, &state.format())
}

/// What a sheet can be exported as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Export {
    /// Commas, UTF-8, as Excel's "CSV UTF-8".
    Csv,
    /// The same with a byte-order mark, which older Excel needs to read it
    /// as UTF-8.
    CsvBom,
    Tab,
}

impl Export {
    pub fn extension(self) -> &'static str {
        match self {
            Export::Csv | Export::CsvBom => "csv",
            Export::Tab => "tsv",
        }
    }
}

/// Sheet `sheet` as the bytes of a file of `kind`.
pub fn export(workbook: &Workbook, sheet: usize, kind: Export) -> Vec<u8> {
    let layout = Layout {
        delimiter: if kind == Export::Tab { '\t' } else { ',' },
        ..Layout::default()
    };
    let text = csv::write(workbook, sheet, &layout);
    let format = TextFormat {
        line_ending: LineEnding::Lf,
        encoding: Encoding::Utf8,
        bom: kind == Export::CsvBom,
        mixed_line_endings: false,
    };
    // UTF-8 holds every character.
    aster_markdown::encode(&text, &format).unwrap_or_default()
}

/// Every cell and every property of every sheet as changed, for writing a
/// whole workbook into the empty one: the new sheets are written from
/// scratch.
pub fn full_changes(workbook: &Workbook) -> Changes {
    let mut changes = Changes {
        formulas_changed: true,
        origins: vec![None; workbook.sheets.len()],
        ..Changes::default()
    };
    for (index, sheet) in workbook.sheets.iter().enumerate() {
        for row in sheet.rows() {
            for cell in &row.cells {
                let at = (index, CellRef::new(row.index, cell.col));
                changes.cells.insert(at);
                changes.edited.insert(at);
            }
        }
        changes.merges.insert(index);
        for (first, end, _) in sheet.columns.runs() {
            for col in first..end.min(first.saturating_add(16_384)) {
                changes.columns.insert((index, col));
            }
        }
        for (first, end, _) in sheet.row_sizes.runs() {
            for row in first..end.min(first.saturating_add(1_048_576)) {
                changes.rows.insert((index, row));
            }
        }
        for &(first, last, _) in &sheet.column_styles {
            for col in first..=last.min(first.saturating_add(16_383)) {
                changes.line_styles.insert((index, true, col));
            }
        }
        for &(row, _) in &sheet.row_styles {
            changes.line_styles.insert((index, false, row));
        }
        if sheet.frozen != (0, 0) {
            changes.frozen.insert(index);
        }
        if sheet.auto_filter.is_some() {
            changes.filters.insert(index);
        }
        if !sheet.comments.is_empty() {
            changes.comments.insert(index);
        }
        if !sheet.print_area.is_empty() {
            changes.print_areas.insert(index);
        }
    }
    changes
}
