//! UI tests of the picture side of a presentation in the window: Format →
//! Picture (crop mode with Return, Escape and the pointer, crop to a ratio,
//! change, reset, save out, the colours with their check marks and the
//! dialog for the three numbers), a picture pasted from the clipboard, and
//! that nothing runs while an input method composes. Every command is driven
//! through the window's callbacks and the presentation, the menu state and
//! the status bar are checked. The file chooser, the save dialog and the
//! clipboard are replaced by the test hooks of `slides_picture`.

use super::*;
use crate::slides_picture::{CLIPBOARD, PICK_OPEN, PICK_SAVE};
use aster_platform::clipboard::ClipboardPicture;
use aster_slides::{Recolour, Shape};
use std::sync::Arc;

fn slide_item(ui: &AppWindow, item: i32) {
    ui.invoke_slide_command(item);
    ui.invoke_menu_marks();
}

fn strings(app: &App) -> &'static i18n::Strings {
    app.shell.borrow().language.strings()
}

fn refresh(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

fn notice(ui: &AppWindow) -> String {
    ui.get_status_notice().to_string()
}

fn shapes(app: &App) -> Vec<Shape> {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .shapes
            .clone()
    })
}

/// A PNG of one colour, written by hand (stored deflate blocks).
fn png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc32(&body).to_be_bytes());
    }
    let mut row = vec![0u8];
    for _ in 0..width {
        row.extend(rgb);
    }
    let raw = row.repeat(height as usize);
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend((block.len() as u16).to_le_bytes());
        z.extend((!(block.len() as u16)).to_le_bytes());
        z.extend(*block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A presentation with one picture of 200 by 100 pixels, selected.
fn picture_app() -> App {
    let app = slides_app();
    add_picture(&app, 200, 100, [200, 30, 30]);
    app
}

/// Put a picture on the slide, selected; its index.
fn add_picture(app: &App, w: u32, h: u32, rgb: [u8; 3]) -> usize {
    let bytes = png(w, h, rgb);
    assert!(with_slides(app, |tab| tab
        .view
        .insert_picture(Arc::from(bytes), (w, h))));
    refresh(app);
    shapes(app).len() - 1
}

fn picture_of(app: &App, index: usize) -> aster_slides::Picture {
    shapes(app)[index].picture.clone().expect("a picture")
}

/// A window point from a point of the view in physical pixels.
fn at_px(app: &App, (x, y): (f64, f64)) -> (f32, f32) {
    let ui = &app.ui;
    present(ui, &mut app.shell.borrow_mut());
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .expect("the document pane");
    let origin = pane.absolute_position();
    let scale = ui.window().scale_factor();
    (origin.x + x as f32 / scale, origin.y + y as f32 / scale)
}

fn depth(app: &App) -> usize {
    with_slides(app, |tab| tab.view.depth())
}

fn middle_of(app: &App, index: usize) -> (f32, f32) {
    let frame = shapes(app)[index].frame;
    on_slide(app, frame.x + frame.width / 2, frame.y + frame.height / 2)
}

// --- Crop mode ---

#[test]
fn crop_is_a_checked_item_that_return_accepts_and_escape_gives_up() {
    let app = picture_app();
    let ui = &app.ui;
    let words = strings(&app);
    let index = shapes(&app).len() - 1;
    // Selected with a click, so that the slide has the keyboard.
    click_at(ui, middle_of(&app, index));
    assert!(ui.get_pic_can_edit());
    assert!(!ui.get_mark_pic_crop() && !ui.get_pic_cropping());
    slide_item(ui, 550);
    assert!(with_slides(&app, |tab| tab.view.is_cropping()));
    assert!(ui.get_mark_pic_crop());
    assert_eq!(notice(ui), words.pic_crop_status);
    // Choosing the item again accepts.
    slide_item(ui, 550);
    assert!(!with_slides(&app, |tab| tab.view.is_cropping()));
    assert!(!ui.get_mark_pic_crop());
    assert_eq!(notice(ui), "");
    // Return accepts a crop made in the mode: one step of undo.
    let steps = depth(&app);
    slide_item(ui, 550);
    let handles = with_slides(&app, |tab| tab.view.crop_handles());
    let right = handles
        .iter()
        .find(|h| h.cursor == aster_surface::slide_view::Cursor::CropX && h.x > handles[0].x)
        .expect("a side handle");
    let from = at_px(&app, (right.x, right.y));
    let to = (from.0 - 40.0, from.1);
    drag(ui, &[from, to]);
    let cut = with_slides(&app, |tab| tab.view.picture_crop()).expect("a crop");
    assert!(cut[2] > 0.05, "{cut:?}");
    key(ui, Key::Return);
    assert!(!with_slides(&app, |tab| tab.view.is_cropping()));
    assert_eq!(notice(ui), "");
    assert_eq!(depth(&app), steps + 1);
    assert!(ui.get_pic_can_reset_crop());
    // Escape gives up: the picture is as it was, no step.
    let kept = picture_of(&app, index).crop;
    slide_item(ui, 550);
    let handles = with_slides(&app, |tab| tab.view.crop_handles());
    let top = handles
        .iter()
        .find(|h| h.cursor == aster_surface::slide_view::Cursor::CropY)
        .expect("a top or bottom handle");
    let from = at_px(&app, (top.x, top.y));
    drag(ui, &[from, (from.0, from.1 + 12.0)]);
    assert_ne!(picture_of(&app, index).crop, kept);
    key(ui, Key::Escape);
    assert!(!with_slides(&app, |tab| tab.view.is_cropping()));
    assert_eq!(picture_of(&app, index).crop, kept);
    assert_eq!(depth(&app), steps + 1);
    assert_eq!(notice(ui), "");
    // One undo takes the whole crop back.
    ui.invoke_edit_undo();
    assert_eq!(picture_of(&app, index).crop, [0.0; 4]);
}

#[test]
fn dragging_inside_crop_mode_moves_the_picture_and_a_press_outside_accepts() {
    let app = picture_app();
    let ui = &app.ui;
    let index = shapes(&app).len() - 1;
    // Crop by command first, so that there is something to move.
    slide_item(ui, 554 + 3);
    let crop = picture_of(&app, index).crop;
    assert_ne!(crop, [0.0; 4]);
    click_at(ui, middle_of(&app, index));
    slide_item(ui, 550);
    let frame = shapes(&app)[index].frame;
    let inside = middle_of(&app, index);
    let steps = depth(&app);
    drag(ui, &[inside, (inside.0 + 3.0, inside.1 + 3.0)]);
    // The frame stays, the part of the picture it shows moves.
    assert_eq!(shapes(&app)[index].frame, frame);
    assert_ne!(picture_of(&app, index).crop, crop);
    // A press outside the picture accepts and selects what is there.
    let outside = on_slide(&app, 100_000, 6_700_000);
    click_at(ui, outside);
    assert!(!with_slides(&app, |tab| tab.view.is_cropping()));
    assert!(depth(&app) <= steps + 1);
}

#[test]
fn shift_on_a_corner_of_the_crop_frame_keeps_its_ratio() {
    let app = picture_app();
    let ui = &app.ui;
    let index = shapes(&app).len() - 1;
    click_at(ui, middle_of(&app, index));
    slide_item(ui, 550);
    let corner = with_slides(&app, |tab| tab.view.crop_handles())
        .into_iter()
        .find(|h| h.kind == aster_surface::slide_view::CropHandleKind::BottomRight)
        .expect("the bottom right handle");
    let from = at_px(&app, (corner.x, corner.y));
    let frame = shapes(&app)[index].frame;
    let shift = slint::SharedString::from(Key::Shift);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: shift.clone(),
    });
    drag(
        ui,
        &[
            from,
            (from.0 - 30.0, from.1 - 5.0),
            (from.0 - 60.0, from.1 - 10.0),
        ],
    );
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: shift });
    let now = shapes(&app)[index].frame;
    assert!(now.width < frame.width, "{now:?} {frame:?}");
    let (before, after) = (
        frame.width as f64 / frame.height as f64,
        now.width as f64 / now.height as f64,
    );
    assert!((before - after).abs() < 0.02, "{before} {after}");
    key(ui, Key::Escape);
}

#[test]
fn another_command_ends_crop_mode_and_keeps_the_crop() {
    let app = picture_app();
    let ui = &app.ui;
    let index = shapes(&app).len() - 1;
    slide_item(ui, 550);
    // Transparency 50 % (item 570) is a command of its own.
    slide_item(ui, 570);
    assert!(!with_slides(&app, |tab| tab.view.is_cropping()));
    assert_eq!(picture_of(&app, index).look.transparency, 0.5);
    assert!(!ui.get_mark_pic_crop());
    // Undo during the mode keeps the crop first, then undoes.
    slide_item(ui, 550);
    let steps = depth(&app);
    ui.invoke_edit_undo();
    assert!(!with_slides(&app, |tab| tab.view.is_cropping()));
    assert!(depth(&app) <= steps);
}

// --- Crop commands ---

#[test]
fn the_ratio_items_fill_fit_and_reset_crop_are_one_step_each() {
    let app = picture_app();
    let ui = &app.ui;
    let index = shapes(&app).len() - 1;
    assert!(ui.get_pic_can_edit() && !ui.get_pic_can_reset_crop());
    let steps = depth(&app);
    // 16:9 is the fourth ratio: item 557.
    slide_item(ui, 557);
    let frame = shapes(&app)[index].frame;
    let ratio = frame.width as f64 / frame.height as f64;
    assert!((ratio - 16.0 / 9.0).abs() < 0.05, "{ratio}");
    assert_eq!(depth(&app), steps + 1);
    assert!(ui.get_pic_can_reset_crop());
    slide_item(ui, 553);
    assert_eq!(picture_of(&app, index).crop, [0.0; 4]);
    assert!(!ui.get_pic_can_reset_crop());
    assert_eq!(depth(&app), steps + 2);
    // Portrait 9:16 (item 561), then undo twice.
    slide_item(ui, 561);
    let frame = shapes(&app)[index].frame;
    assert!(frame.height > frame.width);
    // Fill and Fit act on the frame the picture has.
    slide_item(ui, 551);
    slide_item(ui, 552);
    for _ in 0..5 {
        ui.invoke_edit_undo();
    }
    assert_eq!(depth(&app), steps);
    // Not with several pictures selected, and not with none.
    let second = add_picture(&app, 50, 50, [1, 2, 3]);
    with_slides(&app, |tab| tab.view.select_shapes(&[index, second]));
    refresh(&app);
    assert!(!ui.get_pic_can_edit() && ui.get_pic_can_look());
    let kept = shapes(&app);
    slide_item(ui, 556);
    assert_eq!(shapes(&app), kept);
    with_slides(&app, |tab| tab.view.escape());
    refresh(&app);
    assert!(!ui.get_pic_can_edit() && !ui.get_pic_can_look());
}

// --- Change, reset, save out ---

#[test]
fn change_picture_replaces_the_image_and_a_gif_is_refused_in_plain_words() {
    let app = picture_app();
    let ui = &app.ui;
    let words = strings(&app);
    let index = shapes(&app).len() - 1;
    let dir = tempfile::tempdir().unwrap();
    let new = png(60, 120, [10, 200, 10]);
    let path = dir.path().join("new.png");
    std::fs::write(&path, &new).unwrap();
    let steps = depth(&app);
    PICK_OPEN.with(|p| *p.borrow_mut() = Some(Some(path.clone())));
    slide_item(ui, 563);
    assert_eq!(&*picture_of(&app, index).image, new.as_slice());
    // The frame follows the new ratio (taller than wide).
    let frame = shapes(&app)[index].frame;
    assert!(frame.height > frame.width);
    assert_eq!(depth(&app), steps + 1);
    ui.invoke_edit_undo();
    assert_ne!(&*picture_of(&app, index).image, new.as_slice());
    // A cancelled chooser changes nothing.
    slide_item(ui, 563);
    assert_eq!(depth(&app), steps);
    // A GIF is said not to be readable yet.
    let gif = dir.path().join("a.gif");
    std::fs::write(&gif, b"GIF89a\x01\x00\x01\x00\x00\x00\x00;").unwrap();
    PICK_OPEN.with(|p| *p.borrow_mut() = Some(Some(gif)));
    slide_item(ui, 563);
    assert_eq!(ui.get_dialog_kind(), 2);
    assert_eq!(ui.get_dialog_body().as_str(), words.pic_unsupported);
    assert_eq!(depth(&app), steps);
    // A file that is no picture.
    ui.set_dialog_kind(0);
    let text = dir.path().join("t.png");
    std::fs::write(&text, b"not a picture").unwrap();
    PICK_OPEN.with(|p| *p.borrow_mut() = Some(Some(text)));
    slide_item(ui, 563);
    assert_eq!(ui.get_dialog_kind(), 2);
    assert_eq!(depth(&app), steps);
    ui.set_dialog_kind(0);
}

#[test]
fn reset_picture_and_reset_size_are_enabled_from_what_was_changed() {
    let app = picture_app();
    let ui = &app.ui;
    let index = shapes(&app).len() - 1;
    assert!(!ui.get_pic_can_reset());
    slide_item(ui, 556);
    slide_item(ui, 570);
    slide_item(ui, 587);
    assert!(ui.get_pic_can_reset());
    let steps = depth(&app);
    slide_item(ui, 564);
    let picture = picture_of(&app, index);
    assert_eq!(picture.crop, [0.0; 4]);
    assert_eq!(picture.look.transparency, 0.0);
    assert_eq!(picture.look.recolour, Recolour::None);
    assert_eq!(depth(&app), steps + 1);
    assert!(!ui.get_pic_can_reset());
    // A picture that was scaled down to fit the slide has a natural size
    // to go back to (1200 pixels at 96 to the inch are wider than the slide's
    // two thirds).
    let big = add_picture(&app, 1200, 600, [1, 1, 1]);
    assert!(ui.get_pic_can_reset_size());
    let small = shapes(&app)[big].frame;
    let steps = depth(&app);
    slide_item(ui, 565);
    let natural = shapes(&app)[big].frame;
    assert_eq!(natural.width, 1200 * 9_525);
    assert!(natural.width > small.width);
    assert_eq!(depth(&app), steps + 1);
    ui.invoke_edit_undo();
    assert_eq!(shapes(&app)[big].frame, small);
}

#[test]
fn save_as_picture_writes_the_original_bytes_with_the_pictures_extension() {
    let app = picture_app();
    let ui = &app.ui;
    let index = shapes(&app).len() - 1;
    let dir = tempfile::tempdir().unwrap();
    let want = picture_of(&app, index).image.to_vec();
    // A name without an extension gets the picture's own.
    let target = dir.path().join("out");
    PICK_SAVE.with(|p| *p.borrow_mut() = Some(Some(target)));
    slide_item(ui, 566);
    assert_eq!(std::fs::read(dir.path().join("out.png")).unwrap(), want);
    // A cancelled dialog writes nothing.
    slide_item(ui, 566);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    // Not for several pictures.
    let second = add_picture(&app, 30, 30, [9, 9, 9]);
    with_slides(&app, |tab| tab.view.select_shapes(&[index, second]));
    refresh(&app);
    let other = dir.path().join("two.png");
    PICK_SAVE.with(|p| *p.borrow_mut() = Some(Some(other.clone())));
    slide_item(ui, 566);
    assert!(!other.exists());
    PICK_SAVE.with(|p| *p.borrow_mut() = None);
}

// --- Colours ---

#[test]
fn transparency_brightness_contrast_and_recolour_are_marked_and_one_step_each() {
    let app = picture_app();
    let ui = &app.ui;
    let index = shapes(&app).len() - 1;
    // The picture is plain: 0 %, 0 %, 0 %, no recolour.
    assert!(ui.get_mark_pic_trans_0() && !ui.get_mark_pic_trans_3());
    assert!(ui.get_mark_pic_bright_2() && ui.get_mark_pic_contrast_2());
    assert!(ui.get_mark_pic_recolour_0());
    let steps = depth(&app);
    slide_item(ui, 570);
    assert!(ui.get_mark_pic_trans_3() && !ui.get_mark_pic_trans_0());
    assert_eq!(picture_of(&app, index).look.transparency, 0.5);
    slide_item(ui, 577);
    assert!(ui.get_mark_pic_bright_3());
    assert_eq!(picture_of(&app, index).look.brightness, 0.2);
    slide_item(ui, 580);
    assert!(ui.get_mark_pic_contrast_0());
    assert_eq!(picture_of(&app, index).look.contrast, -0.4);
    assert_eq!(depth(&app), steps + 3);
    // Recolour: grayscale, black and white, a duotone of accent 2.
    slide_item(ui, 587);
    assert!(ui.get_mark_pic_recolour_1());
    assert_eq!(picture_of(&app, index).look.recolour, Recolour::Grayscale);
    slide_item(ui, 588);
    assert!(ui.get_mark_pic_recolour_2());
    assert_eq!(
        picture_of(&app, index).look.recolour,
        Recolour::BlackAndWhite(0.5)
    );
    slide_item(ui, 590);
    assert!(ui.get_mark_pic_recolour_4());
    assert!(matches!(
        picture_of(&app, index).look.recolour,
        Recolour::Duotone([0xED, 0x7D, 0x31, _], [0xFF, 0xFF, 0xFF, _])
    ));
    slide_item(ui, 586);
    assert!(ui.get_mark_pic_recolour_0());
    assert_eq!(depth(&app), steps + 7);
    // Undo takes one back and the marks follow.
    ui.invoke_edit_undo();
    assert!(ui.get_mark_pic_recolour_4() && !ui.get_mark_pic_recolour_0());
    // A value the menu does not list has no mark.
    with_slides(&app, |tab| tab.view.set_picture_transparency(33.0));
    refresh(&app);
    ui.invoke_menu_marks();
    assert!(!ui.get_mark_pic_trans_0() && !ui.get_mark_pic_trans_1());
    assert_eq!(ui.get_pic_trans(), -1);
}

#[test]
fn pictures_that_differ_show_no_mark_and_one_item_sets_them_all() {
    let app = picture_app();
    let ui = &app.ui;
    let first = shapes(&app).len() - 1;
    let second = add_picture(&app, 80, 80, [0, 0, 200]);
    with_slides(&app, |tab| tab.view.select_shapes(&[second]));
    slide_item(ui, 570);
    with_slides(&app, |tab| tab.view.select_shapes(&[first, second]));
    refresh(&app);
    ui.invoke_menu_marks();
    assert!(ui.get_pic_can_look() && !ui.get_pic_can_edit());
    for on in [
        ui.get_mark_pic_trans_0(),
        ui.get_mark_pic_trans_1(),
        ui.get_mark_pic_trans_2(),
        ui.get_mark_pic_trans_3(),
        ui.get_mark_pic_trans_4(),
        ui.get_mark_pic_trans_5(),
    ] {
        assert!(!on);
    }
    // One item sets both, as one step.
    let steps = depth(&app);
    slide_item(ui, 572);
    assert_eq!(picture_of(&app, first).look.transparency, 0.9);
    assert_eq!(picture_of(&app, second).look.transparency, 0.9);
    assert_eq!(depth(&app), steps + 1);
    assert!(ui.get_mark_pic_trans_5());
}

#[test]
fn the_dialog_for_the_three_numbers_takes_the_keyboard_checks_and_is_one_step() {
    let app = picture_app();
    let ui = &app.ui;
    let words = strings(&app);
    let index = shapes(&app).len() - 1;
    let steps = depth(&app);
    slide_item(ui, 573);
    assert!(ui.get_pic_open());
    assert_eq!(ui.get_pic_trans_text().as_str(), "0");
    assert_eq!(ui.get_pic_title().as_str(), words.pic_look_title);
    // The keyboard is the dialog's, in the first field.
    type_text(ui, "35");
    assert_eq!(ui.get_pic_trans_text().as_str(), "35");
    // A wrong number keeps the dialog open and says what is allowed.
    ui.set_pic_bright_text("150".into());
    ui.invoke_pic_accept();
    assert!(ui.get_pic_open());
    let said = ui.get_pic_problem().to_string();
    assert!(said.contains("-100") && said.contains("100"), "{said}");
    assert!(said.contains(words.pic_brightness), "{said}");
    assert_eq!(depth(&app), steps);
    ui.set_pic_bright_text("-20".into());
    ui.set_pic_contrast_text("15,5".into());
    ui.invoke_pic_accept();
    assert!(!ui.get_pic_open());
    let look = picture_of(&app, index).look;
    assert!((look.transparency - 0.35).abs() < 1e-6);
    assert!((look.brightness + 0.2).abs() < 1e-6);
    assert!((look.contrast - 0.155).abs() < 1e-6);
    // Three values, one step.
    assert_eq!(depth(&app), steps + 1);
    ui.invoke_edit_undo();
    assert_eq!(picture_of(&app, index).look.transparency, 0.0);
    // Cancel changes nothing; the contrast item puts the keyboard in the
    // third field.
    // A window that has drawn since the last dialog (a hand takes time)
    // builds the new one: walking the elements makes the window do so.
    let _ = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane").count();
    slide_item(ui, 585);
    assert!(ui.get_pic_open());
    type_text(ui, "7");
    let said = (
        ui.get_pic_trans_text().to_string(),
        ui.get_pic_bright_text().to_string(),
        ui.get_pic_contrast_text().to_string(),
    );
    assert_eq!(said, ("0".into(), "0".into(), "7".into()));
    ui.invoke_pic_cancel();
    assert!(!ui.get_pic_open());
    assert_eq!(picture_of(&app, index).look.contrast, 0.0);
    // Any other command closes it without applying it.
    slide_item(ui, 579);
    assert!(ui.get_pic_open());
    ui.set_pic_bright_text("40".into());
    slide_item(ui, 5);
    assert!(!ui.get_pic_open());
    assert_eq!(picture_of(&app, index).look.brightness, 0.0);
}

/// A dialog opened for an item as the first one: the keyboard is in the
/// field of that item.
fn first_dialog_has_the_keyboard_in(item: i32, field: usize) {
    let app = picture_app();
    let ui = &app.ui;
    slide_item(ui, item);
    assert!(ui.get_pic_open());
    type_text(ui, "7");
    let said = [
        ui.get_pic_trans_text().to_string(),
        ui.get_pic_bright_text().to_string(),
        ui.get_pic_contrast_text().to_string(),
    ];
    for (i, text) in said.iter().enumerate() {
        assert_eq!(text == "7", i == field, "item {item}: {said:?}");
    }
}

#[test]
fn the_transparency_dialog_has_the_keyboard_in_its_first_field() {
    first_dialog_has_the_keyboard_in(573, 0);
}

#[test]
fn the_brightness_dialog_has_the_keyboard_in_its_second_field() {
    first_dialog_has_the_keyboard_in(579, 1);
}

#[test]
fn the_contrast_dialog_has_the_keyboard_in_its_third_field() {
    first_dialog_has_the_keyboard_in(585, 2);
}

// --- Paste ---

#[test]
fn a_picture_on_the_clipboard_is_pasted_in_the_middle_of_the_slide() {
    let app = slides_app();
    let ui = &app.ui;
    let before = shapes(&app).len();
    // Nothing on the clipboard: nothing happens.
    ui.invoke_edit_paste();
    assert_eq!(shapes(&app).len(), before);
    let bytes = png(120, 60, [5, 50, 150]);
    CLIPBOARD.with(|c| {
        *c.borrow_mut() = Some(ClipboardPicture {
            bytes: bytes.clone(),
            extension: "png",
        });
    });
    let steps = depth(&app);
    ui.invoke_edit_paste();
    assert_eq!(shapes(&app).len(), before + 1);
    let pasted = shapes(&app).pop().unwrap();
    assert_eq!(&*pasted.picture.unwrap().image, bytes.as_slice());
    let page = with_slides(&app, |tab| tab.view.presentation().size);
    let middle = (
        pasted.frame.x + pasted.frame.width / 2,
        pasted.frame.y + pasted.frame.height / 2,
    );
    assert!((middle.0 - page.0 / 2).abs() < 20_000, "{middle:?}");
    assert!((middle.1 - page.1 / 2).abs() < 20_000, "{middle:?}");
    assert_eq!(depth(&app), steps + 1);
    ui.invoke_edit_undo();
    assert_eq!(shapes(&app).len(), before);
    // A clipboard that is not a picture is refused in words.
    CLIPBOARD.with(|c| {
        *c.borrow_mut() = Some(ClipboardPicture {
            bytes: b"\x89PNG\r\n\x1a\nxx".to_vec(),
            extension: "png",
        });
    });
    ui.invoke_edit_paste();
    assert_eq!(shapes(&app).len(), before);
    CLIPBOARD.with(|c| *c.borrow_mut() = None);
    ui.set_dialog_kind(0);
}

// --- Composing and other tabs ---

#[test]
fn no_picture_item_runs_while_an_input_method_composes() {
    let app = picture_app();
    let ui = &app.ui;
    let index = shapes(&app).len() - 1;
    // Text in another shape is being composed.
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text("ab");
        tab.view.ime(aster_surface::ImeEvent::Preedit {
            text: "ni".into(),
            cursor: Some((2, 2)),
        });
        assert!(tab.view.is_composing());
    });
    refresh(&app);
    assert!(!ui.get_pic_can_edit() && !ui.get_pic_can_look());
    let deck = with_slides(&app, |tab| tab.view.presentation().clone());
    let steps = depth(&app);
    for code in 550..600 {
        slide_item(ui, code);
    }
    for family in 0..8 {
        for i in 0..30 {
            ui.invoke_slide_reshape(family, i);
        }
    }
    with_slides(&app, |tab| {
        assert!(tab.view.is_composing());
        assert_eq!(*tab.view.presentation(), deck);
        assert!(!tab.view.is_cropping());
    });
    assert_eq!(depth(&app), steps);
    assert!(!ui.get_pic_open());
    let _ = index;
}

#[test]
fn the_picture_items_do_nothing_in_a_word_or_workbook_tab() {
    let app = app();
    let ui = &app.ui;
    for code in 550..600 {
        slide_item(ui, code);
    }
    ui.invoke_slide_reshape(0, 1);
    assert!(!ui.get_pic_open());
    app.shell.borrow_mut().open_untitled(DocKind::Writer);
    {
        let mut shell = app.shell.borrow_mut();
        after_tab_change(&app.ui, &mut shell);
    }
    for code in 550..600 {
        slide_item(ui, code);
    }
    assert!(!ui.get_pic_open());
}
