//! Pictures of a presentation, in the window: Format → Picture (crop mode,
//! crop to a ratio, change, reset, save out, transparency, brightness,
//! contrast and recolour), pasting a picture from the system clipboard, and
//! the status bar's words while the crop mode is on.
//!
//! The work is the view's (`SlideView::begin_crop` and the picture commands
//! next to it). The items are `slide-command` codes 550 to 599:
//!
//! - 550 Crop (checked while `is_cropping`; choosing it again accepts),
//!   551 Fill, 552 Fit, 553 Reset Crop, 554 to 562 the ratios
//!   ([`RATIOS`]: 1:1, 3:2, 4:3, 16:9, 16:10, then the portrait forms 2:3,
//!   3:4, 9:16, 10:16);
//! - 563 Change Picture…, 564 Reset Picture, 565 Reset Size, 566 Save as
//!   Picture…;
//! - 567 to 572 transparency ([`TRANSPARENCY`] percent), 574 to 578
//!   brightness and 580 to 584 contrast ([`STEPS`] percent); 573, 579 and
//!   585 "More…" open the dialog for the three numbers (the field of the item
//!   has the keyboard);
//! - 586 no recolour, 587 grayscale, 588 black and white (threshold 50 %),
//!   589 to 594 a duotone of accent 1 to 6 and white.
//!
//! The items are enabled from `can_edit_picture` (the crop commands, change,
//! save), `can_reset_crop`, `can_reset_picture`, `can_reset_picture_size` and
//! `can_set_picture_look` (colours, on every selected picture), which are all
//! false while an input method composes or a show runs; the check marks are
//! the value the pictures share (none when they differ). Return and Escape
//! in crop mode reach the view through the slide's key path (`enter`,
//! `escape`). The texts of the menu are one list, `pic-labels`, set with the
//! language ([`labels`] gives its order).
//!
//! **Files dropped on the window do not arrive.** Slint 1.19's winit backend
//! forwards no `DroppedFile` or `HoveredFile` event and its `DropArea` only
//! takes drags that start inside the program, so a picture dropped on the
//! slide cannot be inserted at the pointer; Finder and the Dock hand files to
//! the program as open requests without a place, which is the Open path. The
//! view has `insert_picture_at` for the day a drop arrives. **Pasting does**
//! work: a picture the system clipboard holds as PNG or JPEG
//! (`aster_platform::clipboard::picture`, macOS only; other systems give
//! nothing) is inserted in the middle of the slide when the clipboard holds
//! no text.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use aster_platform::dialogs::{self, FileType};
use aster_shell::i18n::{Language, Strings};
use aster_shell::tabs::TabId;
use aster_slides::Recolour;
use aster_surface::slide_view::{PictureError, SlideView};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::slides_ui::{after_change, picture_size};
use super::{AppWindow, Content, Shell, deliver, files, i18n, show_dialog};

pub(crate) const FIRST: i32 = 550;
pub(crate) const LAST: i32 = 599;

const CROP: i32 = 550;
const FILL: i32 = 551;
const FIT: i32 = 552;
const RESET_CROP: i32 = 553;
const RATIO_FIRST: i32 = 554;
const CHANGE: i32 = 563;
const RESET: i32 = 564;
const RESET_SIZE: i32 = 565;
const SAVE_AS: i32 = 566;
const TRANSPARENCY_FIRST: i32 = 567;
const TRANSPARENCY_MORE: i32 = 573;
const BRIGHTNESS_FIRST: i32 = 574;
const BRIGHTNESS_MORE: i32 = 579;
const CONTRAST_FIRST: i32 = 580;
const CONTRAST_MORE: i32 = 585;
const RECOLOUR_NONE: i32 = 586;
const RECOLOUR_BW: i32 = 588;
const DUOTONE_FIRST: i32 = 589;

/// The ratios of the Crop to Ratio submenu (width, height).
pub(crate) const RATIOS: [(u32, u32); 9] = [
    (1, 1),
    (3, 2),
    (4, 3),
    (16, 9),
    (16, 10),
    (2, 3),
    (3, 4),
    (9, 16),
    (10, 16),
];

/// The transparencies of the menu, percent.
pub(crate) const TRANSPARENCY: [i32; 6] = [0, 10, 25, 50, 75, 90];

/// The brightness and contrast steps of the menu, percent.
pub(crate) const STEPS: [i32; 5] = [-40, -20, 0, 20, 40];

/// The six accent colours of Office's standard theme, which the duotone
/// presets use (reading the presentation's own theme is not done: the model
/// keeps only its first accent). Each is the dark colour of a duotone whose
/// light colour is white.
pub(crate) const ACCENTS: [[u8; 3]; 6] = [
    [0x44, 0x72, 0xC4],
    [0xED, 0x7D, 0x31],
    [0xA5, 0xA5, 0xA5],
    [0xFF, 0xC0, 0x00],
    [0x5B, 0x9B, 0xD5],
    [0x70, 0xAD, 0x47],
];

/// The black and white threshold of the menu item.
const THRESHOLD: f32 = 0.5;

/// The recolour the item `index` of the Recolour list stands for: 0 none,
/// 1 grayscale, 2 black and white, 3 to 8 the duotones.
fn recolour_of(index: usize) -> Option<Recolour> {
    Some(match index {
        0 => Recolour::None,
        1 => Recolour::Grayscale,
        2 => Recolour::BlackAndWhite(THRESHOLD),
        3..=8 => {
            let [r, g, b] = ACCENTS[index - 3];
            Recolour::Duotone([r, g, b, 0xFF], [0xFF, 0xFF, 0xFF, 0xFF])
        }
        _ => return None,
    })
}

/// The item of the Recolour list a recolour is shown as, `-1` for none (a
/// threshold or colours the menu does not list).
fn recolour_index(recolour: Recolour) -> i32 {
    match recolour {
        Recolour::None => 0,
        Recolour::Grayscale => 1,
        Recolour::BlackAndWhite(t) if (t - THRESHOLD).abs() < 0.005 => 2,
        Recolour::BlackAndWhite(_) => -1,
        Recolour::Duotone(dark, light) => (0..ACCENTS.len())
            .find(|&k| {
                let [r, g, b] = ACCENTS[k];
                dark[..3] == [r, g, b] && light[..3] == [0xFF, 0xFF, 0xFF]
            })
            .map_or(-1, |k| k as i32 + 3),
    }
}

/// The position of `value` in `list`, `-1` when it is not there or the
/// pictures have none in common.
fn index_in(list: &[i32], value: Option<f64>) -> i32 {
    value
        .and_then(|v| list.iter().position(|&x| (f64::from(x) - v).abs() < 0.5))
        .map_or(-1, |i| i as i32)
}

/// The texts of Format → Picture, in the order the menu uses them: 0 the
/// menu, 1 Crop, 2 Crop to Ratio, 3 Fill, 4 Fit, 5 Reset Crop, 6 to 14 the
/// ratios, 15 Change Picture, 16 Reset Picture, 17 Reset Size, 18 Save as
/// Picture, 19 Transparency, 20 to 25 its percents, 26 More, 27 Brightness,
/// 28 to 32 its percents, 33 Contrast, 34 to 38 its percents, 39 Recolour,
/// 40 none, 41 grayscale, 42 black and white, 43 to 48 the duotones.
pub(crate) fn labels(strings: &Strings) -> Vec<String> {
    // Transparency is a share; brightness and contrast carry a sign.
    let percent = |n: i32, signed: bool| {
        let shown = if signed && n > 0 {
            format!("+{n}")
        } else {
            n.to_string()
        };
        i18n::fill(strings.pic_percent, "n", &shown)
    };
    let mut all = vec![
        strings.pic_menu.to_owned(),
        strings.pic_crop.to_owned(),
        strings.pic_crop_ratio.to_owned(),
        strings.pic_crop_fill.to_owned(),
        strings.pic_crop_fit.to_owned(),
        strings.pic_crop_reset.to_owned(),
    ];
    all.extend(RATIOS.iter().map(|(w, h)| format!("{w}:{h}")));
    all.extend([
        strings.pic_change.to_owned(),
        strings.pic_reset.to_owned(),
        strings.pic_reset_size.to_owned(),
        strings.pic_save_as.to_owned(),
        strings.pic_transparency.to_owned(),
    ]);
    all.extend(TRANSPARENCY.iter().map(|&n| percent(n, false)));
    all.push(strings.pic_more.to_owned());
    all.push(strings.pic_brightness.to_owned());
    all.extend(STEPS.iter().map(|&n| percent(n, true)));
    all.push(strings.pic_contrast.to_owned());
    all.extend(STEPS.iter().map(|&n| percent(n, true)));
    all.extend([
        strings.pic_recolour.to_owned(),
        strings.pic_none.to_owned(),
        strings.pic_gray.to_owned(),
        strings.pic_bw.to_owned(),
    ]);
    all.extend((1..=6).map(|n| i18n::fill(strings.pic_duotone, "n", &n.to_string())));
    all
}

/// Put the texts of the menu and of the dialog into the window (called when
/// the language is set).
pub(crate) fn set_labels(ui: &AppWindow, language: Language) {
    let strings = language.strings();
    let shown: Vec<SharedString> = labels(strings).into_iter().map(Into::into).collect();
    ui.set_pic_labels(ModelRc::new(VecModel::from(shown)));
    ui.set_pic_title(strings.pic_look_title.into());
    let fields = [
        strings.pic_transparency,
        strings.pic_brightness,
        strings.pic_contrast,
    ]
    .map(|name| SharedString::from(format!("{name} (%)")));
    ui.set_pic_dialog_labels(ModelRc::new(VecModel::from(fields.to_vec())));
    ui.set_reshape_title(strings.reshape_menu.into());
}

/// Tell the menu what the picture items may do and which values are in
/// effect.
pub(crate) fn sync(ui: &AppWindow, view: &SlideView) {
    ui.set_pic_can_edit(view.can_edit_picture());
    ui.set_pic_can_look(view.can_set_picture_look());
    ui.set_pic_can_reset_crop(view.can_reset_crop());
    ui.set_pic_can_reset(view.can_reset_picture());
    ui.set_pic_can_reset_size(view.can_reset_picture_size());
    ui.set_pic_cropping(view.is_cropping());
    let looks = view.can_set_picture_look();
    let pick = |f: fn(&SlideView) -> Option<f64>| if looks { f(view) } else { None };
    ui.set_pic_trans(index_in(
        &TRANSPARENCY,
        pick(SlideView::picture_transparency),
    ));
    ui.set_pic_bright(index_in(&STEPS, pick(SlideView::picture_brightness)));
    ui.set_pic_contrast(index_in(&STEPS, pick(SlideView::picture_contrast)));
    ui.set_pic_recolour(
        looks
            .then(|| view.picture_recolour())
            .flatten()
            .map_or(-1, recolour_index),
    );
}

/// Write what the check marks of Format → Picture must show (called with the
/// other marks).
pub(crate) fn sync_marks(ui: &AppWindow) {
    let on = ui.get_viewer() == 2;
    let pick = |state: i32| if on { state } else { -1 };
    ui.set_mark_pic_crop(on && ui.get_pic_cropping());
    let t = pick(ui.get_pic_trans());
    ui.set_mark_pic_trans_0(t == 0);
    ui.set_mark_pic_trans_1(t == 1);
    ui.set_mark_pic_trans_2(t == 2);
    ui.set_mark_pic_trans_3(t == 3);
    ui.set_mark_pic_trans_4(t == 4);
    ui.set_mark_pic_trans_5(t == 5);
    let b = pick(ui.get_pic_bright());
    ui.set_mark_pic_bright_0(b == 0);
    ui.set_mark_pic_bright_1(b == 1);
    ui.set_mark_pic_bright_2(b == 2);
    ui.set_mark_pic_bright_3(b == 3);
    ui.set_mark_pic_bright_4(b == 4);
    let c = pick(ui.get_pic_contrast());
    ui.set_mark_pic_contrast_0(c == 0);
    ui.set_mark_pic_contrast_1(c == 1);
    ui.set_mark_pic_contrast_2(c == 2);
    ui.set_mark_pic_contrast_3(c == 3);
    ui.set_mark_pic_contrast_4(c == 4);
    let r = pick(ui.get_pic_recolour());
    ui.set_mark_pic_recolour_0(r == 0);
    ui.set_mark_pic_recolour_1(r == 1);
    ui.set_mark_pic_recolour_2(r == 2);
    ui.set_mark_pic_recolour_3(r == 3);
    ui.set_mark_pic_recolour_4(r == 4);
    ui.set_mark_pic_recolour_5(r == 5);
    ui.set_mark_pic_recolour_6(r == 6);
    ui.set_mark_pic_recolour_7(r == 7);
    ui.set_mark_pic_recolour_8(r == 8);
}

/// What the status bar says while the crop mode is on.
pub(crate) fn crop_notice(strings: &Strings, view: &SlideView) -> Option<String> {
    view.is_cropping()
        .then(|| strings.pic_crop_status.to_owned())
}

/// One of the items of this module. Returns whether `item` was one of them.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, item: i32) -> bool {
    if !(FIRST..=LAST).contains(&item) {
        return false;
    }
    match item {
        CHANGE => return change_picture(ui, shell),
        SAVE_AS => return save_picture(ui, shell),
        TRANSPARENCY_MORE => return open_look(ui, shell, 0),
        BRIGHTNESS_MORE => return open_look(ui, shell, 1),
        CONTRAST_MORE => return open_look(ui, shell, 2),
        _ => {}
    }
    let Some(tab) = shell.active_slides() else {
        return true;
    };
    let view = &mut tab.view;
    if view.is_composing() {
        return true;
    }
    let done = match item {
        CROP if view.is_cropping() => view.end_crop(true),
        CROP => view.begin_crop(),
        FILL => view.crop_fill(),
        FIT => view.crop_fit(),
        RESET_CROP => view.reset_crop(),
        RESET => view.reset_picture(),
        RESET_SIZE => view.reset_picture_size(),
        RATIO_FIRST..=562 => {
            let (w, h) = RATIOS[(item - RATIO_FIRST) as usize];
            view.crop_to_ratio(f64::from(w), f64::from(h))
        }
        TRANSPARENCY_FIRST..=572 => {
            let n = TRANSPARENCY[(item - TRANSPARENCY_FIRST) as usize];
            view.set_picture_transparency(f64::from(n))
        }
        BRIGHTNESS_FIRST..=578 => {
            let n = STEPS[(item - BRIGHTNESS_FIRST) as usize];
            view.set_picture_brightness(f64::from(n))
        }
        CONTRAST_FIRST..=584 => {
            let n = STEPS[(item - CONTRAST_FIRST) as usize];
            view.set_picture_contrast(f64::from(n))
        }
        RECOLOUR_NONE..=RECOLOUR_BW | DUOTONE_FIRST..=594 => {
            let index = if item >= DUOTONE_FIRST {
                (item - DUOTONE_FIRST) as usize + 3
            } else {
                (item - RECOLOUR_NONE) as usize
            };
            recolour_of(index).is_some_and(|r| view.set_picture_recolour(r))
        }
        _ => false,
    };
    if done {
        after_change(ui, shell);
    } else {
        super::writer_ui::sync_menu_marks(ui, true);
    }
    true
}

// --- Test hooks: no file chooser, save dialog or system clipboard ---

#[cfg(test)]
thread_local! {
    /// What the next file chooser answers (`Some(None)` is a cancel).
    pub(crate) static PICK_OPEN: RefCell<Option<Option<PathBuf>>> = const { RefCell::new(None) };
    /// What the next save dialog answers.
    pub(crate) static PICK_SAVE: RefCell<Option<Option<PathBuf>>> = const { RefCell::new(None) };
    /// The picture the system clipboard holds.
    pub(crate) static CLIPBOARD: RefCell<Option<aster_platform::clipboard::ClipboardPicture>> =
        const { RefCell::new(None) };
}

/// `Some(answer)` when a test answers the file chooser in the place of the
/// system (never in the program).
fn test_pick_open() -> Option<Option<PathBuf>> {
    #[cfg(test)]
    {
        Some(PICK_OPEN.with(|p| p.borrow_mut().take()).unwrap_or(None))
    }
    #[cfg(not(test))]
    {
        None
    }
}

fn test_pick_save() -> Option<Option<PathBuf>> {
    #[cfg(test)]
    {
        Some(PICK_SAVE.with(|p| p.borrow_mut().take()).unwrap_or(None))
    }
    #[cfg(not(test))]
    {
        None
    }
}

/// The picture on the system clipboard (a test's own in tests).
fn clipboard_picture() -> Option<aster_platform::clipboard::ClipboardPicture> {
    #[cfg(test)]
    {
        CLIPBOARD.with(|c| c.borrow().clone())
    }
    #[cfg(not(test))]
    {
        aster_platform::clipboard::picture()
    }
}

// --- Change Picture ---

/// The most bytes of a picture file that is read (the decoder's pixel limit
/// stops what is larger in pixels).
const MOST_BYTES: u64 = 256 * 1024 * 1024;

fn read_picture(path: &Path) -> Result<Vec<u8>, PictureError> {
    let too_big = std::fs::metadata(path).is_ok_and(|m| m.len() > MOST_BYTES);
    if too_big {
        return Err(PictureError::TooLarge);
    }
    std::fs::read(path).map_err(|_| PictureError::Broken)
}

/// Change Picture…: the chooser, then the picture of the selected shape
/// is replaced. Returns true (the item was ours).
fn change_picture(ui: &AppWindow, shell: &mut Shell) -> bool {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return true;
    };
    let Some(tab) = shell.active_slides() else {
        return true;
    };
    if !tab.view.can_edit_picture() {
        return true;
    }
    if let Some(answer) = test_pick_open() {
        if let Some(path) = answer {
            let read = read_picture(&path);
            replaced(ui, shell, id, &path, read);
        }
        return true;
    }
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let types = [FileType {
            name: strings.file_type_picture,
            extensions: &["png", "jpg", "jpeg"],
        }];
        let Some(path) = dialogs::pick_file_to_open(strings.pic_choose, &types).await else {
            return;
        };
        // A photo can be large: read on a worker thread.
        std::thread::spawn(move || {
            let read = read_picture(&path);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| replaced(ui, shell, id, &path, read)),
                );
            });
        });
    });
    true
}

/// The words for a picture that could not be used.
pub(crate) fn error_text(strings: &Strings, error: PictureError) -> &'static str {
    match error {
        PictureError::Unsupported => strings.pic_unsupported,
        PictureError::TooLarge => strings.pic_too_large,
        PictureError::NotAPicture | PictureError::Broken => strings.pic_broken,
    }
}

/// The file was read (or not): put it in the place of the picture, or say
/// why not.
fn replaced(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    path: &Path,
    read: Result<Vec<u8>, PictureError>,
) {
    let strings = shell.language.strings();
    let name = files::display_name(path);
    let result = match read {
        Ok(bytes) => match shell.contents.get_mut(&id) {
            Some(Content::Slides(tab)) => tab.view.replace_picture(Arc::from(bytes), &name),
            _ => return,
        },
        Err(error) => Err(error),
    };
    match result {
        Ok(()) => {
            if shell.tabs.active_id() == Some(id) {
                after_change(ui, shell);
            }
        }
        Err(error) => {
            let title = i18n::fill(strings.picture_failed, "name", &name);
            show_dialog(ui, shell, 2, title, error_text(strings, error).to_owned());
        }
    }
    ui.invoke_focus_document();
}

// --- Save as Picture ---

/// The file types a save dialog offers for a picture's own extension.
fn save_types(extension: &str, name: &'static str) -> [FileType; 1] {
    let extensions: &'static [&'static str] = match extension {
        "png" => &["png"],
        "jpg" => &["jpg", "jpeg"],
        "gif" => &["gif"],
        "bmp" => &["bmp"],
        "tif" => &["tif", "tiff"],
        "emf" => &["emf"],
        "wmf" => &["wmf"],
        "svg" => &["svg"],
        _ => &["bin"],
    };
    [FileType { name, extensions }]
}

/// Save as Picture…: the original bytes of the one selected picture, with
/// its own extension, in a file the user names; written atomically.
fn save_picture(ui: &AppWindow, shell: &mut Shell) -> bool {
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return true;
    };
    if !tab.view.can_edit_picture() {
        return true;
    }
    let Some(picture) = tab.view.picture_bytes() else {
        return true;
    };
    let extension = picture.extension;
    let bytes = picture.bytes;
    let suggested = PathBuf::from(format!("{}.{extension}", strings.shape_picture));
    if let Some(answer) = test_pick_save() {
        if let Some(path) = answer {
            let result = write_out(&path, extension, &bytes);
            saved_out(ui, shell, &path, result);
        }
        return true;
    }
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let types = save_types(extension, strings.file_type_picture);
        let Some(path) =
            dialogs::pick_file_to_save(strings.pic_save_dialog, &suggested, &types).await
        else {
            return;
        };
        std::thread::spawn(move || {
            let result = write_out(&path, extension, &bytes);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| saved_out(ui, shell, &path, result)),
                );
            });
        });
    });
    true
}

/// Write the picture to `path`, which gets the picture's extension when it
/// has none. The path written to comes back.
fn write_out(path: &Path, extension: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let target = if path.extension().is_none() {
        path.with_extension(extension)
    } else {
        path.to_path_buf()
    };
    aster_storage::write_atomically(&target, bytes)
        .map(|()| target)
        .map_err(|error| error.to_string())
}

fn saved_out(ui: &AppWindow, shell: &mut Shell, path: &Path, result: Result<PathBuf, String>) {
    let strings = shell.language.strings();
    if let Err(why) = result {
        let title = i18n::fill(strings.save_failed, "name", &files::display_name(path));
        show_dialog(ui, shell, 2, title, why);
    }
}

// --- The dialog for the three numbers ---

/// What the dialog was opened for.
#[derive(Clone, Copy, Debug)]
struct LookState {
    tab: TabId,
}

thread_local! {
    static LOOK: RefCell<Option<LookState>> = const { RefCell::new(None) };
}

/// Whether the dialog for the numbers is open.
pub(crate) fn look_open(ui: &AppWindow) -> bool {
    ui.get_pic_open()
}

/// A percent as the dialog shows it: whole when it is, else one decimal.
fn percent_text(value: f64) -> String {
    if (value - value.round()).abs() < 0.05 {
        format!("{:.0}", value.round())
    } else {
        format!("{value:.1}")
    }
}

/// More…: open the dialog with the numbers the pictures have (a field is
/// empty where they differ), the keyboard in field `focus`.
fn open_look(ui: &AppWindow, shell: &mut Shell, focus: i32) -> bool {
    let Some(id) = shell.tabs.active_id() else {
        return true;
    };
    let Some(tab) = shell.active_slides() else {
        return true;
    };
    if !tab.view.can_set_picture_look() {
        return true;
    }
    let text = |v: Option<f64>| v.map(percent_text).unwrap_or_default();
    ui.set_pic_trans_text(text(tab.view.picture_transparency()).into());
    ui.set_pic_bright_text(text(tab.view.picture_brightness()).into());
    ui.set_pic_contrast_text(text(tab.view.picture_contrast()).into());
    ui.set_pic_problem(SharedString::new());
    ui.set_pic_focus(focus.clamp(0, 2));
    LOOK.with(|l| *l.borrow_mut() = Some(LookState { tab: id }));
    ui.set_pic_open(true);
    true
}

/// A number typed in the dialog in percent; a comma may be the decimal
/// mark. `None` for what is no number.
fn parse_percent(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    value.is_finite().then_some(value)
}

/// What the three fields say: each a value in its range, or nothing for an
/// empty field, or the number (from 0) of the field that is wrong.
fn read_fields(texts: [&str; 3]) -> Result<[Option<f64>; 3], usize> {
    let ranges = [(0.0, 100.0), (-100.0, 100.0), (-100.0, 100.0)];
    let mut values = [None; 3];
    for (i, text) in texts.iter().enumerate() {
        if text.trim().is_empty() {
            continue;
        }
        let value = parse_percent(text).ok_or(i)?;
        let (low, high) = ranges[i];
        if value < low || value > high {
            return Err(i);
        }
        values[i] = Some(value);
    }
    Ok(values)
}

/// OK in the dialog: a wrong number is said and the dialog stays; else it
/// closes and the numbers are set in one step of undo.
pub(crate) fn accept_look(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = LOOK.with(|l| *l.borrow()) else {
        ui.set_pic_open(false);
        return;
    };
    let strings = shell.language.strings();
    let (t, b, c) = (
        ui.get_pic_trans_text(),
        ui.get_pic_bright_text(),
        ui.get_pic_contrast_text(),
    );
    let values = match read_fields([t.as_str(), b.as_str(), c.as_str()]) {
        Ok(values) => values,
        Err(i) => {
            let (name, min, max) = match i {
                0 => (strings.pic_transparency, "0", "100"),
                1 => (strings.pic_brightness, "-100", "100"),
                _ => (strings.pic_contrast, "-100", "100"),
            };
            let said = i18n::fill(strings.pic_look_err, "name", name);
            let said = i18n::fill(&said, "min", min);
            ui.set_pic_problem(i18n::fill(&said, "max", max).into());
            return;
        }
    };
    ui.set_pic_open(false);
    LOOK.with(|l| *l.borrow_mut() = None);
    if shell.tabs.active_id() == Some(state.tab)
        && let Some(tab) = shell.active_slides()
        && tab.view.set_picture_looks(values[0], values[1], values[2])
    {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Escape or Cancel in the dialog.
pub(crate) fn cancel_look(ui: &AppWindow, shell: &mut Shell) {
    let _ = shell;
    ui.set_pic_open(false);
    LOOK.with(|l| *l.borrow_mut() = None);
    ui.invoke_focus_document();
}

// --- Paste ---

/// Paste where the system clipboard holds no text of ours and no text at
/// all but a picture: the picture goes in the middle of the slide. `None`
/// when this is not such a paste (the caller goes on), else whether the
/// presentation changed.
pub(crate) fn paste_picture(ui: &AppWindow, shell: &mut Shell, text: &str) -> Option<bool> {
    if !text.is_empty() {
        return None;
    }
    let strings = shell.language.strings();
    let tab = shell.active_slides()?;
    if tab.view.strip_has_focus() || tab.view.is_composing() || tab.view.count() == 0 {
        return None;
    }
    let picture = clipboard_picture()?;
    let size = picture_size(&picture.bytes);
    let tab = shell.active_slides()?;
    let Some(size) = size else {
        let title = i18n::fill(strings.picture_failed, "name", strings.shape_picture);
        show_dialog(ui, shell, 2, title, strings.pic_broken.to_owned());
        return Some(false);
    };
    let done = tab.view.insert_picture(Arc::from(picture.bytes), size);
    if done {
        after_change(ui, shell);
    }
    Some(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_labels_cover_the_menu_in_every_language() {
        for language in Language::ALL {
            let all = labels(language.strings());
            assert_eq!(all.len(), 49, "{language:?}");
            assert!(all.iter().all(|l| !l.is_empty() && !l.contains('{')));
            assert_eq!(all[6], "1:1");
            assert_eq!(all[14], "10:16");
            assert!(all[48].contains('6'));
        }
    }

    #[test]
    fn recolour_items_and_their_marks_agree() {
        for index in 0..9 {
            let recolour = recolour_of(index).unwrap();
            assert_eq!(recolour_index(recolour), index as i32);
        }
        assert!(recolour_of(9).is_none());
        assert_eq!(recolour_index(Recolour::BlackAndWhite(0.3)), -1);
        assert_eq!(
            recolour_index(Recolour::Duotone([1, 2, 3, 255], [255, 255, 255, 255])),
            -1
        );
    }

    #[test]
    fn a_value_in_a_list_is_found_within_a_half_percent() {
        assert_eq!(index_in(&STEPS, Some(-40.0)), 0);
        assert_eq!(index_in(&STEPS, Some(20.000001)), 3);
        assert_eq!(index_in(&STEPS, Some(5.0)), -1);
        assert_eq!(index_in(&STEPS, None), -1);
    }

    #[test]
    fn the_fields_are_read_in_their_ranges() {
        assert_eq!(read_fields(["", "", ""]), Ok([None; 3]));
        assert_eq!(
            read_fields(["12,5", "-100", " 7 "]),
            Ok([Some(12.5), Some(-100.0), Some(7.0)])
        );
        assert_eq!(read_fields(["101", "", ""]), Err(0));
        assert_eq!(read_fields(["", "-101", ""]), Err(1));
        assert_eq!(read_fields(["", "", "x"]), Err(2));
        assert_eq!(read_fields(["-1", "", ""]), Err(0));
        assert_eq!(read_fields(["NaN", "", ""]), Err(0));
    }

    #[test]
    fn percents_are_shown_whole_or_with_one_decimal() {
        assert_eq!(percent_text(20.0), "20");
        assert_eq!(percent_text(-40.000001), "-40");
        assert_eq!(percent_text(12.5), "12.5");
    }
}
