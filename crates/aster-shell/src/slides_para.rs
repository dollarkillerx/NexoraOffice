//! The paragraphs and the text box of a presentation in the window: Format →
//! Bullets and Numbering…, Indent… and Text Box….
//!
//! The work is the view's (`SlideView::set_bullet`, `set_bullet_color`,
//! `set_bullet_size`, `set_indent`, `set_autofit`, `set_insets`, `set_wrap`,
//! `set_columns`, and their state queries). The three dialogs are forms
//! (`slides_form`): each opens with what the selection has (a value the
//! paragraphs or shapes do not share is a blank field or no choice) and on
//! OK applies only what was changed, as one step of undo.
//!
//! The Format menu's codes (`format` in `app.slint`): 250 Bullets and
//! Numbering…, 251 Indent…, 252 Text Box….
//!
//! Lengths are centimetres, as the Word tab's page dialog has them.
//!
//! Nothing here acts while an input method composes: the items are disabled
//! and the commands return.

use aster_shell::dialog_forms::{hex_text, parse_hex};
use aster_shell::i18n::Strings;
use aster_slides::{AutoFit, BulletSize, number_mark};
use aster_surface::slide_view::{BulletChoice, NUMBER_SCHEMES};

use super::slides_form::{self, Form, Open, Row, cm_text, typed_length};
use super::{AppWindow, Shell, SlideMenu};
use slint::ComponentHandle;

/// The bullets the dialog offers by name, after "none".
pub(crate) const BULLET_CHARS: [&str; 6] = ["•", "◦", "▪", "■", "➢", "✓"];

/// The row of choices of the Bullets dialog: 0 none, 1 to 6 the characters,
/// 7 "other".
const OTHER: i32 = 7;

/// The most an indent is, centimetres (56 inches).
const MAX_INDENT_CM: f32 = 142.24;
/// The most an inset or the space between columns is, centimetres.
const MAX_SPACE_CM: f32 = 142.24;

/// Tell the menu what the items of this module may do.
pub(crate) fn sync(ui: &AppWindow, tab: &aster_shell::office::SlidesTab) {
    let view = &tab.view;
    let idle = !view.is_composing();
    let menu = ui.global::<SlideMenu>();
    menu.set_can_bullets(idle && view.bullet_state().is_some());
    menu.set_can_box(idle && view.can_set_text_box());
}

/// The Format menu's codes (see the module documentation).
pub(crate) fn format(ui: &AppWindow, shell: &mut Shell, code: i32) {
    match code {
        250 => open_bullets(ui, shell),
        251 => open_indent(ui, shell),
        252 => open_box(ui, shell),
        _ => {}
    }
}

// --- Bullets and numbering ---

/// The text a numbering scheme is shown as in the dialog: its first three
/// numbers.
fn scheme_label(scheme: &str) -> String {
    (1..=3)
        .map(|n| number_mark(scheme, n))
        .collect::<Vec<_>>()
        .join("  ")
}

/// The percentage of a bullet size, as the field shows it.
fn percent_text(size: BulletSize) -> String {
    match size {
        BulletSize::Text => "100".to_owned(),
        BulletSize::Percent(share) => {
            aster_shell::page_form::points_text((share * 100.0 * 100.0).round() / 100.0)
        }
        // Points have no percentage: the field stays blank.
        BulletSize::Points(_) => String::new(),
    }
}

fn open_bullets(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let Some(state) = tab.view.bullet_state() else {
        return;
    };
    let mut bullet = -1;
    let mut other = String::new();
    let mut scheme = -1;
    let mut start = String::new();
    match &state.choice {
        Some(BulletChoice::None) => bullet = 0,
        Some(BulletChoice::Char { text, .. }) => {
            match BULLET_CHARS.iter().position(|c| *c == text) {
                Some(i) => bullet = i as i32 + 1,
                None => {
                    bullet = OTHER;
                    other = text.clone();
                }
            }
        }
        Some(BulletChoice::Number {
            scheme: s,
            start: n,
        }) => {
            scheme = NUMBER_SCHEMES
                .iter()
                .position(|known| known == s)
                .map_or(-1, |i| i as i32);
            start = n.to_string();
        }
        None => {}
    }
    let mut chips = vec![strings.list_none.to_owned()];
    chips.extend(BULLET_CHARS.iter().map(|c| (*c).to_owned()));
    chips.push(strings.sx_bul_other.to_owned());
    let schemes: Vec<String> = NUMBER_SCHEMES.iter().map(|s| scheme_label(s)).collect();
    let colour = match state.color {
        Some(Some(color)) => hex_text(color),
        _ => String::new(),
    };
    let size = state.size.map(percent_text).unwrap_or_default();
    let mut rows = vec![
        Row::chips(strings.sx_bul_bullet, chips, bullet),
        Row::field(strings.sx_bul_other_char, other),
        Row::list(strings.sx_bul_numbering, schemes, scheme),
        Row::field(strings.sx_bul_start, start),
        Row::field(strings.sx_bul_colour, colour),
        Row::field(strings.sx_bul_size, size),
    ];
    if state.choice.is_none() || state.color.is_none() || state.size.is_none() {
        rows.push(Row::note(strings.text_mixed_hint));
    }
    let open = Open::new(id, Form::Bullets, rows);
    slides_form::show(ui, shell, strings.sx_bul_title, open);
}

/// A choice in the Bullets dialog: a bullet takes the numbering's choice
/// away and the other way round. Returns the rows that changed besides the
/// one chosen.
pub(crate) fn bullets_chose(open: &mut Open, index: usize) -> Vec<usize> {
    match index {
        0 => {
            if let Some(list) = open.rows.get_mut(2) {
                list.selected = -1;
            }
            vec![2]
        }
        2 => {
            if let Some(chips) = open.rows.first_mut() {
                chips.selected = -1;
            }
            vec![0]
        }
        _ => Vec::new(),
    }
}

pub(crate) fn apply_bullets(shell: &mut Shell, open: &Open) -> Result<bool, String> {
    let strings = shell.language.strings();
    let row = |i: usize| open.rows.get(i).cloned().unwrap_or_default();
    // What the user chose: a bullet, or numbers (whichever was chosen last).
    let mut choice = None;
    let (chips, list) = (row(0), row(2));
    if list.selected >= 0 && (open.changed(2) || open.changed(3)) {
        let scheme = NUMBER_SCHEMES
            .get(list.selected as usize)
            .ok_or_else(|| strings.sx_err_start.to_owned())?;
        let start = match row(3).text.trim() {
            "" => 1,
            text => text
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=32_767).contains(n))
                .ok_or_else(|| strings.sx_err_start.to_owned())?,
        };
        choice = Some(BulletChoice::Number {
            scheme: (*scheme).to_owned(),
            start,
        });
    } else if chips.selected >= 0 && (open.changed(0) || open.changed(1)) {
        choice = Some(match chips.selected {
            0 => BulletChoice::None,
            OTHER => {
                let text = row(1).text;
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(_), None) => BulletChoice::Char { text, font: None },
                    _ => return Err(strings.sx_err_char.to_owned()),
                }
            }
            n => BulletChoice::Char {
                text: BULLET_CHARS[(n - 1) as usize].to_owned(),
                font: None,
            },
        });
    }
    let colour = if open.changed(4) {
        match row(4).text.trim() {
            "" => Some(None),
            text => Some(Some(
                parse_hex(text).ok_or_else(|| strings.sx_err_colour.to_owned())?,
            )),
        }
    } else {
        None
    };
    let size = if open.changed(5) {
        match row(5).text.trim() {
            "" => Some(BulletSize::Text),
            text => {
                let percent = aster_shell::page_form::parse_points(text)
                    .filter(|p| (25.0..=400.0).contains(p))
                    .ok_or_else(|| strings.sx_err_percent.to_owned())?;
                Some(BulletSize::Percent(percent / 100.0))
            }
        }
    } else {
        None
    };
    let Some(tab) = shell.active_slides() else {
        return Ok(false);
    };
    Ok(tab.view.grouped(|view| {
        if let Some(choice) = choice {
            view.set_bullet(choice);
        }
        if let Some(colour) = colour {
            view.set_bullet_color(colour);
        }
        if let Some(size) = size {
            view.set_bullet_size(size);
        }
    }))
}

// --- Indent ---

fn open_indent(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let Some(state) = tab.view.indent_state() else {
        return;
    };
    let show = |emu: Option<i64>| emu.map(cm_text).unwrap_or_default();
    let mut rows = vec![
        Row::field(
            format!("{}{}", strings.para_left, unit(strings)),
            show(state.left),
        ),
        Row::field(
            format!("{}{}", strings.sx_ind_first, unit(strings)),
            show(state.first_line),
        ),
    ];
    if state.left.is_none() || state.first_line.is_none() {
        rows.push(Row::note(strings.text_mixed_hint));
    }
    let mut open = Open::new(id, Form::Indent, rows);
    open.nums = vec![state.left, state.first_line];
    slides_form::show(ui, shell, strings.sx_ind_title, open);
}

/// " (cm)".
fn unit(strings: &Strings) -> String {
    format!(" ({})", strings.page_unit)
}

pub(crate) fn apply_indent(shell: &mut Shell, open: &Open) -> Result<bool, String> {
    let strings = shell.language.strings();
    let one = |index: usize, label: &str, range: (f32, f32)| -> Result<i64, String> {
        if open.changed(index) || open.nums.get(index).copied().flatten().is_none() {
            typed_length(strings, open, index, label, range)
        } else {
            Ok(open.nums[index].unwrap_or(0))
        }
    };
    let left = one(0, strings.para_left, (0.0, MAX_INDENT_CM))?;
    let first = one(1, strings.sx_ind_first, (-MAX_INDENT_CM, MAX_INDENT_CM))?;
    if !open.changed(0) && !open.changed(1) {
        return Ok(false);
    }
    let Some(tab) = shell.active_slides() else {
        return Ok(false);
    };
    Ok(tab.view.set_indent(left, first))
}

// --- Text box ---

fn fit_index(fit: Option<AutoFit>) -> i32 {
    match fit {
        Some(AutoFit::None) => 0,
        Some(AutoFit::Shrink) => 1,
        Some(AutoFit::Grow) => 2,
        None => -1,
    }
}

fn open_box(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if !tab.view.can_set_text_box() {
        return;
    }
    let Some(options) = tab.view.text_box() else {
        return;
    };
    let inset = |i: usize| {
        options
            .insets
            .map(|insets| cm_text(insets[i]))
            .unwrap_or_default()
    };
    let rows = vec![
        Row::list(
            strings.sx_box_fit,
            vec![
                strings.sx_fit_none.to_owned(),
                strings.sx_fit_shrink.to_owned(),
                strings.sx_fit_grow.to_owned(),
            ],
            fit_index(options.fit),
        ),
        Row::field(
            format!("{}{}", strings.page_margin_left, unit(strings)),
            inset(0),
        ),
        Row::field(
            format!("{}{}", strings.page_margin_top, unit(strings)),
            inset(1),
        ),
        Row::field(
            format!("{}{}", strings.page_margin_right, unit(strings)),
            inset(2),
        ),
        Row::field(
            format!("{}{}", strings.page_margin_bottom, unit(strings)),
            inset(3),
        ),
        Row::check(
            strings.sx_box_wrap,
            match options.wrap {
                Some(true) => 1,
                Some(false) => 0,
                None => 2,
            },
        ),
        Row::field(
            strings.page_columns,
            options
                .columns
                .map(|(count, _)| count.to_string())
                .unwrap_or_default(),
        ),
        Row::field(
            format!("{}{}", strings.page_column_space, unit(strings)),
            options
                .columns
                .map(|(_, space)| cm_text(space))
                .unwrap_or_default(),
        ),
        // What the lines of text run along, and which way the columns go.
        Row::list(
            strings.textdir_menu,
            super::slides_context::direction_names(strings)
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            options
                .direction
                .map_or(-1, super::slides_context::direction_index),
        ),
        Row::list(
            strings.textdir_columns,
            vec![
                strings.textdir_ltr.to_owned(),
                strings.textdir_rtl.to_owned(),
            ],
            options.column_rtl.map_or(-1, i32::from),
        ),
    ];
    let mut open = Open::new(id, Form::TextBox, rows);
    open.nums = match options.insets {
        Some(insets) => insets.iter().map(|v| Some(*v)).collect(),
        None => vec![None; 4],
    };
    open.nums.push(options.columns.map(|(_, space)| space));
    slides_form::show(ui, shell, strings.sx_box_title, open);
}

pub(crate) fn apply_box(shell: &mut Shell, open: &Open) -> Result<bool, String> {
    let strings = shell.language.strings();
    let range = (0.0, MAX_SPACE_CM);
    let labels = [
        strings.page_margin_left,
        strings.page_margin_top,
        strings.page_margin_right,
        strings.page_margin_bottom,
    ];
    // The four insets: one that was not changed keeps the value the shapes
    // have (a blank one that differs among the shapes must be typed).
    let mut insets = None;
    if (1..=4).any(|i| open.changed(i)) {
        let mut values = [0i64; 4];
        for (i, value) in values.iter_mut().enumerate() {
            *value = match open.nums.get(i).copied().flatten() {
                Some(known) if !open.changed(i + 1) => known,
                _ => typed_length(strings, open, i + 1, labels[i], range)?,
            };
        }
        insets = Some(values);
    }
    let columns = if open.changed(6) || open.changed(7) {
        let count: u32 = open.rows[6]
            .text
            .trim()
            .parse()
            .ok()
            .filter(|n| (1..=16).contains(n))
            .ok_or_else(|| aster_shell::i18n::fill(strings.page_err_columns, "max", "16"))?;
        let space = match open.nums.get(4).copied().flatten() {
            Some(known) if !open.changed(7) => known,
            _ => typed_length(strings, open, 7, strings.page_column_space, range).or_else(
                |problem| {
                    // Nothing typed for the space of one column: none.
                    if count == 1 && open.rows[7].text.trim().is_empty() {
                        Ok(0)
                    } else {
                        Err(problem)
                    }
                },
            )?,
        };
        Some((count, space))
    } else {
        None
    };
    let fit = match open.rows[0].selected {
        0 => Some(AutoFit::None),
        1 => Some(AutoFit::Shrink),
        2 => Some(AutoFit::Grow),
        _ => None,
    }
    .filter(|_| open.changed(0));
    // Rows 8 and 9: the direction of the text and of the columns.
    let direction = open
        .changed(8)
        .then(|| usize::try_from(open.rows[8].selected).ok())
        .flatten()
        .and_then(|i| super::slides_context::DIRECTIONS.get(i).copied());
    let column_rtl = open
        .changed(9)
        .then(|| usize::try_from(open.rows[9].selected).ok())
        .flatten()
        .filter(|i| *i < 2)
        .map(|i| i == 1);
    let wrap = (open.changed(5) && open.rows[5].state != 2).then_some(open.rows[5].state == 1);
    let Some(tab) = shell.active_slides() else {
        return Ok(false);
    };
    Ok(tab.view.grouped(|view| {
        if let Some(fit) = fit {
            view.set_autofit(fit);
        }
        if let Some([l, t, r, b]) = insets {
            view.set_insets(l, t, r, b);
        }
        if let Some(wrap) = wrap {
            view.set_wrap(wrap);
        }
        if let Some((count, space)) = columns {
            view.set_columns(count, space);
        }
        if let Some(rtl) = column_rtl {
            view.set_columns_rtl(rtl);
        }
        if let Some(direction) = direction {
            view.set_text_direction(direction);
        }
    }))
}
