//! A presentation as a PDF and as pictures.
//!
//! [`export_slides_pdf`] writes one page per slide, the page as big as the
//! slide (EMU to points), hidden slides left out unless asked for, each slide
//! in its final state (no animation steps), optionally followed by pages
//! with its speaker notes. What is vector and what is a picture in the PDF is
//! told in the module doc of `slide_view/export.rs`: text is text, shapes are
//! paths, shadows, rectangular gradients, tiled picture fills and charts are
//! pictures of themselves.
//!
//! [`SlideRenderer`] draws slides at a pixel width to PNG, as the window draws
//! them (and as `render_office` does) but without prompts or selection.
//!
//! Nothing here keeps global state; both can run on any thread, from a copy
//! of the presentation.

use std::collections::HashMap;
use std::sync::Arc;

use aster_slides::Presentation;
use krilla::action::{Action, LinkAction};
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::destination::{Destination, XyzDestination};
use krilla::geom::{Point, Rect as PdfRect};
use krilla::metadata::Metadata;
use krilla::page::PageSettings;
use krilla::{Document, SerializeSettings};

use crate::sheet_view::ChartWords;
use crate::slide_view::{
    MAX_PICTURE_WIDTH, NotesPages, PdfLink, PdfState, PdfTarget, SlideStyle, SlideView,
};

/// Why an export did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlideExportError {
    /// No slide to export: the presentation has none, or only hidden ones
    /// and they were left out, or the slide asked for does not exist.
    NothingToExport,
    /// The progress callback asked to stop.
    Cancelled,
    /// The picture could not be made or encoded.
    Picture(String),
    /// The PDF could not be written.
    Pdf(String),
}

impl std::fmt::Display for SlideExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NothingToExport => f.write_str("there is no slide to export"),
            Self::Cancelled => f.write_str("the export was cancelled"),
            Self::Picture(why) => write!(f, "cannot make the picture: {why}"),
            Self::Pdf(why) => write!(f, "cannot write the PDF: {why}"),
        }
    }
}

impl std::error::Error for SlideExportError {}

/// What the export is asked for, and what the slides need to draw their
/// words.
#[derive(Clone, Debug)]
pub struct SlidesPdfOptions {
    /// Slides hidden from the show are on pages too.
    pub include_hidden: bool,
    /// The speaker notes of a slide that has some, as text on pages after
    /// the slide's (as many as they need, of the slide's size).
    pub notes: bool,
    /// The document's title; the file's name is what the window gives.
    pub title: Option<String>,
    /// A BCP 47 tag of the document's language.
    pub language: Option<String>,
    /// Resolution of the parts that are pictures (shadows, some gradients,
    /// tiled picture fills), dots to the inch; 192 (twice the 96 of a
    /// screen) unless set; kept between 72 and 576.
    pub picture_dpi: f32,
    /// Today for date fields (year, month, day); the system's date (UTC)
    /// when not set.
    pub today: Option<(i32, u32, u32)>,
    /// The time of day for time fields (hour, minute, second); fields with a
    /// time keep the file's text when not set.
    pub clock: Option<(u32, u32, u32)>,
    /// The words boxes of pictures that are not shown carry.
    pub style: SlideStyle,
    /// The words charts write themselves.
    pub chart_words: Option<ChartWords>,
}

impl Default for SlidesPdfOptions {
    fn default() -> Self {
        Self {
            include_hidden: false,
            notes: false,
            title: None,
            language: None,
            picture_dpi: 192.0,
            today: None,
            clock: None,
            style: SlideStyle::default(),
            chart_words: None,
        }
    }
}

/// The slides a PDF has pages for, in order.
pub fn exported_slides(presentation: &Presentation, include_hidden: bool) -> Vec<usize> {
    presentation
        .slides
        .iter()
        .enumerate()
        .filter(|(_, slide)| include_hidden || !slide.hidden)
        .map(|(index, _)| index)
        .collect()
}

/// A view for drawing, with the words and the date of the options.
fn view_for(
    presentation: &Arc<Presentation>,
    style: &SlideStyle,
    chart_words: &Option<ChartWords>,
    today: Option<(i32, u32, u32)>,
) -> SlideView {
    let mut view = SlideView::new(presentation.clone());
    view.set_style(style.clone());
    if let Some(words) = chart_words {
        view.set_chart_words(words.clone());
    }
    if let Some((year, month, day)) = today {
        view.set_today(year, month, day);
    }
    view
}

/// Export `presentation` as a PDF. `progress(done, total)` is called before
/// each slide (and once at the end) and stops the export by returning false.
pub fn export_slides_pdf(
    presentation: &Arc<Presentation>,
    options: &SlidesPdfOptions,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Vec<u8>, SlideExportError> {
    export(presentation, options, progress, true)
}

fn export(
    presentation: &Arc<Presentation>,
    options: &SlidesPdfOptions,
    progress: &mut dyn FnMut(usize, usize) -> bool,
    compress: bool,
) -> Result<Vec<u8>, SlideExportError> {
    let mut view = view_for(
        presentation,
        &options.style,
        &options.chart_words,
        options.today,
    );
    if let Some((hour, minute, second)) = options.clock {
        view.set_clock(hour, minute, second);
    }
    let presentation = view.presentation().clone();
    let slides = exported_slides(&presentation, options.include_hidden);
    if slides.is_empty() {
        return Err(SlideExportError::NothingToExport);
    }
    let (width, height) = view.page_points();
    let settings = || PageSettings::from_wh(width as f32, height as f32);
    // The notes first, to know which page every slide is on.
    let mut notes: Vec<Option<NotesPages>> = Vec::with_capacity(slides.len());
    let mut first_page: Vec<usize> = Vec::with_capacity(slides.len());
    let mut page = 0;
    for (n, &index) in slides.iter().enumerate() {
        if !progress(n, slides.len() * 2) {
            return Err(SlideExportError::Cancelled);
        }
        first_page.push(page);
        page += 1;
        let laid = if options.notes {
            presentation.slides[index]
                .notes
                .as_deref()
                .filter(|text| !text.trim().is_empty())
                .map(|text| view.notes_pages(text))
        } else {
            None
        };
        page += laid.as_ref().map_or(0, NotesPages::count);
        notes.push(laid);
    }
    let by_id: HashMap<u64, usize> = slides
        .iter()
        .enumerate()
        .map(|(n, &index)| (presentation.slides[index].id, n))
        .collect();
    let serialize = SerializeSettings {
        compress_content_streams: compress,
        enable_tagging: false,
        ..SerializeSettings::default()
    };
    let mut pdf = Document::new_with(serialize);
    let mut state = PdfState::default();
    for (n, &index) in slides.iter().enumerate() {
        if !progress(slides.len() + n, slides.len() * 2) {
            return Err(SlideExportError::Cancelled);
        }
        let page_settings =
            settings().ok_or(SlideExportError::Pdf("the page has no size".into()))?;
        let mut pdf_page = pdf.start_page_with(page_settings);
        let mut surface = pdf_page.surface();
        let links = view.pdf_page(
            index,
            &mut state,
            &mut surface,
            f64::from(options.picture_dpi.clamp(72.0, 576.0)),
        );
        surface.finish();
        for link in &links {
            if let Some(annotation) = annotation(link, n, &first_page, &by_id) {
                pdf_page.add_annotation(annotation);
            }
        }
        pdf_page.finish();
        if let Some(laid) = &notes[n] {
            for k in 0..laid.count() {
                let page_settings =
                    settings().ok_or(SlideExportError::Pdf("the page has no size".into()))?;
                let mut notes_page = pdf.start_page_with(page_settings);
                let mut surface = notes_page.surface();
                view.pdf_notes_page(laid, k, &mut state, &mut surface);
                surface.finish();
                notes_page.finish();
            }
        }
        // One slide's laid-out text is not needed again.
        view.forget_laid();
    }
    let mut metadata = Metadata::new().creator("Aster Office".into());
    if let Some(title) = options.title.as_deref().filter(|t| !t.trim().is_empty()) {
        metadata = metadata.title(title.to_owned());
    }
    if let Some(language) = options.language.as_deref().filter(|l| !l.trim().is_empty()) {
        metadata = metadata.language(language.to_owned());
    }
    pdf.set_metadata(metadata);
    let bytes = pdf
        .finish()
        .map_err(|err| SlideExportError::Pdf(format!("{err:?}")))?;
    progress(slides.len() * 2, slides.len() * 2);
    Ok(bytes)
}

/// The annotation of a link on the page of the `n`th exported slide.
fn annotation(
    link: &PdfLink,
    n: usize,
    first_page: &[usize],
    by_id: &HashMap<u64, usize>,
) -> Option<Annotation> {
    let [x0, y0, x1, y1] = link.rect;
    let area = PdfRect::from_ltrb(x0 as f32, y0 as f32, x1 as f32, y1 as f32)?;
    let page_of = |slide: usize| first_page.get(slide).copied();
    let jump = |slide: Option<usize>| {
        let page = page_of(slide?)?;
        Some(Target::Destination(Destination::Xyz(XyzDestination::new(
            page,
            Point::from_xy(0.0, 0.0),
        ))))
    };
    let last = first_page.len().checked_sub(1)?;
    let target = match &link.target {
        PdfTarget::Url(url) => Some(Target::Action(Action::Link(LinkAction::new(url.clone())))),
        PdfTarget::SlideId(id) => jump(by_id.get(id).copied()),
        PdfTarget::Next => jump((n < last).then_some(n + 1)),
        PdfTarget::Previous => jump(n.checked_sub(1)),
        PdfTarget::First => jump(Some(0)),
        PdfTarget::Last => jump(Some(last)),
    }?;
    Some(Annotation::new_link(
        LinkAnnotation::new(area, target),
        None,
    ))
}

/// The size in pixels of a slide picture `width` pixels wide asked for:
/// the height from the slide's proportions, both kept within what the
/// renderer draws (8192 wide, 16384 high).
pub fn picture_size(presentation: &Presentation, width: u32) -> (u32, u32) {
    let (sw, sh) = presentation.size;
    let (sw, sh) = (sw.max(1) as f64, sh.max(1) as f64);
    let mut w = f64::from(width.clamp(16, MAX_PICTURE_WIDTH));
    let mut h = (w * sh / sw).round();
    if h > 16_384.0 {
        h = 16_384.0;
        w = (h * sw / sh).round();
    }
    (w.max(1.0) as u32, h.max(1.0) as u32)
}

/// Slides drawn to pictures one after the other, with the fonts and the
/// decoded pictures kept between them.
pub struct SlideRenderer {
    view: SlideView,
}

impl SlideRenderer {
    pub fn new(
        presentation: &Arc<Presentation>,
        style: &SlideStyle,
        chart_words: &Option<ChartWords>,
        today: Option<(i32, u32, u32)>,
    ) -> Self {
        Self {
            view: view_for(presentation, style, chart_words, today),
        }
    }

    /// Tell the renderer the time of day (hour, minute, second) for time
    /// fields; they keep the file's text without it.
    pub fn set_clock(&mut self, hour: u32, minute: u32, second: u32) {
        self.view.set_clock(hour, minute, second);
    }

    /// How many slides there are.
    pub fn count(&self) -> usize {
        self.view.count()
    }

    /// Slide `index` (from 0) as PNG bytes `width` pixels wide.
    pub fn png(&mut self, index: usize, width: u32) -> Result<Vec<u8>, SlideExportError> {
        if index >= self.view.count() {
            return Err(SlideExportError::NothingToExport);
        }
        let pixmap = self
            .view
            .render_pixmap(index, width)
            .map_err(SlideExportError::Picture)?;
        pixmap
            .into_png()
            .map_err(|err| SlideExportError::Picture(err.to_string()))
    }
}

/// Slide `index` as PNG bytes `width` pixels wide; for one picture.
pub fn render_slide_png(
    presentation: &Arc<Presentation>,
    index: usize,
    width: u32,
) -> Result<Vec<u8>, SlideExportError> {
    SlideRenderer::new(presentation, &SlideStyle::default(), &None, None).png(index, width)
}

#[cfg(test)]
#[path = "slide_export_tests.rs"]
mod tests;
