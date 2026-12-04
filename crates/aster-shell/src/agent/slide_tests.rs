//! A call on a presentation tab goes the way the user's own edit does: the
//! tab is marked modified, one undo takes the call back, and an approval
//! given for an earlier version of the deck is void.

use super::*;
use aster_shell::i18n::Language;
use aster_shell::theme::ThemeMode;

fn slides(shell: &mut Shell, id: TabId) -> &mut aster_shell::office::SlidesTab {
    match shell.contents.get_mut(&id) {
        Some(Content::Slides(tab)) => tab,
        _ => panic!("a presentation tab"),
    }
}

fn modified(shell: &mut Shell, id: TabId) -> bool {
    shell
        .tabs
        .tabs()
        .iter()
        .find(|tab| tab.id == id)
        .is_some_and(|tab| tab.modified)
}

fn call(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    tool: &str,
    mut args: Value,
    expect: Option<&str>,
) -> Result<Value, String> {
    args["document"] = json!(id.0.to_string());
    run_on_document(ui, shell, id, tool, &args, expect)
        .map(|text| serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

#[test]
fn a_presentation_tool_call_is_an_ordinary_edit_of_the_tab() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = AppWindow::new().unwrap();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Slides);
    after_tab_change(&ui, &mut shell);
    assert!(!modified(&mut shell, id));

    // Reading changes nothing.
    let read = call(&ui, &mut shell, id, "read_slides", json!({}), None).unwrap();
    assert!(read["total_slides"].is_number());
    assert!(!modified(&mut shell, id));

    // add_slide is asked about against the version the card showed.
    let args = json!({ "document": id.0.to_string(), "title": "Hello", "body": ["One"] });
    let shown = fingerprint_of(&mut shell, id, "add_slide", &args).unwrap();
    assert_eq!(
        fingerprint_of(&mut shell, id, "add_slide", &args).as_ref(),
        Some(&shown)
    );
    let added = call(
        &ui,
        &mut shell,
        id,
        "add_slide",
        json!({ "title": "Hello", "body": ["One"] }),
        Some(&shown),
    )
    .unwrap();
    assert_eq!(added["ok"], true);
    assert!(modified(&mut shell, id));
    let slide = added["slide"].as_u64().unwrap() as usize;
    assert_eq!(slides(&mut shell, id).view.count(), slide);
    // The same approval cannot be used again: the deck is another.
    let again = call(
        &ui,
        &mut shell,
        id,
        "add_slide",
        json!({ "title": "Hello", "body": ["One"] }),
        Some(&shown),
    );
    assert_eq!(again, Err(aster_tools::CHANGED_WHILE_ASKING.to_owned()));
    // The user undoes what the assistant did, in one step.
    assert!(slides(&mut shell, id).view.undo());
    assert_eq!(slides(&mut shell, id).view.count(), slide - 1);
    assert!(slides(&mut shell, id).view.redo());

    // set_slide_text and find_and_replace on the new slide.
    let done = call(
        &ui,
        &mut shell,
        id,
        "set_slide_text",
        json!({ "slide": slide, "target": "title", "paragraphs": ["Greetings"] }),
        None,
    )
    .unwrap();
    assert_eq!(done["ok"], true);
    let replaced = call(
        &ui,
        &mut shell,
        id,
        "find_and_replace",
        json!({ "find": "Greetings", "replace": "Hi" }),
        None,
    )
    .unwrap();
    assert_eq!(replaced["replaced"], 1);
    let read = call(
        &ui,
        &mut shell,
        id,
        "read_slides",
        json!({ "start_slide": slide }),
        None,
    )
    .unwrap();
    assert_eq!(read["slides"][0]["title"], "Hi");
    // Each of those was one step: undoing twice gets the title back.
    assert!(slides(&mut shell, id).view.undo());
    assert!(slides(&mut shell, id).view.undo());
    let read = call(
        &ui,
        &mut shell,
        id,
        "read_slides",
        json!({ "start_slide": slide }),
        None,
    )
    .unwrap();
    assert_eq!(read["slides"][0]["title"], "Hello");

    // A call that is wrong changes nothing and says why.
    let wrong = call(
        &ui,
        &mut shell,
        id,
        "delete_shape",
        json!({ "slide": slide, "handle": "f77" }),
        None,
    );
    assert!(wrong.unwrap_err().contains("its shapes are"));
    // The Markdown tools do not work on it, and the error points the way.
    let markdown = call(
        &ui,
        &mut shell,
        id,
        "replace_lines",
        json!({ "start_line": 1, "end_line": 1, "text": "x" }),
        None,
    );
    assert!(markdown.unwrap_err().contains("read_slides"));
}

#[test]
fn a_presentation_is_listed_with_its_kind_and_its_file() {
    i_slint_backend_testing::init_no_event_loop();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Slides);
    slides(&mut shell, id).path = Some(PathBuf::from("/talks/deck.pptx"));
    let listed = documents(&mut shell);
    let found = listed
        .iter()
        .find(|d| d.id == id.0.to_string())
        .expect("the tab is listed");
    assert_eq!(found.kind, "presentation");
    // Folder rules apply to it through its file.
    assert_eq!(found.path.as_deref(), Some(Path::new("/talks/deck.pptx")));
    // A save is checked against the path as well as the deck.
    let before = fingerprint_of(&mut shell, id, "save_document", &Value::Null).unwrap();
    slides(&mut shell, id).path = Some(PathBuf::from("/talks/other.pptx"));
    assert_ne!(
        fingerprint_of(&mut shell, id, "save_document", &Value::Null),
        Some(before)
    );
}

#[test]
fn a_blank_presentation_can_be_made_and_filled_by_tools() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = AppWindow::new().unwrap();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Slides);
    after_tab_change(&ui, &mut shell);
    // Whatever slides the blank deck has, a slide can be added and read.
    let added = call(
        &ui,
        &mut shell,
        id,
        "add_slide",
        json!({ "title": "First", "notes": "n" }),
        None,
    )
    .unwrap();
    assert_eq!(added["ok"], true);
    let outline = call(&ui, &mut shell, id, "get_outline", json!({}), None).unwrap();
    assert!(
        outline["slides"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["title"] == "First")
    );
}
