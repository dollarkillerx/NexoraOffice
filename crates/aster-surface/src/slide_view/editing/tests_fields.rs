//! Date and time fields: shown live in more formats, and refreshed in the
//! text they cache only in slides that are written anyway.

use std::sync::Arc;

use aster_slides::fields::DateWords;
use aster_slides::footers::{DateOption, FooterOptions, FooterScope};

use super::*;
use crate::slide_view::SlideView;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn source() -> Vec<u8> {
    aster_ooxml::pptx_save::blank::presentation(&NAMES)
}

fn deck(n: usize) -> SlideView {
    let mut view = SlideView::new(Arc::new(aster_ooxml::pptx::read(source()).unwrap()));
    view.resize(1600, 1000, 1.0);
    view.render();
    for _ in 1..n {
        assert!(view.add_slide(1));
    }
    view.go_to(0);
    view
}

fn date_text(view: &SlideView, slide: usize) -> Option<String> {
    view.presentation().slides[slide]
        .shapes
        .iter()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "dt"))
        .and_then(|s| s.text.as_ref())
        .map(|t| t.plain_text())
}

#[test]
fn the_cached_text_of_a_date_is_refreshed_only_in_slides_that_are_written_anyway() {
    let mut view = deck(2);
    view.set_today(2020, 1, 1);
    let options = FooterOptions {
        date: DateOption::Auto(1),
        number: true,
        ..Default::default()
    };
    assert_eq!(view.set_footers(&options, FooterScope::All).slides, 2);
    assert_eq!(date_text(&view, 0).as_deref(), Some("1/1/2020"));
    assert_eq!(date_text(&view, 1).as_deref(), Some("1/1/2020"));
    // Days later an edit of slide 1 writes it again.
    view.set_today(2026, 12, 4);
    assert!(view.insert_shape(NewShape::Rect));
    assert_eq!(date_text(&view, 0).as_deref(), Some("12/4/2026"));
    // Slide 2 was not edited: its bytes (and cached text) stay.
    assert_eq!(date_text(&view, 1).as_deref(), Some("1/1/2020"));
    // Saved and read again it is the same.
    let saved = aster_ooxml::pptx_save::save(source(), view.presentation()).unwrap();
    let back = aster_ooxml::pptx::read(saved).unwrap();
    assert_eq!(
        back.slides[0]
            .shapes
            .iter()
            .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "dt"))
            .and_then(|s| s.text.as_ref())
            .map(|t| t.plain_text())
            .as_deref(),
        Some("12/4/2026")
    );
    // One undo takes the shape and the refreshed text away together.
    assert!(view.undo());
    assert_eq!(date_text(&view, 0).as_deref(), Some("1/1/2020"));
}

#[test]
fn a_slide_edit_that_moves_slides_refreshes_the_numbers_of_the_slides_it_changed_only() {
    let mut view = deck(3);
    let options = FooterOptions {
        number: true,
        ..Default::default()
    };
    view.set_footers(&options, FooterScope::All);
    let number = |view: &SlideView, i: usize| {
        view.presentation().slides[i]
            .shapes
            .iter()
            .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "sldNum"))
            .and_then(|s| s.text.as_ref())
            .map(|t| t.plain_text())
    };
    assert_eq!(number(&view, 2).as_deref(), Some("3"));
    // Deleting slide 1 renumbers by position when drawn; the cached text of
    // the slides nobody wrote stays what it was.
    view.go_to(0);
    assert!(view.delete_slide());
    assert_eq!(view.count(), 2);
    assert_eq!(number(&view, 1).as_deref(), Some("3"));
}

#[test]
fn the_numeric_formats_and_the_times_are_shown_live_and_names_come_from_the_words() {
    use aster_slides::fields::{Clock, Date, Time, date_text_at};
    let date = Date {
        year: 2026,
        month: 12,
        day: 4,
    };
    fn at<'a>(date: Date, time: Option<Time>, words: Option<&'a DateWords>) -> Clock<'a> {
        Clock { date, time, words }
    }
    let afternoon = Some(Time {
        hour: 14,
        minute: 5,
        second: 9,
    });
    let clock = at(date, afternoon, None);
    assert_eq!(
        date_text_at(1, &clock, "en-US").as_deref(),
        Some("12/4/2026")
    );
    assert_eq!(
        date_text_at(8, &clock, "en-US").as_deref(),
        Some("12/4/2026 2:05 PM")
    );
    assert_eq!(
        date_text_at(9, &clock, "en-US").as_deref(),
        Some("12/4/2026 2:05:09 PM")
    );
    assert_eq!(date_text_at(10, &clock, "en-US").as_deref(), Some("14:05"));
    assert_eq!(
        date_text_at(11, &clock, "ja-JP").as_deref(),
        Some("14:05:09")
    );
    assert_eq!(
        date_text_at(12, &clock, "en-US").as_deref(),
        Some("2:05 PM")
    );
    assert_eq!(
        date_text_at(
            13,
            &at(
                date,
                Some(Time {
                    hour: 0,
                    minute: 0,
                    second: 0
                }),
                None
            ),
            "en-US"
        )
        .as_deref(),
        Some("12:00:00 AM")
    );
    // Without the time of day, and in a language whose 12 hour form is not
    // known, the file's text stays.
    assert_eq!(date_text_at(10, &at(date, None, None), "en-US"), None);
    assert_eq!(date_text_at(12, &clock, "ja-JP"), None);
    assert_eq!(
        date_text_at(1, &clock, "ja-JP").as_deref(),
        Some("2026/12/4")
    );
    assert_eq!(date_text_at(1, &clock, "de-DE"), None);
    // English names are built in; other languages take the window's words.
    assert_eq!(
        date_text_at(2, &clock, "en-US").as_deref(),
        Some("Friday, December 04, 2026")
    );
    assert_eq!(date_text_at(7, &clock, "en-GB").as_deref(), Some("Dec-26"));
    assert_eq!(date_text_at(3, &clock, "de-DE"), None);
    let german = DateWords {
        language: "de".into(),
        months: (1..=12).map(|m| format!("Monat{m}")).collect(),
        months_short: (1..=12).map(|m| format!("M{m}")).collect(),
        weekdays: (0..7).map(|d| format!("Tag{d}")).collect(),
    };
    assert_eq!(
        date_text_at(3, &at(date, None, Some(&german)), "de-DE").as_deref(),
        Some("04 Monat12 2026")
    );
    // Words of another language are not used.
    assert_eq!(
        date_text_at(3, &at(date, None, Some(&german)), "fr-FR"),
        None
    );
}

#[test]
fn the_clock_and_the_words_are_checked_and_redraw() {
    let mut view = deck(1);
    view.set_clock(99, 99, 99);
    let short = DateWords {
        language: "de".into(),
        months: vec!["x".into()],
        months_short: Vec::new(),
        weekdays: Vec::new(),
    };
    assert!(!view.set_date_words(Some(short)));
    assert!(view.set_date_words(None));
}
