//! Files of a workbook in the window: CSV and TSV tabs (what the status bar
//! says, what is asked before saving a workbook as CSV, the import settings),
//! exporting a sheet as CSV or TSV, and saving a CSV tab as an Excel
//! workbook. The PDF export of a sheet is `sheet_pdf_ui`.
//!
//! The work itself is `aster_shell::sheet_csv` and `aster_sheets::csv`; this
//! is the dialogs, the questions and the worker threads around it.
//!
//! - **Opening** goes the way of other workbooks (`office::load_in`); a file
//!   that did not fit is explained once, in a message.
//! - **Saving** a CSV tab writes the sheet in front as the file was (see
//!   `office::SheetTab::begin_save_to`). The first save of a workbook that
//!   holds what a file of fields cannot ([`aster_sheets::csv::Loss`]) asks
//!   once: keep CSV or save as an Excel workbook. A tab with part of its file
//!   left out always asks where to save.
//! - **The import settings** read the file again with another delimiter or
//!   encoding, with the first lines shown as they read. The tab must have no
//!   unsaved changes.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use aster_markdown::Encoding;
use aster_platform::dialogs::{self, FileType};
use aster_sheets::csv::{self as fields, Loss};
use aster_shell::i18n::{self, Language};
use aster_shell::office::{self, SheetTab};
use aster_shell::sheet_csv::{self, CsvState, Export, Settings};
use aster_shell::tabs::TabId;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::{
    AfterSave, AppWindow, Content, Pending, Shell, after_tab_change, deliver, files,
    refresh_status, show_dialog, start_save, start_sheet_save,
};

/// The import settings dialog's state: the start of the file and what its
/// choices mean.
pub(crate) struct Import {
    pub id: TabId,
    pub path: PathBuf,
    /// The first bytes of the file.
    pub sample: Vec<u8>,
    pub encodings: Vec<Encoding>,
}

/// How much of the file the import dialog reads for its preview.
const SAMPLE_BYTES: usize = 256 * 1024;

const DELIMITERS: [char; 4] = [',', ';', '\t', '|'];

fn delimiter_name(strings: &aster_shell::i18n_csv::CsvStrings, delimiter: char) -> &'static str {
    match delimiter {
        ';' => strings.delim_semicolon,
        '\t' => strings.delim_tab,
        '|' => strings.delim_pipe,
        _ => strings.delim_comma,
    }
}

// --- The status bar ---------------------------------------------------------

/// The format label and the notice of a CSV tab's status bar.
pub(crate) fn status(language: Language, tab: &SheetTab) -> Option<(String, Option<String>)> {
    let state = tab.csv.as_ref()?;
    let words = language.csv_strings();
    let label = i18n::fill(
        &i18n::fill(
            words.format_label,
            "encoding",
            &encoding_label(state.encoding, state.bom),
        ),
        "delimiter",
        delimiter_name(words, state.layout.delimiter),
    );
    let notice = if state.partial() {
        Some(words.partial_note.to_owned())
    } else if state.guessed && !tab.is_modified() {
        Some(i18n::fill(
            words.guessed_note,
            "encoding",
            state.encoding.label(),
        ))
    } else if state.report.unterminated {
        Some(words.unterminated.to_owned())
    } else {
        None
    };
    Some((label, notice))
}

fn encoding_label(encoding: Encoding, bom: bool) -> String {
    if bom {
        format!("{} BOM", encoding.label())
    } else {
        encoding.label().to_owned()
    }
}

// --- Opening ---------------------------------------------------------------

/// What was left out of a file just opened, in words; empty if nothing.
pub(crate) fn left_out_text(language: Language, state: &CsvState) -> String {
    let words = language.csv_strings();
    let count = |text: &str, n: u64| i18n::fill(text, "count", &super::group_digits(n as usize));
    let mut lines = Vec::new();
    if state.report.rows_left_out > 0 {
        lines.push(count(words.left_rows, state.report.rows_left_out));
    }
    if state.report.columns_left_out > 0 {
        lines.push(count(words.left_columns, state.report.columns_left_out));
    }
    if state.report.fields_cut > 0 {
        lines.push(count(words.left_cut, state.report.fields_cut));
    }
    if state.report.cells_left_out > 0 {
        lines.push(count(words.left_cells, state.report.cells_left_out));
    }
    if state.bytes_left_out > 0 {
        let megabytes = state.bytes_left_out.div_ceil(1024 * 1024);
        lines.push(i18n::fill(
            words.left_bytes,
            "size",
            &super::group_digits(megabytes as usize),
        ));
    }
    if lines.is_empty() {
        return String::new();
    }
    lines.push(words.left_save.to_owned());
    lines.join("\n")
}

/// A file of fields has been opened in tab `id`: say what did not fit.
pub(crate) fn after_open(ui: &AppWindow, shell: &mut Shell, id: TabId) {
    let language = shell.language;
    let Some(Content::Sheet(tab)) = shell.contents.get(&id) else {
        return;
    };
    let Some(state) = &tab.csv else {
        return;
    };
    let body = left_out_text(language, state);
    if body.is_empty() {
        return;
    }
    let name = shell
        .tabs
        .get(id)
        .map(|tab| tab.title.clone())
        .unwrap_or_default();
    let title = i18n::fill(language.csv_strings().partial_title, "name", &name);
    show_dialog(ui, shell, 2, title, body);
}

// --- Saving -------------------------------------------------------------------

/// Whether saving the CSV tab `id` to `path` must ask first: it holds more
/// than a file of fields can and has not been asked about.
pub(crate) fn needs_question(shell: &Shell, id: TabId, path: &Path) -> Option<Loss> {
    let Some(Content::Sheet(tab)) = shell.contents.get(&id) else {
        return None;
    };
    let state = tab.csv.as_ref()?;
    if state.asked || !sheet_csv::is_csv_path(path) {
        return None;
    }
    let loss = fields::loss_of(tab.view.workbook(), tab.view.sheet_index());
    loss.any().then_some(loss)
}

/// The words that name what a file of fields cannot hold.
fn loss_list(words: &aster_shell::i18n_csv::CsvStrings, loss: &Loss) -> String {
    let mut parts = Vec::new();
    for (lost, text) in [
        (loss.sheets, words.loss_sheets),
        (loss.formats, words.loss_formats),
        (loss.merges, words.loss_merges),
        (loss.formulas, words.loss_formulas),
        (loss.comments, words.loss_comments),
        (loss.pictures, words.loss_pictures),
        (loss.other, words.loss_other),
    ] {
        if lost {
            parts.push(text);
        }
    }
    parts.join(words.list_separator)
}

/// Ask whether to keep the file CSV or save it as an Excel workbook.
pub(crate) fn ask_loss(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    path: PathBuf,
    after: AfterSave,
    loss: Loss,
) {
    let words = shell.language.csv_strings();
    let name = files::display_name(&path);
    let title = i18n::fill(words.loss_title, "name", &name);
    let body = i18n::fill(words.loss_body, "what", &loss_list(words, &loss));
    shell.pending = Some(Pending::CsvLoss { id, path, after });
    show_dialog(ui, shell, 8, title, body);
}

/// "Keep CSV": the question is not asked again for this tab.
pub(crate) fn keep_csv(
    ui: &AppWindow,
    shell: &Rc<RefCell<Shell>>,
    id: TabId,
    path: PathBuf,
    after: AfterSave,
) {
    if let Ok(mut borrowed) = shell.try_borrow_mut()
        && let Some(Content::Sheet(tab)) = borrowed.contents.get_mut(&id)
        && let Some(state) = tab.csv.as_mut()
    {
        state.asked = true;
    }
    start_save(ui, shell, id, path, after);
}

/// A character the file's encoding cannot hold: the message and the
/// question whether to save in UTF-8 instead.
pub(crate) fn ask_utf8(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    path: PathBuf,
    after: AfterSave,
    error: aster_markdown::EncodeError,
) {
    let strings = shell.language.strings();
    let encoding = match shell.contents.get(&id) {
        Some(Content::Sheet(tab)) => tab.csv.as_ref().map_or("", |state| state.encoding.label()),
        _ => "",
    };
    let name = files::display_name(&path);
    let title = i18n::fill(
        &i18n::fill(strings.save_unencodable_title, "name", &name),
        "encoding",
        encoding,
    );
    let body = i18n::fill(
        &i18n::fill(
            &i18n::fill(strings.save_unencodable_body, "char", &error.ch.to_string()),
            "line",
            &super::group_digits(error.offset + 1),
        ),
        "encoding",
        encoding,
    );
    shell.pending = Some(Pending::CsvUtf8 { id, path, after });
    show_dialog(ui, shell, 6, title, body);
}

/// "Save in UTF-8": the tab's file becomes UTF-8 without a mark.
pub(crate) fn use_utf8(shell: &mut Shell, id: TabId) {
    if let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id)
        && let Some(state) = tab.csv.as_mut()
    {
        state.encoding = Encoding::Utf8;
        state.bom = false;
    }
}

/// Where a CSV tab saves as an Excel workbook: its file's name with `.xlsx`.
fn workbook_name(shell: &mut Shell, id: TabId) -> PathBuf {
    let title = shell
        .tabs
        .get(id)
        .map(|tab| tab.title.clone())
        .unwrap_or_default();
    let existing = shell
        .contents
        .get(&id)
        .and_then(|c| c.path().map(Path::to_owned));
    let mut name = existing.unwrap_or_else(|| files::suggested_file_name(&title));
    name.set_extension("xlsx");
    name
}

/// Ask for a name and save the CSV tab `id` as an Excel workbook.
pub(crate) fn save_as_workbook(ui: &AppWindow, shell: &mut Shell, id: TabId, after: AfterSave) {
    let suggested = workbook_name(shell, id);
    let strings = shell.language.strings();
    // A test names the file itself, so that no file dialog opens.
    #[cfg(test)]
    if let Some(target) = shell.sheet_export_target.take() {
        start_sheet_save(ui, shell, id, target, after);
        return;
    }
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let types = [FileType {
            name: strings.file_type_spreadsheet,
            extensions: &["xlsx"],
        }];
        let Some(path) = dialogs::pick_file_to_save(strings.save_dialog, &suggested, &types).await
        else {
            return;
        };
        if let Some(ui) = weak.upgrade() {
            deliver(
                ui,
                Box::new(move |ui, shell| start_sheet_save(ui, shell, id, path, after)),
            );
        }
    });
}

// --- Exporting ------------------------------------------------------------------

/// File, Export as CSV / TSV: the sheet in front as a text file of its own;
/// the tab stays what it was.
pub(crate) fn export_text(ui: &AppWindow, shell: &Rc<RefCell<Shell>>, kind: i32) {
    let kind = match kind {
        1 => Export::CsvBom,
        2 => Export::Tab,
        _ => Export::Csv,
    };
    let (workbook, sheet, suggested, words) = {
        let Ok(mut borrowed) = shell.try_borrow_mut() else {
            return;
        };
        let language = borrowed.language.tag();
        let Some(id) = borrowed.tabs.active_id() else {
            return;
        };
        let title = borrowed
            .tabs
            .get(id)
            .map(|tab| tab.title.clone())
            .unwrap_or_default();
        let existing = borrowed
            .contents
            .get(&id)
            .and_then(|c| c.path().map(Path::to_owned));
        let words = borrowed.language.csv_strings();
        let Some(tab) = borrowed.active_sheet() else {
            return;
        };
        if tab.view.is_composing() {
            return;
        }
        // What is being typed goes in first, as saving does.
        if tab.view.is_editing() {
            let changes = tab.commit(language);
            tab.recalc(&changes);
        }
        let mut suggested = existing.unwrap_or_else(|| files::suggested_file_name(&title));
        suggested.set_extension(kind.extension());
        (
            tab.view.workbook().clone(),
            tab.view.sheet_index(),
            suggested,
            words,
        )
    };
    let title = match kind {
        Export::Csv => words.menu_export_csv,
        Export::CsvBom => words.menu_export_csv_bom,
        Export::Tab => words.menu_export_tsv,
    }
    .trim_end_matches('…');
    #[cfg(test)]
    if let Ok(mut borrowed) = shell.try_borrow_mut()
        && let Some(target) = borrowed.sheet_export_target.take()
    {
        drop(borrowed);
        let bytes = sheet_csv::export(&workbook, sheet, kind);
        if let Err(err) = aster_storage::write_atomically(&target, &bytes) {
            show_failure(ui, shell, &target, err.to_string());
        }
        return;
    }
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let extensions: &'static [&'static str] = match kind {
            Export::Tab => &["tsv"],
            _ => &["csv"],
        };
        let types = [FileType {
            name: words.file_type_csv,
            extensions,
        }];
        let Some(path) = dialogs::pick_file_to_save(title, &suggested, &types).await else {
            return;
        };
        // Writing a large sheet takes a moment.
        std::thread::spawn(move || {
            let bytes = sheet_csv::export(&workbook, sheet, kind);
            let written = aster_storage::write_atomically(&path, &bytes);
            if let Err(err) = written {
                let reason = err.to_string();
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    deliver(
                        ui,
                        Box::new(move |ui, shell| export_failed(ui, shell, &path, reason)),
                    );
                });
            }
        });
    });
}

#[cfg(test)]
fn show_failure(ui: &AppWindow, shell: &Rc<RefCell<Shell>>, path: &Path, reason: String) {
    if let Ok(mut shell) = shell.try_borrow_mut() {
        export_failed(ui, &mut shell, path, reason);
    }
}

fn export_failed(ui: &AppWindow, shell: &mut Shell, path: &Path, reason: String) {
    let strings = shell.language.strings();
    let title = i18n::fill(strings.export_failed, "name", &files::display_name(path));
    show_dialog(ui, shell, 2, title, reason);
}

// --- The import settings ------------------------------------------------------

/// The encodings a start of a file reads in without error: UTF-8 (or
/// UTF-16 by its mark) first, then the likely legacy ones.
fn readable_encodings(sample: &[u8]) -> Vec<Encoding> {
    let mut found = Vec::new();
    if let Ok(decoded) = aster_markdown::decode(sample) {
        found.push(decoded.format.encoding);
    } else if let Some(cut) = utf8_prefix(sample)
        && let Ok(decoded) = aster_markdown::decode(&sample[..cut])
    {
        found.push(decoded.format.encoding);
    }
    found.extend(aster_markdown::guess_encodings(sample));
    found.dedup();
    found
}

/// The length of the longest start of `sample` that is valid UTF-8 apart
/// from a character cut off at its end.
fn utf8_prefix(sample: &[u8]) -> Option<usize> {
    match std::str::from_utf8(sample) {
        Ok(_) => Some(sample.len()),
        Err(err) if sample.len() - err.valid_up_to() < 4 && err.error_len().is_none() => {
            Some(err.valid_up_to())
        }
        Err(_) => None,
    }
}

/// The start of the file in an encoding, as text, cutting what a sample's
/// end leaves of a character.
fn sample_text(sample: &[u8], encoding: Encoding) -> Option<String> {
    for cut in 0..4 {
        let end = sample.len().saturating_sub(cut);
        let decoded = if encoding == Encoding::Utf8 {
            aster_markdown::decode(&sample[..end])
        } else {
            aster_markdown::decode_as(&sample[..end], encoding)
        };
        if let Ok(decoded) = decoded {
            return Some(decoded.text);
        }
    }
    None
}

/// The first records of the sample as lines, fields apart.
fn preview_text(sample: &[u8], encoding: Encoding, delimiter: char) -> String {
    let Some(text) = sample_text(sample, encoding) else {
        return String::new();
    };
    fields::preview(&text, delimiter, 8, 8)
        .into_iter()
        .map(|row| row.join(" │ "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// File, CSV Import Settings.
pub(crate) fn open_import(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let language = shell.language;
    let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
        return;
    };
    if tab.csv.is_none() || tab.view.is_composing() {
        return;
    }
    let Some(path) = tab.path.clone() else {
        return;
    };
    if tab.is_modified() {
        let words = language.csv_strings();
        show_dialog(
            ui,
            shell,
            2,
            words.import_modified_title.to_owned(),
            words.import_modified_body.to_owned(),
        );
        return;
    }
    #[cfg(test)]
    {
        let sample = read_sample(&path).unwrap_or_default();
        show_import(ui, shell, id, path, sample);
        return;
    }
    #[cfg(not(test))]
    open_import_later(ui, id, path);
}

#[cfg(not(test))]
fn open_import_later(ui: &AppWindow, id: TabId, path: PathBuf) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let sample = read_sample(&path);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| match sample {
                    Ok(sample) => show_import(ui, shell, id, path, sample),
                    Err(err) => {
                        let strings = shell.language.strings();
                        let title =
                            i18n::fill(strings.open_failed, "name", &files::display_name(&path));
                        show_dialog(ui, shell, 2, title, err.to_string());
                    }
                }),
            );
        });
    });
}

fn read_sample(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut sample = Vec::new();
    std::fs::File::open(path)?
        .take(SAMPLE_BYTES as u64)
        .read_to_end(&mut sample)?;
    Ok(sample)
}

fn show_import(ui: &AppWindow, shell: &mut Shell, id: TabId, path: PathBuf, sample: Vec<u8>) {
    if shell.tabs.active_id() != Some(id) {
        return;
    }
    let words = shell.language.csv_strings();
    let (current_encoding, current_delimiter) = match shell.contents.get(&id) {
        Some(Content::Sheet(tab)) => match &tab.csv {
            Some(state) => (state.encoding, state.layout.delimiter),
            None => return,
        },
        _ => return,
    };
    let mut encodings = readable_encodings(&sample);
    if !encodings.contains(&current_encoding) {
        encodings.insert(0, current_encoding);
    }
    let selected_encoding = encodings
        .iter()
        .position(|e| *e == current_encoding)
        .unwrap_or(0);
    let selected_delimiter = DELIMITERS
        .iter()
        .position(|d| *d == current_delimiter)
        .unwrap_or(0);
    let names: Vec<SharedString> = DELIMITERS
        .iter()
        .map(|d| delimiter_name(words, *d).into())
        .collect();
    let labels: Vec<SharedString> = encodings.iter().map(|e| e.label().into()).collect();
    ui.set_csv_import_delimiters(ModelRc::new(VecModel::from(names)));
    ui.set_csv_import_delimiter(selected_delimiter as i32);
    ui.set_csv_import_encodings(ModelRc::new(VecModel::from(labels)));
    ui.set_csv_import_encoding(selected_encoding as i32);
    ui.set_csv_import_preview(
        preview_text(&sample, encodings[selected_encoding], current_delimiter).into(),
    );
    shell.csv_import = Some(Import {
        id,
        path,
        sample,
        encodings,
    });
    ui.set_csv_import_open(true);
}

/// A choice in the dialog: show the first lines as they now read.
pub(crate) fn import_changed(ui: &AppWindow, shell: &mut Shell) {
    let Some(import) = &shell.csv_import else {
        return;
    };
    let delimiter = DELIMITERS
        .get(usize::try_from(ui.get_csv_import_delimiter()).unwrap_or(0))
        .copied()
        .unwrap_or(',');
    let Some(encoding) = usize::try_from(ui.get_csv_import_encoding())
        .ok()
        .and_then(|at| import.encodings.get(at))
    else {
        return;
    };
    let preview = preview_text(&import.sample, *encoding, delimiter);
    ui.set_csv_import_preview(preview.into());
}

pub(crate) fn cancel_import(ui: &AppWindow, shell: &mut Shell) {
    shell.csv_import = None;
    ui.set_csv_import_open(false);
    if shell.active_surface().is_some() {
        ui.invoke_focus_document();
    }
}

/// OK: read the file again with the choices.
pub(crate) fn accept_import(ui: &AppWindow, shell: &mut Shell) {
    let Some(import) = shell.csv_import.take() else {
        ui.set_csv_import_open(false);
        return;
    };
    ui.set_csv_import_open(false);
    let delimiter = DELIMITERS
        .get(usize::try_from(ui.get_csv_import_delimiter()).unwrap_or(0))
        .copied();
    let encoding = usize::try_from(ui.get_csv_import_encoding())
        .ok()
        .and_then(|at| import.encodings.get(at))
        .copied();
    let language = shell.language.tag();
    let Import { id, path, .. } = import;
    let settings = Settings {
        delimiter,
        encoding,
    };
    // A test reads on this thread: it has no event loop to hand the result
    // back through.
    #[cfg(test)]
    {
        let loaded = office::load_table(&path, settings, language);
        replace_tab(ui, shell, id, path, loaded);
    }
    #[cfg(not(test))]
    {
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let loaded = office::load_table(&path, settings, language);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| replace_tab(ui, shell, id, path, loaded)),
                );
            });
        });
    }
}

/// The file read again: its tab holds the new reading.
fn replace_tab(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    path: PathBuf,
    loaded: Result<office::Loaded, office::LoadError>,
) {
    let strings = shell.language.strings();
    let loaded = match loaded {
        Ok(office::Loaded::Table(opened)) => opened,
        Ok(_) => return,
        Err(err) => {
            let title = i18n::fill(strings.open_failed, "name", &files::display_name(&path));
            show_dialog(ui, shell, 2, title, err.message(strings));
            return;
        }
    };
    // Changed meanwhile: the new reading would throw those changes away.
    let modified = match shell.contents.get(&id) {
        Some(Content::Sheet(tab)) => tab.is_modified(),
        _ => return,
    };
    if modified {
        let words = shell.language.csv_strings();
        show_dialog(
            ui,
            shell,
            2,
            words.import_modified_title.to_owned(),
            words.import_modified_body.to_owned(),
        );
        return;
    }
    let mut tab = SheetTab::from_table(*loaded, path, &shell.tokens);
    tab.set_words(shell.language.strings());
    shell.contents.insert(id, Content::Sheet(Box::new(tab)));
    super::start_calc(ui, shell, id);
    after_open(ui, shell, id);
    after_tab_change(ui, shell);
    refresh_status(ui, shell);
}
