//! The form dialog of a presentation: one window (`slide_form.slint`) that
//! the Bullets and Numbering, Indent, Text Box, Border Style, Cell Margins,
//! Character Spacing and More Fonts dialogs are built in.
//!
//! The dialog shows rows (a text field, a row of choices, a check box, a
//! list, a note). This module keeps the rows' values (the window only draws
//! them and reports what was typed or chosen), and on OK asks the module of
//! the form (`slides_para`, `slides_chars`, `slides_cells`) to check the
//! values and carry them out. A value that is wrong keeps the dialog open
//! and is said in the dialog. Escape and Cancel change nothing. A form that
//! changes several things does so as one step of undo (`SlideView::grouped`).
//!
//! The values a form was opened with (`shown`) are kept, and only what was
//! changed from them is applied: a field the selection does not share opens
//! blank and stays as it is unless something is typed in it.

use std::cell::RefCell;
use std::rc::Rc;

use aster_shell::i18n::{self, Strings};
use aster_shell::tabs::TabId;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::slides_ui::after_change;
use super::{AppWindow, FormRow, Shell, SlideForm};
use super::{slides_cells, slides_chars, slides_para};

/// The forms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Bullets,
    Indent,
    TextBox,
    BorderStyle,
    Margins,
    Spacing,
    Fonts,
}

/// What a row is (the numbers `FormRow.kind` of the window has).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Field = 0,
    Chips = 1,
    Check = 2,
    List = 3,
    Note = 4,
}

/// One row of a form, as the Rust side keeps it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Row {
    pub kind: Kind,
    pub label: String,
    pub text: String,
    pub options: Vec<String>,
    pub selected: i32,
    /// A check box: 0 off, 1 on, 2 mixed.
    pub state: i32,
    /// A text field that does not apply now (greyed out).
    pub disabled: bool,
    /// A row that does not apply now and is not shown (it keeps its state,
    /// which is still read when the form is accepted).
    pub hidden: bool,
}

impl Row {
    pub fn field(label: impl Into<String>, text: impl Into<String>) -> Row {
        Row {
            kind: Kind::Field,
            label: label.into(),
            text: text.into(),
            selected: -1,
            ..Row::default()
        }
    }

    pub fn chips(label: impl Into<String>, options: Vec<String>, selected: i32) -> Row {
        Row {
            kind: Kind::Chips,
            label: label.into(),
            options,
            selected,
            ..Row::default()
        }
    }

    pub fn list(label: impl Into<String>, options: Vec<String>, selected: i32) -> Row {
        Row {
            kind: Kind::List,
            label: label.into(),
            options,
            selected,
            ..Row::default()
        }
    }

    pub fn check(label: impl Into<String>, state: i32) -> Row {
        Row {
            kind: Kind::Check,
            label: label.into(),
            state,
            selected: -1,
            ..Row::default()
        }
    }

    pub fn note(text: impl Into<String>) -> Row {
        Row {
            kind: Kind::Note,
            label: text.into(),
            selected: -1,
            ..Row::default()
        }
    }

    pub(crate) fn to_window(&self) -> FormRow {
        let options: Vec<SharedString> = self.options.iter().map(SharedString::from).collect();
        if self.hidden {
            // An empty note takes the place of a row that does not apply.
            return FormRow {
                kind: Kind::Note as i32,
                label: SharedString::new(),
                text: SharedString::new(),
                options: ModelRc::new(VecModel::<SharedString>::default()),
                selected: -1,
                state: self.state,
                enabled: false,
                columns: 0,
            };
        }
        FormRow {
            kind: self.kind as i32,
            label: self.label.as_str().into(),
            text: self.text.as_str().into(),
            options: ModelRc::new(VecModel::from(options)),
            selected: self.selected,
            state: self.state,
            enabled: !self.disabled,
            columns: if self.kind == Kind::Chips {
                chip_columns(&self.options)
            } else {
                0
            },
        }
    }
}

/// How many to a row a set of choices is shown in so that they fit the
/// dialog: 0 for one row of chips when they do (about 400 logical pixels
/// at 14 px text, a wide character counting two), else a grid of two or
/// three columns.
fn chip_columns(options: &[String]) -> i32 {
    let width: f32 = options
        .iter()
        .map(|name| {
            let units: f32 = name
                .chars()
                .map(|c| if c as u32 >= 0x2E80 { 2.0 } else { 1.0 })
                .sum();
            units * 7.5 + 28.0
        })
        .sum();
    match options.len() {
        _ if width <= 400.0 => 0,
        0..=4 => 2,
        _ => 3,
    }
}

/// A form that is open: whose it is, what it holds now and what it held when
/// it opened.
pub(crate) struct Open {
    pub tab: TabId,
    pub form: Form,
    pub rows: Vec<Row>,
    pub shown: Vec<Row>,
    /// Numbers of the document a form needs to apply only what changed
    /// (EMU of the four insets, ...), in a form's own order.
    pub nums: Vec<Option<i64>>,
    /// The Fonts form: the family names the list's rows stand for.
    pub names: Vec<String>,
}

impl Open {
    pub fn new(tab: TabId, form: Form, rows: Vec<Row>) -> Open {
        Open {
            tab,
            form,
            shown: rows.clone(),
            rows,
            nums: Vec::new(),
            names: Vec::new(),
        }
    }

    /// Whether row `index` is not what it was when the form opened.
    pub fn changed(&self, index: usize) -> bool {
        self.rows.get(index) != self.shown.get(index)
    }
}

/// Show a form.
pub(crate) fn show(ui: &AppWindow, shell: &mut Shell, title: &str, open: Open) {
    let form = ui.global::<SlideForm>();
    let rows: Vec<FormRow> = open.rows.iter().map(Row::to_window).collect();
    form.set_title(title.into());
    form.set_rows(ModelRc::new(VecModel::from(rows)));
    form.set_problem(SharedString::new());
    // The first text field takes the keyboard, so that Return and Escape
    // work from the start and no key reaches the slide behind.
    let first = open
        .rows
        .iter()
        .position(|row| row.kind == Kind::Field)
        .map_or(-1, |i| i as i32);
    form.set_focus_row(first);
    form.set_open(true);
    shell.slide_form = Some(open);
}

/// Replace row `index` of the window (a row of choices or a list whose
/// choice changed; never a text field, which the window keeps itself).
pub(crate) fn push(ui: &AppWindow, open: &Open, index: usize) {
    let rows = ui.global::<SlideForm>().get_rows();
    if let Some(row) = open.rows.get(index) {
        rows.set_row_data(index, row.to_window());
    }
}

/// A text field was typed into.
fn edited(ui: &AppWindow, shell: &mut Shell, index: usize, text: &str) {
    if shell.data_form.is_some() {
        return super::sheet_data::edited(shell, index, text);
    }
    let Some(open) = shell.slide_form.as_mut() else {
        return;
    };
    let Some(row) = open.rows.get_mut(index) else {
        return;
    };
    row.text = text.to_owned();
    if open.form == Form::Fonts && index == 0 {
        slides_chars::fonts_filter(ui, shell);
    }
}

/// A choice of a row of choices or a list.
fn chose(ui: &AppWindow, shell: &mut Shell, index: usize, choice: i32) {
    if shell.data_form.is_some() {
        return super::sheet_data::chose(ui, shell, index, choice);
    }
    let Some(open) = shell.slide_form.as_mut() else {
        return;
    };
    let Some(row) = open.rows.get_mut(index) else {
        return;
    };
    row.selected = choice;
    push(ui, open, index);
    let form = open.form;
    let others = match form {
        Form::Bullets => slides_para::bullets_chose(open, index),
        _ => Vec::new(),
    };
    for other in others {
        push(ui, open, other);
    }
}

/// A check box was switched: off becomes on, on becomes off, mixed on.
fn toggled(ui: &AppWindow, shell: &mut Shell, index: usize) {
    if shell.data_form.is_some() {
        return super::sheet_data::toggled(ui, shell, index);
    }
    let Some(open) = shell.slide_form.as_mut() else {
        return;
    };
    let Some(row) = open.rows.get_mut(index) else {
        return;
    };
    row.state = if row.state == 1 { 0 } else { 1 };
    push(ui, open, index);
}

/// OK: check the values and apply them.
pub(crate) fn accept(ui: &AppWindow, shell: &mut Shell) {
    if shell.data_form.is_some() {
        return super::sheet_data::accept(ui, shell);
    }
    let Some(open) = shell.slide_form.take() else {
        close(ui, shell);
        return;
    };
    // The tab the form was opened for is gone or not in front: nothing to
    // apply to.
    let result = if shell.tabs.active_id() == Some(open.tab) {
        apply(shell, &open)
    } else {
        Ok(false)
    };
    match result {
        Ok(changed) => {
            close(ui, shell);
            if changed {
                after_change(ui, shell);
            } else {
                super::present(ui, shell);
            }
            ui.invoke_focus_document();
        }
        Err(problem) => {
            ui.global::<SlideForm>().set_problem(problem.into());
            shell.slide_form = Some(open);
        }
    }
}

fn apply(shell: &mut Shell, open: &Open) -> Result<bool, String> {
    match open.form {
        Form::Bullets => slides_para::apply_bullets(shell, open),
        Form::Indent => slides_para::apply_indent(shell, open),
        Form::TextBox => slides_para::apply_box(shell, open),
        Form::BorderStyle => slides_cells::apply_border_style(shell, open),
        Form::Margins => slides_cells::apply_margins(shell, open),
        Form::Spacing => slides_chars::apply_spacing(shell, open),
        Form::Fonts => slides_chars::apply_fonts(shell, open),
    }
}

/// Escape or Cancel.
pub(crate) fn cancel(ui: &AppWindow, shell: &mut Shell) {
    if shell.data_form.is_some() {
        return super::sheet_data::cancel(ui, shell);
    }
    close(ui, shell);
    ui.invoke_focus_document();
}

fn close(ui: &AppWindow, shell: &mut Shell) {
    shell.slide_form = None;
    let form = ui.global::<SlideForm>();
    form.set_open(false);
    form.set_problem(SharedString::new());
    form.set_rows(ModelRc::new(VecModel::<FormRow>::default()));
}

/// Connect the window's callbacks of the form dialog to the shell.
pub(crate) fn wire(ui: &AppWindow, shell: &Rc<RefCell<Shell>>) {
    let form = ui.global::<SlideForm>();
    let with = |run: fn(&AppWindow, &mut Shell)| {
        let (shell, weak) = (shell.clone(), ui.as_weak());
        move || {
            if let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) {
                run(&ui, &mut shell);
            }
        }
    };
    form.on_accept(with(accept));
    form.on_cancel(with(cancel));
    form.on_edited({
        let (shell, weak) = (shell.clone(), ui.as_weak());
        move |index, text| {
            if let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) {
                edited(&ui, &mut shell, index.max(0) as usize, text.as_str());
            }
        }
    });
    form.on_chose({
        let (shell, weak) = (shell.clone(), ui.as_weak());
        move |index, choice| {
            if let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) {
                chose(&ui, &mut shell, index.max(0) as usize, choice);
            }
        }
    });
    form.on_toggled({
        let (shell, weak) = (shell.clone(), ui.as_weak());
        move |index| {
            if let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) {
                toggled(&ui, &mut shell, index.max(0) as usize);
            }
        }
    });
}

// --- Lengths and the problems they can have ---

/// EMU in a centimetre.
const EMU_PER_CM: f64 = 360_000.0;

/// A length of EMU as the forms show it: centimetres, up to two decimals.
pub(crate) fn cm_text(emu: i64) -> String {
    aster_shell::page_form::points_text((emu as f64 / EMU_PER_CM) as f32)
}

/// A length typed in centimetres, as EMU; `None` when it is not a number.
pub(crate) fn parse_cm(text: &str) -> Option<i64> {
    let cm = aster_shell::page_form::parse_points(text)?;
    Some((f64::from(cm) * EMU_PER_CM).round() as i64)
}

/// "“field” needs a number, such as 2.5."
pub(crate) fn number_error(strings: &Strings, field: &str) -> String {
    i18n::fill(strings.page_err_number, "field", field)
}

/// "“field” must be between min and max cm."
pub(crate) fn range_error(
    strings: &Strings,
    field: &str,
    min: f32,
    max: f32,
    unit: &str,
) -> String {
    let text = i18n::fill(strings.page_err_range, "field", field);
    let text = i18n::fill(&text, "min", &aster_shell::page_form::points_text(min));
    let text = i18n::fill(&text, "max", &aster_shell::page_form::points_text(max));
    i18n::fill(&text, "unit", unit)
}

/// A length in centimetres typed in field `index` of the form, as EMU,
/// within `min` to `max` centimetres; the problem when it is wrong.
pub(crate) fn typed_length(
    strings: &Strings,
    open: &Open,
    index: usize,
    label: &str,
    (min, max): (f32, f32),
) -> Result<i64, String> {
    let text = open.rows.get(index).map_or("", |row| row.text.as_str());
    let Some(emu) = parse_cm(text) else {
        return Err(number_error(strings, label));
    };
    let cm = emu as f64 / EMU_PER_CM;
    if cm < f64::from(min) - 0.005 || cm > f64::from(max) + 0.005 {
        return Err(range_error(strings, label, min, max, strings.page_unit));
    }
    Ok(emu)
}
