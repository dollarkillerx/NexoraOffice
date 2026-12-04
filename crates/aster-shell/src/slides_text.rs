//! The text of a presentation in the window: the typeface (toolbar list and
//! the Format menu's Typeface submenu), the text colour with "More
//! Colours...", superscript and subscript, the line spacing presets and the
//! Line Spacing Options dialog, and where the text sits in its shape.
//!
//! The work is the view's (`SlideView::format`, `set_anchor`, `look`). This
//! module asks it what the menus may offer, writes the state into the
//! properties the check marks are bound to, and carries the commands out.
//!
//! The Format menu's codes (`format` in `app.slint`) for a presentation:
//! 332 to 335 line spacing 1.0, 1.15, 1.5, 2.0; 336 the Line Spacing Options
//! dialog; 340 to 342 the text at the top, middle and bottom of its shape;
//! 350 to 369 a typeface of the menu's list; 370 the text colour dialog.
//! Superscript and subscript are the Format menu's items 4 and 5 of
//! `sheet-format`, as for a Word document (see `slides_ui::format_menu`).
//!
//! Nothing here acts while an input method composes: the items are disabled
//! and the commands return.
//!
//! Table cells: the view's `look`, `format` and `set_anchor` act on the cell
//! with the caret, on a range of selected cells and on a whole table
//! selected, so the typeface, colour, super- and subscript, spacing and
//! vertical alignment need nothing special here (see `slides_table`).

use aster_shell::dialog_forms::{self, Label, Problem};
use aster_shell::office::SlidesTab;
use aster_shell::page_form::{parse_points, points_text};
use aster_shell::tabs::TabId;
use aster_shell::toolbar::FONT_FAMILIES;
use aster_slides::{Anchor, LineSpacing, ParaSpace};
use aster_surface::slide_view::{SlideView, TextFormat, TextLook};
use slint::{ModelRc, SharedString, VecModel};

use super::colour_dialog::{self, ColourFor};
use super::slides_ui::after_change;
use super::{AppWindow, Shell};

/// The most typefaces the Format menu's Typeface submenu lists (the toolbar's
/// list has them all).
pub(crate) const MOST_FONTS: usize = 20;

/// The line spacings of the menu, as multiples of single spacing.
const SPACINGS: [f32; 4] = [1.0, 1.15, 1.5, 2.0];

/// The most a space or an exact line height is, points (the view's limit).
const MAX_POINTS: f32 = 1584.0;
/// The multiples the view takes.
const MIN_MULTIPLE: f32 = 0.1;
const MAX_MULTIPLE: f32 = 9.99;
/// The least exact line height the dialog takes, points.
const MIN_EXACT: f32 = 1.0;

/// The typefaces to choose from: those the presentation uses first (and the
/// one at the caret, when it is not among them), then the installed
/// families the Writer toolbar offers.
pub(crate) fn fonts(view: &SlideView) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        if !name.trim().is_empty() && !list.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            list.push(name.to_owned());
        }
    };
    for name in view.presentation().used_fonts() {
        add(&name);
    }
    if let Some(name) = view.look().and_then(|look| look.font) {
        add(&name);
    }
    for name in FONT_FAMILIES {
        add(name);
    }
    list
}

/// The position of the line spacing in the menu's list, -1 for none.
fn spacing_index(spacing: Option<LineSpacing>) -> i32 {
    match spacing {
        Some(LineSpacing::Percent(p)) => SPACINGS
            .iter()
            .position(|s| (s - p).abs() < 0.005)
            .map_or(-1, |i| i as i32),
        _ => -1,
    }
}

/// Tell the menus what the text items may do and which values are in
/// effect (see the properties of `app.slint`).
pub(crate) fn sync(ui: &AppWindow, tab: &SlidesTab) {
    let view = &tab.view;
    let idle = !view.is_composing();
    let look = view.look();
    ui.set_slide_can_text(idle && look.is_some());
    ui.set_slide_can_anchor(idle && view.can_set_anchor());
    ui.set_slide_can_find(view.can_find());
    ui.set_slide_spacing(if idle {
        spacing_index(look.as_ref().and_then(|l| l.line_spacing))
    } else {
        -1
    });
    ui.set_slide_anchor(match view.anchor() {
        Some(Anchor::Top) if idle => 0,
        Some(Anchor::Middle) if idle => 1,
        Some(Anchor::Bottom) if idle => 2,
        _ => -1,
    });
    let list: Vec<String> = fonts(view).into_iter().take(MOST_FONTS).collect();
    let font = look.and_then(|l| l.font).filter(|_| idle);
    ui.set_slide_font(font.map_or(-1, |name| {
        list.iter()
            .position(|f| f.eq_ignore_ascii_case(&name))
            .map_or(-1, |i| i as i32)
    }));
    set_fonts(ui, list);
}

/// The names of the Typeface submenu, set only when they differ (a new list
/// builds the menu anew).
fn set_fonts(ui: &AppWindow, fonts: Vec<String>) {
    use slint::Model;
    let shown = ui.get_slide_fonts();
    let same = shown.row_count() == fonts.len()
        && fonts
            .iter()
            .enumerate()
            .all(|(i, name)| shown.row_data(i).is_some_and(|s| s.as_str() == name));
    if !same {
        let names: Vec<SharedString> = fonts.into_iter().map(SharedString::from).collect();
        ui.set_slide_fonts(ModelRc::new(VecModel::from(names)));
    }
}

/// Write what the check marks of the text menus must show into the
/// properties they are bound to (called with the other marks).
pub(crate) fn sync_marks(ui: &AppWindow) {
    let on = ui.get_viewer() == 2;
    let spacing = if on { ui.get_slide_spacing() } else { -1 };
    ui.set_mark_spacing_0(spacing == 0);
    ui.set_mark_spacing_1(spacing == 1);
    ui.set_mark_spacing_2(spacing == 2);
    ui.set_mark_spacing_3(spacing == 3);
    let anchor = if on { ui.get_slide_anchor() } else { -1 };
    ui.set_mark_anchor_0(anchor == 0);
    ui.set_mark_anchor_1(anchor == 1);
    ui.set_mark_anchor_2(anchor == 2);
    let font = if on { ui.get_slide_font() } else { -1 };
    ui.set_mark_sfont_0(font == 0);
    ui.set_mark_sfont_1(font == 1);
    ui.set_mark_sfont_2(font == 2);
    ui.set_mark_sfont_3(font == 3);
    ui.set_mark_sfont_4(font == 4);
    ui.set_mark_sfont_5(font == 5);
    ui.set_mark_sfont_6(font == 6);
    ui.set_mark_sfont_7(font == 7);
    ui.set_mark_sfont_8(font == 8);
    ui.set_mark_sfont_9(font == 9);
    ui.set_mark_sfont_10(font == 10);
    ui.set_mark_sfont_11(font == 11);
    ui.set_mark_sfont_12(font == 12);
    ui.set_mark_sfont_13(font == 13);
    ui.set_mark_sfont_14(font == 14);
    ui.set_mark_sfont_15(font == 15);
    ui.set_mark_sfont_16(font == 16);
    ui.set_mark_sfont_17(font == 17);
    ui.set_mark_sfont_18(font == 18);
    ui.set_mark_sfont_19(font == 19);
}

/// What the toolbar shows of the text that is not a button's state: the
/// typeface of the field (blank when there is no text or it has several),
/// and the Format menu's superscript and subscript marks.
pub(crate) fn toolbar_look(ui: &AppWindow, tab: &SlidesTab) -> String {
    let look = tab.view.look();
    ui.set_doc_super(look.as_ref().is_some_and(|l| l.superscript));
    ui.set_doc_sub(look.as_ref().is_some_and(|l| l.subscript));
    look.and_then(|l| l.font).unwrap_or_default()
}

/// A typeface chosen from the toolbar's list.
pub(crate) fn choose_font(shell: &mut Shell, index: usize) -> bool {
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    if tab.view.is_composing() {
        return false;
    }
    match fonts(&tab.view).into_iter().nth(index) {
        Some(name) => tab.view.format(TextFormat::Font(name)),
        None => false,
    }
}

/// "More Colours..." of the toolbar's text colour list or the Format menu:
/// the colour dialog, opened with the colour of the text.
pub(crate) fn more_colours(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let Some(look) = tab.view.look() else {
        return;
    };
    colour_dialog::open(ui, shell, ColourFor::SlideText, look.color);
}

/// The text colour from the colour dialog.
pub(crate) fn set_colour(shell: &mut Shell, color: [u8; 4]) -> bool {
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    !tab.view.is_composing() && tab.view.format(TextFormat::Color(Some(color)))
}

/// The Format menu's codes for the text (see the module documentation).
pub(crate) fn format(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let done = match code {
        332..=335 => {
            let spacing = LineSpacing::Percent(SPACINGS[(code - 332) as usize]);
            tab.view.format(TextFormat::LineSpacing(spacing))
        }
        336 => {
            open_spacing(ui, shell);
            return;
        }
        340..=342 => tab.view.set_anchor(match code {
            340 => Anchor::Top,
            341 => Anchor::Middle,
            _ => Anchor::Bottom,
        }),
        350..=369 => match fonts(&tab.view).into_iter().nth((code - 350) as usize) {
            Some(name) => tab.view.format(TextFormat::Font(name)),
            None => false,
        },
        370 => {
            more_colours(ui, shell);
            return;
        }
        _ => false,
    };
    if done {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

// --- Line Spacing Options ---

/// What the Line Spacing Options dialog shows, and takes back: the kind
/// (0 multiple, 1 exactly, -1 the paragraphs differ) and three texts (blank
/// where they differ or the value is not in points).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpacingForm {
    pub kind: i32,
    pub line: String,
    pub before: String,
    pub after: String,
}

/// The line under the dialog's fields when it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpacingHint {
    None,
    /// An empty entry: the selected paragraphs differ.
    Differ,
    /// An empty entry: the space is a percentage of the text size, which
    /// stays as it is unless a number is typed.
    Percent,
}

/// What the dialog was opened with, and the tab it belongs to.
pub(crate) struct SpacingState {
    tab: TabId,
    shown: SpacingForm,
}

impl SpacingForm {
    /// The dialog's fields for the text with this look. A line spacing or a
    /// space the paragraphs do not share, or one given as a share of the
    /// text size, shows blank (and so changes nothing unless typed).
    pub(crate) fn of(look: &TextLook) -> Self {
        let (kind, line) = match look.line_spacing {
            Some(LineSpacing::Percent(p)) => (0, points_text(p)),
            Some(LineSpacing::Points(p)) => (1, points_text(p)),
            None => (-1, String::new()),
        };
        let space = |space: Option<ParaSpace>| match space {
            Some(ParaSpace::Points(p)) => points_text(p),
            _ => String::new(),
        };
        SpacingForm {
            kind,
            line,
            before: space(look.space_before),
            after: space(look.space_after),
        }
    }

    /// What to say about the blank fields: the paragraphs differ (a line
    /// spacing, space before or after they do not share), or a space is a
    /// share of the text size, which a number of points cannot show. The
    /// first wins when both are true.
    fn hint(&self, before: Option<ParaSpace>, after: Option<ParaSpace>) -> SpacingHint {
        if self.kind < 0
            || self.line.is_empty()
            || before.is_none()
            || after.is_none()
        {
            SpacingHint::Differ
        } else if matches!(before, Some(ParaSpace::Percent(_)))
            || matches!(after, Some(ParaSpace::Percent(_)))
        {
            SpacingHint::Percent
        } else {
            SpacingHint::None
        }
    }

    /// The formats that carry what was changed from `shown` into the text:
    /// a field left as it was, or emptied, changes nothing; a field that was
    /// changed must be a number within the limits, else the problem says
    /// which.
    pub(crate) fn changes(&self, shown: &SpacingForm) -> Result<Vec<TextFormat>, Problem> {
        let mut formats = Vec::new();
        let kind_changed = self.kind != shown.kind;
        // The value the line spacing takes: what was typed, or, when only
        // the kind was switched, the value the dialog showed (read as the
        // other kind).
        let value =
            if (kind_changed || !same(&self.line, &shown.line)) && !self.line.trim().is_empty() {
                Some(self.line.as_str())
            } else if kind_changed && self.kind >= 0 && !shown.line.is_empty() {
                Some(shown.line.as_str())
            } else if kind_changed && self.kind >= 0 {
                // A kind chosen where the paragraphs differ, with no value.
                return Err(Problem::Number(Label::LineValue));
            } else {
                None
            };
        if let Some(text) = value {
            let number = parse_points(text).ok_or(Problem::Number(Label::LineValue))?;
            let exact = self.kind == 1;
            let (min, max) = if exact {
                (MIN_EXACT, MAX_POINTS)
            } else {
                (MIN_MULTIPLE, MAX_MULTIPLE)
            };
            if !(min..=max).contains(&number) {
                return Err(Problem::Range(Label::LineValue, min, max, exact));
            }
            formats.push(TextFormat::LineSpacing(if exact {
                LineSpacing::Points(number)
            } else {
                LineSpacing::Percent(number)
            }));
        }
        for (now, was, label, make) in [
            (
                &self.before,
                &shown.before,
                Label::Before,
                TextFormat::SpaceBefore as fn(f32) -> TextFormat,
            ),
            (
                &self.after,
                &shown.after,
                Label::After,
                TextFormat::SpaceAfter as fn(f32) -> TextFormat,
            ),
        ] {
            if same(now, was) || now.trim().is_empty() {
                continue;
            }
            let value = parse_points(now).ok_or(Problem::Number(label))?;
            if !(0.0..=MAX_POINTS).contains(&value) {
                return Err(Problem::Range(label, 0.0, MAX_POINTS, true));
            }
            formats.push(make(value));
        }
        Ok(formats)
    }
}

fn same(now: &str, shown: &str) -> bool {
    now.trim() == shown.trim()
}

/// Open Line Spacing Options on the selected text, with its values.
fn open_spacing(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let Some(look) = tab.view.look() else {
        return;
    };
    let shown = SpacingForm::of(&look);
    ui.set_spc_kind(shown.kind);
    ui.set_spc_line(shown.line.as_str().into());
    ui.set_spc_before(shown.before.as_str().into());
    ui.set_spc_after(shown.after.as_str().into());
    ui.set_spc_problem(match shown.hint(look.space_before, look.space_after) {
        SpacingHint::Differ => strings.spacing_mixed_hint.into(),
        SpacingHint::Percent => strings.spacing_percent_hint.into(),
        SpacingHint::None => SharedString::new(),
    });
    shell.slide_spacing = Some(SpacingState { tab: id, shown });
    ui.set_spc_open(true);
}

fn typed(ui: &AppWindow) -> SpacingForm {
    SpacingForm {
        kind: ui.get_spc_kind(),
        line: ui.get_spc_line().to_string(),
        before: ui.get_spc_before().to_string(),
        after: ui.get_spc_after().to_string(),
    }
}

/// OK in the dialog: a field that was changed must be a number within the
/// limits (else the dialog stays open and says which); the changes are
/// applied to the text as one step of undo.
pub(crate) fn accept_spacing(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.slide_spacing.as_ref() else {
        ui.set_spc_open(false);
        return;
    };
    let id = state.tab;
    let formats = match typed(ui).changes(&state.shown) {
        Ok(formats) => formats,
        Err(problem) => {
            let said = dialog_forms::message(shell.language.strings(), problem);
            ui.set_spc_problem(said.into());
            return;
        }
    };
    ui.set_spc_open(false);
    shell.slide_spacing = None;
    if shell.tabs.active_id() == Some(id)
        && let Some(tab) = shell.active_slides()
    {
        // All of them one step of undo.
        if tab.view.format_all(&formats) {
            after_change(ui, shell);
        }
    }
    ui.invoke_focus_document();
}

/// Escape or Cancel in the dialog.
pub(crate) fn cancel_spacing(ui: &AppWindow, shell: &mut Shell) {
    ui.set_spc_open(false);
    shell.slide_spacing = None;
    ui.invoke_focus_document();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(kind: i32, line: &str, before: &str, after: &str) -> SpacingForm {
        SpacingForm {
            kind,
            line: line.into(),
            before: before.into(),
            after: after.into(),
        }
    }

    #[test]
    fn an_untouched_form_changes_nothing() {
        let shown = form(0, "1.5", "6", "0");
        assert_eq!(shown.changes(&shown), Ok(Vec::new()));
        // Emptied fields change nothing either.
        assert_eq!(form(0, "1.5", "", "").changes(&shown), Ok(Vec::new()));
    }

    #[test]
    fn a_typed_line_value_becomes_a_multiple_or_an_exact_height() {
        let shown = form(0, "1", "0", "0");
        assert_eq!(
            form(0, "1.5", "0", "0").changes(&shown),
            Ok(vec![TextFormat::LineSpacing(LineSpacing::Percent(1.5))])
        );
        assert_eq!(
            form(1, "24", "0", "0").changes(&shown),
            Ok(vec![TextFormat::LineSpacing(LineSpacing::Points(24.0))])
        );
        // Only the kind switched: the value is kept, read as the other kind.
        assert_eq!(
            form(1, "1", "0", "0").changes(&shown),
            Ok(vec![TextFormat::LineSpacing(LineSpacing::Points(1.0))])
        );
        // A comma for the decimals.
        assert_eq!(
            form(0, "1,15", "0", "0").changes(&shown),
            Ok(vec![TextFormat::LineSpacing(LineSpacing::Percent(1.15))])
        );
    }

    #[test]
    fn a_bad_value_names_its_field_and_limits() {
        let shown = form(0, "1", "0", "0");
        assert_eq!(
            form(0, "abc", "0", "0").changes(&shown),
            Err(Problem::Number(Label::LineValue))
        );
        assert_eq!(
            form(0, "50", "0", "0").changes(&shown),
            Err(Problem::Range(
                Label::LineValue,
                MIN_MULTIPLE,
                MAX_MULTIPLE,
                false
            ))
        );
        assert_eq!(
            form(1, "0", "0", "0").changes(&shown),
            Err(Problem::Range(
                Label::LineValue,
                MIN_EXACT,
                MAX_POINTS,
                true
            ))
        );
        assert_eq!(
            form(0, "1", "-3", "0").changes(&shown),
            Err(Problem::Range(Label::Before, 0.0, MAX_POINTS, true))
        );
        assert_eq!(
            form(0, "1", "0", "x").changes(&shown),
            Err(Problem::Number(Label::After))
        );
    }

    #[test]
    fn spaces_are_changed_one_by_one_and_a_mixed_line_needs_a_value() {
        let shown = form(-1, "", "", "");
        assert_eq!(
            form(-1, "", "6", "12").changes(&shown),
            Ok(vec![
                TextFormat::SpaceBefore(6.0),
                TextFormat::SpaceAfter(12.0)
            ])
        );
        // A kind chosen with no value where the paragraphs differ.
        assert_eq!(
            form(1, "", "", "").changes(&shown),
            Err(Problem::Number(Label::LineValue))
        );
        let points = Some(ParaSpace::Points(6.0));
        let percent = Some(ParaSpace::Percent(0.2));
        assert_eq!(shown.hint(points, points), SpacingHint::Differ);
        let one = form(0, "1", "", "");
        assert_eq!(one.hint(percent, points), SpacingHint::Percent);
        assert_eq!(one.hint(points, percent), SpacingHint::Percent);
        // One that differs wins over one that is a percentage.
        assert_eq!(one.hint(percent, None), SpacingHint::Differ);
        assert_eq!(one.hint(points, points), SpacingHint::None);
    }

    #[test]
    fn the_line_spacing_marks_follow_the_four_presets() {
        assert_eq!(spacing_index(Some(LineSpacing::Percent(1.0))), 0);
        assert_eq!(spacing_index(Some(LineSpacing::Percent(1.15))), 1);
        assert_eq!(spacing_index(Some(LineSpacing::Percent(2.0))), 3);
        assert_eq!(spacing_index(Some(LineSpacing::Percent(1.2))), -1);
        assert_eq!(spacing_index(Some(LineSpacing::Points(24.0))), -1);
        assert_eq!(spacing_index(None), -1);
    }
}
