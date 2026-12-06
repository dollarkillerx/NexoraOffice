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

/// Bytes read as text. The decoder turns every line ending into `\n` and
/// says which was the commonest; the writer puts that one back.
struct Decoded {
    text: String,
    encoding: Encoding,
    bom: bool,
    guessed: bool,
    line_ending: LineEnding,
    mixed: bool,
}

/// Turn bytes into text: the encoding asked for, or UTF-8 / UTF-16 by the
/// file's own marks, or else the first legacy encoding that reads it.
fn decode(bytes: &[u8], asked: Option<Encoding>) -> Result<Decoded, Problem> {
    let done = |decoded: aster_markdown::Decoded, guessed: bool| Decoded {
        text: decoded.text,
        encoding: decoded.format.encoding,
        bom: decoded.format.bom,
        guessed,
        line_ending: decoded.format.line_ending,
        mixed: decoded.format.mixed_line_endings,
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
    let Decoded {
        text,
        encoding,
        bom,
        guessed,
        line_ending,
        mixed,
    } = decode(&bytes, settings.encoding)?;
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
    // The records end as the file's line breaks did (a break inside a field
    // is a plain line feed in the cell). A file without any: as Excel writes.
    if layout.final_eol || parsed.report.rows > 1 {
        layout.eol = match line_ending {
            LineEnding::Lf => Eol::Lf,
            LineEnding::CrLf => Eol::CrLf,
            LineEnding::Cr => Eol::Cr,
        };
        layout.mixed_eol = mixed;
    } else {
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
/// scratch, so what a sheet holds is written whatever it is: cells, merged
/// areas, sizes, formats, frozen panes, filter, notes, print area,
/// conditional formats (with their looks), validation rules, links, pictures
/// and charts, and the zoom the person set (`zooms`: sheet and percent).
pub fn full_changes(workbook: &Workbook, zooms: &[(usize, u16)]) -> Changes {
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
        if !sheet.cond_formats.is_empty() {
            changes.conditionals.insert(index);
        }
        if !sheet.validations.is_empty() {
            changes.validations.insert(index);
        }
        if !sheet.links().is_empty() {
            changes.hyperlinks.insert(index);
        }
        if !sheet.pictures.is_empty()
            && let Some(saved) = aster_ooxml::xlsx_save::drawing_changes(&[], &sheet.pictures)
        {
            changes.drawings.insert(index, saved);
        }
    }
    changes.zooms.extend(zooms.iter().copied());
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_sheets::Value;

    fn bytes_of(text: &str, encoding: Encoding, bom: bool) -> Vec<u8> {
        aster_markdown::encode(
            text,
            &TextFormat {
                line_ending: LineEnding::Lf,
                encoding,
                bom,
                mixed_line_endings: false,
            },
        )
        .expect("the text is in the encoding")
    }

    fn file(bytes: &[u8], name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        (dir, path)
    }

    /// Text each legacy encoding holds, long enough to be told from others.
    fn sample(encoding: Encoding) -> String {
        let (head, rows) = match encoding {
            Encoding::Gb18030 => (
                "名称;数量;备注",
                "苹果;3;新鲜的水果\r\n香蕉;12;从海南运来\r\n",
            ),
            Encoding::Big5 => (
                "名稱;數量;備註",
                "蘋果;3;新鮮的水果\r\n香蕉;12;從海南運來\r\n",
            ),
            Encoding::ShiftJis => (
                "名前;数量;備考",
                "りんご;3;新鮮な果物\r\nバナナ;12;沖縄から\r\n",
            ),
            Encoding::EucJp => (
                "名前;数量;備考",
                "りんご;3;新鮮な果物\r\nバナナ;12;沖縄から\r\n",
            ),
            Encoding::EucKr => (
                "이름;수량;비고",
                "사과;3;신선한 과일\r\n바나나;12;제주에서 온\r\n",
            ),
            Encoding::Windows1252 => (
                "Nom;Quantité;Remarque",
                "Pomme;3;Fruit frais à croquer\r\nBanane;12;Arrivée de Guadeloupe\r\n",
            ),
            _ => (
                "name;count;note",
                "apple;3;fresh fruit\r\nbanana;12;from Spain\r\n",
            ),
        };
        format!("{head}\r\n{rows}")
    }

    #[test]
    fn every_encoding_reads_and_writes_back_the_same_bytes() {
        let all = [
            (Encoding::Utf8, false),
            (Encoding::Utf8, true),
            (Encoding::Utf16Le, true),
            (Encoding::Utf16Be, true),
            (Encoding::Gb18030, false),
            (Encoding::Big5, false),
            (Encoding::ShiftJis, false),
            (Encoding::EucJp, false),
            (Encoding::EucKr, false),
            (Encoding::Windows1252, false),
        ];
        for (encoding, bom) in all {
            let text = sample(encoding);
            let original = bytes_of(&text, encoding, bom);
            let (_dir, path) = file(&original, "t.csv");
            // Asked for by name: always read so.
            let asked = Settings {
                delimiter: None,
                encoding: Some(encoding),
            };
            let opened = read(&path, asked, "en").unwrap_or_else(|_| panic!("{encoding:?} reads"));
            assert_eq!(opened.state.encoding, encoding);
            assert_eq!(opened.state.bom, bom, "{encoding:?}");
            assert_eq!(opened.state.layout.delimiter, ';');
            assert_eq!(opened.state.layout.eol, Eol::CrLf);
            let written = encode(&opened.workbook, 0, &opened.state).unwrap();
            assert_eq!(written, original, "{encoding:?} bom {bom}");
            // Detected: the Unicode ones always; a legacy one when nothing
            // else reads it first.
            let found = read(&path, Settings::default(), "en").unwrap();
            if matches!(
                encoding,
                Encoding::Utf8 | Encoding::Utf16Le | Encoding::Utf16Be
            ) {
                assert_eq!(found.state.encoding, encoding);
                assert!(!found.state.guessed);
            } else {
                assert!(found.state.guessed, "{encoding:?}");
            }
        }
    }

    #[test]
    fn a_long_enough_legacy_file_is_detected_as_itself() {
        // What the detection gets right on realistic text, for the report:
        // the ones that are not are told apart by the import settings.
        let mut right = 0;
        for encoding in [
            Encoding::Gb18030,
            Encoding::Big5,
            Encoding::ShiftJis,
            Encoding::EucJp,
            Encoding::EucKr,
            Encoding::Windows1252,
        ] {
            let (_dir, path) = file(&bytes_of(&sample(encoding), encoding, false), "t.csv");
            let found = read(&path, Settings::default(), "en").unwrap();
            if found.state.encoding == encoding {
                right += 1;
            } else {
                eprintln!("{encoding:?} was read as {:?}", found.state.encoding);
            }
        }
        assert!(right >= 3, "only {right} of 6 detected");
    }

    #[test]
    fn a_file_that_is_not_text_is_refused() {
        let (_dir, path) = file(&[0x81, 0xFF, 0xFE, 0x00, 0x80], "t.csv");
        // UTF-16 asked for, odd length: not text in it.
        let asked = Settings {
            delimiter: None,
            encoding: Some(Encoding::Utf16Le),
        };
        assert!(matches!(read(&path, asked, "en"), Err(Problem::NotText)));
    }

    #[test]
    fn a_tsv_file_is_tab_separated_whatever_the_text_looks_like() {
        let (_dir, path) = file(b"a,b\tc\n1,5\t2\n", "t.tsv");
        let opened = read(&path, Settings::default(), "en").unwrap();
        assert_eq!(opened.state.layout.delimiter, '\t');
        let sheet = &opened.workbook.sheets[0];
        let at = |c: &str| {
            sheet
                .cell(aster_sheets::CellRef::parse(c).unwrap())
                .map(|cell| cell.value.clone())
        };
        assert_eq!(at("A1"), Some(Value::Text("a,b".into())));
        assert_eq!(at("B1"), Some(Value::Text("c".into())));
    }

    #[test]
    fn the_sheet_is_named_after_the_file_within_excels_rules() {
        assert_eq!(sheet_name(Path::new("/x/销售.csv")), "销售");
        assert_eq!(sheet_name(Path::new("/x/a:b*c?.csv")), "a_b_c_");
        let long = format!("/x/{}.csv", "n".repeat(50));
        assert_eq!(sheet_name(Path::new(&long)).chars().count(), 31);
        assert_eq!(sheet_name(Path::new("/x/ ?.csv")), "_");
    }

    #[test]
    fn the_layout_goes_through_a_recovery_record() {
        let (_dir, path) = file(b"\xEF\xBB\xBFa;b\r\n1;2\r\n", "t.csv");
        let state = read(&path, Settings::default(), "en").unwrap().state;
        let text = state.to_record();
        let back = CsvState::from_record(&text, &state.format()).unwrap();
        assert_eq!(back.layout, state.layout);
        assert_eq!(back.encoding, state.encoding);
        assert_eq!(back.bom, state.bom);
        assert!(!back.partial());
        assert!(CsvState::from_record("garbage", &state.format()).is_none());
    }

    #[test]
    fn a_workbook_written_whole_reads_back_with_every_value() {
        let (_dir, path) = file("名称,数量\n苹果,3\n香蕉,0012\n".as_bytes(), "t.csv");
        let opened = read(&path, Settings::default(), "en").unwrap();
        let changes = full_changes(&opened.workbook, &[]);
        let bytes = aster_ooxml::xlsx_save::save(opened.source.clone(), &opened.workbook, &changes)
            .unwrap();
        let again = aster_ooxml::xlsx::read(bytes).unwrap();
        let cell = |sheet: &aster_sheets::Sheet, c: &str| {
            sheet
                .cell(aster_sheets::CellRef::parse(c).unwrap())
                .map(|cell| cell.value.clone())
        };
        let (a, b) = (&opened.workbook.sheets[0], &again.sheets[0]);
        for at in ["A1", "B1", "A2", "B2", "A3", "B3"] {
            assert_eq!(cell(a, at), cell(b, at), "{at}");
        }
        assert_eq!(b.name, "t");
        // Back to text: the same file.
        let state = &opened.state;
        assert_eq!(
            encode(&again, 0, state).unwrap(),
            "名称,数量\n苹果,3\n香蕉,0012\n".as_bytes()
        );
    }

    #[test]
    fn the_export_writes_utf8_with_or_without_a_mark() {
        let (_dir, path) = file(b"a,b\n1,2\n", "t.csv");
        let opened = read(&path, Settings::default(), "en").unwrap();
        assert_eq!(
            export(&opened.workbook, 0, Export::Csv),
            b"a,b\r\n1,2\r\n".to_vec()
        );
        assert_eq!(
            export(&opened.workbook, 0, Export::CsvBom),
            b"\xEF\xBB\xBFa,b\r\n1,2\r\n".to_vec()
        );
        assert_eq!(
            export(&opened.workbook, 0, Export::Tab),
            b"a\tb\r\n1\t2\r\n".to_vec()
        );
    }

    #[test]
    fn a_character_the_encoding_cannot_hold_is_an_error_not_a_loss() {
        let (_dir, path) = file(
            &bytes_of("a;b\r\n1;2\r\n", Encoding::Windows1252, false),
            "t.csv",
        );
        let asked = Settings {
            delimiter: None,
            encoding: Some(Encoding::Windows1252),
        };
        let mut opened = read(&path, asked, "en").unwrap();
        let at = aster_sheets::CellRef::parse("A2").unwrap();
        let cell = aster_sheets::Cell::new(at.col, Value::Text("日本".into()));
        opened.workbook.set_cells(0, vec![(at, Some(cell))]);
        let err = encode(&opened.workbook, 0, &opened.state).unwrap_err();
        assert_eq!(err.ch, '日');
    }
}
