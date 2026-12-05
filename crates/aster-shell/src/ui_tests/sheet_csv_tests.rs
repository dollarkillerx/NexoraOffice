//! UI tests of CSV and TSV files in the window: opening one, editing and
//! saving it in the layout it had, the question when the workbook holds more
//! than a text file can, the exports, and the import settings. The places
//! files go to are set by the tests, so that no file dialog opens.

use super::*;
use aster_sheets::{CellRef, Value};
use aster_surface::cell_editor::EditMode;

fn encoded(text: &str, encoding: Encoding, bom: bool) -> Vec<u8> {
    let format = TextFormat {
        line_ending: aster_markdown::LineEnding::Lf,
        encoding,
        bom,
        mixed_line_endings: false,
    };
    aster_markdown::encode(text, &format).expect("the text is in the encoding")
}

/// A CSV file with `bytes` in a folder of its own, opened in the app as
/// the command line or the open dialog would.
pub(super) fn open_csv(app: &App, name: &str, bytes: &[u8]) -> (tempfile::TempDir, PathBuf, TabId) {
    open_csv_as(
        app,
        name,
        bytes,
        aster_shell::sheet_csv::Settings::default(),
    )
}

fn open_csv_as(
    app: &App,
    name: &str,
    bytes: &[u8],
    settings: aster_shell::sheet_csv::Settings,
) -> (tempfile::TempDir, PathBuf, TabId) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let loaded = office::load_table(&path, settings, "en").expect("the file reads");
    let mut shell = app.shell.borrow_mut();
    let id = shell.open_office(path.clone(), loaded);
    start_calc(&app.ui, &mut shell, id);
    after_tab_change(&app.ui, &mut shell);
    sheet_files::after_open(&app.ui, &mut shell, id);
    (dir, path, id)
}

fn value(app: &App, at: &str) -> Option<Value> {
    with_sheet(app, |tab| {
        tab.view
            .sheet()
            .and_then(|s| s.cell(CellRef::parse(at).unwrap()))
            .map(|c| c.value.clone())
    })
}

pub(super) fn type_into(app: &App, at: &str, text: &str) {
    with_sheet(app, |tab| {
        tab.view.select(CellRef::parse(at).unwrap());
        tab.view.begin_edit(EditMode::Enter, Some(text.into()));
        let changes = tab.commit("en");
        tab.recalc(&changes);
    });
}

/// The file's bytes once a save on a worker thread has written them.
fn bytes_after_save(path: &std::path::Path, before: &[u8]) -> Vec<u8> {
    for _ in 0..200 {
        if let Ok(now) = std::fs::read(path)
            && now != before
        {
            return now;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("the file was not written");
}

#[test]
fn a_csv_file_opens_in_a_workbook_tab_named_after_it() {
    let app = app();
    let (_dir, _path, _id) = open_csv(&app, "销售.csv", "名称,数量\n苹果,3\n".as_bytes());
    assert_eq!(app.ui.get_viewer(), 1);
    assert!(app.ui.get_csv_tab());
    assert_eq!(value(&app, "A1"), Some(Value::Text("名称".into())));
    assert_eq!(value(&app, "B2"), Some(Value::Number(3.0)));
    let name = with_sheet(&app, |tab| {
        tab.view.sheet().map(|s| s.name.clone()).unwrap()
    });
    assert_eq!(name, "销售");
    let label = app.ui.get_status_format().to_string();
    assert!(label.contains("UTF-8"), "{label}");
    // Nothing to ask: no dialog.
    assert_eq!(app.ui.get_dialog_kind(), 0);
}

#[test]
fn an_edit_is_saved_in_the_encoding_delimiter_and_line_ends_of_the_file() {
    let app = app();
    let original = encoded("名称;数量\r\n苹果;3\r\n", Encoding::Gb18030, false);
    // A short file in GB18030 is as valid in other encodings: the settings
    // (or the longer text of a real file) decide.
    let settings = aster_shell::sheet_csv::Settings {
        delimiter: None,
        encoding: Some(Encoding::Gb18030),
    };
    let (_dir, path, id) = open_csv_as(&app, "销售.csv", &original, settings);
    let label = app.ui.get_status_format().to_string();
    assert!(label.contains("GB18030"), "{label}");
    type_into(&app, "B2", "5");
    {
        let mut shell = app.shell.borrow_mut();
        let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
            panic!("a sheet tab");
        };
        let job = tab.begin_save_to(Some(&path)).expect("a job");
        let result = job.write(&path);
        finish_sheet_save(
            &app.ui,
            &mut shell,
            id,
            job,
            path.clone(),
            result,
            AfterSave::Nothing,
        );
    }
    let saved = std::fs::read(&path).unwrap();
    assert_eq!(
        saved,
        encoded("名称;数量\r\n苹果;5\r\n", Encoding::Gb18030, false)
    );
    assert!(!with_sheet(&app, |tab| tab.is_modified()));
}

#[test]
fn a_workbook_that_holds_more_than_csv_asks_once() {
    let app = app();
    let original = b"a,b\n1,2\n".to_vec();
    let (_dir, path, id) = open_csv(&app, "t.csv", &original);
    // Frozen rows are more than a text file holds.
    with_sheet(&app, |tab| tab.freeze(1, 0));
    type_into(&app, "B2", "9");
    {
        let mut shell = app.shell.borrow_mut();
        start_sheet_save(&app.ui, &mut shell, id, path.clone(), AfterSave::Nothing);
    }
    assert_eq!(app.ui.get_dialog_kind(), 8);
    assert!(matches!(
        app.shell.borrow().pending,
        Some(Pending::CsvLoss { .. })
    ));
    // The file is as it was until the answer.
    assert_eq!(std::fs::read(&path).unwrap(), original);
    // "Keep CSV": the values are written.
    app.ui.invoke_dialog_save();
    let saved = bytes_after_save(&path, &original);
    assert_eq!(String::from_utf8(saved).unwrap(), "a,b\n1,9\n");
}

#[test]
fn saving_as_a_workbook_leaves_the_csv_file_alone() {
    let app = app();
    let original = b"a,b\n1,2\n".to_vec();
    let (dir, path, id) = open_csv(&app, "t.csv", &original);
    type_into(&app, "C1", "=A2+B2");
    let target = dir.path().join("t.xlsx");
    app.shell.borrow_mut().sheet_export_target = Some(target.clone());
    {
        let mut shell = app.shell.borrow_mut();
        start_sheet_save(&app.ui, &mut shell, id, path.clone(), AfterSave::Nothing);
    }
    assert_eq!(app.ui.get_dialog_kind(), 8);
    app.ui.invoke_dialog_discard();
    let saved = bytes_after_save(&target, &[]);
    let workbook = aster_ooxml::xlsx::read(saved).expect("an Excel workbook");
    let sheet = &workbook.sheets[0];
    assert_eq!(
        sheet
            .cell(CellRef::parse("A1").unwrap())
            .map(|c| c.value.clone()),
        Some(Value::Text("a".into()))
    );
    assert!(sheet.cell(CellRef::parse("C1").unwrap()).is_some());
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn the_export_items_write_utf8_with_or_without_a_mark_and_tabs() {
    let app = app();
    let (dir, _path, _id) = open_csv(&app, "t.csv", "名称,数量\n苹果,3\n".as_bytes());
    for (kind, name, expected) in [
        (0, "a.csv", "名称,数量\r\n苹果,3\r\n".as_bytes().to_vec()),
        (
            1,
            "b.csv",
            [
                b"\xEF\xBB\xBF".as_slice(),
                "名称,数量\r\n苹果,3\r\n".as_bytes(),
            ]
            .concat(),
        ),
        (2, "c.tsv", "名称\t数量\r\n苹果\t3\r\n".as_bytes().to_vec()),
    ] {
        let target = dir.path().join(name);
        app.shell.borrow_mut().sheet_export_target = Some(target.clone());
        app.ui.invoke_file_export_csv(kind);
        assert_eq!(std::fs::read(&target).unwrap(), expected, "{name}");
    }
}

#[test]
fn the_import_settings_read_the_file_again_with_another_delimiter() {
    let app = app();
    let bytes = b"a;b\n1;2\n";
    let (_dir, _path, _id) = open_csv(&app, "t.csv", bytes);
    assert_eq!(value(&app, "B1"), Some(Value::Text("b".into())));
    app.ui.invoke_menu_csv_import();
    assert!(app.ui.get_csv_import_open());
    let comma = aster_sheets::csv::DELIMITERS
        .iter()
        .position(|d| *d == ',')
        .unwrap();
    app.ui.set_csv_import_delimiter(comma as i32);
    app.ui.invoke_csv_import_changed();
    assert!(!app.ui.get_csv_import_preview().is_empty());
    app.ui.invoke_csv_import_accept();
    assert!(!app.ui.get_csv_import_open());
    assert_eq!(value(&app, "A1"), Some(Value::Text("a;b".into())));
    assert_eq!(value(&app, "B1"), None);
}

#[test]
fn cancelling_the_import_settings_changes_nothing() {
    let app = app();
    let (_dir, _path, _id) = open_csv(&app, "t.csv", b"a;b\n1;2\n");
    app.ui.invoke_menu_csv_import();
    assert!(app.ui.get_csv_import_open());
    app.ui.invoke_csv_import_cancel();
    assert!(!app.ui.get_csv_import_open());
    assert_eq!(value(&app, "B1"), Some(Value::Text("b".into())));
}
