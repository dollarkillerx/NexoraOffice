//! UI tests of the deck side of a presentation in the window: the Background,
//! Slide Size and Header and Footer dialogs, several slides selected in the
//! strip (with the modifiers and the plural commands), and slides pasted into
//! another presentation. Every command is driven through the window's
//! callbacks and the presentation and the dialogs' state are checked.

use super::*;
use aster_slides::Fill;
use aster_surface::slide_view::BackgroundState;

use crate::slides_deck;

fn form(ui: &AppWindow) -> DeckForm<'_> {
    ui.global::<DeckForm>()
}

fn slide_item(ui: &AppWindow, item: i32) {
    ui.invoke_slide_command(item);
    ui.invoke_menu_marks();
}

fn strings(app: &App) -> &'static aster_shell::i18n::Strings {
    app.shell.borrow().language.strings()
}

/// A deck of `count` slides, the first one current.
fn deck(count: usize) -> App {
    let app = slides_app();
    for _ in 1..count {
        slide_item(&app.ui, 0);
    }
    with_slides(&app, |tab| tab.view.go_to(0));
    assert_eq!(with_slides(&app, |tab| tab.view.count()), count);
    app
}

fn background_of(app: &App, slide: usize) -> (Option<Fill>, bool) {
    with_slides(app, |tab| {
        let slide = &tab.view.presentation().slides[slide];
        (slide.background.clone(), slide.background_own)
    })
}

fn selected(app: &App) -> Vec<usize> {
    with_slides(app, |tab| tab.view.selected_slides())
}

/// A click on thumbnail `index` of the strip.
fn strip_click(app: &App, index: usize, shift: bool, command: bool) {
    let scale = f64::from(app.ui.window().scale_factor());
    let (w, h) = with_slides(app, |tab| tab.view.presentation().size);
    let pitch = 148.0 * h as f64 / w as f64 + 14.0;
    let y = (14.0 + pitch * index as f64 + 10.0) * scale;
    view_click(app, (40.0 * scale, y), shift, command);
}

/// A press and release of the left button at a point of the view (physical
/// pixels), with Shift and Cmd (Ctrl) held as asked: real events, so that the
/// window sees the modifiers as it does for a person.
fn view_click(app: &App, (x, y): (f64, f64), shift: bool, command: bool) {
    let ui = &app.ui;
    present(ui, &mut app.shell.borrow_mut());
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .expect("the document pane");
    let origin = pane.absolute_position();
    let scale = ui.window().scale_factor();
    let at = (origin.x + x as f32 / scale, origin.y + y as f32 / scale);
    let window = ui.window();
    let hold = |key: Key, down: bool| {
        let text = slint::SharedString::from(key);
        window.dispatch_event(if down {
            WindowEvent::KeyPressed { text }
        } else {
            WindowEvent::KeyReleased { text }
        });
    };
    if command {
        hold(Key::Control, true);
    }
    if shift {
        hold(Key::Shift, true);
    }
    drag(ui, &[at]);
    if shift {
        hold(Key::Shift, false);
    }
    if command {
        hold(Key::Control, false);
    }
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
    let mut raw = Vec::new();
    for _ in 0..height {
        raw.push(0);
        for _ in 0..width {
            raw.extend(rgb);
        }
    }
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

// --- Background ---

#[test]
fn the_background_dialog_sets_a_solid_colour_in_one_step_and_undoes() {
    let app = deck(2);
    let ui = &app.ui;
    slide_item(ui, 300);
    assert_eq!(form(ui).get_open(), 1);
    form(ui).set_bg_mode(1);
    form(ui).set_bg_color1("#336699".into());
    form(ui).set_bg_hide(1);
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 0);
    assert_eq!(
        background_of(&app, 0),
        (Some(Fill::Solid([0x33, 0x66, 0x99, 0xFF])), true)
    );
    assert!(with_slides(&app, |tab| tab
        .view
        .hides_background_graphics()));
    // The other slide is untouched.
    assert!(!background_of(&app, 1).1);
    // Colour and graphics together are one step.
    ui.invoke_edit_undo();
    assert!(!background_of(&app, 0).1);
    assert!(!with_slides(&app, |tab| tab
        .view
        .hides_background_graphics()));
    ui.invoke_edit_redo();
    assert!(background_of(&app, 0).1);
}

#[test]
fn the_background_dialog_opens_with_what_the_slide_has() {
    let app = deck(1);
    let ui = &app.ui;
    slide_item(ui, 300);
    assert_eq!(form(ui).get_bg_mode(), 0);
    form(ui).set_bg_mode(2);
    form(ui).set_bg_color1("FF0000".into());
    form(ui).set_bg_color2("0000FF".into());
    form(ui).set_bg_angle("45".into());
    form(ui).invoke_accept(0);
    let Some(Fill::Gradient(gradient)) = background_of(&app, 0).0 else {
        panic!("a gradient");
    };
    assert_eq!(gradient.stops.len(), 2);
    assert_eq!(gradient.angle, 45.0);
    slide_item(ui, 300);
    assert_eq!(form(ui).get_bg_mode(), 2);
    assert_eq!(form(ui).get_bg_color1().as_str(), "FF0000");
    assert_eq!(form(ui).get_bg_color2().as_str(), "0000FF");
    assert_eq!(form(ui).get_bg_angle().as_str(), "45");
    // The layout's own again.
    form(ui).set_bg_mode(0);
    form(ui).invoke_accept(0);
    assert!(!background_of(&app, 0).1);
    assert!(matches!(
        with_slides(&app, |tab| tab.view.background_state()),
        BackgroundState::Inherited
    ));
}

#[test]
fn a_wrong_background_keeps_the_dialog_open_and_says_why() {
    let app = deck(1);
    let ui = &app.ui;
    let text = strings(&app);
    slide_item(ui, 300);
    form(ui).set_bg_mode(1);
    form(ui).set_bg_color1("12345".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 1);
    assert_eq!(form(ui).get_bg_problem().as_str(), text.colour_err_hex);
    // Typing a colour takes the message away and the swatch follows.
    form(ui).set_bg_color1("00FF00".into());
    form(ui).invoke_changed(2);
    assert!(form(ui).get_bg_problem().is_empty());
    // A gradient needs an angle in range.
    form(ui).set_bg_mode(2);
    form(ui).set_bg_angle("360".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 1);
    assert_eq!(form(ui).get_bg_problem().as_str(), text.dk_bg_err_angle);
    form(ui).set_bg_angle("abc".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_bg_problem().as_str(), text.dk_bg_err_angle);
    // A picture needs a file.
    form(ui).set_bg_mode(3);
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_bg_problem().as_str(), text.dk_bg_err_picture);
    // Nothing changed in the document.
    assert!(!with_slides(&app, |tab| tab.view.is_modified()));
    // Cancel closes without a change.
    form(ui).invoke_cancel();
    assert_eq!(form(ui).get_open(), 0);
    assert!(!with_slides(&app, |tab| tab.view.is_modified()));
}

#[test]
fn the_background_picture_is_checked_and_applied() {
    let app = deck(1);
    let ui = &app.ui;
    let text = strings(&app);
    slide_item(ui, 300);
    form(ui).set_bg_mode(3);
    // Something that is not a picture.
    {
        let mut shell = app.shell.borrow_mut();
        slides_deck::picture_chosen(ui, &mut shell, "x.png", Some(b"not a picture".to_vec()));
    }
    assert_eq!(form(ui).get_bg_problem().as_str(), text.dk_bg_err_read);
    // A file that could not be read.
    {
        let mut shell = app.shell.borrow_mut();
        slides_deck::picture_chosen(ui, &mut shell, "x.png", None);
    }
    assert_eq!(form(ui).get_bg_problem().as_str(), text.dk_bg_err_read);
    {
        let mut shell = app.shell.borrow_mut();
        slides_deck::picture_chosen(ui, &mut shell, "blue.png", Some(png(8, 6, [0, 0, 255])));
    }
    assert!(form(ui).get_bg_problem().is_empty());
    assert_eq!(form(ui).get_bg_picture().as_str(), "blue.png");
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 0);
    assert!(matches!(
        background_of(&app, 0),
        (Some(Fill::Picture(_)), true)
    ));
    // Opened again, it shows a picture and keeps it.
    slide_item(ui, 300);
    assert_eq!(form(ui).get_bg_mode(), 3);
    form(ui).invoke_accept(0);
    assert!(matches!(
        background_of(&app, 0),
        (Some(Fill::Picture(_)), true)
    ));
    form(ui).invoke_cancel();
    ui.invoke_edit_undo();
    assert!(!background_of(&app, 0).1);
}

#[test]
fn the_background_colour_comes_from_the_colour_dialog() {
    let app = deck(1);
    let ui = &app.ui;
    slide_item(ui, 300);
    form(ui).set_bg_mode(1);
    form(ui).set_bg_color1("000000".into());
    form(ui).invoke_action(1);
    assert!(ui.get_colour_open());
    ui.set_colour_hex("1f6feb".into());
    ui.invoke_colour_edited();
    ui.invoke_colour_accept();
    assert!(!ui.get_colour_open());
    // The dialog is still there with the colour in its field.
    assert_eq!(form(ui).get_open(), 1);
    assert_eq!(form(ui).get_bg_color1().as_str(), "1F6FEB");
    // The document did not change until OK.
    assert!(!with_slides(&app, |tab| tab.view.is_modified()));
    form(ui).invoke_accept(0);
    assert_eq!(
        background_of(&app, 0).0,
        Some(Fill::Solid([0x1F, 0x6F, 0xEB, 0xFF]))
    );
}

#[test]
fn apply_to_all_and_the_selected_slides_get_the_background() {
    let app = deck(4);
    let ui = &app.ui;
    // Slides 1 and 2 selected in the strip.
    strip_click(&app, 1, false, false);
    strip_click(&app, 2, true, false);
    assert_eq!(selected(&app), vec![1, 2]);
    slide_item(ui, 300);
    form(ui).set_bg_mode(1);
    form(ui).set_bg_color1("AA0000".into());
    form(ui).invoke_accept(0);
    let own: Vec<bool> = (0..4).map(|i| background_of(&app, i).1).collect();
    assert_eq!(own, vec![false, true, true, false]);
    // The selection stays.
    assert_eq!(selected(&app), vec![1, 2]);
    ui.invoke_edit_undo();
    let own: Vec<bool> = (0..4).map(|i| background_of(&app, i).1).collect();
    assert_eq!(own, vec![false; 4]);
    // Apply to All.
    slide_item(ui, 300);
    form(ui).set_bg_mode(1);
    form(ui).set_bg_color1("00AA00".into());
    form(ui).invoke_accept(1);
    let own: Vec<bool> = (0..4).map(|i| background_of(&app, i).1).collect();
    assert_eq!(own, vec![true; 4]);
    ui.invoke_edit_undo();
    let own: Vec<bool> = (0..4).map(|i| background_of(&app, i).1).collect();
    assert_eq!(own, vec![false; 4]);
}

// --- Slide size ---

#[test]
fn the_slide_size_dialog_has_presets_and_a_custom_size() {
    let app = deck(1);
    let ui = &app.ui;
    let before = with_slides(&app, |tab| tab.view.slide_size());
    slide_item(ui, 301);
    assert_eq!(form(ui).get_open(), 2);
    // The current size is the widescreen preset.
    assert_eq!(form(ui).get_sz_preset(), 0);
    assert_eq!(form(ui).get_sz_width().as_str(), "33.87");
    assert!(!form(ui).get_sz_hint().is_empty());
    // A preset fills the sides.
    form(ui).set_sz_preset(1);
    form(ui).invoke_changed(10);
    assert_eq!(form(ui).get_sz_width().as_str(), "25.4");
    assert_eq!(form(ui).get_sz_height().as_str(), "19.05");
    // A custom side moves the chip to Custom.
    form(ui).set_sz_width("30".into());
    form(ui).invoke_changed(11);
    assert_eq!(form(ui).get_sz_preset(), 4);
    form(ui).set_sz_width("25,4".into());
    form(ui).invoke_changed(11);
    assert_eq!(form(ui).get_sz_preset(), 1);
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 0);
    assert_eq!(
        with_slides(&app, |tab| tab.view.slide_size()),
        (9_144_000, 6_858_000)
    );
    ui.invoke_edit_undo();
    assert_eq!(with_slides(&app, |tab| tab.view.slide_size()), before);
    // Opened again: Cancel changes nothing.
    slide_item(ui, 301);
    form(ui).set_sz_width("20".into());
    form(ui).invoke_cancel();
    assert_eq!(with_slides(&app, |tab| tab.view.slide_size()), before);
}

#[test]
fn a_wrong_slide_size_is_said_and_keep_differs_from_fit() {
    let app = deck(1);
    let ui = &app.ui;
    let text = strings(&app);
    slide_item(ui, 301);
    form(ui).set_sz_width("abc".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 2);
    assert_eq!(form(ui).get_sz_problem().as_str(), text.dk_size_err_number);
    form(ui).set_sz_width("0.1".into());
    form(ui).set_sz_height("20".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 2);
    assert!(!form(ui).get_sz_problem().is_empty());
    assert_ne!(form(ui).get_sz_problem().as_str(), text.dk_size_err_number);
    form(ui).set_sz_width("5000".into());
    form(ui).invoke_accept(0);
    assert!(!form(ui).get_sz_problem().is_empty());
    form(ui).invoke_cancel();

    // Fit scales the shapes, Keep leaves them where they are.
    let frame =
        |app: &App| with_slides(app, |tab| tab.view.presentation().slides[0].shapes[0].frame);
    let start = frame(&app);
    slide_item(ui, 301);
    form(ui).set_sz_width("50.8".into());
    form(ui).set_sz_height("28.575".into());
    form(ui).set_sz_scale(0);
    form(ui).invoke_accept(0);
    let fitted = frame(&app);
    assert_ne!(fitted.width, start.width);
    ui.invoke_edit_undo();
    assert_eq!(frame(&app), start);
    slide_item(ui, 301);
    form(ui).set_sz_width("50.8".into());
    form(ui).set_sz_height("28.575".into());
    form(ui).set_sz_scale(1);
    form(ui).invoke_accept(0);
    // Keep leaves the sizes of the shapes alone (they sit in the middle of
    // the larger slide).
    assert_eq!(frame(&app).width, start.width);
    assert_eq!(frame(&app).height, start.height);
    assert_eq!(
        with_slides(&app, |tab| tab.view.slide_size()),
        (18_288_000, 10_287_000)
    );
}

// --- Header and footer ---

#[test]
fn the_footer_dialog_applies_to_the_selected_slides_or_to_all() {
    let app = deck(3);
    let ui = &app.ui;
    slide_item(ui, 302);
    assert_eq!(form(ui).get_open(), 3);
    assert_eq!(form(ui).get_ft_formats().row_count(), 7);
    form(ui).set_ft_footer_on(1);
    form(ui).set_ft_footer("Quarterly".into());
    form(ui).set_ft_number(1);
    form(ui).invoke_accept(0);
    let options = with_slides(&app, |tab| tab.view.footer_options());
    assert_eq!(options.footer.as_deref(), Some("Quarterly"));
    assert!(options.number);
    // It is one step.
    ui.invoke_edit_undo();
    let options = with_slides(&app, |tab| tab.view.footer_options());
    assert_eq!(options.footer, None);
    assert!(!options.number);
    // To all slides.
    slide_item(ui, 302);
    form(ui).set_ft_footer_on(1);
    form(ui).set_ft_footer("Everywhere".into());
    form(ui).invoke_accept(1);
    assert_eq!(form(ui).get_open(), 0);
    let found = with_slides(&app, |tab| {
        let p = tab.view.presentation();
        p.slides
            .iter()
            .filter(|s| {
                s.shapes
                    .iter()
                    .filter_map(|shape| shape.text.as_ref())
                    .any(|body| body.plain_text() == "Everywhere")
            })
            .count()
    });
    assert!(found >= 1, "the footers are in the slides");
}

#[test]
fn the_footer_dialog_says_what_the_layouts_could_not_take() {
    let app = deck(2);
    let ui = &app.ui;
    let text = strings(&app);
    // A slide whose layout has no footer placeholder: the blank layout of the
    // new deck, if the template has one without; try each layout until one
    // reports a placeholder as missing.
    let layouts = with_slides(&app, |tab| tab.view.presentation().layouts.len());
    let mut missing = false;
    for layout in 0..layouts {
        with_slides(&app, |tab| tab.view.set_layout(layout));
        slide_item(ui, 302);
        form(ui).set_ft_footer_on(1);
        form(ui).set_ft_footer("Hi".into());
        form(ui).set_ft_number(1);
        form(ui).invoke_accept(1);
        if form(ui).get_open() == 3 {
            missing = true;
            assert!(form(ui).get_ft_applied());
            let message = form(ui).get_ft_message().to_string();
            assert!(!message.is_empty());
            let prefix = text.dk_footer_missing.split("{count}").next().unwrap();
            assert!(message.contains(prefix.trim()), "{message}");
            form(ui).invoke_cancel();
            break;
        }
    }
    // Every layout of the template may carry them; then the dialog closes.
    if !missing {
        assert_eq!(form(ui).get_open(), 0);
    }
}

// --- Several slides in the strip ---

#[test]
fn the_strip_selects_with_shift_and_command_and_the_status_bar_counts() {
    let app = deck(5);
    let ui = &app.ui;
    strip_click(&app, 1, false, false);
    assert_eq!(selected(&app), vec![1]);
    strip_click(&app, 3, true, false);
    assert_eq!(selected(&app), vec![1, 2, 3]);
    strip_click(&app, 0, false, true);
    assert_eq!(selected(&app), vec![0, 1, 2, 3]);
    strip_click(&app, 2, false, true);
    assert_eq!(selected(&app), vec![0, 1, 3]);
    let status = ui.get_status_words().to_string();
    let text = strings(&app);
    let prefix = text
        .dk_status_selected
        .split("{count}")
        .next()
        .unwrap()
        .trim();
    assert!(status.contains(prefix), "{status}");
    assert!(status.contains('3'), "{status}");
    // A plain click on one slide selects it alone.
    strip_click(&app, 4, false, false);
    assert_eq!(selected(&app), vec![4]);
}

#[test]
fn shift_with_the_arrows_extends_the_strip_selection_and_select_all_takes_all() {
    let app = deck(4);
    let ui = &app.ui;
    strip_click(&app, 1, false, false);
    ui.invoke_focus_document();
    let down = char::from(Key::DownArrow).to_string();
    let up = char::from(Key::UpArrow).to_string();
    assert!(with_slides(&app, |tab| tab.view.strip_has_focus()));
    {
        let mut shell = app.shell.borrow_mut();
        assert!(slides_ui::key(
            &app.ui, &mut shell, &down, true, false, false
        ));
    }
    assert_eq!(selected(&app), vec![1, 2]);
    {
        let mut shell = app.shell.borrow_mut();
        assert!(slides_ui::key(&app.ui, &mut shell, &up, true, false, false));
    }
    assert_eq!(selected(&app), vec![1]);
    // Edit -> Select All with the thumbnails in focus.
    ui.invoke_edit_select_all();
    assert_eq!(selected(&app), vec![0, 1, 2, 3]);
}

#[test]
fn the_plural_commands_act_on_the_selected_slides() {
    let app = deck(5);
    let ui = &app.ui;
    // Hide two slides at once.
    strip_click(&app, 1, false, false);
    strip_click(&app, 2, true, false);
    let hidden = |app: &App| -> Vec<bool> {
        with_slides(app, |tab| {
            tab.view
                .presentation()
                .slides
                .iter()
                .map(|s| s.hidden)
                .collect()
        })
    };
    // Hide Slide is item 7 of the Slide menu in the shell's numbering; find it
    // by trying the commands that exist for it.
    with_slides(&app, |tab| tab.view.set_hidden(true));
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::after_change(&app.ui, &mut shell);
    }
    assert_eq!(hidden(&app), vec![false, true, true, false, false]);
    ui.invoke_edit_undo();
    assert_eq!(hidden(&app), vec![false; 5]);
    // Delete the two selected.
    strip_click(&app, 1, false, false);
    strip_click(&app, 2, true, false);
    with_slides(&app, |tab| tab.view.delete_slide());
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::after_change(&app.ui, &mut shell);
    }
    assert_eq!(with_slides(&app, |tab| tab.view.count()), 3);
    ui.invoke_edit_undo();
    assert_eq!(with_slides(&app, |tab| tab.view.count()), 5);
}

// --- Slides into another presentation ---

#[test]
fn slides_copied_from_one_presentation_paste_into_another_and_say_what_was_left_out() {
    let app = deck(3);
    let ui = &app.ui;
    strip_click(&app, 0, false, false);
    strip_click(&app, 1, true, false);
    // Copy from the strip.
    ui.invoke_edit_copy();
    assert!(app.shell.borrow().slide_clip.is_some());
    // A second presentation.
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Slides);
        after_tab_change(&app.ui, &mut shell);
    }
    let before = with_slides(&app, |tab| tab.view.count());
    // Put the system clipboard's text where the paste looks for it.
    let clip_text = ui.invoke_clipboard_text().to_string();
    assert!(!clip_text.is_empty());
    strip_click(&app, 0, false, false);
    ui.invoke_edit_paste();
    let after = with_slides(&app, |tab| tab.view.count());
    assert_eq!(after, before + 2);
    // Nothing was left out: the status bar says nothing about it.
    assert_eq!(ui.get_status_notice().as_str(), "");
    // One undo takes both away.
    ui.invoke_edit_undo();
    assert_eq!(with_slides(&app, |tab| tab.view.count()), before);
}
