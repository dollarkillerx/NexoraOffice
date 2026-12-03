//! Character styles with clear formatting, tracked changes and links
//! (item 12 of the seams).

use super::*;
use aster_writer::track::ChangeKind;
use aster_writer::{ParaFields, ParaProps, RunFields, Style, StyleKind, StyleSheet};

fn style(id: &str, kind: StyleKind) -> Style {
    Style {
        id: id.into(),
        name: id.to_owned(),
        kind,
        based_on: None,
        next: None,
        para: ParaProps::default(),
        run: look(),
        hidden: false,
        quick: true,
        priority: 0,
        own_para: ParaFields::NONE,
        own_run: RunFields::NONE,
    }
}

fn sheet() -> Arc<StyleSheet> {
    let mut normal = style("Normal", StyleKind::Paragraph);
    normal.para.style = Some("Normal".into());
    let mut strong = style("Strong", StyleKind::Character);
    strong.run.bold = true;
    strong.own_run = RunFields::BOLD;
    let mut hyperlink = style("Hyperlink", StyleKind::Character);
    hyperlink.run.italic = true;
    hyperlink.own_run = RunFields::ITALIC;
    Arc::new(StyleSheet {
        styles: vec![normal, strong, hyperlink],
        default_para: ParaProps::default(),
        default_run: look(),
        default_style: Some("Normal".into()),
        edits: Vec::new(),
        links: Vec::new(),
    })
}

fn linked_view() -> DocView {
    let mut site = Run::text(
        "site",
        RunLook {
            italic: true,
            ..look()
        },
    );
    site.style = Some("Hyperlink".into());
    site.link = Some(Arc::new(Link {
        target: "https://example.com/".into(),
        tooltip: None,
    }));
    let mut p = paragraph("see ");
    p.runs.push(site);
    p.runs.push(Run::text(" now", look()));
    let mut document = doc(vec![Block::paragraph(p), pb("tail")]);
    document.styles = sheet();
    let mut view = view_of(document);
    view.set_reviewer("Rae Reviewer", "RR");
    view.set_review_date(Some("2024-07-01T12:00:00Z"));
    view
}

fn site_run(view: &DocView) -> Run {
    view.document()
        .paragraph(&Path::body(0))
        .unwrap()
        .runs
        .iter()
        .find(|r| r.link.is_some())
        .cloned()
        .expect("the linked run")
}

fn link_here(view: &DocView, offset: usize) -> Option<String> {
    let caret = view.layout().caret(&pos(0, offset))?;
    let rect = view.page_rect(caret.page);
    let ppp = view.pixels_per_point();
    view.link_at(
        rect.x0 + (f64::from(caret.x) + 2.0) * ppp,
        rect.y0 + f64::from(caret.top + caret.height / 2.0) * ppp,
    )
}

#[test]
fn a_character_style_or_clear_formatting_on_a_link_leaves_a_working_link() {
    // Another character style: the link stays, the style is the new one (as
    // in Word, which replaces Hyperlink).
    let mut view = linked_view();
    view.set_selection(pos(0, 4), pos(0, 8));
    assert_eq!(view.character_style().as_deref(), Some("Hyperlink"));
    assert_eq!(view.apply_character_style(Some("Strong")), Ok(true));
    let run = site_run(&view);
    assert_eq!(run.style.as_deref(), Some("Strong"));
    assert!(run.link.is_some());
    assert_eq!(link_here(&view, 5).as_deref(), Some("https://example.com/"));
    assert!(view.undo());
    assert_eq!(site_run(&view).style.as_deref(), Some("Hyperlink"));
    // Clear formatting: the text goes back to what the paragraph style
    // gives (Word's Ctrl+Space also takes the blue and the underline off a
    // link) but it is still a link and still acts as one.
    assert!(view.clear_formatting());
    let run = site_run(&view);
    assert_eq!(run.style, None);
    assert!(!run.look.italic);
    assert_eq!(
        run.link.as_ref().map(|l| &*l.target),
        Some("https://example.com/")
    );
    assert_eq!(link_here(&view, 5).as_deref(), Some("https://example.com/"));
    assert!(view.undo());
    assert_eq!(site_run(&view).style.as_deref(), Some("Hyperlink"));
}

#[test]
fn a_tracked_character_style_change_on_a_link_is_accepted_and_rejected() {
    for accept in [false, true] {
        let mut view = linked_view();
        assert!(view.set_tracking(true));
        view.set_selection(pos(0, 4), pos(0, 8));
        assert_eq!(view.apply_character_style(Some("Strong")), Ok(true));
        let kinds: Vec<ChangeKind> = view.changes().into_iter().map(|c| c.kind).collect();
        assert!(kinds.contains(&ChangeKind::Formatting), "{kinds:?}");
        assert_eq!(site_run(&view).style.as_deref(), Some("Strong"));
        if accept {
            assert!(view.accept_all_changes());
            let run = site_run(&view);
            assert_eq!(run.style.as_deref(), Some("Strong"));
            assert!(run.link.is_some() && run.look.bold);
        } else {
            assert!(view.reject_all_changes());
            let run = site_run(&view);
            assert_eq!(run.style.as_deref(), Some("Hyperlink"));
            assert!(run.look.italic && !run.look.bold && run.link.is_some());
        }
        assert!(view.changes().is_empty());
        assert_eq!(link_here(&view, 5).as_deref(), Some("https://example.com/"));
    }
}
