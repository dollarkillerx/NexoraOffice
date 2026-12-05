//! The thumbnails of the strip, drawn once.
//!
//! Every frame used to draw every visible slide again at thumbnail size. A
//! thumbnail now goes into a small picture of its own the first time it is
//! seen, and the frame lays that picture down. The picture is kept while
//! what it was drawn from stays the same: the slide itself (compared by
//! value, which is quick for the pictures in it, they are shared), the slide
//! number it shows, the size and scale of the thumbnail, and the clock its
//! date and time fields read. A change of the colours or of the words charts
//! write clears them all.

use std::sync::Arc;

use aster_slides::Slide;
use aster_slides::fields::{Date, DateWords, Time};
use vello_cpu::kurbo::{Affine, Rect};
use vello_cpu::peniko::{ImageQuality, ImageSampler};
use vello_cpu::{Image, ImageSource, Pixmap};

use super::{FillRule, SlideView};

/// What a thumbnail was drawn from besides the slide.
#[derive(Clone, PartialEq)]
struct Context {
    number: u32,
    page: (i64, i64),
    size: (u16, u16),
    scale: f32,
    today: Date,
    time: Option<Time>,
    words: Option<Arc<DateWords>>,
    language: Option<String>,
    special_on_title: bool,
}

/// A thumbnail and what it was drawn from.
pub(super) struct Thumb {
    slide: Slide,
    context: Context,
    pub(super) pixmap: Arc<Pixmap>,
}

/// Thumbnails kept at most.
const KEPT: usize = 64;

impl SlideView {
    fn thumb_context(&self, index: usize, size: (u16, u16)) -> Context {
        let presentation = &self.presentation;
        Context {
            number: index as u32 + presentation.first_slide_number,
            page: presentation.size,
            size,
            scale: self.scale,
            today: self.today_date(),
            time: self.clock_time,
            words: self.date_words.clone(),
            language: presentation.east_asian_language.clone(),
            special_on_title: presentation.show_special_on_title,
        }
    }

    /// Slide `index` as a thumbnail in `rect` (whole pixels) of the frame
    /// being drawn.
    pub(super) fn draw_thumb(&mut self, index: usize, rect: Rect) {
        let size = (rect.width().round(), rect.height().round());
        if size.0 < 1.0 || size.1 < 1.0 || size.0 > 4096.0 || size.1 > 4096.0 {
            self.draw_slide(index, rect, false);
            return;
        }
        let size = (size.0 as u16, size.1 as u16);
        let context = self.thumb_context(index, size);
        // Comparing a slide with the copy it was drawn from is cheap next to
        // drawing it; the copy is made only when it was not.
        let cached = self
            .thumbs
            .get(&index)
            .filter(|thumb| {
                thumb.context == context && thumb.slide == self.presentation.slides[index]
            })
            .map(|thumb| thumb.pixmap.clone());
        let pixmap = match cached {
            Some(pixmap) => pixmap,
            None => {
                let pixmap = Arc::new(self.paint_thumb(index, size));
                if self.thumbs.len() >= KEPT {
                    let count = self.count();
                    self.thumbs.retain(|i, _| *i < count);
                    if self.thumbs.len() >= KEPT {
                        self.thumbs.clear();
                    }
                }
                self.thumbs.insert(
                    index,
                    Thumb {
                        slide: self.presentation.slides[index].clone(),
                        context,
                        pixmap: pixmap.clone(),
                    },
                );
                pixmap
            }
        };
        self.ctx.set_fill_rule(FillRule::NonZero);
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx.set_paint(Image {
            image: ImageSource::Pixmap(pixmap),
            sampler: ImageSampler {
                quality: ImageQuality::Low,
                ..ImageSampler::default()
            },
        });
        self.ctx
            .set_paint_transform(Affine::translate((rect.x0, rect.y0)));
        self.ctx.fill_rect(&Rect::new(
            rect.x0,
            rect.y0,
            rect.x0 + f64::from(size.0),
            rect.y0 + f64::from(size.1),
        ));
        self.ctx.set_paint_transform(Affine::IDENTITY);
    }

    /// Slide `index` drawn on its own in a picture of `size` pixels.
    fn paint_thumb(&mut self, index: usize, size: (u16, u16)) -> Pixmap {
        let page = Rect::new(0.0, 0.0, f64::from(size.0), f64::from(size.1));
        let kept = std::mem::replace(&mut self.ctx, crate::render_context(size.0, size.1));
        let mut pixmap = Pixmap::new(size.0, size.1);
        self.ctx.reset();
        self.ctx.set_fill_rule(FillRule::NonZero);
        self.ctx.set_transform(Affine::IDENTITY);
        self.draw_slide(index, page, false);
        self.ctx.flush();
        self.ctx.render(&mut pixmap, &mut self.resources);
        self.ctx = kept;
        pixmap
    }
}
