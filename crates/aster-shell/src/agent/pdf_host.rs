//! The tools on PDF tabs, as the assistant's and MCP's thread runs them.
//!
//! A PDF's text comes from the tab's worker process, asynchronously: the
//! pages are asked for on the interface thread (`PdfTab::tool_begin`), the
//! answers arrive there as events like the pages the viewer draws, and this
//! thread asks again every few milliseconds whether they are all in. The
//! interface thread is never blocked; only this thread waits, for a bounded
//! time. The orchestration is written against [`PdfAccess`] so that the same
//! code runs on the window ([`TabAccess`]) and, in tests, on a tab fed by
//! a script.

use std::time::{Duration, Instant};

use aster_pdf::OutlineItem;
use aster_shell::pdf_tools;
use serde_json::Value;

use super::*;

/// How long a read waits for the worker (it may have to start its process
/// again, and each page may take a while).
const READ_WAIT: Duration = Duration::from_secs(40);
/// How long the outline is waited for.
const OUTLINE_WAIT: Duration = Duration::from_secs(10);
/// How often the answer is looked for.
const POLL: Duration = Duration::from_millis(25);
/// A search reads the pages this many at a time.
const SEARCH_CHUNK: usize = 100;

/// Where the pages of a read stand.
pub(crate) enum Pages {
    /// All of them are in: the text of each, in the order asked.
    Ready(Vec<String>),
    Waiting,
    /// The worker gave up on the file.
    Failed,
}

/// What the tools need of a PDF tab, each call quick.
pub(crate) trait PdfAccess {
    /// The number of pages.
    fn page_count(&self) -> Result<usize, String>;
    /// Start reading these pages (0-based).
    fn begin(&self, pages: &[usize]) -> Result<(), String>;
    /// Whether the pages started with `begin` have arrived.
    fn poll(&self, pages: &[usize]) -> Pages;
    /// Done with the pages.
    fn end(&self);
    /// The bookmarks, once the worker has sent them.
    fn outline(&self) -> Result<Option<Vec<OutlineItem>>, String>;
    /// The selected text and the page in front (0-based).
    fn selection(&self) -> Result<(String, usize), String>;
}

/// Run a tool on a PDF. Every tool of the catalogue is answered, the ones
/// that need the document's text by waiting for the worker.
pub(crate) fn run(access: &dyn PdfAccess, tool: &str, args: &Value) -> Result<String, String> {
    match tool {
        "read_pdf" => {
            let total = access.page_count()?;
            let plan = pdf_tools::plan(args, total)?;
            let pages = plan.pages();
            let texts = read(access, &pages, READ_WAIT)?;
            let text_of = |page: usize| texts.get(page.checked_sub(plan.first)?).cloned();
            Ok(pdf_tools::read_result(plan, &text_of))
        }
        "search_document" => {
            let total = access.page_count()?;
            if args["query"].as_str().is_none_or(|q| q.is_empty()) {
                return Err("`query` must be some text to look for".to_owned());
            }
            let searched = total.min(pdf_tools::MAX_SEARCH_PAGES);
            let mut texts: Vec<(usize, String)> = Vec::new();
            let all: Vec<usize> = (0..searched).collect();
            for chunk in all.chunks(SEARCH_CHUNK) {
                let read = read(access, chunk, READ_WAIT)?;
                texts.extend(chunk.iter().map(|page| page + 1).zip(read));
            }
            pdf_tools::search(args, &texts, total)
        }
        "get_outline" => {
            let total = access.page_count()?;
            let start = Instant::now();
            let result = loop {
                match access.outline() {
                    Ok(Some(items)) => break Ok(pdf_tools::outline(&items, total)),
                    Ok(None) if start.elapsed() > OUTLINE_WAIT => {
                        break Err(
                            "the PDF's outline is not ready yet; try again in a moment".to_owned()
                        );
                    }
                    Ok(None) => std::thread::sleep(POLL),
                    Err(error) => break Err(error),
                }
            };
            access.end();
            result
        }
        "get_selection" => {
            let total = access.page_count()?;
            let (text, page) = access.selection()?;
            Ok(pdf_tools::selection(&text, page, total))
        }
        other => Err(pdf_tools::refuse(other)),
    }
}

/// The text of `pages`, waiting at most `wait` for the worker.
fn read(access: &dyn PdfAccess, pages: &[usize], wait: Duration) -> Result<Vec<String>, String> {
    access.begin(pages)?;
    let start = Instant::now();
    let result = loop {
        match access.poll(pages) {
            Pages::Ready(texts) => break Ok(texts),
            Pages::Failed => {
                break Err("the PDF could not be read: its worker process gave up".to_owned());
            }
            Pages::Waiting if start.elapsed() > wait => {
                break Err(
                    "the PDF's text was not ready in time; try again, perhaps with fewer pages"
                        .to_owned(),
                );
            }
            Pages::Waiting => std::thread::sleep(POLL),
        }
    };
    access.end();
    result
}

/// The tab `id` on the interface thread, reached through `link`.
pub(crate) struct TabAccess<'a, L: UiLink> {
    pub link: &'a L,
    pub id: TabId,
}

impl<L: UiLink> TabAccess<'_, L> {
    fn with<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut aster_shell::pdf::PdfTab, bool) -> R + Send + 'static,
    ) -> Result<R, String> {
        let id = self.id;
        on_ui(self.link, UI_WAIT, move |_, shell| {
            let in_front = shell.tabs.active_id() == Some(id);
            match shell.contents.get_mut(&id) {
                Some(Content::Pdf(tab)) => Ok(job(tab, in_front)),
                _ => Err("the document was closed".to_owned()),
            }
        })
        .unwrap_or_else(|| Err(NO_ANSWER.to_owned()))
    }
}

impl<L: UiLink> PdfAccess for TabAccess<'_, L> {
    fn page_count(&self) -> Result<usize, String> {
        self.with(|tab, _| tab.info.pages.len())
    }

    fn begin(&self, pages: &[usize]) -> Result<(), String> {
        let pages = pages.to_vec();
        self.with(move |tab, _| tab.tool_begin(&pages))
    }

    fn poll(&self, pages: &[usize]) -> Pages {
        let pages = pages.to_vec();
        let state = self.with(move |tab, _| match tab.tool_state() {
            aster_shell::pdf::ToolState::Ready => Pages::Ready(
                pages
                    .iter()
                    .map(|page| tab.tool_text(*page).unwrap_or_default().to_owned())
                    .collect(),
            ),
            aster_shell::pdf::ToolState::Waiting => Pages::Waiting,
            aster_shell::pdf::ToolState::Failed => Pages::Failed,
        });
        // A closed tab, or an interface that did not answer, is a failure
        // here: the next step would only wait again.
        state.unwrap_or(Pages::Failed)
    }

    fn end(&self) {
        let _ = self.with(|tab, in_front| {
            if tab.tool_done() && !in_front {
                tab.suspend();
            }
        });
    }

    fn outline(&self) -> Result<Option<Vec<OutlineItem>>, String> {
        self.with(|tab, _| {
            let items = tab.outline_items().map(<[OutlineItem]>::to_vec);
            if items.is_none() {
                tab.ask_outline();
            }
            items
        })
    }

    fn selection(&self) -> Result<(String, usize), String> {
        self.with(|tab, _| (tab.view.selected_text(), tab.view.current()))
    }
}
