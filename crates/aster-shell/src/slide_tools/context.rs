//! What the assistant's turn context says about a presentation: the slide in
//! front and the selected shapes (as `get_selection` names them) and the
//! selected text.

use super::handles;
use crate::office::SlidesTab;

/// Where the user is in the deck, in words for the model ("presentation,
/// slide 2 of 5, selected shapes n1, f3"), and the selected text (all of it;
/// the turn cuts it).
pub fn context_of(tab: &SlidesTab) -> (String, String) {
    let view = &tab.view;
    let p = view.presentation();
    let mut place = format!(
        "presentation, slide {} of {}",
        view.current() + 1,
        p.slides.len()
    );
    if let Some(slide) = p.slides.get(view.current()) {
        let marks = handles(slide);
        let selected: Vec<String> = view
            .selection()
            .shapes()
            .into_iter()
            .filter_map(|i| marks.get(i).cloned().flatten())
            .collect();
        if !selected.is_empty() {
            place.push_str(&format!(", selected shapes {}", selected.join(", ")));
        }
    }
    (place, view.selected_text())
}
