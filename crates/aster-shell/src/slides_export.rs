//! Exporting a presentation, in the window: File, Export as PDF (a small
//! dialog asks for the hidden slides and the speaker notes, then where to
//! save) and File, Export Slides as Pictures (the dialog asks for the
//! current slide or all, the width and the hidden slides, then a folder).
//!
//! The work is `aster_surface::slide_export`; it runs on a worker thread
//! from a copy of the presentation taken when OK is pressed, so editing may
//! go on. Pictures are named `<file name>-<number>.png`, the number of the
//! slide in the presentation, zero padded to the width of the largest. A
//! picture is never written over a file that is there: when a name is taken
//! the whole set takes another file name, `<file name> (2)-01.png` and so
//! on. The status bar says how many pages or pictures were written; an
//! error is explained in a dialog like the other exports'.
//!
//! The assistant's tools have no export tool for Markdown or Word, so there
//! is none for a presentation either.

use std::path::Path;
use std::sync::Arc;

use aster_platform::dialogs::{self, FileType};
use aster_shell::files;
use aster_shell::i18n::{self, Strings};
use aster_shell::office::{self, SlideNotice, SlidesTab};
use aster_shell::tabs::TabId;
use aster_shell::theme::{self, ThemeMode};
use aster_slides::Presentation;
use aster_surface::sheet_view::ChartWords;
use aster_surface::slide_export::{
    SlideExportError, SlideRenderer, SlidesPdfOptions, export_slides_pdf, exported_slides,
};
use aster_surface::slide_view::SlideStyle;

use slint::ComponentHandle;

use super::{AppWindow, Content, Shell, deliver, refresh_status, show_dialog};

/// The widths pictures can be made in, in pixels; the dialog offers them in
/// this order.
pub(crate) const WIDTHS: [u32; 3] = [1280, 1920, 3840];
/// The choice (index into [`WIDTHS`]) the dialog starts with.
const DEFAULT_WIDTH: usize = 1;

/// Which slides a set of pictures has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// The slide in front (from 0).
    Current(usize),
    All,
}

/// What an export makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Pdf {
        hidden: bool,
        notes: bool,
    },
    Pictures {
        scope: Scope,
        width: u32,
        hidden: bool,
    },
}

/// An export asked for and not yet made: a copy of what it is made from.
pub(crate) struct Job {
    presentation: Arc<Presentation>,
    kind: Kind,
    /// The file's name without its extension.
    name: String,
    style: SlideStyle,
    words: ChartWords,
    /// The local date and time the date and time fields show.
    now: super::slides_clock::Now,
}

/// Why a job was not done.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Nothing,
    Other(String),
}

impl Job {
    /// Make the export at `target`: a file for a PDF, a folder for
    /// pictures. Returns how many pages or pictures were written.
    pub(crate) fn run(&self, target: &Path) -> Result<(usize, usize), Failure> {
        match self.kind {
            Kind::Pdf { hidden, notes } => {
                let options = SlidesPdfOptions {
                    include_hidden: hidden,
                    notes,
                    title: Some(self.name.clone()).filter(|name| !name.is_empty()),
                    style: self.style.clone(),
                    chart_words: Some(self.words.clone()),
                    today: Some(self.now.date),
                    clock: Some(self.now.time),
                    ..SlidesPdfOptions::default()
                };
                let slides = exported_slides(&self.presentation, hidden).len();
                let bytes = export_slides_pdf(&self.presentation, &options, &mut |_, _| true)
                    .map_err(failure)?;
                aster_storage::write_atomically(target, &bytes)
                    .map_err(|err| Failure::Other(err.to_string()))?;
                // The pages written, not the slides: notes pages are pages.
                Ok((pdf_pages(&bytes).unwrap_or(slides), slides))
            }
            Kind::Pictures {
                scope,
                width,
                hidden,
            } => {
                let slides = match scope {
                    Scope::Current(index) => vec![index],
                    Scope::All => exported_slides(&self.presentation, hidden),
                };
                if slides.is_empty() || slides.iter().any(|i| *i >= self.presentation.slides.len())
                {
                    return Err(Failure::Nothing);
                }
                let digits = self.presentation.slides.len().to_string().len().max(2);
                let base = free_base(target, &self.name, &slides, digits)?;
                let mut renderer = SlideRenderer::new(
                    &self.presentation,
                    &self.style,
                    &Some(self.words.clone()),
                    Some(self.now.date),
                );
                let (hour, minute, second) = self.now.time;
                renderer.set_clock(hour, minute, second);
                let mut written = 0;
                for index in slides {
                    let png = renderer.png(index, width).map_err(failure)?;
                    let path = target.join(picture_name(&base, index, digits));
                    aster_storage::write_atomically(&path, &png)
                        .map_err(|err| Failure::Other(err.to_string()))?;
                    written += 1;
                }
                Ok((written, written))
            }
        }
    }
}

/// How many pages a PDF written by the exporter has, counted by opening it
/// again (its page tree is packed away where a text search cannot see it).
fn pdf_pages(bytes: &[u8]) -> Option<usize> {
    let bytes = bytes.to_vec();
    std::thread::Builder::new()
        .stack_size(aster_pdf::STACK_BYTES)
        .spawn(move || {
            aster_pdf::Document::open(bytes, "", aster_pdf::Limits::default())
                .ok()
                .map(|document| document.info().pages.len())
        })
        .ok()?
        .join()
        .ok()
        .flatten()
}

fn failure(error: SlideExportError) -> Failure {
    match error {
        SlideExportError::NothingToExport => Failure::Nothing,
        other => Failure::Other(other.to_string()),
    }
}

/// `<base>-<number>.png` for slide `index` (from 0).
fn picture_name(base: &str, index: usize, digits: usize) -> String {
    format!("{base}-{:0digits$}.png", index + 1)
}

/// A file name for a set of pictures with none of its files in `folder`:
/// `name`, else `name (2)`, `name (3)` ...
fn free_base(
    folder: &Path,
    name: &str,
    slides: &[usize],
    digits: usize,
) -> Result<String, Failure> {
    let name = clean(name);
    for n in 1..=999 {
        let base = if n == 1 {
            name.clone()
        } else {
            format!("{name} ({n})")
        };
        if !slides
            .iter()
            .any(|i| folder.join(picture_name(&base, *i, digits)).exists())
        {
            return Ok(base);
        }
    }
    Err(Failure::Other(
        std::io::Error::from(std::io::ErrorKind::AlreadyExists).to_string(),
    ))
}

/// A file name part without what a file system takes badly.
fn clean(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_owned();
    if cleaned.is_empty() {
        "slides".to_owned()
    } else {
        cleaned
    }
}

/// File, Export as PDF / Export Slides as Pictures: open the dialog.
pub(crate) fn open(ui: &AppWindow, shell: &mut Shell, pictures: bool) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    // Like the other dialogs, not while an input method composes.
    if tab.view.is_composing() {
        return;
    }
    shell.slides_export = Some((id, pictures));
    ui.set_export_pictures(pictures);
    ui.set_export_hidden(0);
    ui.set_export_notes(0);
    ui.set_export_scope(0);
    ui.set_export_width(DEFAULT_WIDTH as i32);
    let widths: Vec<slint::SharedString> = WIDTHS
        .iter()
        .map(|w| slint::SharedString::from(format!("{w} px")))
        .collect();
    ui.set_export_widths(slint::ModelRc::new(slint::VecModel::from(widths)));
    ui.set_export_open(true);
}

/// Escape or Cancel.
pub(crate) fn cancel(ui: &AppWindow, shell: &mut Shell) {
    shell.slides_export = None;
    ui.set_export_open(false);
    ui.invoke_focus_document();
}

/// OK: take the choices, close the dialog, ask where, and export.
pub(crate) fn accept(ui: &AppWindow, shell: &mut Shell) {
    let Some((id, pictures)) = shell.slides_export.take() else {
        ui.set_export_open(false);
        return;
    };
    let hidden = ui.get_export_hidden() == 1;
    let notes = ui.get_export_notes() == 1;
    let all = ui.get_export_scope() == 1;
    let width = usize::try_from(ui.get_export_width())
        .ok()
        .and_then(|i| WIDTHS.get(i))
        .copied()
        .unwrap_or(WIDTHS[DEFAULT_WIDTH]);
    ui.set_export_open(false);
    ui.invoke_focus_document();
    if shell.tabs.active_id() != Some(id) {
        return;
    }
    let strings = shell.language.strings();
    let now = shell.clock.now();
    let Some((existing, suggested)) = shell.save_target(id) else {
        return;
    };
    let Some(Content::Slides(tab)) = shell.contents.get(&id) else {
        return;
    };
    let kind = if pictures {
        let scope = if all {
            Scope::All
        } else {
            Scope::Current(tab.view.current())
        };
        Kind::Pictures {
            scope,
            width,
            hidden,
        }
    } else {
        Kind::Pdf { hidden, notes }
    };
    let name = existing
        .as_deref()
        .or(Some(suggested.as_path()))
        .and_then(Path::file_stem)
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let job = job_of(tab, kind, name, strings, now);
    // A test sets where the export goes, so that no file dialog is opened.
    #[cfg(test)]
    if let Some(target) = shell.slides_export_target.take() {
        let result = job.run(&target);
        finish(ui, shell, id, &target, kind, result);
        return;
    }
    let start = existing.unwrap_or(suggested);
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let target = if pictures {
            dialogs::pick_folder(strings.menu_export_pictures, start.parent()).await
        } else {
            let types = [FileType {
                name: strings.file_type_pdf,
                extensions: &["pdf"],
            }];
            dialogs::pick_file_to_save(
                strings.menu_export_pdf,
                &start.with_extension("pdf"),
                &types,
            )
            .await
        };
        let Some(target) = target else {
            return;
        };
        // Drawing a long presentation takes a moment.
        std::thread::spawn(move || {
            let result = job.run(&target);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| finish(ui, shell, id, &target, kind, result)),
                );
            });
        });
    });
}

/// The job for a tab: the presentation as it is now.
fn job_of(
    tab: &SlidesTab,
    kind: Kind,
    name: String,
    strings: &Strings,
    now: super::slides_clock::Now,
) -> Job {
    Job {
        presentation: tab.view.presentation().clone(),
        kind,
        name,
        style: office::slide_style(&theme::Tokens::of(ThemeMode::Light), strings),
        words: tab.chart_words.clone(),
        now,
    }
}

/// An export is done: say how much was written, or why not.
fn finish(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    target: &Path,
    kind: Kind,
    result: Result<(usize, usize), Failure>,
) {
    let strings = shell.language.strings();
    match result {
        Ok((count, slides)) => {
            if let Some(Content::Slides(tab)) = shell.contents.get_mut(&id) {
                tab.notice = Some(match kind {
                    Kind::Pdf { .. } if count != slides => SlideNotice::ExportedPagesOfSlides {
                        slides,
                        pages: count,
                    },
                    Kind::Pdf { .. } => SlideNotice::ExportedPages(count),
                    Kind::Pictures { .. } => SlideNotice::ExportedPictures(count),
                });
            }
            refresh_status(ui, shell);
        }
        Err(Failure::Nothing) => {
            let title = i18n::fill(strings.export_failed, "name", &files::display_name(target));
            show_dialog(ui, shell, 2, title, strings.export_nothing.to_owned());
        }
        Err(Failure::Other(why)) => {
            let title = i18n::fill(strings.export_failed, "name", &files::display_name(target));
            show_dialog(ui, shell, 2, title, why);
        }
    }
}
