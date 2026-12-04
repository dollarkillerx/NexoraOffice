//! Text that runs down the page, written to a PDF: real text, drawn the way
//! the screen draws it (see `turned`).
//!
//! The paragraph is written in the transform of its text space (the caller
//! pushes it); the characters that stand upright, or lie otherwise than the
//! line, are written one at a time under a transform of their own that
//! turns them about the middle of their box. The glyphs keep their text
//! (a ToUnicode entry each), so a PDF reader selects and copies the text in
//! its own order: line by line from the first, each line from its start, that
//! is from the top down, the first line at the right for `vert`, `eaVert`
//! and `wordArtVertRtl` and at the left for the others.

use aster_slides::TextDirection;
use aster_text::Paragraph;
use krilla::geom::Transform;
use krilla::surface::Surface;
use vello_cpu::kurbo::Affine;

use super::export::pdf_paragraph;
use super::turned;
use crate::pdf_common::{Fonts, clusters, draw_runs};

fn transform(affine: Affine) -> Transform {
    let [a, b, c, d, e, f] = affine.as_coeffs();
    Transform::from_row(a as f32, b as f32, c as f32, d as f32, e as f32, f as f32)
}

/// Write a paragraph of a body that runs in `direction` whose top left
/// corner is at `(x, y)` of the surface's space (text space of the body).
pub(super) fn pdf_body_paragraph(
    surface: &mut Surface<'_>,
    fonts: &mut Fonts,
    paragraph: &Paragraph,
    x: f64,
    y: f64,
    direction: TextDirection,
) {
    if !turned::needs_glyph_turns(direction) {
        pdf_paragraph(surface, fonts, paragraph, x, y);
        return;
    }
    super::export::pdf_shades(surface, paragraph, x, y);
    let ranges = paragraph.line_ranges();
    for (index, line) in paragraph.lines().iter().enumerate() {
        let middle = line.top + line.height / 2.0;
        let runs = turned::turned_runs(paragraph, direction, index..index + 1);
        if runs.is_empty() {
            continue;
        }
        let range = ranges.get(index).cloned().unwrap_or(0..0);
        let clusters = clusters(paragraph, &runs, middle, range);
        let mut next = 0;
        for run in &runs {
            let count = run.glyphs.len();
            if !turned::run_is_turned(direction, run) {
                draw_runs(
                    surface,
                    fonts,
                    paragraph.text(),
                    std::slice::from_ref(run),
                    &clusters[next..next + count],
                    x,
                    y,
                );
                next += count;
                continue;
            }
            for (k, (g, advance)) in run.glyphs.iter().zip(&run.advances).enumerate() {
                let place = turned::glyph_place(direction, run, (g.x, g.y), *advance);
                // The glyph's own turn is in paragraph coordinates: move it
                // to where the paragraph is.
                let at = Affine::translate((x, y)) * place * Affine::translate((-x, -y));
                let mut one = run.clone();
                one.glyphs = vec![*g];
                one.advances = vec![*advance];
                surface.push_transform(&transform(at));
                draw_runs(
                    surface,
                    fonts,
                    paragraph.text(),
                    &[one],
                    &clusters[next + k..next + k + 1],
                    x,
                    y,
                );
                surface.pop();
            }
            next += count;
        }
    }
    super::export::pdf_decorations(surface, paragraph, x, y);
}
