//! The characters of a presentation in the window: the typefaces (every
//! installed family, on the toolbar's list and in the More Fonts… dialog),
//! the character formats of the Format menu (double strikethrough, kinds of
//! underline, small and all capitals, character spacing, highlight, change
//! of case, clear formatting) and Copy and Paste Formatting.
//!
//! The work is the view's (`SlideView::set_strike`, `set_underline_kind`,
//! `set_char_spacing`, `set_highlight`, `set_caps`, `change_case`,
//! `clear_formatting`, `copy_look`, `paste_look` and `char_state`). The check
//! marks of the menu are written from `char_state` after every command.
//!
//! The Format menu's codes (`format` in `app.slint`): 201 to 206 the kinds of
//! underline (single, double, thick, dotted, dashed, wavy; the checked one
//! switches it off), 208 double strikethrough, 209 small capitals, 210 all
//! capitals, 211 to 215 character spacing (very tight, tight, normal, loose,
//! very loose), 216 the Character Spacing dialog, 225 to 232 the highlight
//! colours, 233 no highlight, 240 to 244 change case (upper, lower, title,
//! sentence, toggle), 245 clear formatting, 246 copy and 247 paste
//! formatting, 253 the More Fonts… dialog.
//!
//! The installed families are listed once on a worker thread
//! (`aster_text::installed_families`, which reads a file for every family):
//! until the list is there the font lists show the short list. A family is
//! shown by the name its font gives for the interface language, and stored
//! under the name the system has it (the one the shaper is asked for).
//!
//! The look that Copy Formatting takes is kept here, not on the system
//! clipboard: it belongs to the window (as the clip of shapes does) and any
//! presentation tab can take it.
//!
//! Nothing here acts while an input method composes: the items are disabled
//! and the commands return.

use std::cell::RefCell;
use std::sync::Arc;

use aster_shell::office::SlidesTab;
use aster_shell::toolbar::FONT_FAMILIES;
use aster_slides::format::Look;
use aster_slides::{Caps, CaseChange, UnderlineKind};
use aster_surface::slide_view::{SlideView, Strike, TextFormat};
use aster_text::FamilyInfo;
use slint::ComponentHandle;

use super::slides_form::{self, Form, Open, Row};
use super::slides_ui::after_change;
use super::{AppWindow, Shell, SlideMenu};

/// The most families the More Fonts… list shows at once (type to narrow it).
const MOST_LISTED: usize = 400;

/// The character spacings of the Character Spacing submenu, points: very
/// tight, tight, normal, loose, very loose (PowerPoint's values).
pub(crate) const SPACINGS: [f32; 5] = [-3.0, -1.5, 0.0, 3.0, 6.0];

/// The most character spacing the dialog takes, points.
const MAX_SPACING: f32 = 1584.0;

/// The highlight colours of the menu.
pub(crate) const HIGHLIGHTS: [[u8; 4]; 8] = [
    [0xFF, 0xFF, 0x00, 0xFF],
    [0x92, 0xD0, 0x50, 0xFF],
    [0xDD, 0xEB, 0xF7, 0xFF],
    [0xFC, 0xE4, 0xD6, 0xFF],
    [0xFF, 0xC0, 0x00, 0xFF],
    [0xFF, 0x00, 0x00, 0xFF],
    [0x70, 0x30, 0xA0, 0xFF],
    [0xD9, 0xD9, 0xD9, 0xFF],
];

const UNDERLINES: [UnderlineKind; 6] = [
    UnderlineKind::Single,
    UnderlineKind::Double,
    UnderlineKind::Thick,
    UnderlineKind::Dotted,
    UnderlineKind::Dashed,
    UnderlineKind::Wavy,
];

const CASES: [CaseChange; 5] = [
    CaseChange::Upper,
    CaseChange::Lower,
    CaseChange::Title,
    CaseChange::Sentence,
    CaseChange::Toggle,
];

thread_local! {
    /// The installed families, once they are listed.
    static INSTALLED: RefCell<Option<Arc<Vec<FamilyInfo>>>> = const { RefCell::new(None) };
    /// The look Copy Formatting took.
    static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
}

// --- The installed fonts ---

/// List the installed families on a worker thread and tell the toolbar when
/// they are there (called once when the application starts).
pub(crate) fn start_font_scan(ui: &AppWindow) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let list = aster_text::installed_families().to_vec();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            super::deliver(
                ui,
                Box::new(move |ui, shell| {
                    set_installed(list);
                    super::refresh_toolbar(ui, shell);
                }),
            );
        });
    });
}

/// Use `list` as the installed families (the scan's result; tests give a
/// fixed one so that the machine's fonts do not matter).
pub(crate) fn set_installed(list: Vec<FamilyInfo>) {
    INSTALLED.with(|installed| *installed.borrow_mut() = Some(Arc::new(list)));
}

fn installed() -> Option<Arc<Vec<FamilyInfo>>> {
    INSTALLED.with(|installed| installed.borrow().clone())
}

/// The tag a font file names its translated names by, for an interface
/// language (fonts say `zh-CN` and `zh-TW`, the interface `zh-Hans` and
/// `zh-Hant`).
fn font_tag(language: &str) -> &str {
    match language {
        "zh-Hans" => "zh-CN",
        "zh-Hant" => "zh-TW",
        other => other,
    }
}

/// A typeface to list: the name to store, the name to show, and the lower
/// case text a search looks in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FontEntry {
    pub stored: String,
    pub shown: String,
    keys: String,
}

/// The typefaces to choose from: those the presentation uses first (and the
/// one at the caret, when it is not among them), then every installed family
/// (the short list of common families while the installed ones are not
/// there yet). `language` is a tag such as `zh-Hans`.
pub(crate) fn font_entries(view: &SlideView, language: &str) -> Vec<FontEntry> {
    let language = font_tag(language);
    let installed = installed();
    let find = |name: &str| {
        installed
            .as_ref()
            .and_then(|list| list.iter().find(|f| f.name.eq_ignore_ascii_case(name)))
    };
    let entry = |name: &str| {
        let info = find(name);
        let shown = info.map_or(name, |f| f.display_name(language)).to_owned();
        let mut keys = format!("{name} {shown}");
        if let Some(info) = info {
            for (_, other) in &info.localized {
                keys.push(' ');
                keys.push_str(other);
            }
        }
        FontEntry {
            stored: name.to_owned(),
            shown,
            keys: keys.to_lowercase(),
        }
    };
    let mut list: Vec<FontEntry> = Vec::new();
    let mut add = |name: &str| {
        if !name.trim().is_empty() && !list.iter().any(|f| f.stored.eq_ignore_ascii_case(name)) {
            list.push(entry(name));
        }
    };
    for name in view.presentation().used_fonts() {
        add(&name);
    }
    if let Some(name) = view.look().and_then(|look| look.font) {
        add(&name);
    }
    match &installed {
        Some(all) => {
            for info in all.iter() {
                add(&info.name);
            }
        }
        None => {
            for name in FONT_FAMILIES {
                add(name);
            }
        }
    }
    list
}

/// The names the toolbar's font list shows.
pub(crate) fn shown_names(view: &SlideView, language: &str) -> Vec<String> {
    font_entries(view, language)
        .into_iter()
        .map(|entry| entry.shown)
        .collect()
}

/// The name the font field of the toolbar shows for a stored name.
pub(crate) fn shown_name(stored: &str, language: &str) -> String {
    let language = font_tag(language);
    installed()
        .and_then(|list| {
            list.iter()
                .find(|f| f.name.eq_ignore_ascii_case(stored))
                .map(|f| f.display_name(language).to_owned())
        })
        .unwrap_or_else(|| stored.to_owned())
}

// --- The menu ---

/// Tell the menu what the items of this module may do and write the check
/// marks.
pub(crate) fn sync(ui: &AppWindow, tab: &SlidesTab) {
    let view = &tab.view;
    let idle = !view.is_composing();
    let menu = ui.global::<SlideMenu>();
    menu.set_can_char(idle && view.can_format_text());
    menu.set_can_fonts(idle && view.can_format_text());
    menu.set_can_copy_look(idle && view.can_copy_look());
    menu.set_can_paste_look(
        idle && LOOK.with(|look| look.borrow().is_some()) && view.can_paste_look(),
    );
    let state = if idle { view.char_state() } else { None };
    let strike = state.as_ref().and_then(|s| s.strike);
    let kind = state.as_ref().and_then(|s| s.underline).flatten();
    let caps = state.as_ref().and_then(|s| s.caps);
    let spacing = state.as_ref().and_then(|s| s.spacing);
    let highlight = state.as_ref().and_then(|s| s.highlight);
    menu.set_mk_strike_dbl(strike == Some(Strike::Double));
    menu.set_mk_small_caps(caps == Some(Caps::Small));
    menu.set_mk_all_caps(caps == Some(Caps::All));
    let ul = |k: UnderlineKind| kind == Some(k);
    menu.set_mk_ul_0(ul(UnderlineKind::Single));
    menu.set_mk_ul_1(ul(UnderlineKind::Double));
    menu.set_mk_ul_2(ul(UnderlineKind::Thick));
    menu.set_mk_ul_3(ul(UnderlineKind::Dotted));
    menu.set_mk_ul_4(ul(UnderlineKind::Dashed));
    menu.set_mk_ul_5(ul(UnderlineKind::Wavy));
    let sp = |i: usize| spacing.is_some_and(|s| (s - SPACINGS[i]).abs() < 0.01);
    menu.set_mk_sp_0(sp(0));
    menu.set_mk_sp_1(sp(1));
    menu.set_mk_sp_2(sp(2));
    menu.set_mk_sp_3(sp(3));
    menu.set_mk_sp_4(sp(4));
    let hl = |i: usize| {
        highlight
            .flatten()
            .is_some_and(|c| c[..3] == HIGHLIGHTS[i][..3])
    };
    menu.set_mk_hl_0(hl(0));
    menu.set_mk_hl_1(hl(1));
    menu.set_mk_hl_2(hl(2));
    menu.set_mk_hl_3(hl(3));
    menu.set_mk_hl_4(hl(4));
    menu.set_mk_hl_5(hl(5));
    menu.set_mk_hl_6(hl(6));
    menu.set_mk_hl_7(hl(7));
    menu.set_mk_hl_none(highlight == Some(None));
}

/// The Format menu's codes (see the module documentation).
pub(crate) fn format(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let state = tab.view.char_state();
    let view = &mut tab.view;
    let done = match code {
        201..=206 => {
            let kind = UNDERLINES[(code - 201) as usize];
            let on = state.and_then(|s| s.underline) == Some(Some(kind));
            view.set_underline_kind((!on).then_some(kind))
        }
        208 => {
            let on = state.and_then(|s| s.strike) == Some(Strike::Double);
            view.set_strike(if on { Strike::None } else { Strike::Double })
        }
        209 | 210 => {
            let wanted = if code == 209 { Caps::Small } else { Caps::All };
            let on = state.and_then(|s| s.caps) == Some(wanted);
            view.set_caps(if on { Caps::None } else { wanted })
        }
        211..=215 => view.set_char_spacing(SPACINGS[(code - 211) as usize]),
        216 => {
            open_spacing(ui, shell);
            return;
        }
        225..=232 => view.set_highlight(Some(HIGHLIGHTS[(code - 225) as usize])),
        233 => view.set_highlight(None),
        240..=244 => view.change_case(CASES[(code - 240) as usize]),
        245 => view.clear_formatting(),
        246 => {
            copy_look(ui, shell);
            return;
        }
        247 => paste_look(shell),
        253 => {
            open_fonts(ui, shell);
            return;
        }
        _ => false,
    };
    if done {
        after_change(ui, shell);
    } else if let Some(tab) = shell.active_slides() {
        // A command that changed nothing leaves the menu's own mark wrong.
        sync(ui, tab);
    }
    ui.invoke_focus_document();
}

// --- Copy and paste formatting ---

/// Keep the look at the selection.
fn copy_look(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if let Some(look) = tab.view.copy_look() {
        LOOK.with(|kept| *kept.borrow_mut() = Some(look));
        super::refresh_chrome(ui, shell);
    }
    ui.invoke_focus_document();
}

fn paste_look(shell: &mut Shell) -> bool {
    let Some(look) = LOOK.with(|look| look.borrow().clone()) else {
        return false;
    };
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    tab.view.paste_look(&look)
}

// --- Character Spacing ---

fn open_spacing(ui: &AppWindow, shell: &mut Shell) {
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
    let Some(state) = tab.view.char_state() else {
        return;
    };
    let text = state
        .spacing
        .map(aster_shell::page_form::points_text)
        .unwrap_or_default();
    let rows = vec![
        Row::field(
            format!("{} ({})", strings.font_spacing, strings.unit_word),
            text,
        ),
        Row::note(strings.text_mixed_hint),
    ];
    let rows = if state.spacing.is_some() {
        rows[..1].to_vec()
    } else {
        rows
    };
    let open = Open::new(id, Form::Spacing, rows);
    slides_form::show(ui, shell, strings.font_spacing, open);
}

pub(crate) fn apply_spacing(shell: &mut Shell, open: &Open) -> Result<bool, String> {
    let strings = shell.language.strings();
    if !open.changed(0) {
        return Ok(false);
    }
    let text = open.rows[0].text.trim();
    // A field emptied changes nothing.
    if text.is_empty() {
        return Ok(false);
    }
    let Some(points) = aster_shell::page_form::parse_points(text) else {
        return Err(slides_form::number_error(strings, strings.font_spacing));
    };
    if !(-MAX_SPACING..=MAX_SPACING).contains(&points) {
        return Err(slides_form::range_error(
            strings,
            strings.font_spacing,
            -MAX_SPACING,
            MAX_SPACING,
            strings.unit_word,
        ));
    }
    let Some(tab) = shell.active_slides() else {
        return Ok(false);
    };
    Ok(tab.view.set_char_spacing(points))
}

// --- More Fonts ---

fn open_fonts(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let language = shell.language.tag();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() || !tab.view.can_format_text() {
        return;
    }
    let entries = font_entries(&tab.view, language);
    let current = tab.view.look().and_then(|look| look.font);
    let selected = current
        .and_then(|name| {
            entries
                .iter()
                .position(|e| e.stored.eq_ignore_ascii_case(&name))
        })
        .map_or(-1, |i| i as i32);
    let shown: Vec<String> = entries
        .iter()
        .take(MOST_LISTED)
        .map(|e| e.shown.clone())
        .collect();
    let rows = vec![
        Row::field(strings.sx_fonts_search, ""),
        Row::list(strings.sx_fonts_title, shown, selected),
        Row::note(""),
    ];
    let mut open = Open::new(id, Form::Fonts, rows);
    open.names = entries
        .into_iter()
        .take(MOST_LISTED)
        .map(|e| e.stored)
        .collect();
    slides_form::show(ui, shell, strings.sx_fonts_title, open);
}

/// The search of the More Fonts… dialog was typed into: list the families
/// that match (their names in any language it has), keeping the choice when
/// it is still listed.
pub(crate) fn fonts_filter(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let language = shell.language.tag();
    let query = match shell.slide_form.as_ref() {
        Some(open) if open.form == Form::Fonts => open.rows[0].text.trim().to_lowercase(),
        _ => return,
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let entries = font_entries(&tab.view, language);
    let matching: Vec<FontEntry> = entries
        .into_iter()
        .filter(|e| query.is_empty() || e.keys.contains(&query))
        .take(MOST_LISTED)
        .collect();
    let Some(open) = shell.slide_form.as_mut() else {
        return;
    };
    let chosen = open
        .rows
        .get(1)
        .and_then(|row| usize::try_from(row.selected).ok())
        .and_then(|i| open.names.get(i).cloned());
    open.names = matching.iter().map(|e| e.stored.clone()).collect();
    if let Some(list) = open.rows.get_mut(1) {
        list.options = matching.iter().map(|e| e.shown.clone()).collect();
        list.selected = chosen
            .and_then(|name| open.names.iter().position(|n| *n == name))
            .map_or(-1, |i| i as i32);
    }
    if let Some(note) = open.rows.get_mut(2) {
        note.label = if matching.is_empty() {
            strings.sx_fonts_none.to_owned()
        } else {
            String::new()
        };
    }
    slides_form::push(ui, open, 1);
    slides_form::push(ui, open, 2);
}

pub(crate) fn apply_fonts(shell: &mut Shell, open: &Open) -> Result<bool, String> {
    let strings = shell.language.strings();
    let name = usize::try_from(open.rows[1].selected)
        .ok()
        .and_then(|i| open.names.get(i))
        .cloned()
        .ok_or_else(|| strings.sx_err_pick.to_owned())?;
    let Some(tab) = shell.active_slides() else {
        return Ok(false);
    };
    Ok(tab.view.format(TextFormat::Font(name)))
}

/// A choice of the toolbar's font list (a name of [`font_entries`]).
pub(crate) fn choose_font(shell: &mut Shell, index: usize) -> bool {
    let language = shell.language.tag();
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    if tab.view.is_composing() {
        return false;
    }
    match font_entries(&tab.view, language).into_iter().nth(index) {
        Some(entry) => tab.view.format(TextFormat::Font(entry.stored)),
        None => false,
    }
}
