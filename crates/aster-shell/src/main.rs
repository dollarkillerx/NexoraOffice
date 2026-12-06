//! The Aster Office shell: binds the shell logic in the library half of this
//! crate to the Slint UI under `ui/`, and hosts the custom-drawn text surface
//! from `aster-surface` in Writer and Markdown tabs.
//!
//! Input-method events never reach a Slint `FocusScope`, so they are taken from
//! winit through Slint's `unstable-winit-030` window-event hook, exactly as the
//! Phase 0 gate G1 spike does.
//!
//! Files are read and written on worker threads. Their results come back to
//! this thread through the event loop.
//!
//! Every Markdown document with unsaved changes has a recovery record. Its
//! edits go to the record writer's thread as they are made; this thread never
//! waits for the disk. A record is deleted when its document is saved or
//! closed, so the records found at start-up are what a crash left behind, and
//! the user is asked what to do with them.
//!
//! A Markdown tab shows its source, its preview, or both side by side. The
//! source is highlighted as it is typed; the preview is laid out on a worker
//! thread shortly after typing stops, and only drawn here.

// Counts allocations in a PDF child process (a no-op elsewhere), so the
// child can end itself when it passes its memory budget.
#[global_allocator]
static ALLOCATOR: aster_pdf::child::Budgeted = aster_pdf::child::Budgeted;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use aster_markdown::format::Styles;
use aster_markdown::{DecodeError, Encoding, Rope, SavePoint, TextFormat};
use aster_platform::dialogs::{self, FileType};
use aster_shell::cli::{self, Options};
use aster_shell::files::{self, Dropped, LoadError};
use aster_shell::i18n::{self, Language};
use aster_shell::icons::Icon;
use aster_shell::office::{self, SheetTab, SlidesTab};
use aster_shell::pdf::{self, PdfTab};
use aster_shell::recovery::{self, Age, Candidate, RecordInfo};
use aster_shell::review;
use aster_shell::settings::{self, Settings};
use aster_shell::sidebar::{self, Look, SIDEBAR_RECENT};
use aster_shell::stats::{ImeState, TextStats, group_digits};
use aster_shell::tabs::{DocKind, TabId, Tabs};
use aster_shell::theme::{self, Rgba, ThemeMode};
use aster_shell::toolbar::{self, CellLook, Command, Control, ViewMode, ViewState, zoom_step};
use aster_shell::toolbar_overflow::{self, Slot, SlotKind, slot_of};
use aster_shell::writer_tab::{DocTab, shown_style_name};
use aster_storage::{
    Contents, Event, FileState, Fingerprint, RecordKey, RecordWriter, RecoveryRoot,
};
use aster_surface::cell_editor::EditMode;
use aster_surface::host::{self, to_px};
use aster_surface::preview::{PreviewBuilder, PreviewLayout, PreviewWorker};
use aster_surface::{ImeEvent, Surface};
use aster_workspace::{
    FileTree, Filter, RecentFiles, Row, RowKind, Store, WorkspaceState, read_folder,
};
use chrono::Local;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{
    CloseRequestResponse, Color, ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode,
    VecModel,
};

use aster_shell::content::{
    self, DiskWarning, Format, JournalStep, MarkdownEditor, Opened, Prepared, ReplaceJob,
    SearchJob, rope_bytes,
};

slint::include_modules!();

#[cfg(test)]
#[path = "../../aster-ooxml/tests/common/docx_sample.rs"]
mod docx_sample;
mod frames;

mod activity_ui;
mod agent;
mod colour_dialog;
mod inline_ai_ui;
mod sheet_cells_text;
mod sheet_cells_ui;
mod sheet_clip_text;
mod sheet_clip_ui;
mod sheet_data;
mod sheet_files;
mod sheet_files_text;
mod sheet_objects_ui;
mod sheet_pdf_ui;
mod slides_anim;
mod slides_arrange;
mod slides_cells;
mod slides_chars;
mod slides_clip;
mod slides_clock;
mod slides_context;
mod slides_deck;
mod slides_dialogs;
mod slides_export;
mod slides_fill;
mod slides_fill_text;
mod slides_find;
mod slides_form;
mod slides_guides;
mod slides_insert;
mod slides_links;
mod slides_para;
mod slides_picture;
mod slides_presenter;
mod slides_reshape;
mod slides_shadow;
mod slides_shapes;
mod slides_show;
mod slides_table;
mod slides_text;
mod slides_ui;
mod tab_dialogs;
mod writer_borders;
mod writer_dialogs;
mod writer_lists;
mod writer_marginal;
mod writer_nav;
mod writer_shapes;
mod writer_styles;
mod writer_ui;

#[cfg(target_os = "macos")]
mod macos;

const CARET_BLINK: Duration = Duration::from_millis(530);
/// Documents up to this size get their first preview laid out at once, on
/// this thread, instead of an empty pane while the worker does it.
const PREVIEW_AT_ONCE: usize = 256 * 1024;
/// How long typing has to pause before the preview is laid out again.
const PREVIEW_DELAY: Duration = Duration::from_millis(250);
/// Width kept free for the window buttons when the tab strip is the title bar.
const WINDOW_BUTTONS_INSET: f32 = 76.0;
/// Two clicks on the same folder closer together than this are one double
/// click: the folder opens (or closes) once.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
/// Extensions offered in the open and save dialogs.
const TEXT_EXTENSIONS: &[&str] = &["md", "markdown", "txt"];
/// Everything the open dialog offers at once.
const SUPPORTED_EXTENSIONS: &[&str] = &[
    "md", "markdown", "txt", "docx", "docm", "xlsx", "xlsm", "csv", "tsv", "pptx", "pptm", "pdf",
];

/// What a tab holds. Untitled Sheets, Slides and PDF tabs hold nothing yet.
enum Content {
    // Boxed: each is several kilobytes, and tabs are moved around.
    /// A Word document: from a file or a new one.
    Doc(Box<DocTab>),
    Markdown(Box<MarkdownEditor>),
    /// A workbook from a file or a new one.
    Sheet(Box<SheetTab>),
    /// A presentation from a file or a new one.
    Slides(Box<SlidesTab>),
    /// A PDF file, read-only.
    Pdf(Box<PdfTab>),
}

impl Content {
    /// What the frame log calls this kind of document.
    fn kind(&self) -> &'static str {
        match self {
            Content::Doc(_) => "writer",
            Content::Markdown(_) => "markdown",
            Content::Sheet(_) => "sheet",
            Content::Slides(_) => "slides",
            Content::Pdf(_) => "pdf",
        }
    }

    fn surface(&mut self) -> &mut dyn Surface {
        match self {
            Content::Doc(tab) => &mut tab.view,
            Content::Markdown(editor) => &mut editor.surface,
            Content::Sheet(tab) => &mut tab.view,
            Content::Slides(tab) => &mut tab.view,
            Content::Pdf(tab) => &mut tab.view,
        }
    }

    fn stats(&self) -> TextStats {
        match self {
            Content::Markdown(editor) => editor.stats,
            Content::Doc(tab) => tab.stats,
            Content::Sheet(_) | Content::Slides(_) | Content::Pdf(_) => TextStats::default(),
        }
    }

    /// The file a tab shows, if it came from one.
    fn path(&self) -> Option<&Path> {
        match self {
            Content::Markdown(editor) => editor.path.as_deref(),
            Content::Sheet(tab) => tab.path.as_deref(),
            Content::Slides(tab) => tab.path.as_deref(),
            Content::Pdf(tab) => Some(&tab.path),
            Content::Doc(tab) => tab.path.as_deref(),
        }
    }
}

/// What the question on screen is about.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pending {
    /// Closing a tab whose document has unsaved changes.
    CloseTab(TabId),
    /// Quitting while documents have unsaved changes.
    Quit,
    /// A recent file is no longer there; it may be taken off the list.
    MissingRecent(PathBuf),
    /// Another program changed the file of a document with unsaved changes;
    /// what the file holds now waits in `Shell::disk_loaded`.
    DiskChanged(TabId),
    /// Saving failed because the file's encoding cannot hold a character;
    /// it may be saved in UTF-8 instead.
    SaveInUtf8 {
        id: TabId,
        path: PathBuf,
        after: AfterSave,
    },
    /// Moving this file or folder to the trash, once confirmed.
    Trash(PathBuf),
    /// Saving a CSV tab whose workbook holds more than a file of fields can:
    /// keep it CSV, or save it as an Excel workbook.
    CsvLoss {
        id: TabId,
        path: PathBuf,
        after: AfterSave,
    },
    /// Saving a CSV tab failed because its encoding cannot hold a character;
    /// it may be saved in UTF-8 instead.
    CsvUtf8 {
        id: TabId,
        path: PathBuf,
        after: AfterSave,
    },
}

/// What happens once a save has succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterSave {
    Nothing,
    CloseTab,
}

/// What became of a request to close a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closing {
    Closed,
    /// The document has unsaved changes; the user has to say what to do.
    NeedsAnswer(TabId),
    NoSuchTab,
}

/// Everything a worker thread needs to write a document, and what to tell the
/// document afterwards.
struct SaveJob {
    id: TabId,
    path: PathBuf,
    text: Rope,
    format: TextFormat,
    point: SavePoint,
}

/// A PDF file being opened: its worker, until the file is open or fails.
struct PdfLoad {
    path: PathBuf,
    /// None when the child process could not be started: the failure is
    /// reported as an event.
    worker: Option<aster_pdf::Worker>,
}

struct Shell {
    tabs: Tabs,
    contents: HashMap<TabId, Content>,
    tokens: theme::Tokens,
    language: Language,
    ime: ImeState,
    caret_on: bool,
    last_blink: Instant,
    pending: Option<Pending>,
    /// The file's new content, while the user decides whether to load it.
    disk_loaded: Option<(TabId, files::Loaded)>,
    /// Files behind open documents are being looked at on another thread.
    checking_disk: bool,
    /// What the one-line question on screen is about.
    prompt: Option<Prompt>,
    /// Where a selection is being dragged past the preview's edge, in
    /// physical pixels, while `drag_timer` scrolls it.
    preview_drag_at: Option<(f64, f64)>,
    /// Counts double and triple clicks in the source and the preview.
    clicks: content::ClickCounter,
    drag_timer: Timer,
    /// What the encoding question is about, and the encodings it offers.
    encoding_for: Option<(EncodingFor, Vec<Encoding>)>,
    /// Writes recovery records. `None` when the system gives no folder for
    /// them; documents are then not protected against a crash.
    writer: Option<RecordWriter>,
    next_key: RecordKey,
    /// Records found at start-up that the user has not decided about yet.
    candidates: Vec<Candidate>,
    /// Lays out Markdown previews. `None` in tests.
    previews: Option<PreviewWorker>,
    /// The heading level the toolbar's paragraph style field shows.
    shown_heading: u8,
    /// The styles the toolbar shows pressed.
    shown_styles: Styles,
    /// How the toolbar shows the active cell of a workbook.
    shown_cell: CellLook,
    /// The autofilter list open on screen: the column and what it offers.
    filter_list: Option<office::FilterList>,
    /// The "Move or Copy" question open: the sheet, and what each place in
    /// its list means (before which sheet; `None` for the end).
    move_copy: Option<(usize, Vec<Option<usize>>)>,
    /// The drop-down list open on screen: its cell and its values.
    dropdown: Option<(aster_sheets::CellRef, Vec<String>)>,
    /// The cell under the pointer, to show its note.
    hover_cell: Option<aster_sheets::CellRef>,
    /// The functions, names and signature offered while a formula is typed.
    hints: aster_shell::formula_hints::FormulaHints,
    /// Lays out a small document's first preview on this thread, so the
    /// pane is never shown empty. Made and warmed up on a worker thread at
    /// start-up; `None` until then.
    preview_builder: Option<PreviewBuilder>,
    /// Files being read and prepared on a worker thread.
    opening: Vec<PathBuf>,
    /// PDF files being opened, by the token their worker's events carry.
    pdf_loads: HashMap<u64, PdfLoad>,
    next_pdf_token: u64,
    /// The PDF page and zoom the toolbar and status bar show.
    shown_pdf: Option<(usize, u32)>,
    /// The same for a Word document.
    shown_doc: Option<(usize, u32)>,
    /// Runs once typing has paused, to count a Word document's words.
    doc_count_timer: Timer,
    /// What the last copy from a Word document put on the clipboard: the
    /// text, the formatted paragraphs and the tab they came from (a
    /// document closed and opened again is another tab, so another
    /// document).
    doc_clip: Option<(String, Vec<aster_writer::Block>, TabId)>,
    /// What the last copy from a presentation put on the clipboard: shapes
    /// or a slide, with the text that went on the system clipboard (see
    /// `slides_clip`).
    slide_clip: Option<slides_clip::SlideClipboard>,
    /// What the colour dialog is open for, and in which tab.
    colour_for: Option<(TabId, colour_dialog::ColourFor)>,
    /// What the Line Spacing Options dialog of a presentation was opened with.
    slide_spacing: Option<slides_text::SpacingState>,
    /// The insert table dialog is open for this presentation.
    slide_table_for: Option<TabId>,
    /// The gradient, transparency and adjust dialogs of a presentation that
    /// are open (see `slides_fill` and `slides_insert`).
    shape_dialogs: slides_fill::ShapeDialogs,
    /// The form dialog of a presentation (bullets, indents, text box, border
    /// style, cell margins, character spacing, more fonts) that is open.
    slide_form: Option<slides_form::Open>,
    /// The form dialog of a workbook's data commands (conditional formats,
    /// data validation, sort, filter conditions) that is open.
    data_form: Option<sheet_data::Open>,
    /// The tab that was in front when the window last looked: the dialogs
    /// of a presentation close when it changes.
    dialog_tab: Option<TabId>,
    /// The system input method is switched off because a slide show runs.
    ime_off_for_show: bool,
    /// The dialogs of the deck and the links of a presentation (see
    /// `slides_deck`), and the slide show's clock and timer (see
    /// `slides_show`).
    deck: slides_deck::DeckState,
    slide_show: slides_show::ShowDriver,
    /// The animation pane's selection and what it showed (see `slides_anim`).
    anim: slides_anim::AnimState,
    /// The local date and time the presentations are given, and its timer
    /// (see `slides_clock`).
    clock: slides_clock::ClockDriver,
    /// The export dialog is open for this presentation (true: pictures).
    slides_export: Option<(TabId, bool)>,
    /// A test's answer to where the export goes, so no file dialog opens.
    #[cfg(test)]
    slides_export_target: Option<PathBuf>,
    /// The import settings of a CSV tab, while their dialog is open.
    csv_import: Option<sheet_files::Import>,
    sheet_pdf: Option<sheet_pdf_ui::Open>,
    /// A test's answer to where a CSV export or a save as workbook goes.
    #[cfg(test)]
    sheet_export_target: Option<PathBuf>,
    /// Where a selection in a Word document is being dragged past the
    /// window's edge, in physical pixels, while `drag_timer` scrolls it.
    doc_drag_at: Option<(f64, f64)>,
    /// The PDF tab in front, as far as the workers know: the one not
    /// suspended.
    fronted_pdf: Option<TabId>,
    /// Runs once typing has paused, to bring the preview up to date.
    preview_timer: Timer,
    /// Runs once typing has paused, to search again with the find bar open.
    find_timer: Timer,
    /// Files opened or saved lately. What is read from disk at start-up is
    /// merged in when it arrives; until then nothing is written back.
    recent: RecentFiles,
    recent_loaded: bool,
    /// The folder in the sidebar.
    tree: Option<FileTree>,
    /// The built-in assistant and MCP; set up once the window exists.
    ai: Option<agent::Assistant>,
    /// The prompt of AI at the caret (Cmd+Shift+I).
    inline_ai: inline_ai_ui::Inline,
    /// The headings of the Markdown document in front, for the sidebar's
    /// outline, and which document and text version they are of.
    outline: Vec<aster_markdown::structure::Heading>,
    outline_of: Option<(TabId, u64)>,
    outline_timer: Timer,
    /// The link dialog is open for this tab, over this range of its text as
    /// it was at this version, for an image or not.
    link_edit: Option<(TabId, std::ops::Range<usize>, u64, bool)>,
    /// The link dialog is open for this Word document; and the insert table
    /// dialog, and the split cell dialog.
    doc_link_for: Option<TabId>,
    doc_table_for: Option<TabId>,
    doc_split_for: Option<TabId>,
    /// The page setup dialog is open for this Word document: what it was
    /// shown from, and which sections it applies to.
    doc_page: Option<writer_ui::PageDialogState>,
    /// The page number format dialog is open for this Word document.
    doc_numbering: Option<writer_marginal::NumberState>,
    /// The table of contents dialog is open for this Word document.
    doc_toc: Option<writer_nav::TocState>,
    /// The Bookmarks dialog is open for this Word document.
    doc_bookmarks: Option<writer_nav::BookmarkState>,
    /// The Styles dialog is open for this Word document.
    doc_styles: Option<writer_styles::StylesState>,
    /// The Tabs dialog is open for this Word document.
    doc_tabs: Option<writer_styles::TabsState>,
    /// The Define List Levels dialog is open for this Word document.
    doc_levels: Option<writer_lists::LevelsState>,
    /// The paragraph, font, borders and shading, and row height and column
    /// width dialogs are open for a Word document, with what they were
    /// opened with.
    doc_para: Option<writer_dialogs::ParaState>,
    doc_font: Option<writer_dialogs::FontState>,
    doc_borders: Option<writer_dialogs::BordersState>,
    /// The paragraph borders and shading dialog is open.
    doc_pborders: Option<writer_borders::BordersState>,
    doc_sizes: Option<writer_dialogs::SizesState>,
    doc_crop: Option<writer_dialogs::CropState>,
    /// Formatting marks are shown in every Word document: an application
    /// setting for the session, applied to the open documents and to those
    /// opened later.
    show_marks: bool,
    /// The switches kept in the data folder (and the lines of keys this
    /// build does not know, which are written back).
    settings: Settings,
    /// Who tracked changes and comments are recorded for in every Word
    /// document: an application setting.
    reviewer: review::Reviewer,
    /// Whether the remembered folder has been looked up; until then the
    /// sidebar state is not written back.
    workspace_loaded: bool,
    /// What the sidebar's search field holds.
    filter: Option<Filter>,
    /// The files and tree lines behind the rows on screen, by index.
    sidebar_recent: Vec<PathBuf>,
    start_recent: Vec<PathBuf>,
    tree_rows: Vec<Row>,
    /// The folder last expanded or collapsed, and when: a double click
    /// toggles it once, not open and shut again.
    last_toggle: Option<(PathBuf, Instant)>,
    /// Writes the recent list and the sidebar state. `None` in tests and
    /// when the system gives no data folder.
    store: Option<Store>,
}

impl Shell {
    fn new(mode: ThemeMode, language: Language) -> Self {
        Self {
            tabs: Tabs::new(),
            contents: HashMap::new(),
            tokens: theme::Tokens::of(mode),
            language,
            ime: ImeState::default(),
            caret_on: true,
            last_blink: Instant::now(),
            pending: None,
            disk_loaded: None,
            checking_disk: false,
            prompt: None,
            preview_drag_at: None,
            clicks: content::ClickCounter::default(),
            drag_timer: Timer::default(),
            anim: Default::default(),
            encoding_for: None,
            writer: None,
            next_key: 0,
            candidates: Vec::new(),
            previews: None,
            preview_builder: None,
            shown_heading: 0,
            shown_styles: Styles::default(),
            shown_cell: CellLook::default(),
            filter_list: None,
            hover_cell: None,
            hints: Default::default(),
            dropdown: None,
            move_copy: None,
            opening: Vec::new(),
            pdf_loads: HashMap::new(),
            next_pdf_token: 1,
            shown_pdf: None,
            shown_doc: None,
            doc_count_timer: Timer::default(),
            doc_clip: None,
            slide_clip: None,
            colour_for: None,
            slide_spacing: None,
            slide_table_for: None,
            shape_dialogs: slides_fill::ShapeDialogs::default(),
            slide_form: None,
            data_form: None,
            dialog_tab: None,
            ime_off_for_show: false,
            deck: Default::default(),
            slide_show: Default::default(),
            clock: Default::default(),
            slides_export: None,
            #[cfg(test)]
            slides_export_target: None,
            csv_import: None,
            sheet_pdf: None,
            #[cfg(test)]
            sheet_export_target: None,
            doc_drag_at: None,
            fronted_pdf: None,
            preview_timer: Timer::default(),
            find_timer: Timer::default(),
            recent: RecentFiles::default(),
            recent_loaded: false,
            tree: None,
            ai: None,
            inline_ai: Default::default(),
            outline: Vec::new(),
            outline_of: None,
            outline_timer: Timer::default(),
            link_edit: None,
            doc_link_for: None,
            doc_table_for: None,
            doc_split_for: None,
            doc_page: None,
            doc_numbering: None,
            doc_toc: None,
            doc_bookmarks: None,
            doc_styles: None,
            doc_tabs: None,
            doc_levels: None,
            doc_para: None,
            doc_font: None,
            doc_borders: None,
            doc_pborders: None,
            doc_sizes: None,
            doc_crop: None,
            show_marks: false,
            settings: Settings::default(),
            reviewer: review::Reviewer::default(),
            workspace_loaded: false,
            filter: None,
            sidebar_recent: Vec::new(),
            start_recent: Vec::new(),
            tree_rows: Vec::new(),
            last_toggle: None,
            store: None,
        }
    }

    fn active_content(&mut self) -> Option<&mut Content> {
        let id = self.tabs.active_id()?;
        self.contents.get_mut(&id)
    }

    /// The surface of the tab in front, if it has one.
    fn active_surface(&mut self) -> Option<&mut dyn Surface> {
        // Text committed by an input method goes through here: a Word
        // document is told the reviewer and the time first.
        let id = self.tabs.active_id()?;
        let content = self.contents.get_mut(&id)?;
        if let Content::Doc(tab) = content {
            tab.stamp(&self.reviewer);
        }
        Some(content.surface())
    }

    fn active_markdown(&mut self) -> Option<&mut MarkdownEditor> {
        match self.active_content()? {
            Content::Markdown(editor) => Some(&mut **editor),
            _ => None,
        }
    }

    fn active_sheet(&mut self) -> Option<&mut SheetTab> {
        match self.active_content()? {
            Content::Sheet(tab) => Some(&mut **tab),
            _ => None,
        }
    }

    fn active_slides(&mut self) -> Option<&mut SlidesTab> {
        match self.active_content()? {
            Content::Slides(tab) => Some(&mut **tab),
            _ => None,
        }
    }

    /// The Word document in front, told who the reviewer is and what time
    /// it is now, so that what is done to it is recorded with them.
    fn active_doc(&mut self) -> Option<&mut DocTab> {
        let id = self.tabs.active_id()?;
        match self.contents.get_mut(&id)? {
            Content::Doc(tab) => {
                tab.stamp(&self.reviewer);
                Some(&mut **tab)
            }
            _ => None,
        }
    }

    /// The Word document of tab `id`, stamped like [`Shell::active_doc`].
    fn doc(&mut self, id: TabId) -> Option<&mut DocTab> {
        match self.contents.get_mut(&id)? {
            Content::Doc(tab) => {
                tab.stamp(&self.reviewer);
                Some(&mut **tab)
            }
            _ => None,
        }
    }

    /// Give every Word document the application's marks setting and the
    /// words for its breaks in the interface language.
    fn apply_marks(&mut self) {
        let strings = self.language.strings();
        for content in self.contents.values_mut() {
            if let Content::Doc(tab) = content {
                writer_dialogs::apply_marks_to(tab, self.show_marks, strings);
            }
        }
    }

    /// Keep the switches for the next start (written by the store's thread).
    fn save_settings(&mut self) {
        self.settings.show_marks = self.show_marks;
        if let (Some(store), Some(file)) = (&self.store, settings_file()) {
            store.write(file, self.settings.encode().into_bytes());
        }
    }

    /// Give every open presentation the setting of the smart guides.
    fn give_smart_guides(&mut self) {
        let on = self.settings.smart_guides.unwrap_or(true);
        for content in self.contents.values_mut() {
            if let Content::Slides(tab) = content {
                tab.view.set_smart_guides(on);
            }
        }
    }

    /// Change the reviewer (an application setting) and keep it for the
    /// next start.
    fn set_reviewer(&mut self, reviewer: review::Reviewer) {
        if let (Some(store), Some(file)) = (&self.store, aster_platform::paths::reviewer()) {
            store.write(file, reviewer.encode().into_bytes());
        }
        self.reviewer = reviewer;
    }

    fn active_pdf(&mut self) -> Option<&mut PdfTab> {
        match self.active_content()? {
            Content::Pdf(tab) => Some(&mut **tab),
            _ => None,
        }
    }

    fn markdown(&mut self, id: TabId) -> Option<&mut MarkdownEditor> {
        match self.contents.get_mut(&id)? {
            Content::Markdown(editor) => Some(&mut **editor),
            _ => None,
        }
    }

    fn wake_caret(&mut self) {
        self.caret_on = true;
        self.last_blink = Instant::now();
    }

    /// The tab in front is about to change: a composition must not be left
    /// behind in a document that can no longer receive its commit.
    /// Keep only the PDF tab in front rendering: the one that was in front
    /// frees its pixels and pauses its worker, the new one wakes up. Called
    /// wherever the tab in front may have changed (`present` runs after
    /// every such change).
    fn sync_pdf_front(&mut self) {
        let now = self
            .tabs
            .active_id()
            .filter(|id| matches!(self.contents.get(id), Some(Content::Pdf(_))));
        if now == self.fronted_pdf {
            return;
        }
        if let Some(Content::Pdf(tab)) = self.fronted_pdf.and_then(|id| self.contents.get_mut(&id))
        {
            tab.suspend();
        }
        if let Some(Content::Pdf(tab)) = now.and_then(|id| self.contents.get_mut(&id)) {
            tab.resume();
        }
        self.fronted_pdf = now;
    }

    fn leave_active_document(&mut self) {
        match self.active_content() {
            Some(Content::Slides(tab)) if tab.view.is_composing() => {
                tab.view.ime(ImeEvent::Disabled);
            }
            Some(Content::Doc(tab)) if tab.view.is_composing() => {
                tab.view.cancel_composition();
            }
            Some(Content::Markdown(editor)) if editor.surface.is_composing() => {
                editor.ime(ImeEvent::Disabled);
            }
            _ => {}
        }
    }

    fn open_untitled(&mut self, kind: DocKind) -> TabId {
        self.leave_active_document();
        let strings = self.language.strings();
        let id = self.tabs.open_untitled(kind, strings.untitled(kind));
        match kind {
            DocKind::Writer => {
                // Our own template: it always reads.
                if let Some(mut tab) = DocTab::blank(&self.tokens) {
                    writer_dialogs::apply_marks_to(
                        &mut tab,
                        self.show_marks,
                        self.language.strings(),
                    );
                    self.contents.insert(id, Content::Doc(Box::new(tab)));
                }
            }
            DocKind::Markdown => {
                let editor =
                    MarkdownEditor::new("", TextFormat::default(), None, None, &self.tokens);
                self.contents
                    .insert(id, Content::Markdown(Box::new(editor)));
            }
            DocKind::Sheets => {
                let source = office::blank_workbook(self.language.tag());
                // Our own template: it always reads.
                if let Ok(workbook) = aster_ooxml::xlsx::read(source.clone()) {
                    let mut tab = SheetTab::new(workbook, Arc::new(source), None, &self.tokens);
                    tab.set_words(self.language.strings());
                    self.contents.insert(id, Content::Sheet(Box::new(tab)));
                }
            }
            DocKind::Slides => {
                let source = office::blank_presentation(strings);
                // Our own template: it always reads.
                if let Ok(presentation) = aster_ooxml::pptx::read(source.clone()) {
                    let mut tab =
                        SlidesTab::new(presentation, Arc::new(source), None, &self.tokens, strings);
                    self.clock.give(&mut tab.view);
                    tab.view
                        .set_smart_guides(self.settings.smart_guides.unwrap_or(true));
                    self.contents.insert(id, Content::Slides(Box::new(tab)));
                }
            }
            DocKind::Pdf => {}
        }
        id
    }

    /// Put a file at the top of the recent list, in its canonical spelling so
    /// it is listed once however it was reached.
    fn remember_file(&mut self, path: &Path) {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        if self.recent.add(&path, SystemTime::now()) {
            self.save_recent();
        }
    }

    fn save_recent(&self) {
        if !self.recent_loaded {
            return;
        }
        if let (Some(store), Some(file)) = (&self.store, aster_platform::paths::recent_files()) {
            store.write(file, self.recent.encode().into_bytes());
        }
    }

    fn save_workspace(&self) {
        if !self.workspace_loaded {
            return;
        }
        let state = match &self.tree {
            Some(tree) => WorkspaceState {
                folder: Some(tree.root().to_owned()),
                expanded: tree.expanded(),
            },
            None => WorkspaceState::default(),
        };
        if let (Some(store), Some(file)) = (&self.store, aster_platform::paths::workspace_state()) {
            store.write(file, state.encode().into_bytes());
        }
    }

    /// Show `folder` in the sidebar with `expanded` folders open. Returns the
    /// folders to read.
    fn open_folder(&mut self, folder: &Path, expanded: Vec<PathBuf>) -> Vec<PathBuf> {
        let root = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
        let mut tree = FileTree::new(root);
        tree.restore_expanded(expanded);
        let wanted = tree.wanted();
        self.tree = Some(tree);
        self.save_workspace();
        wanted
    }

    /// The tab that already shows this file, if any.
    fn tab_of_file(&self, path: &Path) -> Option<TabId> {
        self.contents.iter().find_map(|(id, content)| {
            content
                .path()
                .is_some_and(|open| files::same_file(open, path))
                .then_some(*id)
        })
    }

    /// Show a file that has been read from disk. A file that is already open is
    /// brought to the front instead; its tab keeps whatever was typed into it.
    fn open_file(&mut self, path: PathBuf, opened: Opened) -> TabId {
        self.leave_active_document();
        if let Some(id) = self.tab_of_file(&path) {
            self.tabs.activate(id);
            return id;
        }
        let id = self
            .tabs
            .open(DocKind::Markdown, files::display_name(&path));
        let Opened {
            prepared,
            format,
            fingerprint,
        } = opened;
        let editor = MarkdownEditor::from_prepared(
            prepared,
            format,
            Some(path),
            Some(fingerprint),
            &self.tokens,
        );
        self.contents
            .insert(id, Content::Markdown(Box::new(editor)));
        id
    }

    /// Show a workbook or presentation that has been read from disk.
    fn open_office(&mut self, path: PathBuf, loaded: office::Loaded) -> TabId {
        self.leave_active_document();
        if let Some(id) = self.tab_of_file(&path) {
            self.tabs.activate(id);
            return id;
        }
        let title = files::display_name(&path);
        let content = match loaded {
            office::Loaded::Workbook(workbook, source) => {
                let id = self.tabs.open(DocKind::Sheets, title);
                let mut tab = SheetTab::new(workbook, source, Some(path), &self.tokens);
                tab.set_words(self.language.strings());
                self.contents.insert(id, Content::Sheet(Box::new(tab)));
                return id;
            }
            office::Loaded::Table(opened) => {
                let id = self.tabs.open(DocKind::Sheets, title);
                let mut tab = SheetTab::from_table(*opened, path, &self.tokens);
                tab.set_words(self.language.strings());
                self.contents.insert(id, Content::Sheet(Box::new(tab)));
                return id;
            }
            office::Loaded::Document(view, source) => {
                let id = self.tabs.open(DocKind::Writer, title);
                let mut tab = DocTab::new(*view, source, Some(path), &self.tokens);
                writer_dialogs::apply_marks_to(&mut tab, self.show_marks, self.language.strings());
                self.contents.insert(id, Content::Doc(Box::new(tab)));
                return id;
            }
            office::Loaded::Presentation(presentation, source) => {
                let mut tab = SlidesTab::new(
                    presentation,
                    source,
                    Some(path),
                    &self.tokens,
                    self.language.strings(),
                );
                self.clock.give(&mut tab.view);
                tab.view
                    .set_smart_guides(self.settings.smart_guides.unwrap_or(true));
                tab
            }
        };
        let id = self.tabs.open(DocKind::Slides, title);
        self.contents.insert(id, Content::Slides(Box::new(content)));
        id
    }

    /// Show a PDF file the worker has opened.
    fn open_pdf(
        &mut self,
        path: PathBuf,
        token: u64,
        worker: aster_pdf::Worker,
        info: aster_pdf::Info,
    ) -> TabId {
        self.leave_active_document();
        if let Some(id) = self.tab_of_file(&path) {
            self.tabs.activate(id);
            return id;
        }
        let title = files::display_name(&path);
        let id = self.tabs.open(DocKind::Pdf, title);
        let tab = PdfTab::new(path, token, worker, info, &self.tokens);
        self.contents.insert(id, Content::Pdf(Box::new(tab)));
        id
    }

    /// Bring back a document from a record left by an earlier run, in a tab of
    /// its own, and keep writing to that record. Unreadable records stay where
    /// they are. Returns the new tab.
    fn restore(&mut self, candidate: Candidate) -> Option<TabId> {
        if candidate
            .info
            .as_ref()
            .is_some_and(|info| info.presentation)
        {
            return self.restore_presentation(candidate);
        }
        if candidate.info.as_ref().is_some_and(|info| info.document) {
            return self.restore_document(candidate);
        }
        if candidate.workbook.is_some() {
            return self.restore_workbook(candidate);
        }
        let Candidate {
            record,
            info: Some(info),
            text: Ok(text),
            prepared,
            disk,
            ..
        } = candidate
        else {
            return None;
        };
        let prepared = prepared
            .and_then(|prepared| prepared.downcast::<Prepared>().ok())
            .map_or_else(|| content::prepare(text.clone()), |prepared| *prepared);
        self.leave_active_document();
        let warning = match disk {
            Some(FileState::Changed | FileState::Unreadable(_)) => Some(DiskWarning::Changed),
            Some(FileState::Missing) => Some(DiskWarning::Missing),
            Some(FileState::Unchanged) | None => None,
        };
        let title = if info.title.is_empty() {
            info.path
                .as_deref()
                .map_or_else(String::new, files::display_name)
        } else {
            info.title.clone()
        };
        let id = self.tabs.open(DocKind::Markdown, title);
        let mut editor = MarkdownEditor::recovered(
            prepared,
            info.format,
            info.path.clone(),
            info.disk,
            warning,
            &self.tokens,
        );
        if let Some(writer) = &self.writer {
            let key = self.next_key;
            self.next_key += 1;
            // The restored text becomes the record's new checkpoint.
            writer.adopt(
                key,
                record,
                info.to_meta(),
                Contents::later(move || rope_bytes(&text)),
            );
            editor.record = Some(key);
        }
        self.contents
            .insert(id, Content::Markdown(Box::new(editor)));
        self.sync_modified();
        Some(id)
    }

    /// Bring back a workbook from its record: the workbook as it was last
    /// written, in a tab of its own with unsaved changes, saving to the file
    /// it belongs to. The record is kept writing.
    fn restore_workbook(&mut self, candidate: Candidate) -> Option<TabId> {
        let Candidate {
            record,
            info: Some(info),
            workbook: Some(bytes),
            ..
        } = candidate
        else {
            return None;
        };
        let workbook = aster_ooxml::xlsx::read(bytes.clone()).ok()?;
        self.leave_active_document();
        let title = if info.title.is_empty() {
            info.path
                .as_deref()
                .map_or_else(String::new, files::display_name)
        } else {
            info.title.clone()
        };
        let id = self.tabs.open(DocKind::Sheets, title);
        let source = Arc::new(bytes);
        let mut tab = SheetTab::new(workbook, source.clone(), info.path.clone(), &self.tokens);
        tab.disk = info.disk;
        tab.csv = info
            .csv
            .as_deref()
            .and_then(|text| aster_shell::sheet_csv::CsvState::from_record(text, &info.format));
        tab.mark_recovered();
        if let Some(writer) = &self.writer {
            let key = self.next_key;
            self.next_key += 1;
            writer.adopt(
                key,
                record,
                info.to_meta(),
                Contents::Bytes((*source).clone()),
            );
            tab.record = Some(key);
            tab.recorded = Some((tab.history.version(), std::time::Instant::now()));
        }
        tab.set_words(self.language.strings());
        self.contents.insert(id, Content::Sheet(Box::new(tab)));
        self.sync_modified();
        Some(id)
    }

    /// What the recovery record of a tab's document says about it.
    fn record_info(&self, id: TabId, editor: &MarkdownEditor) -> RecordInfo {
        RecordInfo {
            title: self
                .tabs
                .get(id)
                .map(|tab| tab.title.clone())
                .unwrap_or_default(),
            path: editor.path.clone(),
            format: editor.format,
            disk: editor.disk,
            workbook: false,
            presentation: false,
            document: false,
            csv: None,
        }
    }

    /// What the recovery record of a workbook says about it.
    fn sheet_record_info(&self, id: TabId, tab: &SheetTab) -> RecordInfo {
        RecordInfo {
            title: self
                .tabs
                .get(id)
                .map(|tab| tab.title.clone())
                .unwrap_or_default(),
            path: tab.path.clone(),
            format: tab.csv.as_ref().map_or_else(
                TextFormat::default,
                aster_shell::sheet_csv::CsvState::format,
            ),
            disk: tab.disk,
            workbook: true,
            presentation: false,
            document: false,
            csv: tab
                .csv
                .as_ref()
                .map(aster_shell::sheet_csv::CsvState::to_record),
        }
    }

    /// Write each workbook with unsaved changes to its recovery record, as
    /// saving would write it, at most every few seconds (more seldom for a
    /// workbook that takes long to make): the whole workbook is made again
    /// each time, on the writer thread. A record goes once
    /// its workbook has no unsaved changes. Called after edits and by a
    /// timer, which writes what changed since the last time.
    fn sync_sheet_records(&mut self) {
        let ids: Vec<TabId> = self.contents.keys().copied().collect();
        for id in ids {
            let Some(Content::Sheet(tab)) = self.contents.get(&id) else {
                continue;
            };
            let info = self.sheet_record_info(id, tab);
            let Some(writer) = &self.writer else {
                return;
            };
            let Some(Content::Sheet(tab)) = self.contents.get_mut(&id) else {
                continue;
            };
            if !tab.is_modified() {
                if let Some(key) = tab.record.take() {
                    writer.discard(key);
                }
                tab.recorded = None;
                continue;
            }
            let version = tab.history.version();
            let every = tab.record_every();
            match tab.recorded {
                Some((done, _)) if done == version && tab.record.is_some() => continue,
                Some((_, at)) if at.elapsed() < every => continue,
                _ => {}
            }
            let contents = Contents::maybe(tab.snapshot());
            match tab.record {
                Some(key) => {
                    let meta = info.to_meta();
                    let remove = RecordInfo::optional_keys()
                        .into_iter()
                        .filter(|optional| !meta.iter().any(|(key, _)| key == optional))
                        .collect();
                    writer.set_meta(key, meta, remove);
                    writer.checkpoint(key, contents);
                }
                None => {
                    let key = self.next_key;
                    self.next_key += 1;
                    writer.open(key, info.to_meta(), contents);
                    tab.record = Some(key);
                }
            }
            tab.recorded = Some((version, std::time::Instant::now()));
        }
    }

    /// Hand every Markdown document's new edits to the record writer, and
    /// start or delete records as documents gain or lose unsaved changes.
    /// Cheap: it encodes a few bytes per edit and queues them.
    fn sync_records(&mut self) {
        let ids: Vec<TabId> = self.contents.keys().copied().collect();
        for id in ids {
            let Some(Content::Markdown(editor)) = self.contents.get(&id) else {
                continue;
            };
            let info = self.record_info(id, editor);
            let next_key = &mut self.next_key;
            let Some(Content::Markdown(editor)) = self.contents.get_mut(&id) else {
                continue;
            };
            let previous = editor.record;
            let step = editor.journal_step(|| {
                *next_key += 1;
                *next_key - 1
            });
            let Some(writer) = &self.writer else {
                continue;
            };
            match (step, editor.record.or(previous)) {
                (JournalStep::Nothing, _) | (_, None) => {}
                (JournalStep::Open(text), Some(key)) => {
                    writer.open(
                        key,
                        info.to_meta(),
                        Contents::later(move || rope_bytes(&text)),
                    );
                }
                (JournalStep::Append(entries, checkpoint), Some(key)) => {
                    for entry in entries {
                        writer.append(key, entry);
                    }
                    if let Some(text) = checkpoint {
                        writer.checkpoint(key, Contents::later(move || rope_bytes(&text)));
                    }
                }
                (JournalStep::Discard, Some(key)) => writer.discard(key),
            }
        }
    }

    fn activate(&mut self, index: usize) {
        if let Some(id) = self.tabs.tabs().get(index).map(|tab| tab.id) {
            self.leave_active_document();
            self.tabs.activate(id);
        }
    }

    /// Close a tab, unless its document has changes that would be lost.
    fn close(&mut self, index: usize) -> Closing {
        let Some(id) = self.tabs.tabs().get(index).map(|tab| tab.id) else {
            return Closing::NoSuchTab;
        };
        let modified = match self.contents.get(&id) {
            Some(Content::Markdown(editor)) => editor.is_modified(),
            Some(Content::Sheet(tab)) => tab.is_modified(),
            Some(Content::Slides(tab)) => tab.is_modified(),
            Some(Content::Doc(tab)) => tab.is_modified(),
            _ => false,
        };
        if modified {
            return Closing::NeedsAnswer(id);
        }
        self.force_close(id);
        Closing::Closed
    }

    /// Close a tab whatever state its document is in. Its recovery record goes
    /// with it: closing is the user's decision, not a crash.
    fn force_close(&mut self, id: TabId) {
        self.tabs.close(id);
        let record = match self.contents.remove(&id) {
            Some(Content::Markdown(editor)) => editor.record,
            Some(Content::Sheet(tab)) => tab.record,
            Some(Content::Slides(tab)) => tab.record,
            Some(Content::Doc(tab)) => tab.record,
            _ => None,
        };
        if let (Some(writer), Some(key)) = (&self.writer, record) {
            writer.discard(key);
        }
    }

    /// Delete every recovery record: the user chose to quit without saving.
    fn discard_all_records(&mut self) {
        for content in self.contents.values_mut() {
            let record = match content {
                Content::Markdown(editor) => editor.record.take(),
                Content::Sheet(tab) => tab.record.take(),
                Content::Slides(tab) => tab.record.take(),
                Content::Doc(tab) => tab.record.take(),
                _ => None,
            };
            if let (Some(key), Some(writer)) = (record, &self.writer) {
                writer.discard(key);
            }
        }
    }

    fn show_start_page(&mut self) {
        self.leave_active_document();
        self.tabs.show_start_page();
    }

    fn set_theme(&mut self, mode: ThemeMode) {
        self.tokens = theme::Tokens::of(mode);
        let strings = self.language.strings();
        for content in self.contents.values_mut() {
            match content {
                Content::Doc(tab) => tab.restyle(&self.tokens),
                Content::Markdown(editor) => editor.restyle(&self.tokens),
                Content::Sheet(tab) => tab.restyle(&self.tokens, strings),
                Content::Slides(tab) => tab.restyle(&self.tokens, strings),
                Content::Pdf(tab) => tab.restyle(&self.tokens),
            }
        }
    }

    /// Carry out a toolbar or status-bar command. Returns whether anything changed.
    fn run(&mut self, command: Command) -> bool {
        let Some(kind) = self.tabs.active().map(|tab| tab.kind) else {
            return false;
        };
        if !command.is_available(kind) {
            return false;
        }
        let tokens = self.tokens;
        let reviewer = self.reviewer.clone();
        match (self.active_content(), command) {
            (Some(Content::Markdown(editor)), command) if format_of(command).is_some() => {
                format_of(command).is_some_and(|format| editor.format(format))
            }
            (Some(Content::Markdown(editor)), Command::Undo) => editor.undo(),
            (Some(Content::Markdown(editor)), Command::Redo) => editor.redo(),
            (Some(Content::Sheet(tab)), Command::FormatPainter) => tab.paint_toggle(),
            (
                Some(Content::Sheet(tab)),
                Command::ZoomIn | Command::ZoomOut | Command::ZoomReset,
            ) => {
                let up = match command {
                    Command::ZoomIn => Some(true),
                    Command::ZoomOut => Some(false),
                    _ => None,
                };
                let percent = office::cells::sheet_zoom_step(tab.view.zoom_percent(), up);
                tab.view.set_zoom(percent)
            }
            (Some(Content::Sheet(_)), command) if sheet_formats(command) => {
                let language = self.language.tag();
                let Some(tab) = self.active_sheet() else {
                    return false;
                };
                let mut changes = if tab.view.is_editing() {
                    tab.commit(language)
                } else {
                    Vec::new()
                };
                let started = match command {
                    Command::MergeCells => {
                        changes.extend(tab.merge());
                        true
                    }
                    Command::AutoSum => {
                        changes.extend(tab.auto_sum(language));
                        true
                    }
                    _ => match tab.edit_for(command, language) {
                        Some(edit) => {
                            changes.extend(tab.format(&edit));
                            false
                        }
                        None => false,
                    },
                };
                tab.recalc(&changes);
                started || !changes.is_empty()
            }
            (Some(Content::Slides(_)), command) => slides_ui::run(self, command),
            (Some(Content::Sheet(tab)), Command::Undo | Command::Redo) => {
                // A step may change no cell (a print area, frozen panes).
                let version = tab.history.version();
                let changes = if command == Command::Undo {
                    tab.undo()
                } else {
                    tab.redo()
                };
                tab.recalc(&changes);
                tab.history.version() != version
            }
            (
                Some(Content::Markdown(editor)),
                Command::ViewSource | Command::ViewSplit | Command::ViewPreview,
            ) => {
                let mode = ViewMode::of(command).unwrap_or_default();
                if editor.view_mode == mode {
                    return false;
                }
                // The preview takes no typing, so a composition cannot go on.
                if !mode.shows_source() {
                    editor.ime(ImeEvent::Disabled);
                }
                editor.set_view_mode(mode);
                true
            }
            (
                Some(Content::Markdown(editor)),
                Command::ZoomIn | Command::ZoomOut | Command::ZoomReset,
            ) => {
                let percent = match command {
                    Command::ZoomIn => zoom_step(editor.zoom_percent, true),
                    Command::ZoomOut => zoom_step(editor.zoom_percent, false),
                    _ => 100,
                };
                if percent == editor.zoom_percent {
                    return false;
                }
                editor.set_zoom(percent, &tokens);
                true
            }
            (Some(Content::Pdf(tab)), Command::ZoomIn) => tab.zoom(Some(true)),
            (Some(Content::Pdf(tab)), Command::ZoomOut) => tab.zoom(Some(false)),
            (Some(Content::Pdf(tab)), Command::ZoomReset) => tab.zoom(None),
            (Some(Content::Pdf(tab)), Command::FitWidth) => tab.fit(),
            (Some(Content::Pdf(tab)), Command::PageThumbnails) => {
                let on = tab.view.strip_on();
                tab.view.set_strip(!on);
                true
            }
            (Some(Content::Doc(tab)), Command::ZoomIn) => tab.zoom(Some(true)),
            (Some(Content::Doc(tab)), Command::ZoomOut) => tab.zoom(Some(false)),
            (Some(Content::Doc(tab)), Command::ZoomReset) => tab.zoom(None),
            (Some(Content::Doc(tab)), Command::FitWidth) => tab.fit(),
            (Some(Content::Doc(tab)), command) => {
                tab.stamp(&reviewer);
                tab.run(command)
            }
            _ => false,
        }
    }

    /// Bring the tab strip's "modified" marks in line with the documents.
    /// Returns whether any mark changed.
    fn sync_modified(&mut self) -> bool {
        let mut changed = false;
        for (id, content) in &self.contents {
            match content {
                Content::Markdown(editor) => {
                    changed |= self.tabs.set_modified(*id, editor.is_modified());
                }
                Content::Sheet(tab) => {
                    changed |= self.tabs.set_modified(*id, tab.is_modified());
                }
                Content::Slides(tab) => {
                    changed |= self.tabs.set_modified(*id, tab.is_modified());
                }
                Content::Doc(tab) => {
                    changed |= self.tabs.set_modified(*id, tab.is_modified());
                }
                _ => {}
            }
        }
        changed
    }

    /// Where saving a document would write, or a name to suggest if it has
    /// never been saved.
    fn save_target(&mut self, id: TabId) -> Option<(Option<PathBuf>, PathBuf)> {
        let title = self.tabs.get(id)?.title.clone();
        if let Some(Content::Sheet(tab)) = self.contents.get(&id) {
            let suggested = tab.path.clone().unwrap_or_else(|| {
                let mut name = files::suggested_file_name(&title);
                name.set_extension("xlsx");
                name
            });
            // A file of fields that was not read whole is never written over
            // without asking where to: the rest would be lost.
            let existing = tab
                .path
                .clone()
                .filter(|_| !tab.csv.as_ref().is_some_and(|state| state.partial()));
            return Some((existing, suggested));
        }
        if let Some(Content::Slides(tab)) = self.contents.get(&id) {
            let suggested = tab.path.clone().unwrap_or_else(|| {
                let mut name = files::suggested_file_name(&title);
                name.set_extension("pptx");
                name
            });
            return Some((tab.path.clone(), suggested));
        }
        if let Some(Content::Doc(tab)) = self.contents.get(&id) {
            let extension = tab
                .path
                .as_deref()
                .and_then(|p| p.extension())
                .and_then(|e| e.to_str())
                .filter(|e| e.eq_ignore_ascii_case("docm"))
                .map_or("docx", |_| "docm");
            let suggested = tab.path.clone().unwrap_or_else(|| {
                let mut name = files::suggested_file_name(&title);
                name.set_extension(extension);
                name
            });
            return Some((tab.path.clone(), suggested));
        }
        let editor = self.markdown(id)?;
        let suggested = editor
            .path
            .clone()
            .unwrap_or_else(|| files::suggested_file_name(&title));
        // A restored document whose file changed or vanished is never written
        // over silently: saving asks where to, starting at the old place.
        let existing = editor
            .path
            .clone()
            .filter(|_| editor.disk_warning.is_none());
        Some((existing, suggested))
    }

    /// Take a snapshot of a document for writing to `path`. `None` if there is
    /// no such document or a save of it is already running.
    fn begin_save(&mut self, id: TabId, path: PathBuf) -> Option<SaveJob> {
        let editor = self.markdown(id)?;
        if editor.saving {
            return None;
        }
        editor.saving = true;
        let (text, point) = editor.snapshot();
        Some(SaveJob {
            id,
            path,
            text,
            format: editor.format,
            point,
        })
    }

    /// A save has finished. On success the document is tied to the file it was
    /// written to and the state that was written counts as saved.
    fn finish_save(
        &mut self,
        id: TabId,
        path: &Path,
        point: SavePoint,
        written: Option<Fingerprint>,
    ) {
        let Some(editor) = self.markdown(id) else {
            return;
        };
        editor.saving = false;
        let Some(written) = written else {
            return;
        };
        editor.path = Some(path.to_owned());
        editor.disk = Some(written);
        editor.disk_warning = None;
        // What is on disk now has one line-ending style, and is what the
        // format says.
        editor.format.mixed_line_endings = false;
        editor.format_changed = false;
        editor.document.mark_saved(point);
        self.tabs.rename(id, files::display_name(path));
        self.sync_modified();

        // Typed on while the save ran: the record stays, and now describes the
        // file as it is.
        if let Some(Content::Markdown(editor)) = self.contents.get(&id)
            && let (Some(writer), Some(key)) = (&self.writer, editor.record)
        {
            let meta = self.record_info(id, editor).to_meta();
            let remove = RecordInfo::optional_keys()
                .into_iter()
                .filter(|optional| !meta.iter().any(|(key, _)| key == optional))
                .collect();
            writer.set_meta(key, meta, remove);
        }
        // Saved with nothing typed since: the record goes.
        self.sync_records();
    }
}

fn color(value: Rgba) -> Color {
    Color::from_argb_u8(value.3, value.0, value.1, value.2)
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// Copy the design tokens into the Slint globals.
fn apply_tokens(ui: &AppWindow, tokens: &theme::Tokens) {
    let t = ui.global::<Tokens>();
    let c = &tokens.colors;
    t.set_dark(tokens.mode == ThemeMode::Dark);
    t.set_surface(color(c.surface));
    t.set_sunken(color(c.sunken));
    t.set_panel(color(c.panel));
    t.set_fill(color(c.fill));
    t.set_hover(color(c.hover));
    t.set_pressed(color(c.pressed));
    t.set_hairline(color(c.hairline));
    t.set_outline(color(c.outline));
    t.set_text(color(c.text));
    t.set_text_secondary(color(c.text_secondary));
    t.set_text_tertiary(color(c.text_tertiary));
    t.set_text_disabled(color(c.text_disabled));
    t.set_accent(color(c.accent));
    t.set_on_accent(color(c.on_accent));
    t.set_accent_soft(color(c.accent_soft));
    t.set_selection(color(c.selection));
    t.set_desk(color(c.desk));
    t.set_page(color(c.page));
    t.set_page_edge(color(c.page_edge));

    let m = &tokens.metrics;
    t.set_space_xs(m.space_xs);
    t.set_space_sm(m.space_sm);
    t.set_space_md(m.space_md);
    t.set_space_lg(m.space_lg);
    t.set_space_xl(m.space_xl);
    t.set_radius_sm(m.radius_sm);
    t.set_radius_md(m.radius_md);
    t.set_radius_lg(m.radius_lg);
    t.set_control_height(m.control_height);
    t.set_tab_strip_height(m.tab_strip_height);
    t.set_toolbar_height(m.toolbar_height);
    t.set_status_bar_height(m.status_bar_height);
    t.set_sidebar_width(m.sidebar_width);
    t.set_icon_size(m.icon_size);
    t.set_font_xs(m.font_xs);
    t.set_font_sm(m.font_sm);
    t.set_font_md(m.font_md);
    t.set_font_lg(m.font_lg);
    t.set_font_xl(m.font_xl);
    t.set_font_display(m.font_display);

    apply_native_theme(ui, tokens.mode);
}

/// Make the native parts of the window (title bar, window buttons) follow the
/// theme. Returns false while the native window does not exist yet.
fn apply_native_theme(ui: &AppWindow, mode: ThemeMode) -> bool {
    let native = match mode {
        ThemeMode::Light => winit::window::Theme::Light,
        ThemeMode::Dark => winit::window::Theme::Dark,
    };
    ui.window()
        .with_winit_window(|window| window.set_theme(Some(native)))
        .is_some()
}

/// Set-up that needs the native window, which Slint only creates when the
/// window is first shown. Returns false until it has been done.
fn prepare_native_window(ui: &AppWindow, mode: ThemeMode) -> bool {
    #[cfg(target_os = "macos")]
    ui.window().with_winit_window(macos::claim_title_bar_clicks);
    apply_native_theme(ui, mode)
}

fn apply_icons(ui: &AppWindow) {
    let icons = ui.global::<Icons>();
    icons.set_close(Icon::Close.path().into());
    icons.set_plus(Icon::Plus.path().into());
    icons.set_minus(Icon::Minus.path().into());
    icons.set_chevron_down(Icon::ChevronDown.path().into());
    icons.set_chevron_right(Icon::ChevronRight.path().into());
    icons.set_sidebar(Icon::Sidebar.path().into());
    icons.set_sun(Icon::Sun.path().into());
    icons.set_moon(Icon::Moon.path().into());
    icons.set_folder(Icon::Folder.path().into());
    icons.set_clock(Icon::Clock.path().into());
    icons.set_search(Icon::Search.path().into());
    icons.set_globe(Icon::Globe.path().into());
    icons.set_assistant(Icon::Assistant.path().into());
    icons.set_check(Icon::Check.path().into());
    icons.set_folder_open(Icon::FolderOpen.path().into());
    icons.set_chevron_up(Icon::ChevronUp.path().into());
    icons.set_refresh(Icon::Refresh.path().into());
}

/// Copy the interface text of a language into the Slint globals, and rebuild
/// the lists that carry text.
fn apply_language(ui: &AppWindow, language: Language) {
    let strings = language.strings();
    let s = ui.global::<Strings>();
    s.set_tagline(strings.tagline.into());
    s.set_new_document(strings.new_document.into());
    s.set_recent(strings.recent.into());
    s.set_files(strings.files.into());
    s.set_outline(strings.outline.into());
    s.set_outline_empty(strings.outline_empty.into());
    s.set_outline_none(strings.outline_none.into());
    s.set_placeholder_view(strings.placeholder_view.into());
    s.set_search_files(strings.search_files.into());
    s.set_language(strings.language.into());
    s.set_placeholder_body(strings.placeholder_body.into());
    s.set_ai_title(strings.ai_title.into());
    s.set_ai_body(strings.ai_body.into());
    s.set_ai_point_tools(strings.ai_point_tools.into());
    s.set_ai_point_approval(strings.ai_point_approval.into());
    s.set_ai_point_keys(strings.ai_point_keys.into());
    s.set_ai_input(strings.ai_input.into());
    s.set_menu_file(strings.menu_file.into());
    s.set_menu_edit(strings.menu_edit.into());
    s.set_menu_new_markdown(strings.menu_new_markdown.into());
    s.set_menu_new_writer(strings.menu_new_writer.into());
    s.set_menu_new_sheets(strings.menu_new_sheets.into());
    s.set_menu_new_slides(strings.menu_new_slides.into());
    s.set_menu_open(strings.menu_open.into());
    s.set_menu_save(strings.menu_save.into());
    s.set_menu_save_as(strings.menu_save_as.into());
    s.set_menu_export_html(strings.menu_export_html.into());
    s.set_menu_export_pdf(strings.menu_export_pdf.into());
    s.set_menu_close_tab(strings.menu_close_tab.into());
    s.set_menu_quit(strings.menu_quit.into());
    s.set_menu_undo(strings.menu_undo.into());
    s.set_menu_redo(strings.menu_redo.into());
    s.set_menu_cut(strings.menu_cut.into());
    s.set_menu_copy(strings.menu_copy.into());
    s.set_menu_paste(strings.menu_paste.into());
    s.set_menu_select_all(strings.menu_select_all.into());
    s.set_menu_insert_rows(strings.menu_insert_rows.into());
    s.set_menu_insert_columns(strings.menu_insert_columns.into());
    s.set_menu_delete_rows(strings.menu_delete_rows.into());
    s.set_menu_delete_columns(strings.menu_delete_columns.into());
    s.set_menu_hide_rows(strings.menu_hide_rows.into());
    s.set_menu_hide_columns(strings.menu_hide_columns.into());
    s.set_menu_unhide_rows(strings.menu_unhide_rows.into());
    s.set_menu_unhide_columns(strings.menu_unhide_columns.into());
    s.set_menu_view(strings.menu_view.into());
    s.set_menu_freeze_top_row(strings.menu_freeze_top_row.into());
    s.set_menu_freeze_first_column(strings.menu_freeze_first_column.into());
    s.set_menu_freeze_panes(strings.menu_freeze_panes.into());
    s.set_menu_unfreeze(strings.menu_unfreeze.into());
    s.set_menu_data(strings.menu_data.into());
    s.set_sort_ascending(strings.sort_ascending.into());
    s.set_sort_descending(strings.sort_descending.into());
    s.set_menu_filter(strings.menu_filter.into());
    s.set_filter_select_all(strings.filter_select_all.into());
    s.set_filter_blanks(strings.filter_blanks.into());
    s.set_menu_comment_new(strings.menu_comment_new.into());
    s.set_menu_comment_edit(strings.menu_comment_edit.into());
    s.set_menu_comment_delete(strings.menu_comment_delete.into());
    s.set_sheet_add(strings.sheet_add.into());
    s.set_sheet_rename(strings.sheet_rename.into());
    s.set_sheet_delete(strings.sheet_delete.into());
    s.set_sheet_move_copy(strings.sheet_move_copy.into());
    s.set_copy_make(strings.copy_make.into());
    s.set_menu_find(strings.menu_find.into());
    s.set_menu_find_next(strings.menu_find_next.into());
    s.set_menu_find_previous(strings.menu_find_previous.into());
    s.set_menu_find_selection(strings.menu_find_selection.into());
    s.set_menu_replace(strings.menu_replace.into());
    s.set_find_placeholder(strings.find_placeholder.into());
    s.set_replace_placeholder(strings.replace_placeholder.into());
    s.set_find_match_case(strings.find_match_case.into());
    s.set_find_whole_word(strings.find_whole_word.into());
    s.set_find_regex(strings.find_regex.into());
    s.set_find_whole_cell(strings.find_whole_cell.into());
    s.set_find_in_sheet(strings.find_in_sheet.into());
    s.set_find_in_book(strings.find_in_book.into());
    s.set_formula_hint_list(strings.formula_hint_list.into());
    s.set_formula_hint_name(strings.formula_hint_name.into());
    s.set_menu_print_area_set(strings.menu_print_area_set.into());
    s.set_menu_print_area_clear(strings.menu_print_area_clear.into());
    s.set_find_close(strings.find_close.into());
    s.set_replace_one(strings.replace_one.into());
    s.set_replace_all(strings.replace_all.into());
    s.set_open_file(strings.open_file.into());
    s.set_button_save(strings.button_save.into());
    s.set_button_discard(strings.button_discard.into());
    s.set_button_cancel(strings.button_cancel.into());
    s.set_button_ok(strings.button_ok.into());
    s.set_button_quit_anyway(strings.button_quit_anyway.into());
    s.set_recovery_title(strings.recovery_title.into());
    s.set_recovery_body(strings.recovery_body.into());
    s.set_recovery_restore(strings.recovery_restore.into());
    s.set_recovery_discard(strings.recovery_discard.into());
    s.set_recovery_restore_all(strings.recovery_restore_all.into());
    s.set_recovery_later(strings.recovery_later.into());
    s.set_menu_open_folder(strings.menu_open_folder.into());
    s.set_menu_clear_recent(strings.menu_clear_recent.into());
    s.set_reveal(sidebar::reveal_label(strings).into());
    s.set_recent_remove(strings.recent_remove.into());
    s.set_tree_new_file(strings.tree_new_file.into());
    s.set_tree_new_folder(strings.tree_new_folder.into());
    s.set_tree_rename(strings.tree_rename.into());
    s.set_trash(sidebar::trash_label(strings).into());
    s.set_button_open(strings.button_open.into());
    s.set_button_save_utf8(strings.button_save_utf8.into());
    s.set_menu_reopen_encoding(strings.menu_reopen_encoding.into());
    s.set_menu_convert_utf8(strings.menu_convert_utf8.into());
    s.set_menu_line_endings_lf(strings.menu_line_endings_lf.into());
    s.set_menu_line_endings_crlf(strings.menu_line_endings_crlf.into());
    s.set_menu_go_to_line(strings.menu_go_to_line.into());
    s.set_button_load_disk(strings.button_load_disk.into());
    s.set_button_keep_mine(strings.button_keep_mine.into());
    s.set_recent_empty(strings.recent_empty.into());
    s.set_recent_missing(strings.recent_missing.into());
    s.set_no_folder(strings.no_folder.into());
    s.set_refresh(strings.refresh.into());
    s.set_unsupported(strings.unsupported.into());
    s.set_drop_to_open(strings.drop_to_open.into());
    s.set_no_matches(strings.no_matches.into());
    s.set_menu_format(strings.menu_format.into());
    s.set_format_bold(strings.format_bold.into());
    s.set_format_italic(strings.format_italic.into());
    s.set_format_strike(strings.format_strike.into());
    s.set_format_underline(strings.format_underline.into());
    s.set_format_code(strings.format_code.into());
    s.set_format_code_block(strings.format_code_block.into());
    s.set_format_rule(strings.format_rule.into());
    s.set_format_toc(strings.format_toc.into());
    s.set_format_footnote(strings.format_footnote.into());
    s.set_link_title(strings.link_title.into());
    s.set_image_title(strings.image_title.into());
    s.set_link_label(strings.link_label.into());
    s.set_link_address(strings.link_address.into());
    s.set_image_label(strings.image_label.into());
    s.set_image_address(strings.image_address.into());
    s.set_format_bullet(strings.format_bullet.into());
    s.set_format_numbered(strings.format_numbered.into());
    s.set_format_task(strings.format_task.into());
    s.set_format_quote(strings.format_quote.into());
    s.set_format_link(strings.format_link.into());
    s.set_format_image(strings.format_image.into());
    s.set_format_table(strings.format_table.into());
    s.set_notes_title(strings.notes_title.into());
    s.set_notes_empty(strings.notes_empty.into());
    s.set_notes_show(strings.notes_show.into());
    s.set_notes_hide(strings.notes_hide.into());
    s.set_notes_placeholder(strings.notes_placeholder.into());
    s.set_menu_slide(strings.menu_slide.into());
    s.set_menu_new_slide(strings.menu_new_slide.into());
    s.set_menu_duplicate_slide(strings.menu_duplicate_slide.into());
    s.set_menu_delete_slide(strings.menu_delete_slide.into());
    s.set_menu_duplicate_shape(strings.menu_duplicate_shape.into());
    s.set_menu_delete_shape(strings.menu_delete_shape.into());
    s.set_menu_bring_front(strings.menu_bring_front.into());
    s.set_menu_send_back(strings.menu_send_back.into());
    s.set_menu_indent_more(strings.menu_indent_more.into());
    s.set_menu_indent_less(strings.menu_indent_less.into());
    s.set_menu_present(strings.menu_present.into());
    s.set_ai_new_chat(strings.ai_new_chat.into());
    s.set_ai_settings(strings.ai_settings.into());
    s.set_ai_back(strings.ai_back.into());
    s.set_ai_send(strings.ai_send.into());
    s.set_ai_quick_rewrite(strings.ai_quick_rewrite.into());
    s.set_ai_quick_proofread(strings.ai_quick_proofread.into());
    s.set_ai_quick_summarize(strings.ai_quick_summarize.into());
    s.set_ai_quick_continue(strings.ai_quick_continue.into());
    s.set_ai_quick_translate(strings.ai_quick_translate.into());
    s.set_ai_reply_copy(strings.ai_reply_copy.into());
    s.set_ai_reply_insert(strings.ai_reply_insert.into());
    s.set_ai_reply_replace(strings.ai_reply_replace.into());
    s.set_ai_reply_retry(strings.ai_reply_retry.into());
    s.set_ai_chats(strings.ai_chats.into());
    s.set_mcp_disconnect(strings.mcp_disconnect.into());
    s.set_ai_stop(strings.ai_stop.into());
    s.set_ai_input_hint(strings.ai_input_hint.into());
    s.set_ai_empty(strings.ai_empty.into());
    s.set_ai_access_none(strings.ai_access_none.into());
    s.set_level_off(strings.level_off.into());
    s.set_level_read_only(strings.level_read_only.into());
    s.set_level_ask(strings.level_ask.into());
    s.set_level_trusted(strings.level_trusted.into());
    s.set_level_full(strings.level_full.into());
    s.set_level_help(strings.level_help.into());
    s.set_ai_not_configured(strings.ai_not_configured.into());
    s.set_ai_thinking(strings.ai_thinking.into());
    s.set_approve_allow(strings.approve_allow.into());
    s.set_approve_session(strings.approve_session.into());
    s.set_approve_deny(strings.approve_deny.into());
    s.set_approval_timeout(strings.approval_timeout.into());
    s.set_approval_removed_label(strings.approval_removed_label.into());
    s.set_approval_inserted_label(strings.approval_inserted_label.into());
    s.set_ai_settings_title(strings.ai_settings_title.into());
    s.set_ai_provider(strings.ai_provider.into());
    s.set_provider_custom(strings.provider_custom.into());
    s.set_ai_base_url(strings.ai_base_url.into());
    s.set_ai_model(strings.ai_model.into());
    s.set_ai_api_key(strings.ai_api_key.into());
    s.set_ai_key_hint(strings.ai_key_hint.into());
    s.set_ai_insecure(strings.ai_insecure.into());
    s.set_ai_allow_insecure(strings.ai_allow_insecure.into());
    s.set_ai_thought(strings.ai_thought.into());
    s.set_ai_details(strings.ai_details.into());
    s.set_ai_think_level(strings.ai_think_level.into());
    s.set_ai_think_off(strings.ai_think_off.into());
    s.set_ai_think_low(strings.ai_think_low.into());
    s.set_ai_think_medium(strings.ai_think_medium.into());
    s.set_ai_think_high(strings.ai_think_high.into());
    s.set_ai_think_note(strings.ai_think_note.into());
    s.set_ai_add_provider(strings.ai_add_provider.into());
    s.set_ai_add_openai_compat(strings.ai_add_openai_compat.into());
    s.set_ai_add_anthropic_compat(strings.ai_add_anthropic_compat.into());
    s.set_ai_remove_provider(strings.ai_remove_provider.into());
    s.set_ai_protocol(strings.ai_protocol.into());
    s.set_ai_context(strings.ai_context.into());
    s.set_ai_context_auto(strings.ai_context_auto.into());
    s.set_ai_test_connection(strings.ai_test_connection.into());
    s.set_ai_refresh_models(strings.ai_refresh_models.into());
    s.set_ai_key_save(strings.ai_key_save.into());
    s.set_ai_key_delete(strings.ai_key_delete.into());
    s.set_ai_redact(strings.ai_redact.into());
    s.set_ai_access_title(strings.ai_access_title.into());
    s.set_ai_untitled_access(strings.ai_untitled_access.into());
    s.set_ai_no_folder(strings.ai_no_folder.into());
    s.set_mcp_title(strings.mcp_title.into());
    s.set_mcp_enable(strings.mcp_enable.into());
    s.set_mcp_off_note(strings.mcp_off_note.into());
    s.set_mcp_no_clients(strings.mcp_no_clients.into());
    s.set_mcp_setup_cli(strings.mcp_setup_cli.into());
    s.set_mcp_setup_json(strings.mcp_setup_json.into());
    s.set_mcp_copy(strings.mcp_copy.into());
    s.set_table_edit(strings.table_edit.into());
    s.set_table_row_above(strings.table_row_above.into());
    s.set_table_row_below(strings.table_row_below.into());
    s.set_table_column_left(strings.table_column_left.into());
    s.set_table_column_right(strings.table_column_right.into());
    s.set_table_delete_row(strings.table_delete_row.into());
    s.set_table_delete_column(strings.table_delete_column.into());
    s.set_table_align_left(strings.table_align_left.into());
    s.set_table_align_center(strings.table_align_center.into());
    s.set_table_align_right(strings.table_align_right.into());
    s.set_table_delete_table(strings.table_delete_table.into());
    s.set_table_dialog_title(strings.table_dialog_title.into());
    s.set_table_rows(strings.table_rows.into());
    s.set_table_columns(strings.table_columns.into());
    s.set_menu_edit_header(strings.menu_edit_header.into());
    s.set_menu_edit_footer(strings.menu_edit_footer.into());
    s.set_menu_back_to_body(strings.menu_back_to_body.into());
    s.set_menu_page_number(strings.menu_page_number.into());
    s.set_story_header(strings.story_header.into());
    s.set_story_footer(strings.story_footer.into());
    s.set_story_footnote(strings.story_footnote.into());
    s.set_story_endnote(strings.story_endnote.into());
    s.set_table_merge(strings.table_merge.into());
    s.set_table_split(strings.table_split.into());
    s.set_table_unmerge(strings.table_unmerge.into());
    s.set_split_dialog_title(strings.split_dialog_title.into());
    s.set_picture_wrap(strings.picture_wrap.into());
    s.set_wrap_inline(strings.wrap_inline.into());
    s.set_wrap_square(strings.wrap_square.into());
    s.set_wrap_tight(strings.wrap_tight.into());
    s.set_wrap_top_bottom(strings.wrap_top_bottom.into());
    s.set_wrap_behind(strings.wrap_behind.into());
    s.set_wrap_front(strings.wrap_front.into());
    s.set_menu_review(strings.menu_review.into());
    s.set_review_show_markup(strings.review_show_markup.into());
    s.set_review_previous(strings.review_previous.into());
    s.set_review_next(strings.review_next.into());
    s.set_review_accept(strings.review_accept.into());
    s.set_review_reject(strings.review_reject.into());
    s.set_review_accept_all(strings.review_accept_all.into());
    s.set_review_reject_all(strings.review_reject_all.into());
    s.set_review_comments(strings.review_comments.into());
    s.set_comments_title(strings.comments_title.into());
    s.set_comments_empty(strings.comments_empty.into());
    s.set_clipboard_picture(strings.clipboard_picture.into());
    s.set_review_track(strings.review_track.into());
    s.set_review_new_comment(strings.review_new_comment.into());
    s.set_review_reviewer(strings.review_reviewer.into());
    s.set_reviewer_title(strings.reviewer_title.into());
    s.set_reviewer_name(strings.reviewer_name.into());
    s.set_reviewer_initials(strings.reviewer_initials.into());
    s.set_reviewer_hint(strings.reviewer_hint.into());
    s.set_comment_edit(strings.comment_edit.into());
    s.set_comment_delete(strings.comment_delete.into());
    s.set_menu_page_setup(strings.menu_page_setup.into());
    s.set_page_title(strings.page_title.into());
    s.set_page_this_section(strings.page_this_section.into());
    s.set_page_whole_document(strings.page_whole_document.into());
    s.set_page_paper(strings.page_paper.into());
    s.set_page_custom(strings.page_custom.into());
    s.set_page_width(strings.page_width.into());
    s.set_page_height(strings.page_height.into());
    s.set_page_portrait(strings.page_portrait.into());
    s.set_page_landscape(strings.page_landscape.into());
    s.set_page_margin_top(strings.page_margin_top.into());
    s.set_page_margin_bottom(strings.page_margin_bottom.into());
    s.set_page_margin_left(strings.page_margin_left.into());
    s.set_page_margin_right(strings.page_margin_right.into());
    s.set_page_columns(strings.page_columns.into());
    s.set_page_column_space(strings.page_column_space.into());
    s.set_page_separator(strings.page_separator.into());
    s.set_page_unit(strings.page_unit.into());
    s.set_format_endnote(strings.format_endnote.into());
    s.set_menu_column_break(strings.menu_column_break.into());
    s.set_menu_section_break(strings.menu_section_break.into());
    s.set_section_next_page(strings.section_next_page.into());
    s.set_section_continuous(strings.section_continuous.into());
    s.set_section_even(strings.section_even.into());
    s.set_section_odd(strings.section_odd.into());
    s.set_menu_section_remove(strings.menu_section_remove.into());
    s.set_menu_paragraph(strings.menu_paragraph.into());
    s.set_para_title(strings.para_title.into());
    s.set_spacing_before(strings.spacing_before.into());
    s.set_spacing_after(strings.spacing_after.into());
    s.set_spacing_page_break(strings.spacing_page_break.into());
    s.set_spacing_mixed_hint(strings.spacing_mixed_hint.into());
    s.set_cells_mixed_hint(strings.cells_mixed_hint.into());
    s.set_text_mixed_hint(strings.text_mixed_hint.into());
    s.set_menu_show_marks(strings.menu_show_marks.into());
    s.set_toolbar_more(strings.toolbar_more.into());
    s.set_menu_font(strings.menu_font.into());
    s.set_table_align_menu(strings.table_align_menu.into());
    s.set_tbl_left(strings.tbl_left.into());
    s.set_tbl_center(strings.tbl_center.into());
    s.set_tbl_right(strings.tbl_right.into());
    s.set_table_distribute_columns(strings.table_distribute_columns.into());
    s.set_table_distribute_rows(strings.table_distribute_rows.into());
    s.set_table_borders_shading(strings.table_borders_shading.into());
    s.set_table_size(strings.table_size.into());
    s.set_cell_apply_to(strings.cell_apply_to.into());
    s.set_cell_scope_cells(strings.cell_scope_cells.into());
    s.set_cell_scope_table(strings.cell_scope_table.into());
    s.set_bs_title(strings.bs_title.into());
    s.set_bs_borders(strings.bs_borders.into());
    s.set_bs_width(strings.bs_width.into());
    s.set_bs_color(strings.bs_color.into());
    s.set_bs_shading(strings.bs_shading.into());
    s.set_bs_shading_color(strings.bs_shading_color.into());
    s.set_sz_title(strings.sz_title.into());
    s.set_sz_column(strings.sz_column.into());
    s.set_sz_row(strings.sz_row.into());
    s.set_sz_auto(strings.sz_auto.into());
    s.set_sz_at_least(strings.sz_at_least.into());
    s.set_sz_exactly(strings.sz_exactly.into());
    s.set_sz_height(strings.sz_height.into());
    s.set_format_text_box(strings.format_text_box.into());
    s.set_wrap_side_menu(strings.wrap_side_menu.into());
    s.set_wrap_both(strings.wrap_both.into());
    s.set_wrap_left(strings.wrap_left.into());
    s.set_wrap_right(strings.wrap_right.into());
    s.set_wrap_largest(strings.wrap_largest.into());
    s.set_menu_crop_picture(strings.menu_crop_picture.into());
    s.set_crop_title(strings.crop_title.into());
    s.set_crop_left(strings.crop_left.into());
    s.set_crop_top(strings.crop_top.into());
    s.set_crop_right(strings.crop_right.into());
    s.set_crop_bottom(strings.crop_bottom.into());
    s.set_crop_hint(strings.crop_hint.into());
    s.set_comment_reply(strings.comment_reply.into());
    s.set_comment_resolve(strings.comment_resolve.into());
    s.set_comment_reopen(strings.comment_reopen.into());
    s.set_comment_resolved_tag(strings.comment_resolved_tag.into());
    s.set_review_reply(strings.review_reply.into());
    s.set_para_left(strings.para_left.into());
    s.set_para_right(strings.para_right.into());
    s.set_para_special(strings.para_special.into());
    s.set_para_special_none(strings.para_special_none.into());
    s.set_para_first_line(strings.para_first_line.into());
    s.set_para_hanging(strings.para_hanging.into());
    s.set_para_by(strings.para_by.into());
    s.set_para_line(strings.para_line.into());
    s.set_para_line_single(strings.para_line_single.into());
    s.set_para_line_15(strings.para_line_15.into());
    s.set_para_line_double(strings.para_line_double.into());
    s.set_para_line_at_least(strings.para_line_at_least.into());
    s.set_para_line_exactly(strings.para_line_exactly.into());
    s.set_para_line_multiple(strings.para_line_multiple.into());
    s.set_para_line_value(strings.para_line_value.into());
    s.set_para_keep_next(strings.para_keep_next.into());
    s.set_para_keep_lines(strings.para_keep_lines.into());
    s.set_para_widow(strings.para_widow.into());
    s.set_font_title(strings.font_title.into());
    s.set_font_superscript(strings.font_superscript.into());
    s.set_font_subscript(strings.font_subscript.into());
    s.set_font_small_caps(strings.font_small_caps.into());
    s.set_font_all_caps(strings.font_all_caps.into());
    s.set_font_double_strike(strings.font_double_strike.into());
    s.set_font_hidden(strings.font_hidden.into());
    s.set_font_spacing(strings.font_spacing.into());
    s.set_font_raise(strings.font_raise.into());
    s.set_page_margin_header(strings.page_margin_header.into());
    s.set_page_margin_footer(strings.page_margin_footer.into());
    s.set_page_margin_gutter(strings.page_margin_gutter.into());
    s.set_cell_shading(strings.cell_shading.into());
    s.set_shade_none(strings.shade_none.into());
    s.set_shade_light_gray(strings.shade_light_gray.into());
    s.set_shade_gray(strings.shade_gray.into());
    s.set_shade_orange(strings.shade_orange.into());
    s.set_shade_yellow(strings.shade_yellow.into());
    s.set_shade_green(strings.shade_green.into());
    s.set_shade_blue(strings.shade_blue.into());
    s.set_cell_borders(strings.cell_borders.into());
    s.set_border_all(strings.border_all.into());
    s.set_border_none(strings.border_none.into());
    s.set_border_outside(strings.border_outside.into());
    s.set_border_inside(strings.border_inside.into());
    s.set_cell_valign(strings.cell_valign.into());
    s.set_valign_top(strings.valign_top.into());
    s.set_valign_center(strings.valign_center.into());
    s.set_valign_bottom(strings.valign_bottom.into());
    s.set_link_follow_bookmark(strings.link_follow_bookmark.into());
    s.set_link_bookmarks(strings.link_bookmarks.into());
    s.set_menu_bookmarks(strings.menu_bookmarks.into());
    s.set_bm_title(strings.bm_title.into());
    s.set_bm_name(strings.bm_name.into());
    s.set_bm_show_hidden(strings.bm_show_hidden.into());
    s.set_bm_add(strings.bm_add.into());
    s.set_bm_delete(strings.bm_delete.into());
    s.set_bm_go(strings.bm_go.into());
    s.set_bm_page(strings.bm_page.into());
    s.set_bm_elsewhere(strings.bm_elsewhere.into());
    s.set_bm_none(strings.bm_none.into());
    s.set_bm_moved(strings.bm_moved.into());
    s.set_bm_err_empty(strings.bm_err_empty.into());
    s.set_bm_err_start(strings.bm_err_start.into());
    s.set_bm_err_char(strings.bm_err_char.into());
    s.set_bm_err_long(strings.bm_err_long.into());
    s.set_bm_err_range(strings.bm_err_range.into());
    s.set_notice_bookmark_missing(strings.notice_bookmark_missing.into());
    s.set_toc_insert(strings.toc_insert.into());
    s.set_toc_insert_levels(strings.toc_insert_levels.into());
    s.set_toc_update(strings.toc_update.into());
    s.set_toc_update_all(strings.toc_update_all.into());
    s.set_toc_dialog_title(strings.toc_dialog_title.into());
    s.set_toc_level_from(strings.toc_level_from.into());
    s.set_toc_level_to(strings.toc_level_to.into());
    s.set_toc_err_levels(strings.toc_err_levels.into());
    s.set_toc_err_no_headings(strings.toc_err_no_headings.into());
    s.set_toc_err_inside(strings.toc_err_inside.into());
    s.set_toc_err_switch(strings.toc_err_switch.into());
    s.set_toc_err_layout(strings.toc_err_layout.into());
    s.set_toc_err_no_toc(strings.toc_err_no_toc.into());
    s.set_toc_err_not_body(strings.toc_err_not_body.into());
    s.set_page_mirror(strings.page_mirror.into());
    s.set_page_gutter_top(strings.page_gutter_top.into());
    s.set_page_whole_group(strings.page_whole_group.into());
    s.set_page_inside(strings.page_inside.into());
    s.set_page_outside(strings.page_outside.into());
    s.set_pn_insert(strings.pn_insert.into());
    s.set_pn_insert_count(strings.pn_insert_count.into());
    s.set_pn_insert_section(strings.pn_insert_section.into());
    s.set_pn_format(strings.pn_format.into());
    s.set_pn_title(strings.pn_title.into());
    s.set_pn_number_format(strings.pn_number_format.into());
    s.set_pn_other_format(strings.pn_other_format.into());
    s.set_pn_continue(strings.pn_continue.into());
    s.set_pn_start_at(strings.pn_start_at.into());
    s.set_pn_err_start(strings.pn_err_start.into());
    s.set_pn_err_format(strings.pn_err_format.into());
    s.set_menu_header_footer(strings.menu_header_footer.into());
    s.set_hf_title_page(strings.hf_title_page.into());
    s.set_hf_odd_even(strings.hf_odd_even.into());
    s.set_hf_link_previous(strings.hf_link_previous.into());
    s.set_hf_remove_header(strings.hf_remove_header.into());
    s.set_hf_remove_footer(strings.hf_remove_footer.into());
    s.set_notice_unlink_refused(strings.notice_unlink_refused.into());
    s.set_story_header_first(strings.story_header_first.into());
    s.set_story_header_even(strings.story_header_even.into());
    s.set_story_footer_first(strings.story_footer_first.into());
    s.set_story_footer_even(strings.story_footer_even.into());
    s.set_story_in_section(strings.story_in_section.into());
    s.set_story_same_as_previous(strings.story_same_as_previous.into());
    s.set_format_styles(strings.format_styles.into());
    s.set_menu_bullets(strings.menu_bullets.into());
    s.set_menu_numbering(strings.menu_numbering.into());
    s.set_list_none(strings.list_none.into());
    s.set_numbering_restart(strings.numbering_restart.into());
    s.set_numbering_continue(strings.numbering_continue.into());
    s.set_numbering_set_value(strings.numbering_set_value.into());
    s.set_format_tabs(strings.format_tabs.into());
    s.set_format_clear(strings.format_clear.into());
    s.set_style_title(strings.style_title.into());
    s.set_style_list_head(strings.style_list_head.into());
    s.set_style_based_on(strings.style_based_on.into());
    s.set_style_next(strings.style_next.into());
    s.set_style_east_font(strings.style_east_font.into());
    s.set_style_size(strings.style_size.into());
    s.set_style_list_head_char(strings.style_list_head_char.into());
    s.set_style_new_hint_char(strings.style_new_hint_char.into());
    s.set_style_highlight(strings.style_highlight.into());
    s.set_unit_suffix(strings.unit_suffix.into());
    s.set_unit_word(strings.unit_word.into());
    s.set_style_color(strings.style_color.into());
    s.set_style_align(strings.style_align.into());
    s.set_align_left(strings.align_left.into());
    s.set_align_center(strings.align_center.into());
    s.set_align_right(strings.align_right.into());
    s.set_align_justify(strings.align_justify.into());
    s.set_style_apply(strings.style_apply.into());
    s.set_style_new(strings.style_new.into());
    s.set_style_update(strings.style_update.into());
    s.set_style_create(strings.style_create.into());
    s.set_style_back(strings.style_back.into());
    s.set_style_new_name(strings.style_new_name.into());
    s.set_style_from_caret(strings.style_from_caret.into());
    s.set_style_pick_hint(strings.style_pick_hint.into());
    s.set_style_new_hint(strings.style_new_hint.into());
    s.set_tabs_title(strings.tabs_title.into());
    s.set_tabs_list_head(strings.tabs_list_head.into());
    s.set_tabs_position(strings.tabs_position.into());
    s.set_tabs_leader(strings.tabs_leader.into());
    s.set_tabs_decimal(strings.tabs_decimal.into());
    s.set_tabs_bar(strings.tabs_bar.into());
    s.set_tabs_leader_dots(strings.tabs_leader_dots.into());
    s.set_tabs_leader_hyphens(strings.tabs_leader_hyphens.into());
    s.set_tabs_leader_underscore(strings.tabs_leader_underscore.into());
    s.set_tabs_leader_middle(strings.tabs_leader_middle.into());
    s.set_tabs_add(strings.tabs_add.into());
    s.set_tabs_remove(strings.tabs_remove.into());
    s.set_tabs_clear(strings.tabs_clear.into());
    s.set_tabs_default(strings.tabs_default.into());
    s.set_tabs_none(strings.tabs_none.into());
    s.set_tabs_mixed(strings.tabs_mixed.into());
    ui.set_heading_names(model(
        toolbar::heading_names(strings)
            .into_iter()
            .map(SharedString::from)
            .collect(),
    ));

    ui.set_language_index(language.index() as i32);
    ui.set_kinds(model(
        DocKind::ALL
            .into_iter()
            .map(|kind| KindItem {
                kind: kind.index() as i32,
                name: kind.name().into(),
                tagline: strings.kind_tagline(kind).into(),
            })
            .collect(),
    ));
    s.set_pbd_title(strings.pbd_title.into());
    s.set_pbd_box(strings.pbd_box.into());
    s.set_pbd_sides(strings.pbd_sides.into());
    s.set_pbd_top(strings.pbd_top.into());
    s.set_pbd_bottom(strings.pbd_bottom.into());
    s.set_pbd_left(strings.pbd_left.into());
    s.set_pbd_right(strings.pbd_right.into());
    s.set_pbd_between(strings.pbd_between.into());
    s.set_pbd_style(strings.pbd_style.into());
    s.set_pbd_single(strings.pbd_single.into());
    s.set_pbd_double(strings.pbd_double.into());
    s.set_pbd_dotted(strings.pbd_dotted.into());
    s.set_pbd_dashed(strings.pbd_dashed.into());
    s.set_pbd_thick(strings.pbd_thick.into());
    s.set_pbd_distance(strings.pbd_distance.into());
    s.set_pbd_mixed_hint(strings.pbd_mixed_hint.into());
    s.set_approval_word_highlight(strings.approval_word_highlight.into());
    s.set_menu_char_style(strings.menu_char_style.into());
    s.set_style_none_choice(strings.style_none_choice.into());
    s.set_char_style_more(strings.char_style_more.into());
    s.set_menu_multilevel(strings.menu_multilevel.into());
    s.set_ml_chapter(strings.ml_chapter.into());
    s.set_ml_demote(strings.ml_demote.into());
    s.set_ml_promote(strings.ml_promote.into());
    s.set_ml_define(strings.ml_define.into());
    s.set_menu_table_style(strings.menu_table_style.into());
    s.set_tl_header(strings.tl_header.into());
    s.set_tl_total(strings.tl_total.into());
    s.set_tl_first_col(strings.tl_first_col.into());
    s.set_tl_last_col(strings.tl_last_col.into());
    s.set_tl_band_rows(strings.tl_band_rows.into());
    s.set_tl_band_cols(strings.tl_band_cols.into());
    s.set_sd_tab_para(strings.sd_tab_para.into());
    s.set_sd_tab_char(strings.sd_tab_char.into());
    s.set_style_new_char_from(strings.style_new_char_from.into());
    s.set_style_linked(strings.style_linked.into());
    s.set_ll_title(strings.ll_title.into());
    s.set_ll_levels_head(strings.ll_levels_head.into());
    s.set_ll_format(strings.ll_format.into());
    s.set_ll_text(strings.ll_text.into());
    s.set_ll_text_hint(strings.ll_text_hint.into());
    s.set_ll_start(strings.ll_start.into());
    s.set_ll_restart(strings.ll_restart.into());
    s.set_ll_align(strings.ll_align.into());
    s.set_ll_position(strings.ll_position.into());
    s.set_ll_indent(strings.ll_indent.into());
    s.set_ll_follow(strings.ll_follow.into());
    s.set_ll_follow_tab(strings.ll_follow_tab.into());
    s.set_ll_follow_space(strings.ll_follow_space.into());
    s.set_ll_follow_nothing(strings.ll_follow_nothing.into());
    s.set_ll_scope(strings.ll_scope.into());
    s.set_menu_shape(strings.menu_shape.into());
    s.set_shape_triangle(strings.shape_triangle.into());
    s.set_shape_right_arrow(strings.shape_right_arrow.into());
    s.set_shape_arrow(strings.shape_arrow.into());
    s.set_menu_shape_fill(strings.menu_shape_fill.into());
    s.set_menu_shape_outline(strings.menu_shape_outline.into());
    s.set_shape_no_line(strings.shape_no_line.into());
    s.set_shape_line_color(strings.shape_line_color.into());
    s.set_shape_line_width(strings.shape_line_width.into());
    s.set_shape_line_dash(strings.shape_line_dash.into());
    s.set_dash_solid(strings.dash_solid.into());
    s.set_dash_dot(strings.dash_dot.into());
    s.set_dash_dash(strings.dash_dash.into());
    s.set_dash_dash_dot(strings.dash_dash_dot.into());
    s.set_dash_long(strings.dash_long.into());
    s.set_dash_long_dot(strings.dash_long_dot.into());
    s.set_menu_shape_text(strings.menu_shape_text.into());
    s.set_menu_more_colours(strings.menu_more_colours.into());
    s.set_colour_title(strings.colour_title.into());
    s.set_colour_hex(strings.colour_hex.into());
    s.set_colour_err_hex(strings.colour_err_hex.into());
    s.set_menu_arrange(strings.menu_arrange.into());
    s.set_arrange_rotate_right(strings.arrange_rotate_right.into());
    s.set_arrange_rotate_left(strings.arrange_rotate_left.into());
    s.set_arrange_flip_h(strings.arrange_flip_h.into());
    s.set_arrange_flip_v(strings.arrange_flip_v.into());
    s.set_arrange_align(strings.arrange_align.into());
    s.set_align_top(strings.align_top.into());
    s.set_align_middle(strings.align_middle.into());
    s.set_align_bottom(strings.align_bottom.into());
    s.set_arrange_distribute_h(strings.arrange_distribute_h.into());
    s.set_arrange_distribute_v(strings.arrange_distribute_v.into());
    s.set_menu_arrowheads(strings.menu_arrowheads.into());
    s.set_arrow_start(strings.arrow_start.into());
    s.set_arrow_end(strings.arrow_end.into());
    s.set_arrow_none(strings.arrow_none.into());
    s.set_arrow_open(strings.arrow_open.into());
    s.set_arrow_triangle(strings.arrow_triangle.into());
    s.set_arrow_stealth(strings.arrow_stealth.into());
    s.set_arrow_oval(strings.arrow_oval.into());
    s.set_arrow_diamond(strings.arrow_diamond.into());
    s.set_menu_layout(strings.menu_layout.into());
    s.set_menu_hide_slide(strings.menu_hide_slide.into());
    s.set_slide_shapes_selected(strings.slide_shapes_selected.into());
    s.set_table_style_fill(strings.table_style_fill.into());
    s.set_table_limit_hint(strings.table_limit_hint.into());
    s.set_clipboard_slide(strings.clipboard_slide.into());
    s.set_menu_typeface(strings.menu_typeface.into());
    s.set_menu_text_colour(strings.menu_text_colour.into());
    s.set_menu_line_spacing(strings.menu_line_spacing.into());
    s.set_menu_line_spacing_options(strings.menu_line_spacing_options.into());
    s.set_spacing_dialog_title(strings.spacing_dialog_title.into());
    s.set_sx_underline_style(strings.sx_underline_style.into());
    s.set_sx_ul_single(strings.sx_ul_single.into());
    s.set_sx_ul_double(strings.sx_ul_double.into());
    s.set_sx_ul_thick(strings.sx_ul_thick.into());
    s.set_sx_ul_dotted(strings.sx_ul_dotted.into());
    s.set_sx_ul_dashed(strings.sx_ul_dashed.into());
    s.set_sx_ul_wavy(strings.sx_ul_wavy.into());
    s.set_sx_spc_very_tight(strings.sx_spc_very_tight.into());
    s.set_sx_spc_tight(strings.sx_spc_tight.into());
    s.set_sx_spc_normal(strings.sx_spc_normal.into());
    s.set_sx_spc_loose(strings.sx_spc_loose.into());
    s.set_sx_spc_very_loose(strings.sx_spc_very_loose.into());
    s.set_sx_more(strings.sx_more.into());
    s.set_sx_highlight(strings.sx_highlight.into());
    s.set_sx_change_case(strings.sx_change_case.into());
    s.set_sx_case_upper(strings.sx_case_upper.into());
    s.set_sx_case_lower(strings.sx_case_lower.into());
    s.set_sx_case_title(strings.sx_case_title.into());
    s.set_sx_case_sentence(strings.sx_case_sentence.into());
    s.set_sx_case_toggle(strings.sx_case_toggle.into());
    s.set_sx_copy_look(strings.sx_copy_look.into());
    s.set_sx_paste_look(strings.sx_paste_look.into());
    s.set_sx_bullets_item(strings.sx_bullets_item.into());
    s.set_sx_indent_item(strings.sx_indent_item.into());
    s.set_sx_box_item(strings.sx_box_item.into());
    s.set_sx_more_fonts(strings.sx_more_fonts.into());
    s.set_sx_border_top(strings.sx_border_top.into());
    s.set_sx_border_bottom(strings.sx_border_bottom.into());
    s.set_sx_border_left(strings.sx_border_left.into());
    s.set_sx_border_right(strings.sx_border_right.into());
    s.set_sx_border_inside_h(strings.sx_border_inside_h.into());
    s.set_sx_border_inside_v(strings.sx_border_inside_v.into());
    s.set_sx_border_diag_down(strings.sx_border_diag_down.into());
    s.set_sx_border_diag_up(strings.sx_border_diag_up.into());
    s.set_sx_border_style(strings.sx_border_style.into());
    s.set_sx_cell_margins(strings.sx_cell_margins.into());
    s.set_sx_text_direction(strings.sx_text_direction.into());
    s.set_sx_dir_horizontal(strings.sx_dir_horizontal.into());
    s.set_sx_dir_rotate90(strings.sx_dir_rotate90.into());
    s.set_sx_dir_rotate270(strings.sx_dir_rotate270.into());
    s.set_sx_dir_stacked(strings.sx_dir_stacked.into());
    s.set_sx_table_options(strings.sx_table_options.into());
    s.set_sx_opt_header(strings.sx_opt_header.into());
    s.set_sx_opt_total(strings.sx_opt_total.into());
    s.set_sx_opt_banded_rows(strings.sx_opt_banded_rows.into());
    s.set_sx_opt_first_col(strings.sx_opt_first_col.into());
    s.set_sx_opt_last_col(strings.sx_opt_last_col.into());
    s.set_sx_opt_banded_cols(strings.sx_opt_banded_cols.into());
    s.set_sx_table_style(strings.sx_table_style.into());
    s.set_color_white(strings.color_white.into());
    s.set_color_light_gray(strings.color_light_gray.into());
    s.set_color_gray(strings.color_gray.into());
    s.set_color_pale_orange(strings.color_pale_orange.into());
    s.set_color_pale_yellow(strings.color_pale_yellow.into());
    s.set_color_pale_green(strings.color_pale_green.into());
    s.set_color_pale_blue(strings.color_pale_blue.into());
    s.set_color_black(strings.color_black.into());
    s.set_color_dark_red(strings.color_dark_red.into());
    s.set_color_red(strings.color_red.into());
    s.set_color_orange(strings.color_orange.into());
    s.set_color_yellow(strings.color_yellow.into());
    s.set_color_light_green(strings.color_light_green.into());
    s.set_color_green(strings.color_green.into());
    s.set_color_blue(strings.color_blue.into());
    s.set_color_purple(strings.color_purple.into());
    s.set_shape_rect(strings.shape_rect.into());
    s.set_shape_round_rect(strings.shape_round_rect.into());
    s.set_shape_ellipse(strings.shape_ellipse.into());
    s.set_shape_line(strings.shape_line.into());
    s.set_menu_group(strings.menu_group.into());
    s.set_menu_ungroup(strings.menu_ungroup.into());
    s.set_menu_bring_forward(strings.menu_bring_forward.into());
    s.set_menu_send_backward(strings.menu_send_backward.into());
    s.set_shape_group(strings.shape_group.into());
    s.set_slide_objects_selected(strings.slide_objects_selected.into());
    s.set_menu_gradient(strings.menu_gradient.into());
    s.set_menu_transparency(strings.menu_transparency.into());
    s.set_menu_transparency_more(strings.menu_transparency_more.into());
    s.set_menu_arrow_size_start(strings.menu_arrow_size_start.into());
    s.set_menu_arrow_size_end(strings.menu_arrow_size_end.into());
    s.set_size_small(strings.size_small.into());
    s.set_size_medium(strings.size_medium.into());
    s.set_size_large(strings.size_large.into());
    s.set_gradient_title(strings.gradient_title.into());
    s.set_gradient_stop(strings.gradient_stop.into());
    s.set_gradient_position(strings.gradient_position.into());
    s.set_gradient_colour(strings.gradient_colour.into());
    s.set_gradient_angle(strings.gradient_angle.into());
    s.set_gradient_direction(strings.gradient_direction.into());
    s.set_gradient_add_stop(strings.gradient_add_stop.into());
    s.set_gradient_remove_stop(strings.gradient_remove_stop.into());
    s.set_gradient_err_position(strings.gradient_err_position.into());
    s.set_gradient_err_angle(strings.gradient_err_angle.into());
    s.set_transparency_fill_title(strings.transparency_fill_title.into());
    s.set_transparency_line_title(strings.transparency_line_title.into());
    s.set_transparency_value(strings.transparency_value.into());
    s.set_transparency_err(strings.transparency_err.into());
    s.set_family_basic(strings.family_basic.into());
    s.set_family_arrows(strings.family_arrows.into());
    s.set_family_stars(strings.family_stars.into());
    s.set_family_callouts(strings.family_callouts.into());
    s.set_family_flowchart(strings.family_flowchart.into());
    s.set_family_brackets(strings.family_brackets.into());
    s.set_family_equation(strings.family_equation.into());
    s.set_family_lines(strings.family_lines.into());
    s.set_menu_adjust_shape(strings.menu_adjust_shape.into());
    s.set_adjust_title(strings.adjust_title.into());
    s.set_adjust_label(strings.adjust_label.into());
    s.set_adjust_reset(strings.adjust_reset.into());
    s.set_adjust_err(strings.adjust_err.into());
    s.set_adjust_hint(strings.adjust_hint.into());
    slides_insert::set_names(ui, language);
    slides_picture::set_labels(ui, language);
    slides_deck::install_text(ui, strings);
    slides_presenter::install_text(ui, strings);
    slides_fill_text::install_text(ui, language);
    sheet_cells_text::install_text(ui, language);
    sheet_data::install_text(ui, language);
    sheet_objects_ui::install_text(ui, language);
    sheet_files_text::install_text(ui, language);
    sheet_clip_text::install_text(ui, language);
    inline_ai_ui::install_text(ui, language);
    agent::install_panel_text(ui, language);
    slides_anim::install_text(ui, language);
    slides_context::install_text(ui, strings);
    s.set_menu_export_pictures(strings.menu_export_pictures.into());
    s.set_export_dialog_pdf(strings.export_dialog_pdf.into());
    s.set_export_dialog_pictures(strings.export_dialog_pictures.into());
    s.set_export_hidden(strings.export_hidden.into());
    s.set_export_notes(strings.export_notes.into());
    s.set_export_scope_current(strings.export_scope_current.into());
    s.set_export_scope_all(strings.export_scope_all.into());
    s.set_export_width(strings.export_width.into());
    // Japanese text must not be drawn with Simplified Chinese letterforms, nor
    // the other way round.
    host::configure_shell_fonts_for(language.tag());
}

/// Lists that never change while the window is open.
fn apply_static_models(ui: &AppWindow) {
    ui.set_writer_kind(DocKind::Writer.index() as i32);
    ui.set_sheets_kind(DocKind::Sheets.index() as i32);
    ui.set_slides_kind(DocKind::Slides.index() as i32);
    ui.set_languages(model(
        Language::ALL
            .into_iter()
            .map(|language| SharedString::from(language.native_name()))
            .collect(),
    ));
}

fn tool_item(item: &toolbar::Item) -> ToolItem {
    let mut out = ToolItem {
        enabled: item.enabled,
        active: item.active,
        command: item.command.map_or(-1, Command::id),
        sticky: item.command.is_some_and(Command::keeps_panel_open),
        options: model(
            item.options
                .iter()
                .map(|option| SharedString::from(option.as_str()))
                .collect(),
        ),
        ..ToolItem::default()
    };
    match &item.control {
        Control::Button(icon) => {
            out.control = 0;
            out.icon = icon.path().into();
        }
        Control::Letter(text, style) => {
            out.control = 1;
            out.text = (*text).into();
            out.bold = style.bold;
            out.italic = style.italic;
            out.underline = style.underline;
            out.strike = style.strike;
        }
        Control::Select { value, width } => {
            out.control = 2;
            out.text = value.into();
            out.width = *width;
        }
        Control::Value { text, width } => {
            out.control = 3;
            out.text = text.into();
            out.width = *width;
        }
        Control::Swatch {
            icon,
            letter,
            color,
        } => {
            out.control = 6;
            out.icon = icon.map_or(SharedString::new(), |icon| icon.path().into());
            out.text = (*letter).into();
            out.has_swatch = color.is_some();
            if let Some([r, g, b, a]) = color {
                out.swatch = slint::Color::from_argb_u8(*a, *r, *g, *b);
            }
            out.colours = model(
                toolbar::PALETTE
                    .iter()
                    .map(|[r, g, b, a]| slint::Color::from_argb_u8(*a, *r, *g, *b))
                    .collect(),
            );
        }
        Control::Separator => out.control = 4,
        Control::Spacer => out.control = 5,
    }
    out
}

/// The toolbar's items for the window, each with the right edge it has in a
/// bar that has room (`button` is the width of a square control).
fn tool_items(items: &[toolbar::Item], button: f32) -> Vec<ToolItem> {
    let slots: Vec<Slot> = items.iter().map(|item| slot_of(item, button)).collect();
    items
        .iter()
        .zip(toolbar_overflow::ends(&slots))
        .map(|(item, end)| ToolItem {
            end,
            ..tool_item(item)
        })
        .collect()
}

/// Make the panel of the toolbar's "more" button for the room the bar has
/// now: the items it does not show, wrapped into rows. Called when the
/// toolbar's items or its width change.
fn refresh_overflow(ui: &AppWindow) {
    let items = ui.get_toolbar_items();
    let button = ui.global::<Tokens>().get_control_height();
    let mut slots = Vec::with_capacity(items.row_count());
    let mut at = 0.0_f32;
    for index in 0..items.row_count() {
        let Some(item) = items.row_data(index) else {
            break;
        };
        // The width is what the edge says, less the gap before it.
        let width = item.end
            - at
            - if index > 0 {
                toolbar_overflow::ITEM_GAP
            } else {
                0.0
            };
        at = item.end;
        slots.push(Slot {
            kind: match item.control {
                4 => SlotKind::Separator,
                5 => SlotKind::Spacer,
                _ => SlotKind::Item,
            },
            width: width.max(0.0),
        });
    }
    let panel = toolbar_overflow::panel(
        &slots,
        ui.get_toolbar_available(),
        ui.get_toolbar_row(),
        button,
    );
    let placed: Vec<OverflowItem> = panel
        .as_ref()
        .map(|panel| {
            panel
                .placed
                .iter()
                .filter_map(|placed| {
                    Some(OverflowItem {
                        item: items.row_data(placed.index)?,
                        x: placed.x,
                        y: placed.y,
                        width: placed.width,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    ui.set_toolbar_overflow_height(panel.map_or(0.0, |panel| panel.height));
    // The panel's controls are changed where they stand when only their
    // state changed: a control that is replaced while one of its lists is
    // being chosen from (a palette opened from the panel) is torn down in
    // the middle of the click that chose, which Slint does not survive.
    let current = ui.get_toolbar_overflow();
    let Some(rows) = current.as_any().downcast_ref::<VecModel<OverflowItem>>() else {
        ui.set_toolbar_overflow(model(placed));
        return;
    };
    let same_shape = rows.row_count() == placed.len()
        && placed.iter().enumerate().all(|(index, new)| {
            rows.row_data(index).is_some_and(|old| {
                old.item.command == new.item.command
                    && old.item.control == new.item.control
                    && old.x == new.x
                    && old.y == new.y
                    && old.width == new.width
            })
        });
    if same_shape {
        for (index, new) in placed.into_iter().enumerate() {
            if rows.row_data(index).is_some_and(|old| old != new) {
                rows.set_row_data(index, new);
            }
        }
    } else {
        rows.set_vec(placed);
    }
}

/// The tab strip.
fn refresh_tabs(ui: &AppWindow, shell: &Shell) {
    ui.set_tabs(model(
        shell
            .tabs
            .tabs()
            .iter()
            .map(|tab| TabItem {
                title: tab.title.as_str().into(),
                modified: tab.modified,
                kind: tab.kind.index() as i32,
            })
            .collect(),
    ));
    ui.set_active_index(shell.tabs.active_index().map_or(-1, |index| index as i32));
}

/// Push everything that depends on which tab is in front.
fn refresh_chrome(ui: &AppWindow, shell: &mut Shell) {
    shell.sync_modified();
    refresh_tabs(ui, shell);

    let active = shell.tabs.active().map(|tab| (tab.kind, tab.title.clone()));
    match active {
        Some((kind, title)) => {
            ui.set_active_kind(kind.index() as i32);
            ui.set_active_title(title.into());
            let strings = shell.language.strings();
            ui.set_placeholder_title(
                i18n::fill(strings.placeholder_title, "name", kind.name()).into(),
            );
            ui.set_placeholder_plan(strings.plan(kind).into());
        }
        None => {
            ui.set_active_kind(-1);
            ui.set_active_title(SharedString::new());
        }
    }
    ui.set_editing(shell.active_markdown().is_some());
    ui.set_can_save(
        shell.active_markdown().is_some()
            || shell.active_sheet().is_some()
            || shell.active_slides().is_some()
            || shell.active_doc().is_some(),
    );
    agent::refresh(ui, shell);
    schedule_outline(ui, shell);
    refresh_viewer(ui, shell);
    refresh_toolbar(ui, shell);
    refresh_status(ui, shell);
    refresh_find(ui, shell);
}

fn refresh_toolbar(ui: &AppWindow, shell: &mut Shell) {
    let (can_undo, can_redo) = undo_state(shell);
    ui.set_can_undo(can_undo);
    ui.set_can_redo(can_redo);
    let Some(kind) = shell.tabs.active().map(|tab| tab.kind) else {
        ui.set_toolbar_items(model(Vec::new()));
        refresh_overflow(ui);
        return;
    };
    let view = ViewState {
        zoom_percent: match shell.active_pdf().map(|tab| tab.view.zoom_percent()) {
            Some(percent) => percent as u32,
            None => match shell.active_sheet() {
                Some(tab) => u32::from(tab.view.zoom_percent()),
                None => shell
                    .active_doc()
                    .map_or(100, |tab| tab.view.zoom_percent() as u32),
            },
        },
        page: shell
            .active_pdf()
            .map_or((0, 0), |tab| (tab.view.current() + 1, tab.view.count())),
        thumbnails: shell.active_pdf().is_some_and(|tab| tab.view.strip_on()),
        can_undo,
        can_redo,
        view_mode: shell
            .active_markdown()
            .map_or(ViewMode::Edit, |editor| editor.view_mode),
        heading: shell
            .active_markdown()
            .map_or(0, |editor| editor.heading_level()),
        styles: shell
            .active_markdown()
            .map_or_else(Styles::default, |editor| editor.styles()),
        cell: shell
            .active_sheet()
            .map_or_else(CellLook::default, |tab| tab.cell_look()),
        ..ViewState::default()
    };
    let mut view = view;
    let mut doc_look = toolbar::DocLook::default();
    ui.set_doc_super(false);
    ui.set_doc_sub(false);
    if let Some(tab) = shell.active_doc() {
        let look = tab.look();
        view.cell = CellLook {
            bold: look.bold,
            italic: look.italic,
            underline: look.underline,
            strike: look.strike,
            ..CellLook::default()
        };
        ui.set_doc_super(look.superscript);
        ui.set_doc_sub(look.subscript);
        doc_look = look;
        // The file names built-in styles in English; the box shows Word's
        // name in the interface language, as the list does.
        doc_look.style = shown_style_name(
            shell.language.strings(),
            std::mem::take(&mut doc_look.style),
        );
    }
    let language_tag = shell.language.tag();
    if let Some(tab) = shell.active_slides() {
        let (cell, text, list, has_slide) = slides_ui::toolbar_state(tab);
        view.cell = cell;
        view.slide_text = text;
        view.slide_list = list;
        view.has_slide = has_slide;
        // The field shows the name of the family in the interface language.
        doc_look.font = slides_chars::shown_name(&slides_text::toolbar_look(ui, tab), language_tag);
    }
    shell.shown_cell = view.cell;
    shell.shown_heading = view.heading;
    shell.shown_styles = view.styles;
    ui.set_in_table(view.styles.table || writer_ui::in_table(shell));
    writer_ui::sync_flags(ui, shell);
    {
        use aster_markdown::format::Block;
        let styles = view.styles;
        ui.set_cell_bold(view.cell.bold);
        ui.set_cell_italic(view.cell.italic);
        ui.set_cell_underline(view.cell.underline);
        ui.set_cell_strike(view.cell.strike);
        ui.set_mark_bold(styles.bold);
        ui.set_mark_italic(styles.italic);
        ui.set_mark_strike(styles.strike);
        ui.set_mark_code(styles.code);
        ui.set_mark_block(match styles.block {
            Some(Block::Bullet) => 1,
            Some(Block::Numbered) => 2,
            Some(Block::Task) => 3,
            Some(Block::Quote) => 4,
            None => 0,
        });
        ui.set_mark_heading(i32::from(view.heading));
    }
    writer_ui::sync_format_marks(ui);
    let mut items = toolbar::toolbar_for(kind, view, &doc_look, shell.language.strings());
    let strings = shell.language.strings();
    if let Some(tab) = shell.active_slides() {
        slides_ui::fill_lists(&mut items, tab, strings, language_tag);
    }
    if let Some(tab) = shell.active_sheet() {
        let enabled = tab
            .view
            .sheet()
            .is_some_and(|s| s.kind == aster_sheets::SheetKind::Worksheet)
            && !tab.view.is_composing();
        sheet_objects_ui::fill_lists(&mut items, shell.language, enabled);
    }
    if let Some(tab) = shell.active_doc() {
        let styles = tab.style_names(strings);
        let can_save = ui.get_can_save();
        let composing = tab.view.is_composing();
        let can_comment = tab.view.can_add_comment();
        for item in &mut items {
            match item.command {
                Some(Command::ParagraphStyle) => item.options = styles.clone(),
                Some(Command::FontFamily) => {
                    item.options = toolbar::FONT_FAMILIES
                        .iter()
                        .map(|name| (*name).to_owned())
                        .collect();
                }
                // The same rule as the Review menu's "New Comment...".
                Some(Command::InsertComment) => {
                    item.enabled = can_save && !composing && can_comment;
                }
                Some(Command::FontSize) => {
                    item.options = toolbar::FONT_SIZES
                        .iter()
                        .map(|size| format!("{size}"))
                        .collect();
                }
                _ => {}
            }
        }
    }
    let button = ui.global::<Tokens>().get_control_height();
    ui.set_toolbar_items(model(tool_items(&items, button)));
    refresh_overflow(ui);
}

/// What the status bar says about a file's encoding and line endings.
fn format_label(format: &TextFormat) -> String {
    let mut label = String::from(format.encoding.label());
    let has_bom = matches!(
        format.encoding,
        Encoding::Utf8 | Encoding::Utf16Le | Encoding::Utf16Be
    );
    if format.bom && has_bom {
        label.push_str(" BOM");
    }
    label.push_str(" · ");
    label.push_str(format.line_ending.label());
    label
}

fn refresh_status(ui: &AppWindow, shell: &mut Shell) {
    // The assistant's chips follow the selection in the document in front.
    if ui.get_assistant_open() {
        agent::refresh_chips(ui, shell);
    }
    let strings = shell.language.strings();
    let words = shell.language.cells_strings();
    let kind = shell.tabs.active().map(|tab| tab.kind);
    let ime = shell.ime;
    ui.set_status_kind(
        kind.map_or(strings.start, |kind| strings.kind_label(kind))
            .into(),
    );
    // Workbooks and presentations can be edited and saved.
    ui.set_status_note(
        match kind {
            Some(DocKind::Pdf) if shell.active_pdf().is_some() => strings.read_only_note,
            Some(DocKind::Sheets) if shell.active_sheet().is_some() => "",
            Some(DocKind::Slides) if shell.active_slides().is_some() => "",
            Some(DocKind::Writer) if shell.active_doc().is_some() => "",
            Some(DocKind::Markdown) => strings.markdown_note,
            Some(_) => strings.placeholder_view,
            None => "",
        }
        .into(),
    );

    // Zoom exists on Writer and Markdown tabs; file details on Markdown tabs only.
    let language = shell.language;
    match shell.active_content() {
        Some(Content::Doc(tab)) => writer_ui::status(ui, strings, tab),
        Some(Content::Markdown(editor)) => {
            ui.set_status_zoom(format!("{}%", editor.zoom_percent).into());
            ui.set_zoom_enabled(true);
            ui.set_status_format(format_label(&editor.format).into());
            ui.set_format_utf8(editor.format.encoding == Encoding::Utf8);
            ui.set_format_crlf(editor.format.line_ending == aster_markdown::LineEnding::CrLf);
            writer_ui::sync_format_marks(ui);
            let notice = if let Some(reason) = &editor.record_failed {
                i18n::fill(strings.notice_record_failed, "reason", reason)
            } else if let Some(warning) = editor.disk_warning {
                match warning {
                    DiskWarning::Changed => strings.notice_disk_changed.to_owned(),
                    DiskWarning::Missing => strings.notice_disk_missing.to_owned(),
                    DiskWarning::ChangedWhileOpen => strings.notice_disk_changed_open.to_owned(),
                    DiskWarning::MissingWhileOpen => strings.notice_disk_missing_open.to_owned(),
                }
            } else if editor.reloaded {
                strings.notice_reloaded.to_owned()
            } else if editor.reopened {
                i18n::fill(
                    strings.notice_reopened,
                    "encoding",
                    editor.format.encoding.label(),
                )
            } else if editor.format_changed {
                i18n::fill(
                    strings.notice_format_changed,
                    "format",
                    &format_label(&editor.format),
                )
            } else if editor.find.replacing {
                strings.notice_replacing.to_owned()
            } else if let Some(count) = editor.find.replaced {
                i18n::fill(strings.notice_replaced, "count", &group_digits(count))
            } else if editor.link_refused {
                strings.notice_link_refused.to_owned()
            } else if editor.format.mixed_line_endings {
                i18n::fill(
                    strings.mixed_line_endings,
                    "style",
                    editor.format.line_ending.label(),
                )
            } else {
                String::new()
            };
            ui.set_status_notice(notice.into());
        }
        Some(Content::Sheet(tab)) => {
            ui.set_status_zoom(format!("{}%", tab.view.zoom_percent()).into());
            ui.set_zoom_enabled(true);
            let csv = sheet_files::status(language, tab);
            ui.set_csv_tab(csv.is_some());
            ui.set_status_format(csv.as_ref().map_or("XLSX", |(label, _)| label).into());
            let mut notice = match &tab.calc {
                office::Calc::Running => strings.calc_running.to_owned(),
                office::Calc::Done(0) => String::new(),
                office::Calc::Done(count) => {
                    i18n::fill(strings.calc_done, "count", &group_digits(*count))
                }
                office::Calc::Failed(reason) => i18n::fill(strings.calc_failed, "reason", reason),
            };
            // Excel shows 0 in a circular reference and says where it is.
            if let Some(&(sheet, at)) = tab.circular.first() {
                let name = tab
                    .view
                    .workbook()
                    .sheets
                    .get(sheet)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                notice = i18n::fill(strings.calc_circular, "cell", &format!("{name}!{at}"));
            }
            match &tab.refusal {
                Some(office::Refusal::Holds(what)) => {
                    let what = blocker_label(strings, what);
                    notice = i18n::fill(strings.lines_refused, "what", &what);
                }
                Some(office::Refusal::Full) => notice = strings.lines_full.to_owned(),
                Some(office::Refusal::LastSheet) => notice = strings.sheet_last.to_owned(),
                Some(office::Refusal::SheetHolds(what)) => {
                    let what = blocker_label(strings, what);
                    notice = i18n::fill(strings.sheet_holds, "what", &what);
                }
                Some(office::Refusal::Merged) => notice = strings.sort_merged.to_owned(),
                Some(office::Refusal::NoData) => notice = strings.filter_empty.to_owned(),
                Some(office::Refusal::Threaded) => notice = strings.comment_threaded.to_owned(),
                Some(office::Refusal::Data(text)) => notice = text.clone(),
                Some(office::Refusal::Object(err)) => {
                    notice = sheet_objects_ui::refusal_text(language, err);
                }
                Some(office::Refusal::CellsMerged) => {
                    notice = words.ic_merged.to_owned();
                }
                Some(office::Refusal::CellsFilter) => {
                    notice = words.ic_filter.to_owned();
                }
                Some(office::Refusal::NotOnList {
                    message,
                    kept,
                    list,
                }) => {
                    // The rule's own message first; the list's wording only
                    // for a list; else Excel's default for every other kind.
                    notice = if !message.is_empty() {
                        message.clone()
                    } else if *kept {
                        strings.list_kept.to_owned()
                    } else if *list {
                        strings.list_refused.to_owned()
                    } else {
                        language.data_strings().a_default.to_owned()
                    };
                }
                None => {
                    if let Some(count) = tab.find.replaced {
                        notice = i18n::fill(strings.notice_replaced, "count", &group_digits(count));
                    } else if let Some(text) = sheet_objects_ui::status(language, tab) {
                        notice = text;
                    }
                    if let Some(painter) = &tab.painter {
                        notice = if painter.sticky {
                            words.painter_sticky.to_owned()
                        } else {
                            words.painter_on.to_owned()
                        };
                    } else if let Some(link) = tab.active_link() {
                        notice = format!("{} ({})", link.shown(), words.link_tip_open);
                    }
                }
            }
            if notice.is_empty()
                && let Some((_, Some(note))) = csv
            {
                notice = note;
            }
            ui.set_status_notice(notice.into());
            sheet_clip_ui::sync(ui, shell);
        }
        Some(Content::Slides(tab)) => {
            ui.set_status_zoom(SharedString::new());
            ui.set_zoom_enabled(false);
            ui.set_status_format("PPTX".into());
            let notice = match tab.notice {
                Some(office::SlideNotice::PasteLeftOut(count)) => {
                    i18n::fill(strings.paste_left_out, "count", &group_digits(count))
                }
                Some(office::SlideNotice::Replaced(count)) => {
                    i18n::fill(strings.notice_replaced, "count", &group_digits(count))
                }
                Some(office::SlideNotice::MatchInNotes) => strings.find_in_notes.to_owned(),
                Some(office::SlideNotice::ExportedPages(count)) => {
                    i18n::fill(strings.export_done_pdf, "count", &group_digits(count))
                }
                Some(office::SlideNotice::ExportedPagesOfSlides { slides, pages }) => {
                    let said = i18n::fill(
                        strings.export_done_pdf_notes,
                        "slides",
                        &group_digits(slides),
                    );
                    i18n::fill(&said, "pages", &group_digits(pages))
                }
                Some(office::SlideNotice::ExportedPictures(count)) => {
                    i18n::fill(strings.export_done_pictures, "count", &group_digits(count))
                }
                Some(office::SlideNotice::LinkRefused) => strings.notice_link_refused.to_owned(),
                Some(office::SlideNotice::LinkNotFollowed) => {
                    strings.dk_link_follow_other.to_owned()
                }
                Some(office::SlideNotice::LinkGone) => strings.dk_link_missing_slide.to_owned(),
                Some(notice) => slides_cells::notice_text(strings, notice).unwrap_or_default(),
                // The crop mode, a connector's end or an adjust handle being
                // dragged: what is going on.
                None if slides_picture::crop_notice(strings, &tab.view).is_some()
                    || slides_reshape::notice(strings, &tab.view).is_some() =>
                {
                    slides_picture::crop_notice(strings, &tab.view)
                        .or_else(|| slides_reshape::notice(strings, &tab.view))
                        .unwrap_or_default()
                }
                // Over a link: where it goes and how to follow it.
                None => match &tab.link_hover {
                    Some(hint) => slides_links::hint_text(strings, tab.view.presentation(), hint),
                    None => String::new(),
                },
            };
            ui.set_status_notice(notice.into());
        }
        Some(Content::Pdf(tab)) => {
            ui.set_status_zoom(format!("{}%", tab.view.zoom_percent()).into());
            ui.set_zoom_enabled(true);
            ui.set_status_format("PDF".into());
            let notice = if tab.stopped() {
                strings.pdf_stopped.to_owned()
            } else if tab.find.open && tab.find.truncated {
                pdf::truncated_notice(strings, tab.view.hit_count())
            } else if tab.view.text_state(tab.view.current()) == Some(false) {
                strings.pdf_no_text_page.to_owned()
            } else {
                String::new()
            };
            ui.set_status_notice(notice.into());
        }
        None => {
            ui.set_status_zoom(SharedString::new());
            ui.set_zoom_enabled(false);
            ui.set_status_format(SharedString::new());
            ui.set_status_notice(SharedString::new());
        }
    }

    if let Some(cells) = shell
        .active_sheet()
        .map(|tab| tab.view.sheet().map_or(0, |sheet| sheet.cell_count()))
    {
        ui.set_status_words(i18n::fill(strings.cell_count, "count", &group_digits(cells)).into());
        // Average, count and sum of the selected numbers.
        let stats = sheet_cells_ui::stats_text(shell);
        ui.set_status_chars(stats.into());
        ui.set_status_ime(SharedString::new());
        ui.set_status_composing(false);
    } else if let Some(tab) = shell.active_pdf() {
        let position = i18n::fill(
            &i18n::fill(
                strings.pdf_page_position,
                "index",
                &group_digits(tab.view.current() + 1),
            ),
            "count",
            &group_digits(tab.view.count()),
        );
        ui.set_status_words(position.into());
        ui.set_status_chars(SharedString::new());
        ui.set_status_ime(SharedString::new());
        ui.set_status_composing(false);
    } else if let Some(tab) = shell.active_slides() {
        let hidden = tab
            .view
            .presentation()
            .slides
            .get(tab.view.current())
            .is_some_and(|slide| slide.hidden);
        let mut position = if tab.view.count() == 0 {
            String::new()
        } else {
            i18n::fill(
                &i18n::fill(
                    strings.slide_position,
                    "index",
                    &(tab.view.current() + 1).to_string(),
                ),
                "count",
                &tab.view.count().to_string(),
            )
        };
        if hidden {
            position = format!("{position} · {}", strings.slide_hidden);
        }
        // How many slides are selected, how many animations this one has.
        for part in slides_deck::status_parts(strings, tab) {
            position = format!("{position} · {part}");
        }
        ui.set_status_words(position.into());
        let selected = slides_shapes::selection_name(strings, &tab.view);
        let selected = slides_context::with_group_hint(strings, &tab.view, selected);
        ui.set_status_note(selected.unwrap_or_default().into());
        ui.set_status_chars(SharedString::new());
        ui.set_status_ime(SharedString::new());
        ui.set_status_composing(false);
    } else if let Some(tab) = shell.active_doc() {
        writer_ui::counts(ui, strings, tab);
    } else {
        match shell.active_content() {
            Some(content) => {
                let stats = content.stats();
                let count = |template: &str, value: usize| {
                    SharedString::from(i18n::fill(template, "count", &group_digits(value)))
                };
                ui.set_status_words(count(strings.word_count, stats.words));
                ui.set_status_chars(count(strings.char_count, stats.chars));
                let composing = content.surface().is_composing();
                let state = if composing { ImeState::Composing } else { ime };
                ui.set_status_ime(strings.ime(state).into());
                ui.set_status_composing(composing);
            }
            None => {
                ui.set_status_words(SharedString::new());
                ui.set_status_chars(SharedString::new());
                ui.set_status_ime(SharedString::new());
                ui.set_status_composing(false);
            }
        }
    }

    // A file being opened says so above anything else.
    if let Some(path) = shell.opening.last() {
        let name = files::display_name(path);
        ui.set_status_notice(i18n::fill(strings.notice_opening, "name", &name).into());
    }
}

/// Count the words of the tab in front again on another thread, if an edit
/// could not be counted locally and its text is too large to count here.
fn schedule_count(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(editor) = shell.markdown(id) else {
        return;
    };
    if !editor.stats_stale || editor.counting {
        return;
    }
    editor.counting = true;
    let text = editor.document.text().clone();
    let version = editor.text_version();
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let stats = TextStats::of_rope(&text);
        drop(text);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| {
                    if let Some(editor) = shell.markdown(id) {
                        editor.counting = false;
                        editor.counted(version, stats);
                    }
                    // The text may have changed again meanwhile.
                    schedule_count(ui, shell);
                    refresh_status(ui, shell);
                }),
            );
        });
    });
}

/// Bring the document area up to date after something changed: the surface
/// takes its size and caret, the scroll bar and the input method's candidate
/// window follow it, and a Markdown tab's preview and the source are lined up.
/// Drawing the pixels waits until the pending events have been handled, so
/// that ten pointer moves in one display frame are one frame ([`draw_frame`]).
fn present(ui: &AppWindow, shell: &mut Shell) {
    shell.sync_pdf_front();
    if slides_ui::present_show(ui, shell) {
        frames::forget_shown();
        return;
    }
    let scale = ui.window().scale_factor();
    let width = to_px(ui.get_surface_width(), scale);
    let height = to_px(ui.get_surface_height(), scale);
    let focused = ui.get_surface_focused();
    let caret_on = shell.caret_on && focused;
    let mode = shell
        .active_markdown()
        .map_or(ViewMode::Edit, |editor| editor.view_mode);
    ui.set_view_mode(match mode {
        ViewMode::Edit => 0,
        ViewMode::Split => 1,
        ViewMode::Preview => 2,
    });
    if mode.shows_preview() {
        present_preview(ui, shell);
    }
    if mode.shows_source() {
        if let Some(editor) = shell.active_markdown() {
            editor.decorate();
        }
        if width != 0
            && height != 0
            && let Some(surface) = shell.active_surface()
        {
            surface.resize(width, height, scale);
            surface.set_caret_on(caret_on);
            feed_back_scroll(ui, surface, scale);
        }
        // The page number and zoom of a Word document follow the view.
        writer_ui::follow_view(ui, shell);
    }
    request_frame(ui, shell);
}

/// The range of the scroll bar. It does not need the surface drawn.
fn feed_back_scroll(ui: &AppWindow, surface: &mut dyn Surface, scale: f32) {
    let (offset, max) = surface.scroll_range();
    ui.set_scroll_offset(offset as f32 / scale);
    ui.set_scroll_max(max as f32 / scale);
}

/// Ask for the document area to be drawn: once, after the events that are
/// waiting, however many requests come before then.
fn request_frame(ui: &AppWindow, shell: &mut Shell) {
    let waiting = frames::request();
    if !frames::defers() {
        draw_frame(ui, shell);
    } else if !waiting {
        let ui = ui.clone_strong();
        Timer::single_shot(Duration::ZERO, move || {
            deliver(ui, Box::new(draw_frame));
        });
    }
}

/// Draw the document in front (and the preview of a Markdown tab) and hand
/// the frames to Slint; what `present` asked for since the last frame.
fn draw_frame(ui: &AppWindow, shell: &mut Shell) {
    let presents = frames::take();
    if shell
        .active_slides()
        .is_some_and(|tab| tab.view.is_presenting())
    {
        // A show is drawn by `present_show`, when it asks.
        return;
    }
    let scale = ui.window().scale_factor();
    let width = to_px(ui.get_surface_width(), scale);
    let height = to_px(ui.get_surface_height(), scale);
    let focused = ui.get_surface_focused();
    let mode = shell
        .active_markdown()
        .map_or(ViewMode::Edit, |editor| editor.view_mode);
    if mode.shows_preview() {
        draw_preview(ui, shell, presents);
    }
    if !mode.shows_source() || width == 0 || height == 0 {
        return;
    }
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let kind = shell.contents.get(&id).map(Content::kind);
    let held = frames::is_shown(id);
    let Some(surface) = shell.active_surface() else {
        return;
    };
    surface.resize(width, height, scale);
    match host::frame(surface, held) {
        host::Frame::New(frame, times) => {
            ui.set_frame(frame);
            frames::set_shown(id);
            frames::log(kind.unwrap_or("?"), (width, height), times, presents);
        }
        host::Frame::Unchanged | host::Frame::Empty => {}
    }
    feed_back_scroll(ui, surface, scale);
    // The candidate window goes under the caret, where this frame has it:
    // some surfaces only know that once drawn.
    if focused {
        let origin = (ui.get_surface_x(), ui.get_surface_y());
        host::place_candidate_window(ui.window(), origin, surface);
    }
    // A PDF asks its worker for the pages now on screen, and the page
    // number and zoom on show follow the view.
    if let Some(tab) = shell.active_pdf() {
        tab.request();
        let shown = Some((tab.view.current(), tab.view.zoom_percent() as u32));
        if shown != shell.shown_pdf {
            shell.shown_pdf = shown;
            refresh_toolbar(ui, shell);
            refresh_status(ui, shell);
        }
    }
}

/// The part of a Markdown tab's preview that `present` does at once: ask for
/// a new layout if its size or colours changed, or if typing has paused since
/// the text changed, and line the preview up with the source. The pixels
/// follow in [`draw_preview`].
fn present_preview(ui: &AppWindow, shell: &mut Shell) {
    let scale = ui.window().scale_factor();
    let width = to_px(ui.get_preview_width(), scale);
    let height = to_px(ui.get_preview_height(), scale);
    if width == 0 || height == 0 {
        return;
    }
    first_preview_at_once(shell, width, height, scale);
    request_preview(shell, !shell.preview_timer.running());
    let strings = shell.language.strings();
    let Some(editor) = shell.active_markdown() else {
        return;
    };
    let note = if editor.preview_too_large() {
        let limit = format!("{} MB", content::PREVIEW_LIMIT / (1024 * 1024));
        i18n::fill(strings.preview_too_large, "size", &limit)
    } else {
        String::new()
    };
    if ui.get_preview_note().as_str() != note {
        ui.set_preview_note(note.into());
    }
    editor.preview.resize(width, height, scale);
    editor.follow_editor();
}

/// Draw the preview of the Markdown tab in front.
fn draw_preview(ui: &AppWindow, shell: &mut Shell, presents: u32) {
    let scale = ui.window().scale_factor();
    let width = to_px(ui.get_preview_width(), scale);
    let height = to_px(ui.get_preview_height(), scale);
    if width == 0 || height == 0 {
        return;
    }
    let Some(editor) = shell.active_markdown() else {
        return;
    };
    editor.preview.resize(width, height, scale);
    // A caret blink in the source does not change the preview: keep the
    // frame Slint already has.
    if !editor.preview.needs_render() {
        return;
    }
    let started = std::time::Instant::now();
    let pixmap = editor.preview.render();
    let rendered = std::time::Instant::now();
    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        pixmap.data_as_u8_slice(),
        u32::from(width),
        u32::from(height),
    );
    let frame = slint::Image::from_rgba8_premultiplied(buffer);
    let copied = std::time::Instant::now();
    ui.set_preview_frame(frame);
    let (offset, max) = editor.preview.scroll_range();
    ui.set_preview_scroll_offset(offset as f32 / scale);
    ui.set_preview_scroll_max(max as f32 / scale);
    frames::log(
        "preview",
        (width, height),
        host::FrameTimes {
            render_ms: (rendered - started).as_secs_f64() * 1000.0,
            copy_ms: (copied - rendered).as_secs_f64() * 1000.0,
        },
        presents,
    );
}

/// The first time the preview of a small document is shown, lay it out here
/// and now: the worker would leave the pane empty for a moment.
fn first_preview_at_once(shell: &mut Shell, width: u16, height: u16, scale: f32) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let style = content::preview_style(&shell.tokens, shell.language.strings());
    let Some(mut builder) = shell.preview_builder.take() else {
        return;
    };
    if let Some(editor) = shell.markdown(id)
        && editor.preview.layout().is_none()
        && editor.document.len() <= PREVIEW_AT_ONCE
    {
        editor.preview.resize(width, height, scale);
        if let Some(job) = editor.preview_job(u64::from(id.0), true, style) {
            builder.set_base(job.base.clone());
            let layout = builder.build(&job.source, job.width, job.scale, &job.style);
            editor.show_preview(layout);
        }
    }
    shell.preview_builder = Some(builder);
}

/// Hand the preview of the tab in front to the worker if it is out of date.
/// Changes to the text count only when `text_changes` is set.
fn request_preview(shell: &mut Shell, text_changes: bool) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let style = content::preview_style(&shell.tokens, shell.language.strings());
    let Some(editor) = shell.markdown(id) else {
        return;
    };
    if let Some(job) = editor.preview_job(u64::from(id.0), text_changes, style)
        && let Some(worker) = &shell.previews
    {
        worker.request(job);
    }
}

/// The text of the tab in front changed: lay out its preview again once
/// typing pauses.
fn schedule_preview(ui: &AppWindow, shell: &mut Shell) {
    if !shell
        .active_markdown()
        .is_some_and(|editor| editor.preview_is_behind())
    {
        return;
    }
    let weak = ui.as_weak();
    shell
        .preview_timer
        .start(TimerMode::SingleShot, PREVIEW_DELAY, move || {
            if let Some(ui) = weak.upgrade() {
                deliver(ui, Box::new(|_, shell| request_preview(shell, true)));
            }
        });
}

/// A layout arrived from the preview worker.
fn finish_preview(ui: &AppWindow, shell: &mut Shell, key: u64, layout: PreviewLayout) {
    let Ok(id) = u32::try_from(key).map(TabId) else {
        return;
    };
    let Some(editor) = shell.markdown(id) else {
        return;
    };
    editor.show_preview(layout);
    if shell.tabs.active_id() == Some(id) {
        present(ui, shell);
    }
}

/// Tell the platform to drop any composition it is holding. The input method
/// is switched on again by `present` once a document has the keyboard.
pub(crate) fn stop_platform_composition(ui: &AppWindow) {
    ui.window().with_winit_window(|window| {
        #[cfg(target_os = "macos")]
        macos::discard_marked_text(window);
        window.set_ime_allowed(false);
    });
}

/// A presentation is in front and an input method is composing in it: every
/// command is refused until the composition ends (the rule of the view's own
/// commands, kept here once for the menus, the toolbar and the shortcuts).
fn slides_composing(shell: &mut Shell) -> bool {
    shell
        .active_slides()
        .is_some_and(|tab| tab.view.is_composing())
}

/// After the set of tabs or the tab in front changed.
fn after_tab_change(ui: &AppWindow, shell: &mut Shell) {
    // The dialogs of a presentation belong to the tab they were opened in:
    // when another comes to the front (or theirs closes) they go, unapplied.
    let front = shell.tabs.active_id();
    if front != shell.dialog_tab {
        shell.dialog_tab = front;
        slides_dialogs::close_all(ui, shell);
        // The Markdown, Word and Sheets dialogs go the same way.
        tab_dialogs::close_all(ui, shell);
        // So does the prompt of AI at the caret.
        inline_ai_ui::close(ui, shell);
    }
    // What a PDF tab showed in the toolbar was another tab's.
    shell.shown_pdf = None;
    shell.shown_doc = None;
    shell.doc_drag_at = None;
    // The document a composition was typed into may be gone or behind another
    // tab; without this its candidate window would stay on screen.
    stop_platform_composition(ui);
    // The preview frame on screen belongs to the tab that was in front.
    if let Some(editor) = shell.active_markdown() {
        editor.preview.invalidate();
    }
    shell.wake_caret();
    refresh_chrome(ui, shell);
    refresh_sidebar(ui, shell);
    present(ui, shell);
    if shell.active_surface().is_some() && shell.pending.is_none() {
        ui.invoke_focus_document();
    }
}

/// After the text or the view of the document in front changed.
fn after_edit(ui: &AppWindow, shell: &mut Shell, text_changed: bool) {
    if shell.active_doc().is_some() {
        writer_ui::after_edit(ui, shell);
        return;
    }
    shell.wake_caret();
    if text_changed {
        if shell.sync_modified() {
            refresh_tabs(ui, shell);
        }
        shell.sync_records();
        // Rebuild the toolbar only when what it shows has changed.
        let (can_undo, can_redo) = undo_state(shell);
        if (can_undo, can_redo) != (ui.get_can_undo(), ui.get_can_redo()) {
            refresh_toolbar(ui, shell);
        }
        schedule_preview(ui, shell);
        schedule_outline(ui, shell);
        schedule_count(ui, shell);
        schedule_search(ui, shell);
        schedule_highlight(ui, shell);
    }
    if shell.active_sheet().is_some() || shell.active_slides().is_some() {
        refresh_viewer(ui, shell);
    }
    if text_changed && let Some(tab) = shell.active_slides() {
        // Undo, redo or an edit: what the status bar said about the
        // last replace or match is stale, and the find bar's count with it.
        tab.notice = None;
        refresh_find(ui, shell);
    }
    follow_selection(ui, shell);
    refresh_status(ui, shell);
    present(ui, shell);
}

/// Whether the document in front can undo and redo.
fn undo_state(shell: &mut Shell) -> (bool, bool) {
    match shell.active_content() {
        Some(Content::Markdown(editor)) => (editor.document.can_undo(), editor.document.can_redo()),
        Some(Content::Sheet(tab)) => (tab.history.can_undo(), tab.history.can_redo()),
        Some(Content::Slides(tab)) => (tab.view.can_undo(), tab.view.can_redo()),
        Some(Content::Doc(tab)) => (tab.view.can_undo(), tab.view.can_redo()),
        _ => (false, false),
    }
}

/// Save a picture from the clipboard beside the document in front, on a
/// worker thread, then put a reference to it at the caret.
fn paste_picture(
    ui: &AppWindow,
    shell: &mut Shell,
    picture: aster_platform::clipboard::ClipboardPicture,
) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(document) = shell.markdown(id).and_then(|editor| editor.path.clone()) else {
        show_dialog(
            ui,
            shell,
            2,
            strings.paste_picture_title.to_owned(),
            strings.paste_picture_body.to_owned(),
        );
        return;
    };
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let saved =
            files::save_pasted_picture(&document, &stamp, picture.extension, &picture.bytes);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| match saved {
                    Ok(path) => {
                        let Some(editor) = shell.markdown(id) else {
                            return;
                        };
                        let reference = files::picture_reference(Some(&document), &path);
                        let at = editor.document.selection().range();
                        let end = at.start + reference.len();
                        if editor
                            .apply_external(at, &reference, aster_markdown::Selection::caret(end))
                            .is_ok()
                        {
                            after_edit(ui, shell, true);
                        }
                    }
                    Err(err) => {
                        let strings = shell.language.strings();
                        show_dialog(
                            ui,
                            shell,
                            2,
                            strings.paste_picture_failed.to_owned(),
                            err.to_string(),
                        );
                    }
                }),
            );
        });
    });
}

/// Body text size of an exported PDF, in points.
const PDF_FONT_SIZE: f32 = 10.5;

/// Documents up to this size get their outline worked out at once, as they
/// are typed; larger ones once typing pauses.
const OUTLINE_AT_ONCE: usize = 256 * 1024;
/// Larger documents have no outline: reading all of their headings on the
/// interface thread would hold it up.
const OUTLINE_LIMIT: usize = 16 * 1024 * 1024;
const OUTLINE_DELAY: Duration = Duration::from_millis(400);

/// Bring the sidebar's outline up to date with the document in front: at
/// once for small documents, after a pause in typing for large ones.
fn schedule_outline(ui: &AppWindow, shell: &mut Shell) {
    let active = shell.tabs.active_id();
    let state = active.and_then(|id| {
        shell
            .markdown(id)
            .map(|editor| (id, editor.text_version(), editor.document.len()))
    });
    let Some((id, version, len)) = state else {
        shell.outline.clear();
        shell.outline_of = None;
        if refresh_pdf_outline(ui, shell) || writer_ui::refresh_outline(ui, shell) {
            return;
        }
        ui.set_outline_pdf(false);
        ui.set_outline_hint(SharedString::new());
        ui.set_has_outline(false);
        ui.set_outline(model(Vec::new()));
        return;
    };
    ui.set_outline_pdf(false);
    ui.set_outline_hint(SharedString::new());
    ui.set_has_outline(true);
    if shell.outline_of == Some((id, version)) {
        mark_outline(ui, shell);
        return;
    }
    if len <= OUTLINE_AT_ONCE || shell.outline_of.is_none_or(|(shown, _)| shown != id) {
        build_outline(ui, shell);
        return;
    }
    let weak = ui.as_weak();
    shell
        .outline_timer
        .start(TimerMode::SingleShot, OUTLINE_DELAY, move || {
            if let Some(ui) = weak.upgrade() {
                deliver(ui, Box::new(build_outline));
            }
        });
}

/// One step of scrolling the preview while a selection is dragged past its
/// edge: faster the farther the pointer is past it.
fn drag_scroll_preview(ui: &AppWindow, shell: &mut Shell) {
    let Some((x, y)) = shell.preview_drag_at else {
        shell.drag_timer.stop();
        return;
    };
    let Some(editor) = shell.active_markdown() else {
        shell.preview_drag_at = None;
        shell.drag_timer.stop();
        return;
    };
    let height = f64::from(editor.preview.size().1);
    let past = if y < 0.0 { y } else { y - height };
    let step = past.signum() * past.abs().clamp(8.0, 120.0);
    if editor.scroll_preview(step) {
        editor.preview_drag(x, y);
        present(ui, shell);
    }
}

fn build_outline(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(editor) = shell.markdown(id) else {
        return;
    };
    let version = editor.text_version();
    let headings = if editor.document.len() <= OUTLINE_LIMIT {
        aster_markdown::structure::headings(&editor.document.text().to_string())
    } else {
        Vec::new()
    };
    shell.outline = headings;
    shell.outline_of = Some((id, version));
    mark_outline(ui, shell);
}

/// The outline rows shown for a PDF: at most this deep, so a deeply nested
/// file does not push its titles out of the sidebar.
const PDF_OUTLINE_INDENT: u16 = 8;

/// Show the bookmarks of the PDF in front in the sidebar: only the rows
/// whose parents are open are put into the model. False when the tab in
/// front is not a PDF.
fn refresh_pdf_outline(ui: &AppWindow, shell: &mut Shell) -> bool {
    let strings = shell.language.strings();
    let Some(tab) = shell.active_pdf() else {
        return false;
    };
    let (items, hint) = match &tab.outline {
        Some(outline) => (
            outline
                .rows()
                .map(|row| OutlineItem {
                    level: i32::from(row.depth.min(PDF_OUTLINE_INDENT)) + 1,
                    text: row.title.into(),
                    current: false,
                    expandable: row.expandable,
                    expanded: row.expanded,
                })
                .collect::<Vec<_>>(),
            if outline.is_empty() {
                strings.pdf_outline_none
            } else {
                ""
            },
        ),
        // Not here yet: nothing to say.
        None => (Vec::new(), ""),
    };
    ui.set_outline_pdf(true);
    ui.set_has_outline(true);
    ui.set_outline_hint(hint.into());
    ui.set_outline(model(items));
    true
}

/// Show the outline with the heading the caret is under marked.
fn mark_outline(ui: &AppWindow, shell: &mut Shell) {
    let caret = shell
        .active_markdown()
        .map_or(0, |editor| editor.document.selection().focus);
    let current = shell
        .outline
        .partition_point(|heading| heading.offset <= caret)
        .checked_sub(1);
    let items: Vec<OutlineItem> = shell
        .outline
        .iter()
        .enumerate()
        .map(|(index, heading)| OutlineItem {
            level: i32::from(heading.level),
            text: heading.text.as_str().into(),
            current: Some(index) == current,
            expandable: false,
            expanded: false,
        })
        .collect();
    ui.set_outline(model(items));
}

/// Rebuild the toolbar if the paragraph style field or the pressed format
/// buttons no longer match the selection.
fn follow_selection(ui: &AppWindow, shell: &mut Shell) {
    let shown = shell
        .active_markdown()
        .map_or((0, Styles::default()), |editor| {
            (editor.heading_level(), editor.styles())
        });
    if shown != (shell.shown_heading, shell.shown_styles) {
        refresh_toolbar(ui, shell);
    }
    schedule_outline(ui, shell);
}

/// The formatting a toolbar command stands for in a Markdown tab.
fn format_of(command: Command) -> Option<Format> {
    use aster_markdown::format::{Block, Inline};
    Some(match command {
        Command::Bold => Format::Inline(Inline::Bold),
        Command::Italic => Format::Inline(Inline::Italic),
        Command::Strikethrough => Format::Inline(Inline::Strike),
        Command::InlineCode => Format::Inline(Inline::Code),
        Command::BulletList => Format::Block(Block::Bullet),
        Command::NumberedList => Format::Block(Block::Numbered),
        Command::Checklist => Format::Block(Block::Task),
        Command::Quote => Format::Block(Block::Quote),
        Command::InsertLink => Format::Link,
        Command::InsertImage => Format::Image,
        Command::InsertTable => Format::Table,
        _ => return None,
    })
}

/// The formatting a Format menu code stands for; see `format` in
/// `ui/app.slint`.
fn format_of_menu(code: i32) -> Option<Format> {
    let command = match code {
        0 => Command::Bold,
        1 => Command::Italic,
        2 => Command::Strikethrough,
        3 => Command::InlineCode,
        4 => Command::BulletList,
        5 => Command::NumberedList,
        6 => Command::Checklist,
        7 => Command::Quote,
        8 => Command::InsertLink,
        9 => Command::InsertImage,
        10 => Command::InsertTable,
        11 => return Some(Format::CodeBlock),
        12 => return Some(Format::Rule),
        13 => return Some(Format::Toc),
        14 => return Some(Format::Footnote),
        20..=26 => return Some(Format::Heading((code - 20) as u8)),
        30..=38 => {
            use aster_markdown::table::TableEdit;
            return Some(Format::TableEdit(match code {
                30 => TableEdit::RowAbove,
                31 => TableEdit::RowBelow,
                32 => TableEdit::ColumnLeft,
                33 => TableEdit::ColumnRight,
                34 => TableEdit::DeleteRow,
                35 => TableEdit::DeleteColumn,
                36 => TableEdit::AlignLeft,
                37 => TableEdit::AlignCenter,
                _ => TableEdit::AlignRight,
            }));
        }
        _ => return None,
    };
    format_of(command)
}

/// Carry out a formatting command on the Markdown tab in front.
fn apply_format(ui: &AppWindow, shell: &mut Shell, format: Format) {
    if matches!(format, Format::Link | Format::Image) {
        open_link_dialog(ui, shell, format == Format::Image);
        return;
    }
    let changed = shell
        .active_markdown()
        .is_some_and(|editor| editor.format(format));
    if changed {
        after_edit(ui, shell, true);
        refresh_toolbar(ui, shell);
    }
}

/// Open the link dialog: on the link or image around the selection to
/// change it, or else for a new one, with the selected text as its text (or
/// as its address, if it looks like one).
fn open_link_dialog(ui: &AppWindow, shell: &mut Shell, image: bool) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(editor) = shell.markdown(id) else {
        return;
    };
    if !editor.view_mode.shows_source() || editor.locked() {
        return;
    }
    let text = editor.document.text();
    let selection = editor.document.selection();
    let (range, label, address, image) = match aster_markdown::format::link_around(text, selection)
    {
        Some(link) => (link.range, link.label, link.address, link.image),
        None => {
            let range = selection.range();
            let selected = if range.len() <= 4096 {
                aster_markdown::document::slice(text, range.clone())
            } else {
                String::new()
            };
            let selected = if selected.contains('\n') {
                String::new()
            } else {
                selected
            };
            if aster_markdown::format::is_address(&selected) {
                (range, String::new(), selected.trim().to_owned(), image)
            } else {
                (range, selected, String::new(), image)
            }
        }
    };
    let version = editor.text_version();
    shell.link_edit = Some((id, range, version, image));
    ui.set_link_image(image);
    ui.set_link_bookmarks(model(Vec::new()));
    ui.set_link_label(label.into());
    ui.set_link_address(address.into());
    ui.set_link_open(true);
}

/// OK in the link dialog: write the link, one undo step. Nothing is written
/// if the document changed while the dialog was open.
fn accept_link(ui: &AppWindow, shell: &mut Shell) {
    ui.set_link_open(false);
    let Some((id, range, version, image)) = shell.link_edit.take() else {
        return;
    };
    let label = ui.get_link_label().to_string();
    let address = ui.get_link_address().to_string();
    if let Some(editor) = shell.markdown(id)
        && editor.text_version() == version
        && !(label.trim().is_empty() && address.trim().is_empty())
    {
        let edit = aster_markdown::format::write_link(range, &label, &address, image);
        if editor
            .apply_external(edit.range, &edit.text, edit.selection)
            .is_ok()
        {
            after_edit(ui, shell, true);
            refresh_toolbar(ui, shell);
        }
    }
    ui.invoke_focus_document();
}

/// Shortcuts the shell handles before the document sees the key.
/// A key while the preview has the keyboard: arrows, Page Up and Down,
/// space and Home and End scroll it, Cmd+A selects all of it, Cmd+C copies
/// (also through the menu), Esc drops the selection. Returns whether the key
/// was used. Typing does nothing: the preview is not editable.
fn preview_key(editor: &mut MarkdownEditor, text: &str, shift: bool, primary: bool) -> bool {
    use slint::platform::Key;

    let mut chars = text.chars();
    let (Some(key), None) = (chars.next(), chars.next()) else {
        return false;
    };
    let is = |k: Key| char::from(k) == key;
    let view = editor.preview.view_height();
    let scale = f64::from(editor.preview.size().2);
    let line = 40.0 * scale.max(1.0);
    let page = (view - line).max(line);
    if primary {
        if is(Key::UpArrow) {
            editor.scroll_preview_to(0.0);
            return true;
        }
        if is(Key::DownArrow) {
            editor.scroll_preview_to(f64::MAX);
            return true;
        }
        return match key.to_ascii_lowercase() {
            'a' => {
                editor.preview.select_all();
                true
            }
            _ => false,
        };
    }
    if is(Key::UpArrow) {
        editor.scroll_preview(-line);
    } else if is(Key::DownArrow) {
        editor.scroll_preview(line);
    } else if is(Key::PageUp) || (key == ' ' && shift) {
        editor.scroll_preview(-page);
    } else if is(Key::PageDown) || key == ' ' {
        editor.scroll_preview(page);
    } else if is(Key::Home) {
        editor.scroll_preview_to(0.0);
    } else if is(Key::End) {
        editor.scroll_preview_to(f64::MAX);
    } else if is(Key::Escape) {
        editor.preview.clear_selection();
    } else {
        // Typing into a preview does nothing; let it fall through quietly.
        return true;
    }
    true
}

fn shell_shortcut(text: &str, primary: bool) -> Option<Command> {
    if !primary {
        return None;
    }
    match text {
        "=" | "+" => Some(Command::ZoomIn),
        "-" => Some(Command::ZoomOut),
        "0" => Some(Command::ZoomReset),
        _ => None,
    }
}

/// Put a question or a message over the window. See `ui/dialog.slint` for the
/// kinds.
///
/// A composition in progress is dropped first, and the platform is told to stop
/// composing: otherwise its candidate window stays on screen over the dialog,
/// and a commit could arrive in a document the user is not looking at. The
/// input method comes back when the document has the keyboard again.
fn show_dialog(ui: &AppWindow, shell: &mut Shell, kind: i32, title: String, body: String) {
    shell.leave_active_document();
    stop_platform_composition(ui);
    ui.set_dialog_title(title.into());
    ui.set_dialog_body(body.into());
    ui.set_dialog_kind(kind);
    present(ui, shell);
    refresh_status(ui, shell);
}

fn hide_dialog(ui: &AppWindow, shell: &mut Shell) {
    shell.pending = None;
    ui.set_dialog_kind(0);
    if shell.active_surface().is_some() {
        ui.invoke_focus_document();
    }
}

fn text_file_types(strings: &'static i18n::Strings) -> [FileType; 1] {
    [FileType {
        name: strings.file_type_text,
        extensions: TEXT_EXTENSIONS,
    }]
}

/// What the open dialog offers: everything at once, then each kind.
fn open_file_types(strings: &'static i18n::Strings, language: Language) -> [FileType; 7] {
    [
        FileType {
            name: strings.file_type_supported,
            extensions: SUPPORTED_EXTENSIONS,
        },
        FileType {
            name: strings.file_type_text,
            extensions: TEXT_EXTENSIONS,
        },
        FileType {
            name: strings.file_type_document,
            extensions: office::DOCUMENT_EXTENSIONS,
        },
        FileType {
            name: strings.file_type_spreadsheet,
            extensions: office::SHEET_EXTENSIONS,
        },
        FileType {
            name: language.csv_strings().file_type_csv,
            extensions: aster_shell::sheet_csv::CSV_EXTENSIONS,
        },
        FileType {
            name: strings.file_type_presentation,
            extensions: office::SLIDE_EXTENSIONS,
        },
        FileType {
            name: strings.file_type_pdf,
            extensions: pdf::EXTENSIONS,
        },
    ]
}

/// The open dialog, then the usual open path for the chosen file.
fn pick_and_open(
    weak: slint::Weak<AppWindow>,
    strings: &'static i18n::Strings,
    types: Vec<FileType>,
) {
    // Dialogs cannot run in the headless UI tests.
    if cfg!(test) {
        return;
    }
    // Never block on a dialog inside an event handler: see `dialogs`.
    let _ = slint::spawn_local(async move {
        if let Some(path) = dialogs::pick_file_to_open(strings.open_dialog, &types).await
            && let Some(ui) = weak.upgrade()
        {
            spawn_load(&ui, path);
        }
    });
}

/// The PDF card and the PDF entry of the new-document menu: the open dialog,
/// offering only PDF files.
fn ask_for_pdf(ui: &AppWindow, strings: &'static i18n::Strings) {
    pick_and_open(
        ui.as_weak(),
        strings,
        vec![FileType {
            name: strings.file_type_pdf,
            extensions: pdf::EXTENSIONS,
        }],
    );
}

// --- Work that leaves this thread and comes back ---------------------------

thread_local! {
    /// The shell, for results arriving from worker threads. Handlers set up in
    /// `run` hold their own reference; this one exists because a closure sent
    /// across threads cannot carry an `Rc`.
    static SHELL: RefCell<Option<Rc<RefCell<Shell>>>> = const { RefCell::new(None) };
}

type Delivery = Box<dyn FnOnce(&AppWindow, &mut Shell)>;

/// Run `job` with the shell, on this thread. If the shell is in use right now
/// — a handler is in the middle of something — try again shortly instead of
/// dropping the result.
fn deliver(ui: AppWindow, job: Delivery) {
    let shell = SHELL.with(|cell| cell.borrow().clone());
    let Some(shell) = shell else {
        return;
    };
    match shell.try_borrow_mut() {
        Ok(mut shell) => job(&ui, &mut shell),
        Err(_) => Timer::single_shot(Duration::from_millis(30), move || deliver(ui, job)),
    };
}

// --- Files and folders: the recent list and the sidebar's tree -------------

fn recent_item(row: &sidebar::RecentRow) -> RecentItem {
    RecentItem {
        title: row.title.as_str().into(),
        kind: row.kind.index() as i32,
        location: row.location.as_str().into(),
        opened: row.opened.as_str().into(),
        missing: row.missing,
    }
}

/// Bring the recent lists and the tree on screen up to date.
fn refresh_sidebar(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let now = Local::now();
    let home = sidebar::home_folder();
    let all = sidebar::recent_rows(strings, &shell.recent, None, now, home.as_deref());
    let short: Vec<_> = match &shell.filter {
        Some(filter) => {
            sidebar::recent_rows(strings, &shell.recent, Some(filter), now, home.as_deref())
        }
        None => all.iter().take(SIDEBAR_RECENT).cloned().collect(),
    };
    ui.set_recent(model(all.iter().map(recent_item).collect()));
    ui.set_sidebar_recent(model(short.iter().map(recent_item).collect()));
    shell.start_recent = all.into_iter().map(|row| row.path).collect();
    shell.sidebar_recent = short.into_iter().map(|row| row.path).collect();
    ui.set_sidebar_filtering(shell.filter.is_some());

    // The file in front is marked in the tree.
    let current = shell
        .active_markdown()
        .and_then(|editor| editor.path.clone())
        .map(|path| std::fs::canonicalize(&path).unwrap_or(path));
    ui.set_current_has_file(current.is_some());
    let Some(tree) = &shell.tree else {
        ui.set_folder_name(SharedString::new());
        ui.set_tree(model(Vec::new()));
        shell.tree_rows.clear();
        return;
    };
    ui.set_folder_name(files::display_name(tree.root()).into());
    let rows = tree.rows(shell.filter.as_ref());
    let items = sidebar::tree_lines(strings, &rows)
        .into_iter()
        .map(|line| {
            let mut item = TreeItem {
                name: line.label.into(),
                depth: i32::try_from(line.depth).unwrap_or(i32::MAX),
                ..TreeItem::default()
            };
            match line.look {
                Look::Folder { expanded } => {
                    item.kind = -1;
                    item.expanded = expanded;
                }
                Look::Loop => item.kind = -2,
                Look::File { kind, opens } => {
                    item.kind = kind.index() as i32;
                    item.opens = opens;
                    item.current = current.as_deref() == Some(line.path.as_path());
                }
                Look::Note { problem } => {
                    item.kind = -3;
                    item.problem = problem;
                }
            }
            item
        })
        .collect();
    ui.set_tree(model(items));
    shell.tree_rows = rows;
}

/// Read the recent list and the remembered folder on a worker thread, and
/// show them when they arrive.
fn spawn_workspace_load(ui: &AppWindow) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let recent = aster_platform::paths::recent_files()
            .map(|file| RecentFiles::load(&file))
            .unwrap_or_else(|| Ok(RecentFiles::default()));
        let state = aster_platform::paths::workspace_state()
            .map(|file| WorkspaceState::load(&file))
            .unwrap_or_else(|| Ok(WorkspaceState::default()));
        let found = recent
            .as_ref()
            .map(|recent| aster_workspace::recent::present(recent.paths()))
            .unwrap_or_default();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| {
                    finish_workspace_load(ui, shell, recent, state, &found);
                }),
            );
        });
    });
}

fn finish_workspace_load(
    ui: &AppWindow,
    shell: &mut Shell,
    recent: std::io::Result<RecentFiles>,
    state: std::io::Result<WorkspaceState>,
    found: &[(PathBuf, bool)],
) {
    match recent {
        Ok(mut loaded) => {
            loaded.set_missing(found);
            // Files opened since start-up go on top of what was stored.
            let opened_since = std::mem::take(&mut shell.recent);
            for file in opened_since.files().iter().rev() {
                loaded.add(&file.path, file.opened);
            }
            shell.recent = loaded;
            shell.recent_loaded = true;
            if !opened_since.is_empty() {
                shell.save_recent();
            }
        }
        // Not overwritten: it may be readable next time.
        Err(err) => eprintln!("aster-shell: cannot read the recent-files list: {err}"),
    }
    match state {
        Ok(state) => {
            shell.workspace_loaded = true;
            // A folder opened since start-up wins.
            if shell.tree.is_none()
                && let Some(folder) = state.folder
            {
                let wanted = shell.open_folder(&folder, state.expanded);
                read_folders(ui, shell, wanted);
            }
        }
        Err(err) => eprintln!("aster-shell: cannot read the sidebar state: {err}"),
    }
    refresh_sidebar(ui, shell);
}

/// Read folders of the tree on a worker thread, one after another, and show
/// each as it arrives.
fn read_folders(ui: &AppWindow, shell: &Shell, dirs: Vec<PathBuf>) {
    let Some(tree) = &shell.tree else {
        return;
    };
    if dirs.is_empty() {
        return;
    }
    let root = tree.root().to_owned();
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for dir in dirs {
            let result = read_folder(&dir);
            let root = root.clone();
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| {
                        let Some(tree) = shell.tree.as_mut().filter(|tree| tree.root() == root)
                        else {
                            return;
                        };
                        tree.finished(dir, result);
                        // Expanded folders inside it are now on screen.
                        let wanted = tree.wanted();
                        read_folders(ui, shell, wanted);
                        refresh_sidebar(ui, shell);
                    }),
                );
            });
        }
    });
}

/// Look at the disk again: the folders on screen and whether the recent
/// files are still there. The folder is not watched; this runs when the
/// window comes back to the front and from the refresh button.
/// Look at the files behind open Markdown documents, on another thread, for
/// changes another program made. Done when the window comes to the front.
fn check_disk(ui: &AppWindow, shell: &mut Shell) {
    if shell.checking_disk || shell.pending.is_some() {
        return;
    }
    let jobs: Vec<(TabId, PathBuf, Fingerprint)> = shell
        .contents
        .iter()
        .filter_map(|(id, content)| match content {
            // A document already warned about is left alone: saving asks
            // where to anyway.
            Content::Markdown(editor) if !editor.saving && editor.disk_warning.is_none() => {
                Some((*id, editor.path.clone()?, editor.disk?))
            }
            _ => None,
        })
        .collect();
    if jobs.is_empty() {
        return;
    }
    shell.checking_disk = true;
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let found: Vec<(TabId, Fingerprint, files::OnDisk)> = jobs
            .into_iter()
            .map(|(id, path, disk)| (id, disk, files::look_again(&path, &disk)))
            .collect();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| finish_check_disk(ui, shell, found)),
            );
        });
    });
}

/// Documents larger than this are not replaced by what is on disk without
/// asking: the undo step would hold the whole old text.
const RELOAD_QUIETLY: usize = 64 * 1024 * 1024;

fn finish_check_disk(
    ui: &AppWindow,
    shell: &mut Shell,
    found: Vec<(TabId, Fingerprint, files::OnDisk)>,
) {
    shell.checking_disk = false;
    let mut ask = None;
    for (id, looked_at, outcome) in found {
        let Some(editor) = shell.markdown(id) else {
            continue;
        };
        // Saved or warned about while the files were being looked at.
        if editor.saving || editor.disk != Some(looked_at) || editor.disk_warning.is_some() {
            continue;
        }
        match outcome {
            files::OnDisk::Unchanged => {}
            files::OnDisk::Missing => editor.disk_warning = Some(DiskWarning::MissingWhileOpen),
            files::OnDisk::Changed(Ok(loaded))
                if !editor.is_modified()
                    && editor.document.len() <= RELOAD_QUIETLY
                    && loaded.decoded.text.len() <= RELOAD_QUIETLY =>
            {
                if editor.reload(loaded).is_err() {
                    // Busy with an input method or a replacement: next time.
                    continue;
                }
                if shell.tabs.active_id() == Some(id) {
                    after_edit(ui, shell, true);
                } else {
                    shell.sync_modified();
                    shell.sync_records();
                }
            }
            files::OnDisk::Changed(Ok(loaded)) if ask.is_none() => ask = Some((id, loaded)),
            // Not readable as text any more, or a second document to ask
            // about: saving it asks where to.
            files::OnDisk::Changed(_) => {
                editor.disk_warning = Some(DiskWarning::ChangedWhileOpen);
            }
        }
    }
    refresh_tabs(ui, shell);
    refresh_status(ui, shell);
    if let Some((id, loaded)) = ask {
        if ui.get_dialog_kind() != 0 || shell.pending.is_some() {
            if let Some(editor) = shell.markdown(id) {
                editor.disk_warning = Some(DiskWarning::ChangedWhileOpen);
            }
            refresh_status(ui, shell);
            return;
        }
        let name = shell
            .tabs
            .get(id)
            .map(|tab| tab.title.clone())
            .unwrap_or_default();
        if let Some(index) = shell.tabs.index_of(id) {
            shell.activate(index);
            after_tab_change(ui, shell);
        }
        shell.pending = Some(Pending::DiskChanged(id));
        shell.disk_loaded = Some((id, loaded));
        let strings = shell.language.strings();
        show_dialog(
            ui,
            shell,
            5,
            i18n::fill(strings.disk_changed_title, "name", &name),
            strings.disk_changed_body.to_owned(),
        );
    }
}

/// Replace a document's text with what its file holds now, after the user
/// chose to, or read again in another encoding (`reopened`).
fn reload_document(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    loaded: files::Loaded,
    reopened: bool,
) {
    let Some(editor) = shell.markdown(id) else {
        return;
    };
    if editor.reload(loaded).is_err() {
        editor.disk_warning = Some(DiskWarning::ChangedWhileOpen);
    } else if reopened {
        editor.reloaded = false;
        editor.reopened = true;
    }
    after_edit(ui, shell, true);
    refresh_tabs(ui, shell);
}

fn refresh_workspace(ui: &AppWindow, shell: &mut Shell) {
    if let Some(tree) = &mut shell.tree {
        let again = tree.reread();
        read_folders(ui, shell, again);
    }
    if shell.recent_loaded && !shell.recent.is_empty() {
        let paths = shell.recent.paths();
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let found = aster_workspace::recent::present(paths);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| {
                        if shell.recent.set_missing(&found) {
                            refresh_sidebar(ui, shell);
                        }
                    }),
                );
            });
        });
    }
    // "Today" may have become "yesterday".
    refresh_sidebar(ui, shell);
}

/// Show a file or folder in Finder or the file manager, on a worker thread;
/// say so if that fails.
fn reveal(ui: &AppWindow, path: PathBuf) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let Err(err) = aster_platform::reveal::show_in_file_manager(&path) else {
            return;
        };
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| {
                    let strings = shell.language.strings();
                    let title =
                        i18n::fill(strings.reveal_failed, "name", &files::display_name(&path));
                    show_dialog(ui, shell, 2, title, err.to_string());
                }),
            );
        });
    });
}

/// A recent file was clicked.
fn open_recent(ui: &AppWindow, shell: &mut Shell, path: PathBuf) {
    if let Some(id) = shell.tab_of_file(&path) {
        shell.tabs.activate(id);
        after_tab_change(ui, shell);
        return;
    }
    // Looked at again now: the list may be minutes old.
    let present = path.is_file();
    if shell.recent.set_missing(&[(path.clone(), present)]) {
        refresh_sidebar(ui, shell);
    }
    if present {
        start_load(ui, shell, path);
        return;
    }
    let strings = shell.language.strings();
    let title = i18n::fill(
        strings.recent_missing_title,
        "name",
        &files::display_name(&path),
    );
    let folder = path
        .parent()
        .map(|folder| folder.to_string_lossy().into_owned())
        .unwrap_or_default();
    let body = i18n::fill(strings.recent_missing_body, "path", &folder);
    show_dialog(ui, shell, 4, title, body);
    shell.pending = Some(Pending::MissingRecent(path));
}

/// A file or folder was dropped on the window: a folder goes in the
/// sidebar, a file opens in a tab (or its tab comes to the front). Ignored
/// while a question is on screen, which the new tab would hide.
fn open_dropped(ui: &AppWindow, shell: &mut Shell, path: PathBuf) {
    if ui.get_dialog_kind() != 0 || !shell.candidates.is_empty() {
        return;
    }
    // A picture dropped on a Markdown document whose source is on screen
    // goes into the document, at the caret, on a line of its own.
    if files::is_picture(&path)
        && let Some(editor) = shell.active_markdown()
        && editor.view_mode.shows_source()
    {
        let reference = files::picture_reference(editor.path.as_deref(), &path);
        let caret = editor.document.selection().focus;
        let text = editor.document.text();
        let line_start = text.line_to_byte(text.byte_to_line(caret));
        let line_end = if text.byte_to_line(caret) + 1 < text.len_lines() {
            text.line_to_byte(text.byte_to_line(caret) + 1) - 1
        } else {
            text.len_bytes()
        };
        let inserted = if caret == line_start && caret == line_end {
            reference
        } else {
            format!("\n{reference}\n")
        };
        let at = if caret == line_start && caret == line_end {
            caret
        } else {
            line_end
        };
        let end = at + inserted.len();
        if editor
            .apply_external(at..at, &inserted, aster_markdown::Selection::caret(end))
            .is_ok()
        {
            after_edit(ui, shell, true);
            ui.invoke_focus_document();
        }
        return;
    }
    match files::dropped(&path) {
        Dropped::Folder => {
            let wanted = shell.open_folder(&path, Vec::new());
            read_folders(ui, shell, wanted);
            ui.set_sidebar_open(true);
            refresh_sidebar(ui, shell);
        }
        Dropped::File => match shell.tab_of_file(&path) {
            Some(id) => {
                shell.tabs.activate(id);
                after_tab_change(ui, shell);
            }
            None => start_load(ui, shell, path),
        },
        Dropped::Unsupported => {
            let strings = shell.language.strings();
            let name = files::display_name(&path);
            let title = i18n::fill(strings.unsupported_title, "name", &name);
            show_dialog(ui, shell, 2, title, strings.unsupported_body.to_owned());
        }
    }
}

/// A line of the tree was clicked.
fn open_tree_row(ui: &AppWindow, shell: &mut Shell, row: Row) {
    let strings = shell.language.strings();
    match row.kind {
        RowKind::Folder { .. } => {
            let Some(tree) = &mut shell.tree else {
                return;
            };
            // The second click of a double click.
            if shell
                .last_toggle
                .as_ref()
                .is_some_and(|(path, at)| *path == row.path && at.elapsed() < DOUBLE_CLICK)
            {
                return;
            }
            shell.last_toggle = Some((row.path.clone(), Instant::now()));
            tree.toggle(&row.path);
            let wanted = tree.wanted();
            shell.save_workspace();
            read_folders(ui, shell, wanted);
            refresh_sidebar(ui, shell);
        }
        RowKind::Loop => {
            let title = i18n::fill(strings.loop_title, "name", &row.name);
            show_dialog(ui, shell, 2, title, strings.loop_body.to_owned());
        }
        RowKind::File(kind) if kind.opens() => match shell.tab_of_file(&row.path) {
            Some(id) => {
                shell.tabs.activate(id);
                after_tab_change(ui, shell);
            }
            None => start_load(ui, shell, row.path),
        },
        RowKind::File(_) => {
            let title = i18n::fill(strings.unsupported_title, "name", &row.name);
            show_dialog(ui, shell, 2, title, strings.unsupported_body.to_owned());
        }
        RowKind::Note(_) => {}
    }
}

/// Ask for a folder and show it in the sidebar.
fn choose_folder(ui: &AppWindow, shell: &Rc<RefCell<Shell>>) {
    // The shell is not borrowed while the system dialog is open.
    let Ok((strings, start)) = shell.try_borrow().map(|shell| {
        (
            shell.language.strings(),
            shell.tree.as_ref().map(|tree| tree.root().to_owned()),
        )
    }) else {
        return;
    };
    let weak = ui.as_weak();
    // Never block on a dialog inside an event handler: see `dialogs`.
    let _ = slint::spawn_local(async move {
        let Some(folder) = dialogs::pick_folder(strings.open_folder_dialog, start.as_deref()).await
        else {
            return;
        };
        let Some(ui) = weak.upgrade() else {
            return;
        };
        deliver(
            ui.clone_strong(),
            Box::new(move |ui, shell| {
                let wanted = shell.open_folder(&folder, Vec::new());
                read_folders(ui, shell, wanted);
                ui.set_sidebar_open(true);
                refresh_sidebar(ui, shell);
            }),
        );
    });
}

// --- Find and replace --------------------------------------------------------

/// What the find bar says about the matches.
fn find_position(strings: &i18n::Strings, editor: &MarkdownEditor) -> String {
    let find = &editor.find;
    if find.error.is_some() {
        return strings.find_bad_pattern.to_owned();
    }
    if find.searching {
        return strings.find_counting.to_owned();
    }
    if find.query.pattern.is_empty() {
        return String::new();
    }
    if find.found.is_empty() {
        return strings.find_none.to_owned();
    }
    let count = group_digits(find.found.len());
    let count = if find.found.truncated {
        i18n::fill(strings.find_too_many, "count", &count)
    } else {
        count
    };
    let index = find
        .current
        .map_or_else(|| "–".to_owned(), |index| group_digits(index + 1));
    i18n::fill(
        &i18n::fill(strings.find_position, "index", &index),
        "count",
        &count,
    )
}

/// Push the find bar's state into the window.
fn refresh_find(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    if writer_ui::refresh_find_bar(ui, shell) || slides_find::refresh_bar(ui, shell) {
        return;
    }
    if let Some(tab) = shell.active_pdf() {
        let find = &tab.find;
        ui.set_find_open(find.open);
        ui.set_find_replace(false);
        ui.set_find_case(find.match_case);
        ui.set_find_whole(false);
        ui.set_find_regex(false);
        ui.set_find_error(false);
        ui.set_find_busy(false);
        let position =
            pdf::find_position(strings, find, tab.view.hit_count(), tab.view.current_hit());
        ui.set_find_position(position.into());
        if ui.get_find_query().as_str() != find.query {
            ui.set_find_query(find.query.as_str().into());
        }
        return;
    }
    if let Some(tab) = shell.active_sheet() {
        let find = &tab.find;
        ui.set_find_open(find.open);
        ui.set_find_replace(find.replace_open);
        ui.set_find_case(find.query.case_sensitive);
        ui.set_find_whole(find.query.whole_word);
        ui.set_find_regex(find.query.regex);
        ui.set_find_whole_cell(find.whole_cell);
        ui.set_find_workbook(find.workbook);
        ui.set_find_error(find.error.is_some());
        ui.set_find_busy(false);
        ui.set_find_position(sheet_find_position(strings, find).into());
        if ui.get_find_query().as_str() != find.query.pattern {
            ui.set_find_query(find.query.pattern.as_str().into());
        }
        if ui.get_find_replacement().as_str() != find.replacement {
            ui.set_find_replacement(find.replacement.as_str().into());
        }
        return;
    }
    let Some(editor) = shell.active_markdown() else {
        ui.set_find_open(false);
        return;
    };
    let find = &editor.find;
    ui.set_find_open(find.open);
    ui.set_find_replace(find.replace_open);
    ui.set_find_case(find.query.case_sensitive);
    ui.set_find_whole(find.query.whole_word);
    ui.set_find_regex(find.query.regex);
    ui.set_find_error(find.error.is_some());
    ui.set_find_busy(find.replacing);
    ui.set_find_position(find_position(strings, editor).into());
    if ui.get_find_query().as_str() != find.query.pattern {
        ui.set_find_query(find.query.pattern.as_str().into());
    }
    if ui.get_find_replacement().as_str() != find.replacement {
        ui.set_find_replacement(find.replacement.as_str().into());
    }
}

/// Where the find bar is on a workbook: "3 / 12", none, or a bad pattern.
fn sheet_find_position(strings: &i18n::Strings, find: &office::SheetFind) -> String {
    if find.error.is_some() {
        return strings.find_bad_pattern.to_owned();
    }
    if find.query.pattern.is_empty() {
        return String::new();
    }
    if find.matches.is_empty() {
        return strings.find_none.to_owned();
    }
    let count = group_digits(find.matches.len());
    let count = if find.truncated {
        i18n::fill(strings.find_too_many, "count", &count)
    } else {
        count
    };
    let index = find
        .current
        .map_or_else(|| "–".to_owned(), |index| group_digits(index + 1));
    i18n::fill(
        &i18n::fill(strings.find_position, "index", &index),
        "count",
        &count,
    )
}

/// After the find bar acted on a workbook: the cells it changed are
/// recalculated, the selection and the bar are shown.
fn after_sheet_find(ui: &AppWindow, shell: &mut Shell, changes: Vec<aster_sheets::Change>) {
    if !changes.is_empty() && shell.sync_modified() {
        refresh_tabs(ui, shell);
    }
    refresh_find(ui, shell);
    after_sheet_change(ui, shell, changes);
}

/// After the find bar's state changed: redraw and say so.
fn after_find(ui: &AppWindow, shell: &mut Shell, job: Option<SearchJob>) {
    if let Some(job) = job {
        spawn_search(ui, shell, job);
    }
    refresh_find(ui, shell);
    refresh_status(ui, shell);
    present(ui, shell);
}

/// Search a large document on a worker thread.
fn spawn_search(ui: &AppWindow, shell: &mut Shell, job: SearchJob) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let (generation, found) = job.run();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| {
                    if let Some(editor) = shell.markdown(id) {
                        editor.search_finished(generation, found);
                    }
                    if shell.tabs.active_id() == Some(id) {
                        refresh_find(ui, shell);
                        present(ui, shell);
                    }
                }),
            );
        });
    });
}

/// Replace throughout a large document on a worker thread.
fn spawn_replace(ui: &AppWindow, shell: &mut Shell, job: ReplaceJob) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let replaced = job.run();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| {
                    let changed = shell
                        .markdown(id)
                        .is_some_and(|editor| editor.replace_all_finished(replaced));
                    if shell.tabs.active_id() == Some(id) {
                        after_edit(ui, shell, changed);
                        refresh_find(ui, shell);
                    } else if changed {
                        shell.sync_records();
                    }
                }),
            );
        });
    });
}

/// The text changed with the find bar open: search again once typing pauses.
fn schedule_search(ui: &AppWindow, shell: &mut Shell) {
    if !shell
        .active_markdown()
        .is_some_and(|editor| editor.find.open && editor.find.stale && !editor.find.replacing)
    {
        return;
    }
    let weak = ui.as_weak();
    shell.find_timer.start(
        TimerMode::SingleShot,
        Duration::from_millis(200),
        move || {
            if let Some(ui) = weak.upgrade() {
                deliver(
                    ui,
                    Box::new(|ui, shell| {
                        let job = shell.active_markdown().and_then(|editor| {
                            (editor.find.open && editor.find.stale)
                                .then(|| editor.refresh_search())?
                        });
                        after_find(ui, shell, job);
                    }),
                );
            }
        },
    );
}

/// Rebuild the highlighting of the tab in front on another thread after a
/// change too large to highlight incrementally.
fn schedule_highlight(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some((version, text)) = shell.markdown(id).and_then(MarkdownEditor::highlight_job) else {
        return;
    };
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let highlighter = aster_markdown::highlight::Highlighter::new(&text);
        drop(text);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| {
                    if let Some(editor) = shell.markdown(id) {
                        editor.highlighted(version, highlighter);
                    }
                    // The text may have changed again meanwhile.
                    schedule_highlight(ui, shell);
                    present(ui, shell);
                }),
            );
        });
    });
}

/// Read a file on a worker thread and open it in a tab when it arrives.
fn spawn_load(ui: &AppWindow, path: PathBuf) {
    deliver(
        ui.clone_strong(),
        Box::new(move |ui, shell| start_load(ui, shell, path)),
    );
}

/// [`spawn_load`] with the shell at hand. A file that is being read already
/// is not read twice.
fn start_load(ui: &AppWindow, shell: &mut Shell, path: PathBuf) {
    start_load_as(ui, shell, path, None);
}

/// Open a file, in `encoding` if the user chose one.
fn start_load_as(ui: &AppWindow, shell: &mut Shell, path: PathBuf, encoding: Option<Encoding>) {
    if shell.opening.contains(&path) {
        return;
    }
    // Say so in the status bar while it takes: a large file takes seconds.
    // Noted before the reading starts, so that it is never noted after the
    // file has arrived.
    if pdf::is_pdf(&path) {
        if let Some(id) = shell.tab_of_file(&path) {
            shell.leave_active_document();
            shell.tabs.activate(id);
            after_tab_change(ui, shell);
            return;
        }
        shell.opening.push(path.clone());
        refresh_status(ui, shell);
        start_pdf(ui, shell, path, String::new());
        return;
    }
    shell.opening.push(path.clone());
    refresh_status(ui, shell);
    let weak = ui.as_weak();
    if office::kind_of(&path).is_some() {
        let language = shell.language.tag();
        std::thread::spawn(move || {
            let result = office::load_in(&path, language);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| finish_office_load(ui, shell, path, result)),
                );
            });
        });
        return;
    }
    std::thread::spawn(move || {
        // Reading, decoding and preparing a large file all happen here.
        let result = match encoding {
            Some(encoding) => files::load_as(&path, encoding),
            None => files::load(&path),
        }
        .map(content::open);
        // The window may be gone by the time the file is read.
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| finish_load(ui, shell, path, result)),
            );
        });
    });
}

/// Look for records a crash left behind, on a worker thread, and ask the user
/// about them once they are loaded.
fn spawn_recovery_scan(ui: &AppWindow, root: RecoveryRoot) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let found = recovery::find(&root).map(|mut candidates| {
            // Prepare restorable documents here, so restoring one does not
            // stall the window however large it is.
            for candidate in &mut candidates {
                if candidate.workbook.is_some() {
                    continue;
                }
                if let Ok(text) = &candidate.text {
                    let prepared: Box<dyn std::any::Any + Send> =
                        Box::new(content::prepare(text.clone()));
                    candidate.prepared = Some(prepared);
                }
            }
            candidates
        });
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| match found {
                    Ok(candidates) if candidates.is_empty() => {}
                    Ok(candidates) => {
                        shell.candidates = candidates;
                        refresh_recovery(ui, shell);
                    }
                    // Nothing to offer; editing still works and still writes
                    // records.
                    Err(err) => eprintln!("aster-shell: cannot look for recovery records: {err}"),
                }),
            );
        });
    });
}

/// The words for how long ago a record was written.
fn age_label(strings: &i18n::Strings, written: Option<std::time::SystemTime>) -> String {
    let Some(elapsed) = written.and_then(|written| written.elapsed().ok()) else {
        return String::new();
    };
    match recovery::age(elapsed) {
        Age::JustNow => strings.recovery_just_now.to_owned(),
        Age::Minutes(n) => i18n::fill(strings.recovery_minutes, "count", &n.to_string()),
        Age::Hours(n) => i18n::fill(strings.recovery_hours, "count", &n.to_string()),
        Age::Days(n) => i18n::fill(strings.recovery_days, "count", &n.to_string()),
    }
}

/// One row of the recovery question.
fn recovery_item(strings: &i18n::Strings, candidate: &Candidate) -> RecoveryItem {
    let info = candidate.info.as_ref();
    let title = info
        .map(|info| {
            if info.title.is_empty() {
                info.path
                    .as_deref()
                    .map_or_else(String::new, files::display_name)
            } else {
                info.title.clone()
            }
        })
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| "?".to_owned());
    let detail = match info.and_then(|info| info.path.as_deref()) {
        Some(path) => path.to_string_lossy().into_owned(),
        None if info.is_some() => strings.recovery_new_document.to_owned(),
        None => String::new(),
    };
    let note = match (&candidate.text, &candidate.disk) {
        (Err(reason), _) => i18n::fill(strings.recovery_unreadable, "reason", reason),
        (Ok(_), Some(FileState::Changed)) => strings.recovery_disk_changed.to_owned(),
        (Ok(_), Some(FileState::Missing)) => strings.recovery_disk_missing.to_owned(),
        (Ok(_), Some(FileState::Unreadable(reason))) => {
            i18n::fill(strings.recovery_disk_unreadable, "reason", reason)
        }
        (Ok(_), Some(FileState::Unchanged) | None) => String::new(),
    };
    RecoveryItem {
        title: title.into(),
        detail: detail.into(),
        age: age_label(strings, candidate.last_written).into(),
        note: note.into(),
        readable: candidate.is_readable(),
    }
}

/// Show the recovery question, or take it away once every record is decided.
fn refresh_recovery(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let items: Vec<RecoveryItem> = shell
        .candidates
        .iter()
        .map(|candidate| recovery_item(strings, candidate))
        .collect();
    let open = !items.is_empty();
    if open {
        shell.leave_active_document();
        stop_platform_composition(ui);
    }
    ui.set_recovery_items(model(items));
    if !open && shell.active_surface().is_some() && shell.pending.is_none() {
        ui.invoke_focus_document();
    }
}

/// The record writer could not write a document's record.
fn record_failed(ui: &AppWindow, shell: &mut Shell, key: RecordKey, reason: String) {
    for content in shell.contents.values_mut() {
        if let Content::Markdown(editor) = content
            && editor.record == Some(key)
        {
            editor.record_failed = Some(reason.clone());
        }
    }
    refresh_status(ui, shell);
}

fn finish_load(
    ui: &AppWindow,
    shell: &mut Shell,
    path: PathBuf,
    result: Result<Opened, LoadError>,
) {
    if let Some(at) = shell.opening.iter().position(|opening| opening == &path) {
        shell.opening.remove(at);
    }
    refresh_status(ui, shell);
    match result {
        Ok(opened) => {
            shell.remember_file(&path);
            shell.open_file(path, opened);
            after_tab_change(ui, shell);
        }
        Err(err) => {
            let strings = shell.language.strings();
            let reason = match err {
                LoadError::OtherEncoding(readings) => {
                    let title = i18n::fill(
                        strings.encoding_open_title,
                        "name",
                        &files::display_name(&path),
                    );
                    show_encoding_dialog(
                        ui,
                        shell,
                        EncodingFor::Open(path),
                        readings,
                        title,
                        strings.encoding_open_body.to_owned(),
                    );
                    return;
                }
                err => load_problem(strings, &err),
            };
            let title = i18n::fill(strings.open_failed, "name", &files::display_name(&path));
            show_dialog(ui, shell, 2, title, reason);
        }
    }
}

/// Why a file could not be read as text, in the interface language.
fn load_problem(strings: &i18n::Strings, err: &LoadError) -> String {
    match err {
        LoadError::Decode(DecodeError::NotUtf8 { .. }) | LoadError::OtherEncoding(_) => {
            strings.not_utf8.to_owned()
        }
        LoadError::Decode(DecodeError::Malformed { encoding, offset }) => i18n::fill(
            &i18n::fill(strings.malformed_in, "encoding", encoding.label()),
            "offset",
            &group_digits(*offset),
        ),
        LoadError::Io(err) => err.to_string(),
    }
}

/// What the one-line question is about.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Prompt {
    /// Go to a line of this document.
    GoTo(TabId),
    /// A new name for this file or folder.
    Rename(PathBuf),
    /// A new name for a sheet of this workbook.
    RenameSheet(TabId, usize),
    /// What the active cell's note says, in this workbook.
    Comment(TabId),
    /// What a comment of this Word document says: a new one at the selection
    /// (`None`), or the one with this id.
    DocComment(TabId, Option<i64>),
    /// What an answer to this comment of this Word document says.
    DocReply(TabId, i64),
    /// The number the list item at the caret of this Word document gets.
    DocNumber(TabId),
    /// The password of this PDF file.
    PdfPassword(PathBuf),
    /// A page of this PDF to go to.
    GoToPage(TabId),
    /// A column width, row height or default width of this workbook.
    CellSize(TabId, office::SizeKind),
    /// The range or a title of the selected chart of this workbook.
    Chart(TabId, sheet_objects_ui::ChartPrompt),
}

/// What stops rows, columns or a sheet from changing, as a user would say
/// it: the file names it by its part or element (`vmlDrawing`, `extLst`).
fn blocker_label(strings: &i18n::Strings, what: &str) -> String {
    match what {
        "table" | "tableParts" | "queryTable" => strings.blocker_table.to_owned(),
        "comments" | "vmlDrawing" | "legacyDrawing" | "threadedComment" | "person" => {
            strings.blocker_comments.to_owned()
        }
        "pivotTable" | "pivotCacheDefinition" => strings.blocker_pivot.to_owned(),
        "chart" => strings.blocker_chart.to_owned(),
        "autoFilter" | "sortState" => strings.blocker_filter.to_owned(),
        "extLst" => strings.blocker_newer.to_owned(),
        "oleObjects" | "oleObject" | "controls" | "ctrlProp" | "package" | "control" => {
            strings.blocker_objects.to_owned()
        }
        other => i18n::fill(strings.blocker_other, "name", other),
    }
}

/// Why a sheet cannot have the name typed.
fn sheet_name_problem(strings: &i18n::Strings, problem: &aster_sheets::NameProblem) -> String {
    use aster_sheets::NameProblem;
    match problem {
        NameProblem::Empty => strings.sheet_name_empty.to_owned(),
        NameProblem::TooLong => strings.sheet_name_long.to_owned(),
        NameProblem::Character(c) => {
            i18n::fill(strings.sheet_name_character, "char", &c.to_string())
        }
        NameProblem::Taken => strings.sheet_name_taken.to_owned(),
        NameProblem::Reserved => strings.sheet_name_reserved.to_owned(),
    }
}

/// Ask for one line of text.
fn show_prompt(
    ui: &AppWindow,
    shell: &mut Shell,
    prompt: Prompt,
    title: String,
    label: String,
    text: String,
) {
    shell.prompt = Some(prompt);
    shell.leave_active_document();
    stop_platform_composition(ui);
    ui.set_prompt_title(title.into());
    ui.set_prompt_label(label.into());
    ui.set_prompt_problem(SharedString::new());
    ui.set_prompt_text(text.into());
    ui.set_prompt_multiline(matches!(
        shell.prompt,
        Some(Prompt::Comment(_) | Prompt::DocComment(..) | Prompt::DocReply(..))
    ));
    ui.set_prompt_secret(false);
    ui.set_prompt_open(true);
    present(ui, shell);
}

fn hide_prompt(ui: &AppWindow, shell: &mut Shell) {
    shell.prompt = None;
    ui.set_prompt_open(false);
    // A password typed does not stay in the window's text field.
    ui.set_prompt_text(SharedString::new());
    if shell.active_surface().is_some() {
        ui.invoke_focus_document();
    }
}

/// The folder a new file or folder goes in from a row of the tree: the
/// folder itself, or the one the file is in.
fn folder_of_row(row: &Row) -> Option<PathBuf> {
    match row.kind {
        RowKind::Folder { .. } => Some(row.path.clone()),
        _ => row.path.parent().map(Path::to_owned),
    }
}

/// New Markdown File, New Folder, Rename and Move to Trash from the tree.
fn tree_file_action(ui: &AppWindow, shell: &mut Shell, action: i32, row: Row) {
    let strings = shell.language.strings();
    match action {
        2 | 3 => {
            let Some(dir) = folder_of_row(&row) else {
                return;
            };
            let created = if action == 2 {
                aster_platform::files::create_untitled_file(&dir, strings.untitled_file_base, "md")
            } else {
                aster_platform::files::create_untitled_folder(&dir, strings.untitled_folder_base)
            };
            match created {
                Ok(path) => {
                    if let Some(tree) = &mut shell.tree
                        && dir != tree.root()
                    {
                        tree.expand(&dir);
                        shell.save_workspace();
                    }
                    refresh_workspace(ui, shell);
                    if action == 2 {
                        start_load(ui, shell, path);
                    } else {
                        let name = files::display_name(&path);
                        show_prompt(
                            ui,
                            shell,
                            Prompt::Rename(path),
                            i18n::fill(strings.rename_title, "name", &name),
                            strings.rename_label.to_owned(),
                            name,
                        );
                    }
                }
                Err(err) => {
                    let title = i18n::fill(
                        strings.file_op_failed_create,
                        "name",
                        &files::display_name(&dir),
                    );
                    show_dialog(ui, shell, 2, title, sidebar::create_problem(strings, &err));
                }
            }
        }
        4 => {
            let name = files::display_name(&row.path);
            show_prompt(
                ui,
                shell,
                Prompt::Rename(row.path),
                i18n::fill(strings.rename_title, "name", &name),
                strings.rename_label.to_owned(),
                name,
            );
        }
        5 => {
            let name = files::display_name(&row.path);
            let folder = matches!(row.kind, RowKind::Folder { .. });
            let title = i18n::fill(
                &i18n::fill(strings.trash_question, "name", &name),
                "action",
                sidebar::trash_label(strings),
            );
            let body = if folder {
                strings.trash_body_folder
            } else {
                strings.trash_body_file
            };
            shell.pending = Some(Pending::Trash(row.path));
            show_dialog(ui, shell, 7, title, body.to_owned());
        }
        _ => {}
    }
}

/// Whether a document kept at `path`, or in the folder `path`, is being
/// saved. Renaming then would have the save land under the old name.
fn saving_under(shell: &Shell, path: &Path) -> bool {
    shell.contents.values().any(|content| match content {
        Content::Markdown(editor) => {
            editor.saving
                && editor
                    .path
                    .as_deref()
                    .is_some_and(|kept| kept.starts_with(path))
        }
        Content::Sheet(tab) => {
            tab.saving
                && tab
                    .path
                    .as_deref()
                    .is_some_and(|kept| kept.starts_with(path))
        }
        Content::Slides(tab) => {
            tab.saving
                && tab
                    .path
                    .as_deref()
                    .is_some_and(|kept| kept.starts_with(path))
        }
        Content::Doc(tab) => {
            tab.saving
                && tab
                    .path
                    .as_deref()
                    .is_some_and(|kept| kept.starts_with(path))
        }
        _ => false,
    })
}

/// Give `from` the name the user typed. Open documents in it follow it.
fn rename_entry(ui: &AppWindow, shell: &mut Shell, from: PathBuf) {
    let strings = shell.language.strings();
    if saving_under(shell, &from) {
        ui.set_prompt_problem(strings.rename_while_saving.into());
        return;
    }
    let typed = ui.get_prompt_text().to_string();
    match aster_platform::files::rename(&from, typed.trim()) {
        Ok(to) => {
            hide_prompt(ui, shell);
            let ids: Vec<TabId> = shell.contents.keys().copied().collect();
            for id in ids {
                // Workbooks follow too.
                if let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id)
                    && let Some(rest) = tab.path.as_deref().and_then(|p| p.strip_prefix(&from).ok())
                {
                    let moved = if rest.as_os_str().is_empty() {
                        to.clone()
                    } else {
                        to.join(rest)
                    };
                    tab.path = Some(moved.clone());
                    shell.tabs.rename(id, files::display_name(&moved));
                    continue;
                }
                // And Word documents, which keep their path.
                if let Some(Content::Doc(tab)) = shell.contents.get_mut(&id)
                    && let Some(rest) = tab.path.as_deref().and_then(|p| p.strip_prefix(&from).ok())
                {
                    let moved = if rest.as_os_str().is_empty() {
                        to.clone()
                    } else {
                        to.join(rest)
                    };
                    tab.path = Some(moved.clone());
                    shell.tabs.rename(id, files::display_name(&moved));
                    continue;
                }
                if let Some(Content::Slides(tab)) = shell.contents.get_mut(&id)
                    && let Some(rest) = tab.path.as_deref().and_then(|p| p.strip_prefix(&from).ok())
                {
                    let moved = if rest.as_os_str().is_empty() {
                        to.clone()
                    } else {
                        to.join(rest)
                    };
                    tab.path = Some(moved.clone());
                    shell.tabs.rename(id, files::display_name(&moved));
                    continue;
                }
                let Some(editor) = shell.markdown(id) else {
                    continue;
                };
                let Some(rest) = editor
                    .path
                    .as_deref()
                    .and_then(|p| p.strip_prefix(&from).ok())
                else {
                    continue;
                };
                let moved = if rest.as_os_str().is_empty() {
                    to.clone()
                } else {
                    to.join(rest)
                };
                editor.path = Some(moved.clone());
                shell.tabs.rename(id, files::display_name(&moved));
            }
            let from_real = std::fs::canonicalize(from.parent().unwrap_or(&from))
                .map(|dir| dir.join(from.file_name().unwrap_or_default()))
                .unwrap_or_else(|_| from.clone());
            if shell.recent.remove(&from_real) || shell.recent.remove(&from) {
                shell.remember_file(&to);
            }
            refresh_workspace(ui, shell);
            refresh_tabs(ui, shell);
            refresh_status(ui, shell);
        }
        Err(err) => ui.set_prompt_problem(sidebar::rename_problem(strings, &err).into()),
    }
}

/// Move a file or folder to the system's trash, on another thread.
fn trash_entry(ui: &AppWindow, path: PathBuf) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result = aster_platform::files::move_to_trash(&path);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| {
                    refresh_workspace(ui, shell);
                    match result {
                        // Open documents of it are marked gone.
                        Ok(()) => check_disk(ui, shell),
                        Err(err) => {
                            let strings = shell.language.strings();
                            let title = i18n::fill(
                                strings.file_op_failed_trash,
                                "name",
                                &files::display_name(&path),
                            );
                            show_dialog(ui, shell, 2, title, sidebar::trash_problem(strings, &err));
                        }
                    }
                }),
            );
        });
    });
}

/// What the encoding question is about.
#[derive(Clone, Debug, PartialEq, Eq)]
enum EncodingFor {
    /// A file being opened that is not UTF-8.
    Open(PathBuf),
    /// The file behind an open document, to read again.
    Reopen(TabId, PathBuf),
}

fn show_encoding_dialog(
    ui: &AppWindow,
    shell: &mut Shell,
    target: EncodingFor,
    readings: Vec<files::Reading>,
    title: String,
    body: String,
) {
    let current = match &target {
        EncodingFor::Reopen(id, _) => shell.markdown(*id).map(|editor| editor.format.encoding),
        EncodingFor::Open(_) => None,
    };
    let selected = current
        .and_then(|current| readings.iter().position(|r| r.encoding == current))
        .unwrap_or(0);
    let choices: Vec<EncodingChoice> = readings
        .iter()
        .map(|reading| EncodingChoice {
            label: reading.encoding.label().into(),
            preview: reading.preview.clone().into(),
        })
        .collect();
    shell.encoding_for = Some((target, readings.iter().map(|r| r.encoding).collect()));
    shell.leave_active_document();
    stop_platform_composition(ui);
    ui.set_encoding_title(title.into());
    ui.set_encoding_body(body.into());
    ui.set_encoding_choices(model(choices));
    ui.set_encoding_selected(selected as i32);
    ui.set_encoding_open(true);
    present(ui, shell);
}

/// The user picked an encoding.
fn accept_encoding(ui: &AppWindow, shell: &mut Shell) {
    ui.set_encoding_open(false);
    let Some((target, encodings)) = shell.encoding_for.take() else {
        return;
    };
    let Some(encoding) = usize::try_from(ui.get_encoding_selected())
        .ok()
        .and_then(|at| encodings.get(at).copied())
    else {
        return;
    };
    match target {
        EncodingFor::Open(path) => start_load_as(ui, shell, path, Some(encoding)),
        EncodingFor::Reopen(id, path) => {
            let weak = ui.as_weak();
            std::thread::spawn(move || {
                let result = files::load_as(&path, encoding);
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    deliver(
                        ui,
                        Box::new(move |ui, shell| match result {
                            Ok(loaded) => reload_document(ui, shell, id, loaded, true),
                            Err(err) => {
                                let strings = shell.language.strings();
                                let title = i18n::fill(
                                    strings.open_failed,
                                    "name",
                                    &files::display_name(&path),
                                );
                                show_dialog(ui, shell, 2, title, load_problem(strings, &err));
                            }
                        }),
                    );
                });
            });
        }
    }
}

/// Open a PDF on a worker of its own; what it reports comes back through
/// [`pdf_event`]. `path` is in `shell.opening` until it answers.
fn start_pdf(ui: &AppWindow, shell: &mut Shell, path: PathBuf, password: String) {
    let token = shell.next_pdf_token;
    shell.next_pdf_token += 1;
    let weak = ui.as_weak();
    // Events wait in a mailbox, coalesced; at most one wake-up of the event
    // loop is pending, however fast the worker reports.
    let mailbox = std::sync::Arc::new(pdf::Mailbox::default());
    let worker = pdf::open(path.clone(), password, move |event| {
        if !mailbox.push(event) {
            return;
        }
        let mailbox = mailbox.clone();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| {
                    for event in mailbox.drain() {
                        pdf_event(ui, shell, token, event);
                    }
                }),
            );
        });
    });
    shell.pdf_loads.insert(token, PdfLoad { path, worker });
}

/// Something a PDF worker reported: the file opened or failed, or a page.
fn pdf_event(ui: &AppWindow, shell: &mut Shell, token: u64, event: aster_pdf::Event) {
    use aster_pdf::{Event, OpenError};
    if shell.pdf_loads.contains_key(&token) {
        let (Event::Opened(_) | Event::Failed(_)) = &event else {
            // A page before the file's opening was handled: the view asks
            // for it again.
            return;
        };
        let Some(PdfLoad { path, worker }) = shell.pdf_loads.remove(&token) else {
            return;
        };
        if let Some(at) = shell.opening.iter().position(|opening| opening == &path) {
            shell.opening.remove(at);
        }
        let strings = shell.language.strings();
        match event {
            Event::Opened(info) => {
                let Some(worker) = worker else { return };
                shell.remember_file(&path);
                shell.open_pdf(path, token, worker, info);
                after_tab_change(ui, shell);
            }
            Event::Failed(error @ (OpenError::NeedsPassword | OpenError::WrongPassword)) => {
                refresh_status(ui, shell);
                let title = i18n::fill(
                    strings.pdf_password_title,
                    "name",
                    &files::display_name(&path),
                );
                show_prompt(
                    ui,
                    shell,
                    Prompt::PdfPassword(path),
                    title,
                    strings.pdf_password_label.to_owned(),
                    String::new(),
                );
                ui.set_prompt_secret(true);
                if error == OpenError::WrongPassword {
                    ui.set_prompt_problem(strings.pdf_password_wrong.into());
                }
            }
            Event::Failed(error) => {
                refresh_status(ui, shell);
                let title = i18n::fill(strings.open_failed, "name", &files::display_name(&path));
                show_dialog(ui, shell, 2, title, pdf::error_message(error, strings));
            }
            Event::Page(_) | Event::PageFailed(_) | Event::Stopped => {}
            Event::Text(_)
            | Event::Outline(_)
            | Event::FindHits { .. }
            | Event::FindDone { .. } => {}
        }
        return;
    }
    let active = shell.tabs.active_id();
    let Some((id, tab)) = shell
        .contents
        .iter_mut()
        .find_map(|(id, content)| match content {
            Content::Pdf(tab) if tab.token == token => Some((*id, tab)),
            _ => None,
        })
    else {
        // The tab was closed meanwhile.
        return;
    };
    let gave_up = matches!(event, Event::Failed(_) | Event::Stopped);
    let outline = matches!(event, Event::Outline(_));
    let text = matches!(event, Event::Text(_));
    let find = matches!(event, Event::FindHits { .. } | Event::FindDone { .. });
    let changed = tab.take(event);
    if active == Some(id) {
        if changed {
            present(ui, shell);
        }
        if outline {
            refresh_pdf_outline(ui, shell);
        }
        // A page's text may say the page has none; hits move the count.
        if gave_up || text {
            refresh_status(ui, shell);
        }
        if find {
            refresh_find(ui, shell);
            refresh_status(ui, shell);
        }
    }
}

fn finish_office_load(
    ui: &AppWindow,
    shell: &mut Shell,
    path: PathBuf,
    result: Result<office::Loaded, office::LoadError>,
) {
    if let Some(at) = shell.opening.iter().position(|opening| opening == &path) {
        shell.opening.remove(at);
    }
    match result {
        Ok(loaded) => {
            shell.remember_file(&path);
            let id = shell.open_office(path, loaded);
            start_calc(ui, shell, id);
            after_tab_change(ui, shell);
            sheet_files::after_open(ui, shell, id);
        }
        Err(err) => {
            refresh_status(ui, shell);
            let strings = shell.language.strings();
            let title = i18n::fill(strings.open_failed, "name", &files::display_name(&path));
            show_dialog(ui, shell, 2, title, err.message(strings));
        }
    }
}

/// Start a workbook's calculation thread. Until the first results arrive
/// the grid shows the values saved in the file.
fn start_calc(ui: &AppWindow, shell: &mut Shell, id: TabId) {
    let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
        return;
    };
    let weak = ui.as_weak();
    tab.start_calc(move |message| {
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| finish_calc(ui, shell, id, message)),
            );
        });
    });
}

fn finish_calc(ui: &AppWindow, shell: &mut Shell, id: TabId, message: office::CalcMessage) {
    // The tab may have been closed meanwhile.
    let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
        return;
    };
    tab.take_calc(message);
    if shell.tabs.active_id() == Some(id) {
        refresh_viewer(ui, shell);
        refresh_status(ui, shell);
        present(ui, shell);
    }
}

/// The note beside the cell under the pointer, or else beside the active
/// cell, when it has one and nothing is being typed.
fn show_comment(ui: &AppWindow, shell: &mut Shell) {
    let hover = shell.hover_cell;
    let scale = ui.window().scale_factor();
    let shown = shell.active_sheet().and_then(|tab| {
        if tab.view.is_editing() {
            return None;
        }
        let sheet = tab.view.sheet()?;
        let owner = |at: aster_sheets::CellRef| sheet.merge_at(at).map_or(at, |m| m.first);
        let at = [hover, Some(tab.view.selected())]
            .into_iter()
            .flatten()
            .map(owner)
            .find(|at| sheet.comments.contains_key(at))?;
        let (_, top, right, _) = tab.view.cell_box(at)?;
        Some((
            sheet.comments[&at].text.clone(),
            right as f32 / scale,
            top as f32 / scale,
        ))
    });
    // A cell without a note may have a rule's input message, which shows
    // while the cell is selected, as a note does.
    let shown = shown.or_else(|| {
        let tab = shell.active_sheet()?;
        if tab.view.is_editing() {
            return None;
        }
        let at = tab.view.selected();
        let rule = tab
            .view
            .workbook()
            .validation_at(tab.view.sheet_index(), at)?;
        if !rule.show_input || !rule.has_input_message() {
            return None;
        }
        let (_, top, right, _) = tab.view.cell_box(at)?;
        let text = if rule.input_title.is_empty() {
            rule.input.clone()
        } else if rule.input.is_empty() {
            rule.input_title.clone()
        } else {
            format!("{}\n{}", rule.input_title, rule.input)
        };
        Some((text, right as f32 / scale, top as f32 / scale))
    });
    match shown {
        Some((text, x, y)) => {
            ui.set_comment_x(x);
            ui.set_comment_y(y);
            ui.set_comment_text(text.into());
        }
        None => ui.set_comment_text(SharedString::new()),
    }
}

/// After a PDF scrolled or zoomed: the page number in the toolbar and the
/// status bar, and the frame.
fn after_pdf_move(ui: &AppWindow, shell: &mut Shell) {
    present(ui, shell);
}

/// What the chrome around a viewer shows: the formula bar and sheet tabs of
/// a workbook, the note over an empty presentation.
fn refresh_viewer(ui: &AppWindow, shell: &mut Shell) {
    refresh_hints(ui, shell);
    sheet_objects_ui::reset(ui);
    let language_now = shell.language;
    let strings = shell.language.strings();
    if let Some(tab) = shell.active_sheet() {
        let view = &tab.view;
        let visible = view.visible_sheets();
        let names: Vec<SharedString> = visible
            .iter()
            .map(|&i| view.workbook().sheets[i].name.as_str().into())
            .collect();
        let current = visible.iter().position(|&i| i == view.sheet_index());
        let (address, content) = view.selection_text();
        let note = match view.sheet().map(|sheet| sheet.kind) {
            Some(aster_sheets::SheetKind::Chart) => strings.chart_sheet,
            _ => "",
        };
        ui.set_viewer(1);
        // A new model rebuilds the tabs, and a double-click whose first
        // click switched sheets would land on a new tab: only when the
        // names change.
        let shown = ui.get_sheet_names();
        if shown.row_count() != names.len() || shown.iter().zip(&names).any(|(a, b)| a != *b) {
            ui.set_sheet_names(model(names));
        }
        ui.set_sheet_index(current.map_or(-1, |i| i as i32));
        ui.set_cell_address(address.into());
        ui.set_cell_content(content.into());
        ui.set_viewer_note(note.into());
        ui.set_sheet_filtered(view.sheet().is_some_and(|s| s.auto_filter.is_some()));
        writer_ui::sync_menu_marks(ui, false);
        ui.set_sheet_has_print_area(view.sheet().is_some_and(|s| !s.print_area.is_empty()));
        ui.set_cell_has_comment(tab.comment().is_some());
        sheet_data::sync(ui, tab);
        sheet_objects_ui::sync(ui, language_now, tab);
        show_comment(ui, shell);
        return;
    }
    if let Some(tab) = shell.active_slides() {
        let note = if tab.view.count() == 0 {
            strings.no_slides
        } else {
            ""
        };
        ui.set_viewer(2);
        ui.set_viewer_note(note.into());
        let idle = !tab.view.is_composing() && !tab.view.is_presenting();
        slides_ui::refresh(ui, tab);
        slides_presenter::sync(ui, shell, idle);
        slides_anim::sync(ui, shell, idle);
        return;
    }
    if shell.active_doc().is_some() {
        ui.set_viewer(4);
        ui.set_viewer_note(SharedString::new());
        ui.set_slide_notes(SharedString::new());
        return;
    }
    if shell.active_pdf().is_some() {
        ui.set_viewer(3);
        ui.set_viewer_note(SharedString::new());
        ui.set_slide_notes(SharedString::new());
        return;
    }
    ui.set_viewer(0);
    ui.set_comment_text(SharedString::new());
    ui.set_viewer_note(SharedString::new());
    ui.set_slide_notes(SharedString::new());
}

/// The formula hints for the cell being typed into, looked at again: what
/// the text before the caret offers. Nothing while an input method is
/// composing, so the keys and the candidate window stay the method's.
fn refresh_hints(ui: &AppWindow, shell: &mut Shell) {
    struct Typing {
        text: String,
        caret: usize,
        names: Vec<(String, String)>,
        cell: (f64, f64, f64, f64),
    }
    let typing = shell.active_sheet().and_then(|tab| {
        let editor = tab.view.editor()?;
        if editor.is_composing() || !editor.text().starts_with('=') {
            return None;
        }
        let sheet = tab.view.sheet_index();
        let names = tab
            .view
            .workbook()
            .names
            .iter()
            .filter(|name| name.local.is_none() || name.local == Some(sheet))
            .map(|name| (name.name.clone(), name.formula.clone()))
            .collect();
        let (text, caret, at) = (editor.text().to_owned(), editor.caret(), editor.at);
        let cell = tab.view.cell_box(at).unwrap_or_default();
        Some(Typing {
            text,
            caret,
            names,
            cell,
        })
    });
    let names: Vec<(&str, &str)> = typing.as_ref().map_or_else(Vec::new, |t| {
        t.names
            .iter()
            .map(|(name, formula)| (name.as_str(), formula.as_str()))
            .collect()
    });
    let changed = shell
        .hints
        .update(typing.as_ref().map(|t| (t.text.as_str(), t.caret)), &names);
    if !changed && typing.is_none() {
        return;
    }
    let scale = ui.window().scale_factor();
    if let Some(typing) = &typing {
        let (left, top, _, bottom) = typing.cell;
        ui.set_hint_x(left as f32 / scale);
        ui.set_hint_top(top as f32 / scale);
        ui.set_hint_bottom(bottom as f32 / scale);
    }
    show_hints(ui, shell);
}

/// Put what the formula hints hold into the window.
fn show_hints(ui: &AppWindow, shell: &Shell) {
    let (rows, at) = shell.hints.window();
    ui.set_hint_items(model(
        rows.iter()
            .map(|item| HintItem {
                name: item.name.as_str().into(),
                detail: item.detail.as_str().into(),
                is_name: item.kind == aster_sheets::hints::Kind::Name,
            })
            .collect(),
    ));
    ui.set_hint_selected(if rows.is_empty() { -1 } else { at as i32 });
    let (before, current, after) = match shell.hints.call() {
        Some(call) => call.function.split(Some(call.index)),
        None => Default::default(),
    };
    ui.set_hint_call_before(before.into());
    ui.set_hint_call_current(current.into());
    ui.set_hint_call_after(after.into());
}

/// A key while the list of completions is open: Up and Down choose,
/// Tab inserts (Enter does not: it enters the cell), Esc closes the list. `None` for any other key,
/// which goes on to the cell as usual.
fn hint_key(ui: &AppWindow, shell: &mut Shell, text: &str) -> Option<bool> {
    use slint::platform::Key;

    let is = |key: Key| text.chars().eq(std::iter::once(char::from(key)));
    if shell
        .active_sheet()
        .is_none_or(|tab| tab.view.is_composing())
    {
        return None;
    }
    if is(Key::UpArrow) || is(Key::DownArrow) {
        shell.hints.step(is(Key::DownArrow));
        show_hints(ui, shell);
        return Some(true);
    }
    // Enter is not here: it enters the cell, as it did before the list.
    if is(Key::Tab) {
        return Some(choose_hint(ui, shell, None));
    }
    if is(Key::Escape) {
        let typed = shell
            .active_sheet()
            .and_then(|tab| tab.view.editor().map(|e| e.text().to_owned()))?;
        shell.hints.dismiss(&typed);
        show_hints(ui, shell);
        return Some(true);
    }
    None
}

/// Put the chosen completion (a row of the list, or the selected one) into
/// the cell being typed into, in place of the word before the caret.
fn choose_hint(ui: &AppWindow, shell: &mut Shell, row: Option<usize>) -> bool {
    let Some(insertion) = shell.hints.insertion(row) else {
        return false;
    };
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    let done = tab
        .view
        .edit(|editor| editor.replace_before_caret(insertion.replace, &insertion.text))
        .unwrap_or(false);
    if done {
        refresh_viewer(ui, shell);
        present(ui, shell);
    }
    done
}

/// Open the list of the filter button of a column of the sheet in front,
/// under the button.
fn open_filter_list(ui: &AppWindow, shell: &mut Shell, col: u32) {
    let language = shell.language.tag();
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    if tab.view.is_editing() {
        let changes = tab.commit(language);
        tab.recalc(&changes);
    }
    let (Some(list), Some((_, right, bottom))) =
        (tab.filter_list(col), tab.view.filter_button_point(col))
    else {
        return;
    };
    let scale = ui.window().scale_factor();
    // The list's right edge under the button's, as far as it fits.
    ui.set_filter_x(((right as f32) / scale - 240.0).max(0.0));
    ui.set_filter_y((bottom as f32) / scale + 2.0);
    show_filter_choices(ui, &list);
    shell.filter_list = Some(list);
    sheet_data::list_opened(ui, shell, col);
    ui.invoke_show_filter_list();
}

/// Open the list of the active cell's drop-down arrow, under the arrow.
fn open_dropdown(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    if tab.view.is_editing() {
        return;
    }
    let sheet = tab.view.sheet_index();
    let at = tab.view.selected();
    let (Some(rule), Some((left, right, bottom))) = (
        tab.view.workbook().validation_at(sheet, at),
        tab.view.dropdown_button_point(),
    ) else {
        return;
    };
    let Some(items) = tab.view.workbook().list_items(sheet, rule) else {
        return;
    };
    if items.is_empty() {
        return;
    }
    let cell_left = tab.view.cell_box(at).map_or(left, |b| b.0);
    let scale = ui.window().scale_factor();
    ui.set_dropdown_x(cell_left as f32 / scale);
    ui.set_dropdown_y(bottom as f32 / scale + 2.0);
    ui.set_dropdown_width(((right - cell_left) as f32 / scale).max(0.0));
    ui.set_dropdown_items(model(
        items
            .iter()
            .map(|i| i.as_str().into())
            .collect::<Vec<SharedString>>(),
    ));
    shell.dropdown = Some((at, items));
    ui.invoke_show_dropdown_list();
}

/// The values of the open filter list, and its "select all" box.
fn show_filter_choices(ui: &AppWindow, list: &office::FilterList) {
    let strings = ui.global::<Strings>();
    let mut choices: Vec<FilterChoice> = list
        .values
        .iter()
        .map(|(text, on)| FilterChoice {
            text: text.as_str().into(),
            on: *on,
        })
        .collect();
    if let Some(on) = list.blanks {
        choices.push(FilterChoice {
            text: strings.get_filter_blanks(),
            on,
        });
    }
    let on = choices.iter().filter(|c| c.on).count();
    ui.set_filter_all_on(on == choices.len());
    ui.set_filter_some_on(on > 0 && on < choices.len());
    // The same list: its rows change in place, so the rows on screen (and
    // where the list is scrolled to) stay.
    let shown = ui.get_filter_choices();
    if shown.row_count() == choices.len()
        && shown.iter().zip(&choices).all(|(a, b)| a.text == b.text)
    {
        for (i, choice) in choices.into_iter().enumerate() {
            if shown.row_data(i).is_some_and(|row| row.on != choice.on) {
                shown.set_row_data(i, choice);
            }
        }
    } else {
        ui.set_filter_choices(model(choices));
    }
}

/// After cells changed (or only the selection moved, with no changes):
/// bring the formula bar, the status bar and the frame up to date.
fn after_sheet_change(ui: &AppWindow, shell: &mut Shell, changes: Vec<aster_sheets::Change>) {
    if let Some(tab) = shell.active_sheet() {
        tab.recalc(&changes);
    }
    shell.sync_sheet_records();
    if shell.sync_modified() {
        refresh_tabs(ui, shell);
    }
    let look = shell.active_sheet().map(|tab| tab.cell_look());
    if undo_state(shell) != (ui.get_can_undo(), ui.get_can_redo())
        || look.is_some_and(|look| look != shell.shown_cell)
    {
        refresh_toolbar(ui, shell);
    }
    refresh_viewer(ui, shell);
    refresh_status(ui, shell);
    present(ui, shell);
    sheet_data::ask_alert(ui, shell);
}

/// The toolbar commands that act on a workbook's cells.
fn sheet_formats(command: Command) -> bool {
    command != Command::Undo
        && command != Command::Redo
        && command != Command::NumberFormat
        && !matches!(
            command,
            Command::ZoomIn | Command::ZoomOut | Command::ZoomReset | Command::FormatPainter
        )
        && command.is_available(DocKind::Sheets)
}

/// Whether a key's text is something to type rather than a control key.
fn is_typed(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| !c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(&c))
}

/// A key on a workbook: typing into a cell, moving and stretching the
/// selection, clearing it. Returns whether the key was used.
fn sheet_key_pressed(
    ui: &AppWindow,
    shell: &mut Shell,
    text: &str,
    shift: bool,
    primary: bool,
    alt: bool,
) -> bool {
    use slint::platform::Key;

    if shell.hints.is_open()
        && !primary
        && let Some(used) = hint_key(ui, shell, text)
    {
        return used;
    }
    let language = shell.language.tag();
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    let is = |key: Key| text.chars().eq(std::iter::once(char::from(key)));
    let backtab = is(Key::Backtab);
    let tab_key = is(Key::Tab) || backtab;
    if !tab.view.is_editing()
        && let Some(used) = sheet_objects_ui::key(ui, shell, text, shift, primary)
    {
        return used;
    }
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if let Some(mode) = tab.view.editor().map(|editor| editor.mode) {
        let edit_mode = mode == EditMode::Edit;
        let changed = if is(Key::Escape) {
            if matches!(tab.refusal, Some(office::Refusal::NotOnList { .. })) {
                tab.refusal = None;
            }
            tab.view.cancel_edit()
        } else if is(Key::Return) && alt {
            tab.view.edit(|editor| editor.insert("\n")).is_some()
        } else if is(Key::Return) || tab_key {
            let changes = tab.commit_checked(language);
            if let Some(tab) = shell.active_sheet() {
                tab.view.step(tab_key, shift || backtab);
            }
            after_sheet_change(ui, shell, changes);
            return true;
        } else if (is(Key::LeftArrow) || is(Key::RightArrow)) && edit_mode {
            let left = is(Key::LeftArrow);
            tab.view
                .edit(|editor| if left { editor.left() } else { editor.right() })
                .unwrap_or(false)
        } else if is(Key::UpArrow)
            || is(Key::DownArrow)
            || is(Key::LeftArrow)
            || is(Key::RightArrow)
        {
            if edit_mode {
                return true;
            }
            // Typing a new entry: the arrows keep it and move on.
            let changes = tab.commit_checked(language);
            if let Some(tab) = shell.active_sheet()
                && let Some(key) = viewer_key(text).and_then(|k| office::sheet_key(k, false, false))
            {
                tab.view.key(key);
            }
            after_sheet_change(ui, shell, changes);
            return true;
        } else if is(Key::Home) {
            tab.view.edit(|editor| editor.home()).unwrap_or(false)
        } else if is(Key::End) {
            tab.view.edit(|editor| editor.end()).unwrap_or(false)
        } else if is(Key::Backspace) {
            tab.view.edit(|editor| editor.backspace()).unwrap_or(false)
        } else if is(Key::Delete) {
            tab.view.edit(|editor| editor.delete()).unwrap_or(false)
        } else if is_typed(text) && !primary {
            tab.view.edit(|editor| editor.insert(text)).is_some()
        } else {
            return false;
        };
        if changed {
            refresh_viewer(ui, shell);
            present(ui, shell);
        }
        return true;
    }
    if primary && !tab.view.is_editing() && sheet_cells_ui::shortcut(ui, shell, text, shift) {
        return true;
    }
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if is(Key::Escape) && tab.painter.is_some() {
        return sheet_clip_ui::escape(ui, shell);
    }
    if primary && !tab.view.is_editing() && matches!(text, "k" | "K") {
        sheet_clip_ui::open_link_dialog(ui, shell);
        return true;
    }
    // Cmd+A: every cell. While a cell is typed into it selects the text.
    if primary && !tab.view.is_editing() && matches!(text, "a" | "A") {
        tab.view.select_all();
        after_sheet_change(ui, shell, Vec::new());
        return true;
    }
    if primary && !tab.view.is_editing() {
        let command = match text {
            "b" | "B" => Some(Command::Bold),
            "i" | "I" => Some(Command::Italic),
            "u" | "U" => Some(Command::Underline),
            _ => None,
        };
        if let Some(command) = command {
            if shell.run(command) {
                // The pressed buttons follow, as after a toolbar click.
                refresh_toolbar(ui, shell);
                after_edit(ui, shell, true);
            }
            return true;
        }
    }
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if is(Key::F2) {
        tab.view.begin_edit(EditMode::Edit, None);
    } else if is(Key::Return) || tab_key {
        tab.view.step(tab_key, shift || backtab);
    } else if is(Key::Backspace) || is(Key::Delete) {
        let changes = tab.clear_selection();
        after_sheet_change(ui, shell, changes);
        return true;
    } else if alt && is(Key::DownArrow) {
        open_dropdown(ui, shell);
        return true;
    } else if let Some(key) = viewer_key(text).and_then(|k| office::sheet_key(k, shift, primary)) {
        tab.view.key_extending(key, shift);
    } else if is_typed(text) && !primary {
        tab.view.begin_edit(EditMode::Enter, Some(text.to_owned()));
    } else {
        return false;
    }
    after_sheet_change(ui, shell, Vec::new());
    true
}

/// A key on a viewer, decoded from what Slint reports.
fn viewer_key(text: &str) -> Option<office::Key> {
    use slint::platform::Key;

    let mut chars = text.chars();
    let (Some(key), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let is = |k: Key| char::from(k) == key;
    Some(if is(Key::UpArrow) {
        office::Key::Up
    } else if is(Key::DownArrow) {
        office::Key::Down
    } else if is(Key::LeftArrow) {
        office::Key::Left
    } else if is(Key::RightArrow) {
        office::Key::Right
    } else if is(Key::PageUp) {
        office::Key::PageUp
    } else if is(Key::PageDown) {
        office::Key::PageDown
    } else if is(Key::Home) {
        office::Key::Home
    } else if is(Key::End) {
        office::Key::End
    } else if is(Key::Tab) || key == '\u{19}' {
        office::Key::Tab
    } else if is(Key::Return) {
        office::Key::Enter
    } else if key == ' ' {
        office::Key::Space
    } else {
        return None;
    })
}

/// Write a document on a worker thread.
fn spawn_save(ui: &AppWindow, job: SaveJob, after: AfterSave) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result = files::save(&job.path, &job.text, &job.format);
        let (id, path, point) = (job.id, job.path, job.point);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| finish_save(ui, shell, id, path, point, result, after)),
            );
        });
    });
}

fn finish_save(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    path: PathBuf,
    point: SavePoint,
    result: Result<Fingerprint, files::SaveError>,
    after: AfterSave,
) {
    shell.finish_save(id, &path, point, result.as_ref().ok().copied());
    if result.is_ok() {
        shell.remember_file(&path);
        refresh_sidebar(ui, shell);
    }
    match result {
        Ok(_) if after == AfterSave::CloseTab => {
            shell.force_close(id);
            after_tab_change(ui, shell);
        }
        Ok(_) => {
            refresh_chrome(ui, shell);
            present(ui, shell);
        }
        Err(files::SaveError::Encode { error, line }) => {
            let strings = shell.language.strings();
            let encoding = shell
                .markdown(id)
                .map_or("", |editor| editor.format.encoding.label());
            let name = files::display_name(&path);
            let title = i18n::fill(
                &i18n::fill(strings.save_unencodable_title, "name", &name),
                "encoding",
                encoding,
            );
            let body = i18n::fill(
                &i18n::fill(
                    &i18n::fill(strings.save_unencodable_body, "char", &error.ch.to_string()),
                    "line",
                    &group_digits(line + 1),
                ),
                "encoding",
                encoding,
            );
            shell.pending = Some(Pending::SaveInUtf8 { id, path, after });
            show_dialog(ui, shell, 6, title, body);
        }
        Err(err) => {
            let strings = shell.language.strings();
            let title = i18n::fill(strings.save_failed, "name", &files::display_name(&path));
            show_dialog(ui, shell, 2, title, err.to_string());
        }
    }
}

fn finish_sheet_save(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    job: office::SheetSave,
    path: PathBuf,
    result: Result<Arc<Vec<u8>>, office::SaveError>,
    after: AfterSave,
) {
    if let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) {
        tab.finish_save(&job, &path, result.as_ref().ok().cloned());
    }
    // Saved: the record goes, or says where the workbook is now.
    shell.sync_sheet_records();
    match result {
        Ok(_) => {
            shell.tabs.rename(id, files::display_name(&path));
            shell.sync_modified();
            shell.remember_file(&path);
            refresh_sidebar(ui, shell);
            if after == AfterSave::CloseTab {
                shell.force_close(id);
                after_tab_change(ui, shell);
            } else {
                refresh_chrome(ui, shell);
                present(ui, shell);
            }
        }
        Err(office::SaveError::Encode(error)) => {
            sheet_files::ask_utf8(ui, shell, id, path, after, error);
        }
        Err(office::SaveError::Other(reason)) => {
            let strings = shell.language.strings();
            let title = i18n::fill(strings.save_failed, "name", &files::display_name(&path));
            show_dialog(ui, shell, 2, title, reason);
        }
    }
}

/// Save the document in tab `id`, asking where to if it has no file yet or if
/// `ask` is set. The shell is not borrowed while the system dialog is open, and
/// the dialog is awaited in a task of its own, never inside the event handler
/// that asked for it: see `dialogs`.
fn save_document(
    ui: &AppWindow,
    shell: &Rc<RefCell<Shell>>,
    id: TabId,
    ask: bool,
    after: AfterSave,
) {
    let (target, strings) = {
        let Ok(mut shell) = shell.try_borrow_mut() else {
            return;
        };
        (shell.save_target(id), shell.language.strings())
    };
    let Some((existing, suggested)) = target else {
        return;
    };
    match existing {
        Some(path) if !ask => start_save(ui, shell, id, path, after),
        _ => {
            let is_sheet = matches!(
                shell
                    .try_borrow()
                    .ok()
                    .and_then(|s| s.contents.get(&id).map(|c| matches!(c, Content::Sheet(_)))),
                Some(true)
            );
            let is_csv = shell
                .try_borrow()
                .ok()
                .and_then(|s| match s.contents.get(&id) {
                    Some(Content::Sheet(tab)) => tab.csv.as_ref().map(|_| s.language),
                    _ => None,
                });
            let is_slides = matches!(
                shell
                    .try_borrow()
                    .ok()
                    .and_then(|s| s.contents.get(&id).map(|c| matches!(c, Content::Slides(_)))),
                Some(true)
            );
            let doc_extension = shell
                .try_borrow()
                .ok()
                .and_then(|s| match s.contents.get(&id) {
                    Some(Content::Doc(tab)) => Some(
                        if tab
                            .path
                            .as_deref()
                            .and_then(|p| p.extension())
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("docm"))
                        {
                            "docm"
                        } else {
                            "docx"
                        },
                    ),
                    _ => None,
                });
            let (weak, shell) = (ui.as_weak(), shell.clone());
            let _ = slint::spawn_local(async move {
                let docx_types = [FileType {
                    name: strings.file_type_document,
                    extensions: &["docx"],
                }];
                let docm_types = [FileType {
                    name: strings.file_type_document,
                    extensions: &["docm"],
                }];
                let sheet_types = [FileType {
                    name: strings.file_type_spreadsheet,
                    extensions: &["xlsx"],
                }];
                // A file of fields may be saved as itself or as a workbook.
                let csv_types = is_csv.map(|language| {
                    [
                        FileType {
                            name: language.csv_strings().file_type_csv,
                            extensions: aster_shell::sheet_csv::CSV_EXTENSIONS,
                        },
                        FileType {
                            name: strings.file_type_spreadsheet,
                            extensions: &["xlsx"],
                        },
                    ]
                });
                let slide_types = [FileType {
                    name: strings.file_type_presentation,
                    extensions: &["pptx"],
                }];
                let text_types = text_file_types(strings);
                let types: &[FileType] = if doc_extension == Some("docm") {
                    &docm_types
                } else if doc_extension.is_some() {
                    &docx_types
                } else if let Some(types) = &csv_types {
                    types
                } else if is_sheet {
                    &sheet_types
                } else if is_slides {
                    &slide_types
                } else {
                    &text_types
                };
                let chosen =
                    dialogs::pick_file_to_save(strings.save_dialog, &suggested, types).await;
                // Cancelled: nothing is saved and nothing is closed.
                if let Some(path) = chosen
                    && let Some(ui) = weak.upgrade()
                {
                    start_save(&ui, &shell, id, path, after);
                }
            });
        }
    }
}

fn start_save(
    ui: &AppWindow,
    shell: &Rc<RefCell<Shell>>,
    id: TabId,
    path: PathBuf,
    after: AfterSave,
) {
    let Ok(mut shell) = shell.try_borrow_mut() else {
        return;
    };
    if matches!(shell.contents.get(&id), Some(Content::Sheet(_))) {
        start_sheet_save(ui, &mut shell, id, path, after);
        return;
    }
    if matches!(shell.contents.get(&id), Some(Content::Slides(_))) {
        slides_ui::start_save(ui, &mut shell, id, path, after);
        return;
    }
    if matches!(shell.contents.get(&id), Some(Content::Doc(_))) {
        writer_ui::start_save(ui, &mut shell, id, path, after);
        return;
    }
    if let Some(job) = shell.begin_save(id, path) {
        spawn_save(ui, job, after);
    }
}

/// Write a workbook to `path` on a worker thread.
fn start_sheet_save(ui: &AppWindow, shell: &mut Shell, id: TabId, path: PathBuf, after: AfterSave) {
    {
        let language = shell.language.tag();
        let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
            return;
        };
        // What is being typed goes in first, as Excel does.
        if tab.view.is_editing() {
            let changes = tab.commit(language);
            tab.recalc(&changes);
        }
        // A file of fields that holds less than the workbook does: ask once.
        if let Some(loss) = sheet_files::needs_question(shell, id, &path) {
            sheet_files::ask_loss(ui, shell, id, path, after, loss);
            return;
        }
        let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
            return;
        };
        if let Some(job) = tab.begin_save_to(Some(&path)) {
            let weak = ui.as_weak();
            std::thread::spawn(move || {
                let result = job.write(&path);
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    deliver(
                        ui,
                        Box::new(move |ui, shell| {
                            finish_sheet_save(ui, shell, id, job, path, result, after)
                        }),
                    );
                });
            });
        }
    }
}

/// Close the tab at `index`, or ask first if that would lose changes.
fn close_tab(ui: &AppWindow, shell: &mut Shell, index: usize) {
    match shell.close(index) {
        Closing::Closed => after_tab_change(ui, shell),
        Closing::NeedsAnswer(id) => {
            let strings = shell.language.strings();
            let name = shell.tabs.get(id).map_or("", |tab| tab.title.as_str());
            let title = i18n::fill(strings.unsaved_title, "name", name);
            shell.pending = Some(Pending::CloseTab(id));
            // Show the document the question is about.
            shell.activate(index);
            refresh_chrome(ui, shell);
            present(ui, shell);
            show_dialog(ui, shell, 1, title, strings.unsaved_body.to_owned());
        }
        Closing::NoSuchTab => {}
    }
}

/// Quit, or ask first if documents have unsaved changes. Returns whether the
/// application is going to quit now.
fn request_quit(ui: &AppWindow, shell: &mut Shell) -> bool {
    // A show that is running ends first (and its audience window with it).
    slides_show::abort(ui, shell);
    shell.sync_modified();
    let unsaved = shell.tabs.modified_count();
    if unsaved == 0 {
        return true;
    }
    let strings = shell.language.strings();
    shell.pending = Some(Pending::Quit);
    show_dialog(
        ui,
        shell,
        3,
        i18n::fill(strings.quit_title, "count", &unsaved.to_string()),
        strings.quit_body.to_owned(),
    );
    false
}

fn select_backend() -> Result<(), slint::PlatformError> {
    let selector = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("skia".into());
    // On macOS the tab strip is drawn into the title bar, next to the window
    // buttons. Windows and Linux keep their native title bar above the strip.
    #[cfg(target_os = "macos")]
    let selector = selector.with_winit_window_attributes_hook(|attributes| {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attributes
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
    });
    selector.select()
}

/// Open the files the system sends to the running application (Finder's
/// double click and "Open With", a drop on the Dock icon) the way files from
/// the open dialog are opened. Requests that came before this, while the
/// window was being made, are opened now; `command_line` files are not
/// opened twice.
fn receive_system_open_requests(ui: &AppWindow, command_line: &[PathBuf]) {
    use aster_platform::open_requests;
    if !open_requests::install() {
        return;
    }
    let weak = ui.as_weak();
    open_requests::requests().attach(
        move |paths| {
            let _ = weak.upgrade_in_event_loop(move |ui| open_from_system(&ui, paths));
        },
        command_line,
    );
}

/// Files the system asked to open: each one as if chosen in the open dialog,
/// and the window to the front, since the request comes from outside it.
fn open_from_system(ui: &AppWindow, paths: Vec<PathBuf>) {
    for path in paths {
        spawn_load(ui, path);
    }
    ui.window().with_winit_window(|window| {
        window.set_minimized(false);
        window.focus_window();
    });
}

/// The window with its shell and handlers, ready for the event loop; the
/// timers that drive it live as long as this does.
struct App {
    ui: AppWindow,
    shell: Rc<RefCell<Shell>>,
    _timers: [Timer; 2],
    /// Lets go of the documents when a test's app goes (see [`Release`]).
    #[cfg(test)]
    _release: Release,
}

/// What a test's app gives back when the test is over.
///
/// The window of a test is never closed, so the window and the shell its
/// handlers hold stay in memory until the test program ends, and with them
/// every view of every document. A view draws with a pool of threads of its
/// own; a few hundred tests' worth of them is more threads than a program
/// may have, and the tests that run last then cannot draw. Dropping the
/// documents when the test's `App` goes ends their threads.
#[cfg(test)]
struct Release(Rc<RefCell<Shell>>);

#[cfg(test)]
impl Drop for Release {
    fn drop(&mut self) {
        if let Ok(mut shell) = self.0.try_borrow_mut() {
            shell.contents.clear();
            shell.previews = None;
            shell.preview_builder = None;
        }
    }
}

fn run(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    select_backend()?;
    let command_line: Vec<PathBuf> = options
        .files
        .iter()
        .map(|path| aster_platform::open_requests::absolute(path))
        .collect();
    let App {
        ui, shell, _timers, ..
    } = setup(options)?;
    receive_system_open_requests(&ui, &command_line);
    // The installed fonts are listed on a worker thread.
    slides_chars::start_font_scan(&ui);
    ui.run()?;
    if let Ok(mut shell) = shell.try_borrow_mut() {
        agent::shut_down(&mut shell);
    }
    // Carry out what the record writer still has queued (deleting the records
    // of documents that were saved or discarded) before the process ends.
    if let Ok(mut shell) = shell.try_borrow_mut() {
        drop(shell.writer.take());
        shell.candidates.clear();
        // The same for the recent list and the sidebar state.
        if let Some(store) = shell.store.take() {
            store.finish();
        }
    }
    SHELL.with(|cell| cell.borrow_mut().take());
    Ok(())
}

/// The file the switches are kept in.
fn settings_file() -> Option<PathBuf> {
    // Each test thread has a folder of its own (see `ui_tests::app_opening`),
    // so the switches one test flips do not reach the others.
    #[cfg(test)]
    if let Some(dir) =
        ui_tests::SETTINGS_DIR.with(|dir| dir.borrow().as_ref().map(|d| d.path().to_owned()))
    {
        return Some(dir.join(settings::FILE_NAME));
    }
    aster_platform::paths::data_dir().map(|dir| dir.join(settings::FILE_NAME))
}

/// The switches saved by an earlier run (the defaults when there are none).
fn load_settings() -> Settings {
    settings_file()
        .map(|file| Settings::load(&file))
        .unwrap_or_default()
}

/// The reviewer saved by an earlier run (empty when there is none).
fn load_reviewer() -> review::Reviewer {
    aster_platform::paths::reviewer()
        .map(|file| review::Reviewer::load(&file))
        .unwrap_or_default()
}

/// Make the window and the shell, and connect every handler, on whatever
/// backend is selected: the real one, or the testing one in UI tests.
fn setup(options: Options) -> Result<App, Box<dyn std::error::Error>> {
    // Following the system language is not built yet; without `--lang` the
    // shell starts in Simplified Chinese.
    let language = options.language.unwrap_or(Language::ZhHans);
    host::configure_shell_fonts_for(language.tag());

    let ui = AppWindow::new()?;
    let shell = Rc::new(RefCell::new(Shell::new(options.theme, language)));
    // The reviewer is a few bytes: read here, before anything is edited.
    shell.borrow_mut().reviewer = load_reviewer();
    {
        // The switches too, before the first document is made, which takes
        // the marks setting.
        let mut shell = shell.borrow_mut();
        shell.settings = load_settings();
        shell.show_marks = shell.settings.show_marks;
    }
    // Workbook records are written at most every few seconds; this writes
    // the last change of a burst once it is old enough.
    let record_tick = Timer::default();
    SHELL.with(|cell| *cell.borrow_mut() = Some(shell.clone()));
    {
        let mut shell = shell.borrow_mut();
        slides_clock::start(&ui, &mut shell);
        for kind in options.open {
            shell.open_untitled(kind);
        }
        apply_tokens(&ui, &shell.tokens);
        apply_icons(&ui);
        apply_static_models(&ui);
        apply_language(&ui, shell.language);
        refresh_chrome(&ui, &mut shell);
        // A document asked for on the command line takes the keyboard, the
        // way one made from the start page does.
        if shell.active_surface().is_some() {
            ui.invoke_focus_document();
        }
    }
    if cfg!(target_os = "macos") {
        ui.set_leading_inset(WINDOW_BUTTONS_INSET);
    }
    ui.set_assistant_open(options.assistant);

    // Recovery records: start the writer, then look for what a crash left.
    match aster_platform::paths::recovery_dir() {
        Some(dir) => {
            let root = RecoveryRoot::new(dir);
            let weak = ui.as_weak();
            let writer = RecordWriter::spawn(root.clone(), move |event| {
                if let Event::Failed { key, reason } = event {
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        deliver(
                            ui,
                            Box::new(move |ui, shell| record_failed(ui, shell, key, reason)),
                        );
                    });
                }
            });
            shell.borrow_mut().writer = Some(writer);
            spawn_recovery_scan(&ui, root);
        }
        None => {
            eprintln!("aster-shell: no folder for recovery records; unsaved work is not protected")
        }
    }

    // The recent list and the sidebar's folder: written on a thread of their
    // own, read once at start-up.
    shell.borrow_mut().store = Some(Store::spawn(|file, err| {
        eprintln!("aster-shell: cannot write {}: {err}", file.display());
    }));
    spawn_workspace_load(&ui);

    // Previews are laid out on their own thread.
    {
        let weak = ui.as_weak();
        let worker = PreviewWorker::spawn(move |key, _generation, layout| {
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| finish_preview(ui, shell, key, layout)),
                );
            });
        });
        shell.borrow_mut().previews = Some(worker);
    }
    // And one for first previews on this thread, made where it does not
    // hold up the window: loading the system's font list takes a while.
    {
        let weak = ui.as_weak();
        let style = {
            let shell = shell.borrow();
            content::preview_style(&shell.tokens, shell.language.strings())
        };
        std::thread::spawn(move || {
            let mut builder = PreviewBuilder::new();
            builder.build("# 预热\n\n中文、日本語、English。", 600, 2.0, &style);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |_, shell| shell.preview_builder = Some(builder)),
                );
            });
        });
    }

    // Most handlers below follow the same shape: get the window and the shell,
    // change the shell, then push what changed back into the window.
    macro_rules! handler {
        (|$ui:ident, $shell:ident $(, $arg:ident)*| $body:block) => {{
            let shell = shell.clone();
            let weak = ui.as_weak();
            move |$($arg),*| {
                let (Some($ui), Ok(mut $shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                    return Default::default();
                };
                let $shell = &mut *$shell;
                $body
            }
        }};
    }

    // Input-method events never reach a Slint FocusScope, so take them from winit.
    ui.window().on_winit_window_event({
        let shell = shell.clone();
        let weak = ui.as_weak();
        move |_window, event| {
            match event {
                // Only where a drop would be taken: not over a question.
                winit::event::WindowEvent::HoveredFile(_) => {
                    if let Some(ui) = weak.upgrade() {
                        let asking =
                            ui.get_dialog_kind() != 0 || ui.get_recovery_items().row_count() > 0;
                        ui.set_drop_hover(!asking);
                    }
                    return EventResult::Propagate;
                }
                winit::event::WindowEvent::ModifiersChanged(state) => {
                    sheet_objects_ui::modifiers_changed(state.state().shift_key());
                    return EventResult::Propagate;
                }
                winit::event::WindowEvent::HoveredFileCancelled => {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_drop_hover(false);
                    }
                    return EventResult::Propagate;
                }
                // One event per file. Handled once the shell is free.
                winit::event::WindowEvent::DroppedFile(path) => {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_drop_hover(false);
                        let path = path.clone();
                        deliver(ui, Box::new(move |ui, shell| open_dropped(ui, shell, path)));
                    }
                    return EventResult::Propagate;
                }
                _ => {}
            }
            if let winit::event::WindowEvent::Focused(true) = event {
                if let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) {
                    refresh_workspace(&ui, &mut shell);
                    check_disk(&ui, &mut shell);
                }
                return EventResult::Propagate;
            }
            let winit::event::WindowEvent::Ime(ime) = event else {
                return EventResult::Propagate;
            };
            let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                return EventResult::Propagate;
            };
            let shell = &mut *shell;
            let event = host::ime_event(ime);
            match &event {
                ImeEvent::Enabled => shell.ime = ImeState::Enabled,
                ImeEvent::Disabled => shell.ime = ImeState::Disabled,
                ImeEvent::Preedit { .. } | ImeEvent::Commit(_) => shell.ime = ImeState::Enabled,
            }
            if !ui.get_surface_focused() {
                return EventResult::Propagate;
            }
            if shell
                .active_markdown()
                .is_some_and(|editor| !editor.view_mode.shows_source())
            {
                return EventResult::Propagate;
            }
            let text_changed = match shell.active_content() {
                Some(Content::Doc(tab)) => {
                    if tab.view.ime(event) {
                        writer_ui::after_edit(&ui, shell);
                    }
                    return EventResult::PreventDefault;
                }
                Some(Content::Markdown(editor)) => editor.ime(event),
                Some(Content::Sheet(tab)) => {
                    if tab.view.ime(event) {
                        refresh_viewer(&ui, shell);
                        present(&ui, shell);
                    }
                    return EventResult::PreventDefault;
                }
                Some(Content::Slides(_)) => {
                    slides_ui::ime(&ui, shell, event);
                    return EventResult::PreventDefault;
                }
                _ => return EventResult::Propagate,
            };
            after_edit(&ui, shell, text_changed);
            EventResult::PreventDefault
        }
    });

    ui.on_key_pressed(handler!(|ui, shell, text, shift, primary, alt| {
        let zooms = shell.active_doc().is_some()
            || shell.active_markdown().is_some()
            || shell.active_pdf().is_some()
            || shell.active_sheet().is_some();
        // On a workbook the keys are Excel for Mac's: Cmd+Shift+= inserts
        // cells and Cmd+- (or Cmd+Shift+-) deletes them. Cmd+= and Cmd+0
        // still zoom. What a Mac sends for these differs by keyboard (the
        // key's own character with Shift held, or the shifted one), so both
        // are taken; a plain "+" (the number pad) stays zoom in.
        if primary && shell.active_sheet().is_some() && ui.get_dialog_kind() == 0 {
            let opens = match text.as_str() {
                "+" | "=" if shift => Some(false),
                "-" | "_" => Some(true),
                _ => None,
            };
            if let Some(delete) = opens {
                sheet_clip_ui::open_cells_dialog(&ui, shell, delete);
                return true;
            }
        }
        if zooms && let Some(command) = shell_shortcut(text.as_str(), primary) {
            if shell.run(command) {
                refresh_toolbar(&ui, shell);
                schedule_preview(&ui, shell);
                after_edit(&ui, shell, false);
            }
            return true;
        }
        // Esc in the document closes the find bar, as it does in the bar.
        if text.as_str() == "\u{1b}"
            && let Some(editor) = shell.active_markdown()
            && editor.find.open
        {
            editor.cancel_replace_all();
            editor.close_find();
            after_find(&ui, shell, None);
            return true;
        }
        if let Some(editor) = shell.active_markdown()
            && editor.preview_has_focus()
        {
            let handled = preview_key(editor, text.as_str(), shift, primary);
            if handled {
                present(&ui, shell);
            }
            return handled;
        }
        if shell.active_sheet().is_some() {
            return sheet_key_pressed(&ui, shell, text.as_str(), shift, primary, alt);
        }
        if shell.active_doc().is_some() {
            return writer_ui::key(&ui, shell, text.as_str(), shift, primary, alt);
        }
        if text.as_str() == "\u{1b}"
            && let Some(tab) = shell.active_pdf()
        {
            // Esc closes the find bar, then clears the selection.
            if tab.find.open {
                tab.close_find();
                after_find(&ui, shell, None);
                return true;
            }
            if tab.view.has_selection() {
                tab.view.clear_selection();
                present(&ui, shell);
                return true;
            }
            return false;
        }
        if shell.active_pdf().is_some() {
            let Some(key) = viewer_key(text.as_str()) else {
                return false;
            };
            let scale = f64::from(ui.window().scale_factor());
            let moved = shell
                .active_pdf()
                .is_some_and(|tab| pdf::pdf_key(&mut tab.view, key, shift, scale));
            if moved {
                after_pdf_move(&ui, shell);
            }
            return true;
        }
        if shell.active_slides().is_some() {
            return slides_ui::key(&ui, shell, text.as_str(), shift, primary, alt);
        }
        let Some(action) = host::decode_key(text.as_str(), shift, primary, alt) else {
            return false;
        };
        // With only the preview on screen there is nothing to type into.
        if shell
            .active_markdown()
            .is_some_and(|editor| !editor.view_mode.shows_source())
        {
            return false;
        }
        let text_changed = match shell.active_content() {
            Some(Content::Markdown(editor)) => editor.key(action),
            _ => return false,
        };
        after_edit(&ui, shell, text_changed);
        true
    }));

    ui.on_pointer_down(handler!(|ui, shell, x, y, shift| {
        let language = shell.language.tag();
        let clicks = shell
            .clicks
            .press(f64::from(x), f64::from(y), Instant::now());
        let scale = f64::from(ui.window().scale_factor());
        let (x, y) = (f64::from(x) * scale, f64::from(y) * scale);
        match shell.active_content() {
            Some(Content::Markdown(editor)) => editor.pointer_press(x, y, shift, clicks),
            Some(Content::Sheet(tab)) => {
                tab.cell_press = false;
                if tab.begin_resize(x, y) || tab.begin_fill(x, y) {
                    present(&ui, shell);
                    return;
                }
                if let Some(col) = tab.view.filter_button_hit(x, y) {
                    open_filter_list(&ui, shell, col);
                    return;
                }
                if tab.view.dropdown_button_hit(x, y) {
                    open_dropdown(&ui, shell);
                    return;
                }
                if sheet_objects_ui::pointer_down(&ui, shell, x, y) {
                    return;
                }
                let Some(tab) = shell.active_sheet() else {
                    return;
                };
                // A click elsewhere keeps what was being typed.
                let changes = if tab.view.is_editing() {
                    tab.commit_checked(language)
                } else {
                    Vec::new()
                };
                let Some(tab) = shell.active_sheet() else {
                    return;
                };
                tab.view.press(x, y, shift);
                tab.cell_press = true;
                after_sheet_change(&ui, shell, changes);
                if ui.get_pointer_primary() && !shift {
                    sheet_clip_ui::follow_link_at_pointer(&ui, shell, x, y);
                }
                return;
            }
            Some(Content::Slides(_)) => {
                slides_ui::pointer_down(&ui, shell, x, y, shift, clicks);
                return;
            }
            Some(Content::Doc(_)) => {
                writer_ui::pointer_down(&ui, shell, x, y, shift, clicks);
                return;
            }
            Some(Content::Pdf(tab)) => {
                // A thumbnail goes to its page; on a page the press starts
                // (or, doubled, widens) a text selection.
                if tab.press(x, y, clicks.clamp(1, 3)) {
                    after_pdf_move(&ui, shell);
                }
                return;
            }
            None => return,
        }
        after_edit(&ui, shell, false);
    }));

    ui.on_pointer_drag(handler!(|ui, shell, x, y| {
        let scale = f64::from(ui.window().scale_factor());
        let (x, y) = (f64::from(x) * scale, f64::from(y) * scale);
        match shell.active_content() {
            Some(Content::Markdown(editor)) => editor.pointer_drag(x, y),
            Some(Content::Sheet(tab)) if tab.is_resizing() => {
                if tab.drag_resize(x, y) {
                    present(&ui, shell);
                }
                return;
            }
            Some(Content::Sheet(tab)) if tab.is_filling() => {
                if tab.drag_fill(x, y) {
                    present(&ui, shell);
                }
                return;
            }
            Some(Content::Sheet(tab)) if tab.objects.dragging() => {
                sheet_objects_ui::pointer_drag(&ui, shell, x, y);
                return;
            }
            Some(Content::Sheet(tab)) => {
                if tab.cell_press && !tab.view.is_editing() && tab.view.drag(x, y) {
                    refresh_viewer(&ui, shell);
                    present(&ui, shell);
                }
                return;
            }
            Some(Content::Slides(_)) => {
                slides_ui::pointer_drag(&ui, shell, x, y);
                return;
            }
            Some(Content::Doc(_)) => {
                writer_ui::pointer_drag(&ui, shell, x, y);
                return;
            }
            Some(Content::Pdf(tab)) => {
                if tab.view.drag_text(x, y) {
                    present(&ui, shell);
                }
                return;
            }
            _ => return,
        }
        follow_selection(&ui, shell);
        present(&ui, shell);
    }));

    ui.on_pointer_up(handler!(|ui, shell| {
        if shell.active_slides().is_some() {
            slides_ui::pointer_up(&ui, shell);
            return;
        }
        if shell.active_doc().is_some() {
            writer_ui::pointer_up(&ui, shell);
            return;
        }
        // A drag over cells changed the selection without the status bar
        // knowing: its statistics are worked out once, on release.
        if let Some(tab) = shell.active_sheet()
            && std::mem::take(&mut tab.cell_press)
        {
            refresh_status(&ui, shell);
        }
        if sheet_objects_ui::pointer_up(&ui, shell) {
            return;
        }
        if let Some(tab) = shell.active_sheet()
            && tab.is_filling()
        {
            let changes = tab.end_fill();
            if shell.sync_modified() {
                refresh_tabs(&ui, shell);
            }
            after_sheet_change(&ui, shell, changes);
            return;
        }
        if sheet_clip_ui::pointer_released(&ui, shell) {
            return;
        }
        if let Some(tab) = shell.active_sheet()
            && tab.end_resize()
        {
            after_sheet_change(&ui, shell, Vec::new());
            if shell.sync_modified() {
                refresh_tabs(&ui, shell);
            }
            refresh_toolbar(&ui, shell);
        }
    }));

    ui.on_pointer_hover(handler!(|ui, shell, x, y| {
        let scale = f64::from(ui.window().scale_factor());
        if shell.active_slides().is_some() {
            slides_ui::hover(&ui, shell, f64::from(x) * scale, f64::from(y) * scale);
            return;
        }
        let (x, y) = (f64::from(x) * scale, f64::from(y) * scale);
        if shell.active_doc().is_some() {
            writer_ui::hover(&ui, shell, x, y);
            return;
        }
        if let Some(tab) = shell.active_pdf() {
            // The I-beam over text (4 in the window's cursor numbers).
            let cursor = if tab.view.is_over_text(x, y) { 4 } else { 0 };
            if cursor != ui.get_resize_cursor() {
                ui.set_resize_cursor(cursor);
            }
            return;
        }
        let cursor = shell
            .active_sheet()
            .map_or(0, |tab| match tab.view.resize_hit(x, y) {
                Some(aster_surface::sheet_view::Resize::Column(_)) => 1,
                Some(aster_surface::sheet_view::Resize::Row(_)) => 2,
                None if tab.view.fill_handle_hit(x, y) => 3,
                // The painter shows as the cross hair.
                None if tab.painter.is_some() => 3,
                None => sheet_objects_ui::hover_cursor(tab, x, y),
            });
        if cursor != ui.get_resize_cursor() {
            ui.set_resize_cursor(cursor);
        }
        let over = shell
            .active_sheet()
            .and_then(|tab| match tab.view.hit(x, y) {
                Some(aster_surface::sheet_view::Hit::Cell(at)) => Some(at),
                _ => None,
            });
        if over != shell.hover_cell {
            shell.hover_cell = over;
            show_comment(&ui, shell);
        }
    }));

    ui.on_pointer_double(handler!(|ui, shell, x, y| {
        let scale = f64::from(ui.window().scale_factor());
        let (x, y) = (f64::from(x) * scale, f64::from(y) * scale);
        if sheet_cells_ui::double_click(&ui, shell, x, y) {
            return;
        }
        if let Some(tab) = shell.active_sheet()
            && !tab.view.is_editing()
            && let Some(aster_surface::sheet_view::Hit::Cell(_)) = tab.view.hit(x, y)
        {
            tab.view.begin_edit(EditMode::Edit, None);
            refresh_viewer(&ui, shell);
            present(&ui, shell);
        }
    }));

    ui.on_formula_bar_clicked(handler!(|ui, shell| {
        if let Some(tab) = shell.active_sheet()
            && !tab.view.is_editing()
        {
            tab.view.begin_edit(EditMode::Edit, None);
            refresh_viewer(&ui, shell);
            present(&ui, shell);
        }
    }));

    ui.on_scrolled(handler!(|ui, shell, delta_x, delta, pointer_x| {
        let scale = f64::from(ui.window().scale_factor());
        let (dx, dy) = (-f64::from(delta_x) * scale, -f64::from(delta) * scale);
        if let Some(tab) = shell.active_sheet() {
            if tab.view.scroll_by(dx, dy) {
                present(&ui, shell);
            }
            return;
        }
        if shell.active_doc().is_some() {
            writer_ui::scrolled(&ui, shell, dx, dy);
            return;
        }
        if let Some(tab) = shell.active_pdf() {
            if tab.view.wheel(f64::from(pointer_x) * scale, dx, dy) {
                after_pdf_move(&ui, shell);
            }
            return;
        }
        if let Some(tab) = shell.active_slides() {
            if tab.view.wheel(f64::from(pointer_x) * scale, dy) {
                refresh_viewer(&ui, shell);
                refresh_status(&ui, shell);
                present(&ui, shell);
            }
            return;
        }
        if let Some(surface) = shell.active_surface()
            && surface.scroll_by(-f64::from(delta) * scale)
        {
            present(&ui, shell);
        }
    }));

    ui.on_scroll_to(handler!(|ui, shell, offset| {
        let scale = f64::from(ui.window().scale_factor());
        if let Some(surface) = shell.active_surface() {
            let (current, _) = surface.scroll_range();
            if surface.scroll_by(f64::from(offset) * scale - current) {
                if shell.active_pdf().is_some() {
                    after_pdf_move(&ui, shell);
                } else {
                    present(&ui, shell);
                }
            }
        }
    }));

    ui.on_preview_scroll_to(handler!(|ui, shell, offset| {
        let scale = f64::from(ui.window().scale_factor());
        if let Some(editor) = shell.active_markdown()
            && editor.scroll_preview_to(f64::from(offset) * scale)
        {
            present(&ui, shell);
        }
    }));

    ui.on_preview_scrolled(handler!(|ui, shell, delta| {
        let scale = f64::from(ui.window().scale_factor());
        if let Some(editor) = shell.active_markdown()
            && editor.scroll_preview(-f64::from(delta) * scale)
        {
            present(&ui, shell);
        }
    }));

    ui.on_preview_moved(handler!(|ui, shell, x, y| {
        let scale = f64::from(ui.window().scale_factor());
        let over_link = shell.active_markdown().is_some_and(|editor| {
            editor
                .preview
                .link_at(f64::from(x) * scale, f64::from(y) * scale)
                .is_some()
        });
        if over_link != ui.get_preview_link_hover() {
            ui.set_preview_link_hover(over_link);
        }
    }));

    ui.on_preview_pressed(handler!(|ui, shell, x, y, shift| {
        let clicks = shell
            .clicks
            .press(f64::from(x), f64::from(y), Instant::now());
        let scale = f64::from(ui.window().scale_factor());
        let Some(editor) = shell.active_markdown() else {
            return;
        };
        let (x, y) = (f64::from(x) * scale, f64::from(y) * scale);
        match clicks {
            _ if shift => editor.preview_press(x, y, true),
            2 => editor.preview_select(x, y, false),
            3 => editor.preview_select(x, y, true),
            _ => editor.preview_press(x, y, false),
        }
        present(&ui, shell);
    }));

    ui.on_preview_dragged(handler!(|ui, shell, x, y| {
        let scale = f64::from(ui.window().scale_factor());
        let Some(editor) = shell.active_markdown() else {
            return;
        };
        let (x, y) = (f64::from(x) * scale, f64::from(y) * scale);
        editor.preview_drag(x, y);
        let height = f64::from(editor.preview.size().1);
        // Past the top or the bottom: keep scrolling while the button is
        // held there, as text views do.
        if y < 0.0 || y > height {
            shell.preview_drag_at = Some((x, y));
            if !shell.drag_timer.running() {
                let weak = ui.as_weak();
                shell
                    .drag_timer
                    .start(TimerMode::Repeated, Duration::from_millis(40), move || {
                        if let Some(ui) = weak.upgrade() {
                            deliver(ui, Box::new(drag_scroll_preview));
                        }
                    });
            }
        } else {
            shell.preview_drag_at = None;
            shell.drag_timer.stop();
        }
        present(&ui, shell);
    }));
    ui.on_preview_released(handler!(|_ui, shell| {
        shell.preview_drag_at = None;
        shell.drag_timer.stop();
    }));

    ui.on_preview_clicked(handler!(|ui, shell, x, y| {
        let scale = f64::from(ui.window().scale_factor());
        let Some(editor) = shell.active_markdown() else {
            return;
        };
        // A drag that selected text is not a click on a link.
        if editor
            .preview
            .selection()
            .is_some_and(|selection| !selection.is_empty())
        {
            return;
        }
        let Some(url) = editor
            .preview
            .link_at(f64::from(x) * scale, f64::from(y) * scale)
        else {
            return;
        };
        if url.starts_with('#') {
            if editor.follow_preview_link(&url) {
                present(&ui, shell);
            }
            return;
        }
        // A task box: tick it in the source.
        if let Some(item) = url
            .strip_prefix(aster_surface::preview::TASK_LINK)
            .and_then(|offset| offset.parse::<usize>().ok())
        {
            if editor.toggle_task(item) {
                after_edit(&ui, shell, true);
            }
            return;
        }
        let refused = match aster_platform::links::open(&url) {
            Ok(()) => false,
            Err(aster_platform::links::OpenError::Refused) => true,
            Err(err) => {
                eprintln!("aster-shell: {err}");
                false
            }
        };
        editor.link_refused = refused;
        refresh_status(&ui, shell);
    }));

    ui.on_tab_activate(handler!(|ui, shell, index| {
        shell.activate(usize::try_from(index).unwrap_or(usize::MAX));
        after_tab_change(&ui, shell);
    }));

    ui.on_tab_close(handler!(|ui, shell, index| {
        close_tab(&ui, shell, usize::try_from(index).unwrap_or(usize::MAX));
    }));

    ui.on_new_document(handler!(|ui, shell, kind| {
        if let Some(kind) = usize::try_from(kind).ok().and_then(DocKind::from_index) {
            // A blank PDF makes no sense: ask for a file instead.
            if kind == DocKind::Pdf {
                ask_for_pdf(&ui, shell.language.strings());
                return;
            }
            let id = shell.open_untitled(kind);
            if kind == DocKind::Sheets {
                start_calc(&ui, shell, id);
            }
            after_tab_change(&ui, shell);
        }
    }));

    ui.on_recent_action(handler!(|ui, shell, action, from_sidebar, index| {
        let list = if from_sidebar {
            &shell.sidebar_recent
        } else {
            &shell.start_recent
        };
        let Some(path) = usize::try_from(index)
            .ok()
            .and_then(|i| list.get(i))
            .cloned()
        else {
            return;
        };
        match action {
            0 => open_recent(&ui, shell, path),
            1 => reveal(&ui, path),
            2 => {
                shell.recent.remove(&path);
                shell.save_recent();
                refresh_sidebar(&ui, shell);
            }
            _ => {}
        }
    }));

    ui.on_clear_recent(handler!(|ui, shell| {
        shell.recent.clear();
        shell.save_recent();
        refresh_sidebar(&ui, shell);
    }));

    ui.on_tree_action(handler!(|ui, shell, action, index| {
        // -1: the open folder itself, from the button beside its name.
        let row = if index == -1 {
            shell.tree.as_ref().map(|tree| Row {
                depth: 0,
                name: String::new(),
                path: tree.root().to_owned(),
                kind: RowKind::Folder { expanded: true },
            })
        } else {
            usize::try_from(index)
                .ok()
                .and_then(|i| shell.tree_rows.get(i))
                .cloned()
        };
        let Some(row) = row else {
            return;
        };
        match action {
            0 => open_tree_row(&ui, shell, row),
            1 => reveal(&ui, row.path),
            // Once the menu the command came from has closed: closing it
            // gives the keyboard back to where it was, which would take it
            // from the question this opens.
            _ => {
                let ui = ui.clone_strong();
                Timer::single_shot(Duration::ZERO, move || {
                    deliver(
                        ui,
                        Box::new(move |ui, shell| tree_file_action(ui, shell, action, row)),
                    );
                });
            }
        }
    }));

    ui.on_open_folder({
        let shell = shell.clone();
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                choose_folder(&ui, &shell);
            }
        }
    });

    ui.on_refresh_folder(handler!(|ui, shell| {
        refresh_workspace(&ui, shell);
        check_disk(&ui, shell);
    }));

    ui.on_reveal_current(handler!(|ui, shell| {
        if let Some(path) = shell
            .active_markdown()
            .and_then(|editor| editor.path.clone())
        {
            reveal(&ui, path);
        }
    }));

    ui.on_sidebar_filter_edited(handler!(|ui, shell, text| {
        shell.filter = Filter::new(text.as_str());
        refresh_sidebar(&ui, shell);
    }));

    ui.on_show_start(handler!(|ui, shell| {
        shell.show_start_page();
        after_tab_change(&ui, shell);
    }));

    ui.on_toggle_theme(handler!(|ui, shell| {
        shell.set_theme(shell.tokens.mode.toggled());
        apply_tokens(&ui, &shell.tokens);
        present(&ui, shell);
    }));

    ui.on_sheet_selected(handler!(|ui, shell, index| {
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let visible = tab.view.visible_sheets();
        if let Some(&sheet) = usize::try_from(index).ok().and_then(|i| visible.get(i))
            && tab.view.set_sheet(sheet)
        {
            refresh_viewer(&ui, shell);
            refresh_status(&ui, shell);
            present(&ui, shell);
        }
    }));

    ui.on_set_language(handler!(|ui, shell, index| {
        if let Some(language) = usize::try_from(index).ok().and_then(Language::from_index) {
            // Titles and text of documents that are already open stay as they are.
            shell.language = language;
            shell.apply_marks();
            let mode = shell.tokens.mode;
            shell.set_theme(mode);
            apply_language(&ui, language);
            refresh_chrome(&ui, shell);
            refresh_sidebar(&ui, shell);
            if !shell.candidates.is_empty() {
                refresh_recovery(&ui, shell);
            }
        }
    }));

    ui.on_toolbar_command(handler!(|ui, shell, id| {
        if slides_composing(shell) {
            return;
        }
        if shell.active_doc().is_some() {
            match Command::from_id(id) {
                Some(Command::InsertLink) => return writer_ui::open_link_dialog(&ui, shell),
                Some(Command::InsertImage) => return writer_ui::insert_picture(&ui, shell),
                Some(Command::InsertTable) => return writer_ui::open_table_dialog(&ui, shell),
                Some(Command::InsertComment) => return writer_ui::new_comment(&ui, shell),
                _ => {}
            }
        }
        if shell.active_slides().is_some() {
            match Command::from_id(id) {
                Some(Command::InsertImage) => {
                    slides_ui::insert_picture(&ui, shell);
                    return;
                }
                Some(Command::InsertTable) => {
                    slides_table::open_dialog(&ui, shell);
                    return;
                }
                Some(Command::Present) => {
                    slides_ui::start_show(&ui, shell);
                    return;
                }
                _ => {}
            }
        }
        if Command::from_id(id) == Some(Command::PageNumber) && shell.active_pdf().is_some() {
            ui.invoke_menu_go_to_line();
            return;
        }
        if let Some(command) = Command::from_id(id)
            && shell.run(command)
        {
            if ViewMode::of(command).is_some() {
                if command == Command::ViewPreview {
                    stop_platform_composition(&ui);
                }
                refresh_toolbar(&ui, shell);
                refresh_status(&ui, shell);
                // After `present`, which tells the window the new view: the
                // keyboard goes to the preview when it is alone on screen.
                present(&ui, shell);
                ui.invoke_focus_document();
                return;
            }
            refresh_toolbar(&ui, shell);
            after_edit(&ui, shell, true);
        }
    }));

    // Not through `handler!`: the panel only needs the window, and it must be
    // made right even when the shell was busy.
    ui.on_toolbar_layout({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                refresh_overflow(&ui);
            }
        }
    });

    ui.on_toolbar_option(handler!(|ui, shell, id, index| {
        if slides_composing(shell) {
            return;
        }
        if shell.active_doc().is_some() {
            if let (Some(command), Ok(index)) = (Command::from_id(id), usize::try_from(index)) {
                writer_ui::option(&ui, shell, command, index);
            }
            return;
        }
        if shell.active_slides().is_some() {
            match (Command::from_id(id), usize::try_from(index)) {
                (Some(command), Ok(index)) => slides_ui::option(&ui, shell, command, index),
                // The second row of the text colour list: "More Colours...".
                (Some(Command::TextColor), Err(_)) => slides_text::more_colours(&ui, shell),
                _ => {}
            }
            return;
        }
        // A kind from the chart button's list.
        if Command::from_id(id) == Some(Command::InsertChart) && shell.active_sheet().is_some() {
            sheet_objects_ui::toolbar_chart(&ui, shell, index);
            return;
        }
        // Sort from the toolbar's sort list: A to Z, Z to A.
        if Command::from_id(id) == Some(Command::SortRange) {
            ui.invoke_sheet_sort(index == 1);
            return;
        }
        // A colour from a colour button's palette.
        if let Some(command @ (Command::FillColor | Command::TextColor)) = Command::from_id(id)
            && let Some(color) = usize::try_from(index).ok().and_then(toolbar::palette_color)
        {
            let language = shell.language.tag();
            if let Some(tab) = shell.active_sheet() {
                let mut changes = if tab.view.is_editing() {
                    tab.commit(language)
                } else {
                    Vec::new()
                };
                let edit = if command == Command::FillColor {
                    aster_sheets::StyleEdit::Fill(color)
                } else {
                    aster_sheets::StyleEdit::FontColor(color)
                };
                changes.extend(tab.format(&edit));
                after_sheet_change(&ui, shell, changes);
            }
            return;
        }
        if Command::from_id(id) == Some(Command::NumberFormat)
            && let Ok(index) = usize::try_from(index)
        {
            let language = shell.language.tag();
            if let Some(tab) = shell.active_sheet() {
                let mut changes = if tab.view.is_editing() {
                    tab.commit(language)
                } else {
                    Vec::new()
                };
                changes.extend(tab.format(&office::number_format(index, language)));
                after_sheet_change(&ui, shell, changes);
            }
            return;
        }
        if Command::from_id(id) == Some(Command::Heading)
            && let Ok(level) = u8::try_from(index)
        {
            apply_format(&ui, shell, Format::Heading(level));
        }
    }));

    agent::Assistant::start(&ui, &mut shell.borrow_mut());
    inline_ai_ui::connect_callbacks(&ui, &shell);
    agent::connect_panel(&ui, &shell);
    ui.on_link_bookmark_chosen(handler!(|ui, shell, index| {
        writer_nav::link_bookmark_chosen(&ui, shell, index);
    }));
    ui.on_link_accept(handler!(|ui, shell| {
        if writer_ui::accept_link(&ui, shell) {
            return;
        }
        accept_link(&ui, shell);
    }));
    ui.on_table_accept(handler!(|ui, shell| {
        if slides_table::accept(&ui, shell) {
            return;
        }
        writer_ui::accept_table(&ui, shell);
    }));
    ui.on_file_export_pictures(handler!(|ui, shell| {
        if slides_composing(shell) {
            return;
        }
        slides_export::open(&ui, shell, true);
    }));
    ui.on_export_accept(handler!(|ui, shell| {
        slides_export::accept(&ui, shell);
    }));
    ui.on_file_export_csv({
        let shell = shell.clone();
        let weak = ui.as_weak();
        move |kind| {
            if let Some(ui) = weak.upgrade() {
                sheet_files::export_text(&ui, &shell, kind);
            }
        }
    });
    ui.on_file_save_as_workbook(handler!(|ui, shell| {
        let Some(id) = shell.tabs.active_id() else {
            return;
        };
        sheet_files::save_as_workbook(&ui, shell, id, AfterSave::Nothing);
    }));
    ui.on_menu_csv_import(handler!(|ui, shell| {
        sheet_files::open_import(&ui, shell);
    }));
    ui.on_csv_import_changed(handler!(|ui, shell| {
        sheet_files::import_changed(&ui, shell);
    }));
    ui.on_csv_import_accept(handler!(|ui, shell| {
        sheet_files::accept_import(&ui, shell);
    }));
    ui.on_csv_import_cancel(handler!(|ui, shell| {
        sheet_files::cancel_import(&ui, shell);
    }));
    ui.on_sheet_pdf_accept(handler!(|ui, shell| {
        sheet_pdf_ui::accept(&ui, shell);
    }));
    ui.on_sheet_pdf_cancel(handler!(|ui, shell| {
        sheet_pdf_ui::cancel(&ui, shell);
    }));
    ui.on_export_cancel(handler!(|ui, shell| {
        slides_export::cancel(&ui, shell);
    }));
    ui.on_table_cancel(handler!(|ui, shell| {
        slides_table::cancel(&ui, shell);
    }));
    ui.on_split_accept(handler!(|ui, shell| {
        writer_ui::accept_split(&ui, shell);
    }));
    ui.on_split_cancel(handler!(|ui, shell| {
        ui.set_split_open(false);
        shell.doc_split_for = None;
        ui.invoke_focus_document();
    }));
    // Not through `handler!`: the marks are made right even when the command
    // was skipped because the shell was busy.
    ui.on_menu_marks({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                writer_ui::sync_menu_marks(&ui, true);
            }
        }
    });
    ui.on_comments_close({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                writer_ui::close_comments(&ui);
            }
        }
    });
    ui.on_review(handler!(|ui, shell, code| {
        writer_ui::review(&ui, shell, code);
    }));
    ui.on_comment_clicked(handler!(|ui, shell, index| {
        writer_ui::comment_clicked(&ui, shell, index);
    }));
    ui.on_comment_edit(handler!(|ui, shell, index| {
        writer_ui::comment_edit(&ui, shell, index);
    }));
    ui.on_comment_delete(handler!(|ui, shell, index| {
        writer_ui::comment_delete(&ui, shell, index);
    }));
    ui.on_comment_reply(handler!(|ui, shell, index| {
        writer_ui::comment_reply(&ui, shell, index);
    }));
    ui.on_comment_resolve(handler!(|ui, shell, index| {
        writer_ui::comment_resolve(&ui, shell, index);
    }));
    ui.on_comment_new(handler!(|ui, shell| {
        writer_ui::new_comment(&ui, shell);
    }));
    ui.on_reviewer_accept(handler!(|ui, shell| {
        writer_ui::accept_reviewer(&ui, shell);
    }));
    ui.on_reviewer_cancel(handler!(|ui, _shell| {
        ui.set_reviewer_open(false);
        ui.invoke_focus_document();
    }));
    ui.on_para_accept(handler!(|ui, shell| {
        writer_dialogs::accept_paragraph(&ui, shell);
    }));
    ui.on_para_line_picked(handler!(|ui, shell, old, new| {
        writer_dialogs::paragraph_line_picked(&ui, shell, old, new);
    }));
    ui.on_para_cancel(handler!(|ui, shell| {
        writer_dialogs::cancel_paragraph(&ui, shell);
    }));
    ui.on_font_accept(handler!(|ui, shell| {
        writer_dialogs::accept_font(&ui, shell);
    }));
    ui.on_font_cancel(handler!(|ui, shell| {
        writer_dialogs::cancel_font(&ui, shell);
    }));
    ui.on_bs_accept(handler!(|ui, shell| {
        writer_dialogs::accept_borders(&ui, shell);
    }));
    ui.on_bs_cancel(handler!(|ui, shell| {
        writer_dialogs::cancel_borders(&ui, shell);
    }));
    ui.on_bs_scope_chosen(handler!(|ui, shell, index| {
        writer_dialogs::borders_scope_chosen(&ui, shell, index);
    }));
    ui.on_bs_swatch(handler!(|ui, shell, target, index| {
        writer_dialogs::borders_swatch(&ui, shell, target, index);
    }));
    ui.on_pb_accept(handler!(|ui, shell| {
        writer_borders::accept(&ui, shell);
    }));
    ui.on_pb_cancel(handler!(|ui, shell| {
        writer_borders::cancel(&ui, shell);
    }));
    ui.on_pb_preset_chosen(handler!(|ui, shell, index| {
        writer_borders::preset_chosen(&ui, shell, index);
    }));
    ui.on_pb_side_edited(handler!(|ui, shell| {
        writer_borders::side_edited(&ui, shell);
    }));
    ui.on_pb_swatch(handler!(|ui, shell, target, index| {
        writer_borders::swatch(&ui, shell, target, index);
    }));
    ui.on_crop_accept(handler!(|ui, shell| {
        writer_dialogs::accept_crop(&ui, shell);
    }));
    ui.on_crop_cancel(handler!(|ui, shell| {
        writer_dialogs::cancel_crop(&ui, shell);
    }));
    ui.on_sz_accept(handler!(|ui, shell| {
        writer_dialogs::accept_sizes(&ui, shell);
    }));
    ui.on_sz_cancel(handler!(|ui, shell| {
        writer_dialogs::cancel_sizes(&ui, shell);
    }));
    ui.on_sz_scope_chosen(handler!(|ui, shell, index| {
        writer_dialogs::sizes_scope_chosen(&ui, shell, index);
    }));
    ui.on_file_page_setup(handler!(|ui, shell| {
        writer_ui::open_page_dialog(&ui, shell);
    }));
    ui.on_page_scope_chosen(handler!(|ui, shell, index| {
        writer_ui::page_scope_chosen(&ui, shell, index);
    }));
    ui.on_page_paper_chosen(handler!(|ui, shell, index| {
        writer_ui::page_paper_chosen(&ui, shell, index);
    }));
    ui.on_page_orientation_chosen(handler!(|ui, shell, landscape| {
        writer_ui::page_orientation_chosen(&ui, shell, landscape);
    }));
    ui.on_page_size_edited(handler!(|ui, shell| {
        writer_ui::page_size_edited(&ui, shell);
    }));
    ui.on_page_accept(handler!(|ui, shell| {
        writer_ui::accept_page(&ui, shell);
    }));
    ui.on_page_cancel(handler!(|ui, shell| {
        ui.set_page_open(false);
        shell.doc_page = None;
        ui.invoke_focus_document();
    }));
    ui.on_pn_format_chosen(handler!(|ui, shell, index| {
        writer_marginal::number_format_chosen(&ui, shell, index);
    }));
    ui.on_pn_mode_chosen(handler!(|ui, shell, index| {
        writer_marginal::number_mode_chosen(&ui, shell, index);
    }));
    ui.on_pn_accept(handler!(|ui, shell| {
        writer_marginal::accept_number(&ui, shell);
    }));
    ui.on_pn_cancel(handler!(|ui, shell| {
        writer_marginal::cancel_number(&ui, shell);
    }));
    ui.on_toc_accept(handler!(|ui, shell| {
        writer_nav::accept_toc(&ui, shell);
    }));
    ui.on_toc_cancel(handler!(|ui, shell| {
        writer_nav::cancel_toc(&ui, shell);
    }));
    ui.on_bm_row_chosen(handler!(|ui, shell, index| {
        writer_nav::bookmark_row_chosen(&ui, shell, index);
    }));
    ui.on_bm_hidden_edited(handler!(|ui, shell| {
        writer_nav::bookmark_hidden_edited(&ui, shell);
    }));
    ui.on_bm_add(handler!(|ui, shell| {
        writer_nav::add_bookmark(&ui, shell);
    }));
    ui.on_bm_remove(handler!(|ui, shell| {
        writer_nav::remove_bookmark(&ui, shell);
    }));
    ui.on_bm_go(handler!(|ui, shell| {
        writer_nav::go_to_bookmark(&ui, shell);
    }));
    ui.on_bm_close(handler!(|ui, shell| {
        writer_nav::close_bookmarks(&ui, shell);
    }));
    ui.on_sty_row_chosen(handler!(|ui, shell, index| {
        writer_styles::style_row_chosen(&ui, shell, index);
    }));
    ui.on_sty_kind_chosen(handler!(|ui, shell, kind| {
        writer_styles::style_kind_chosen(&ui, shell, kind);
    }));
    ui.on_sty_based_toggle(handler!(|ui, _shell| {
        writer_styles::style_based_toggle(&ui);
    }));
    ui.on_sty_based_chosen(handler!(|ui, shell, index| {
        writer_styles::style_based_chosen(&ui, shell, index);
    }));
    ui.on_ll_row_chosen(handler!(|ui, shell, index| {
        writer_lists::level_row_chosen(&ui, shell, index);
    }));
    ui.on_ll_format_toggle(handler!(|ui, _shell| {
        writer_lists::level_format_toggle(&ui);
    }));
    ui.on_ll_format_chosen(handler!(|ui, shell, index| {
        writer_lists::level_format_chosen(&ui, shell, index);
    }));
    ui.on_ll_apply(handler!(|ui, shell| {
        writer_lists::level_apply(&ui, shell);
    }));
    ui.on_ll_ok(handler!(|ui, shell| {
        writer_lists::level_ok(&ui, shell);
    }));
    ui.on_ll_close(handler!(|ui, shell| {
        writer_lists::level_close(&ui, shell);
    }));
    ui.on_sty_line_picked(handler!(|ui, shell, old, new| {
        writer_styles::style_line_picked(&ui, shell, old, new);
    }));
    ui.on_sty_pick_next(handler!(|ui, shell| {
        writer_styles::style_pick_next(&ui, shell);
    }));
    ui.on_sty_apply(handler!(|ui, shell| {
        writer_styles::style_apply(&ui, shell);
    }));
    ui.on_sty_new(handler!(|ui, shell| {
        writer_styles::style_new(&ui, shell);
    }));
    ui.on_sty_update(handler!(|ui, shell| {
        writer_styles::style_update(&ui, shell);
    }));
    ui.on_sty_create(handler!(|ui, shell| {
        writer_styles::style_create(&ui, shell);
    }));
    ui.on_sty_back(handler!(|ui, shell| {
        writer_styles::style_back(&ui, shell);
    }));
    ui.on_sty_close(handler!(|ui, shell| {
        writer_styles::style_close(&ui, shell);
    }));
    ui.on_sty_name_edited(handler!(|ui, _shell| {
        ui.set_sty_name_problem(SharedString::new());
    }));
    ui.on_sty_ok(handler!(|ui, shell| {
        writer_styles::style_ok(&ui, shell);
    }));
    ui.on_tstop_row_chosen(handler!(|ui, shell, index| {
        writer_styles::tab_row_chosen(&ui, shell, index);
    }));
    ui.on_tstop_add(handler!(|ui, shell| {
        writer_styles::tab_add(&ui, shell);
    }));
    ui.on_tstop_remove(handler!(|ui, shell| {
        writer_styles::tab_remove(&ui, shell);
    }));
    ui.on_tstop_clear(handler!(|ui, shell| {
        writer_styles::tab_clear(&ui, shell);
    }));
    ui.on_tstop_accept(handler!(|ui, shell| {
        writer_styles::tab_accept(&ui, shell);
    }));
    ui.on_tstop_cancel(handler!(|ui, shell| {
        writer_styles::tab_cancel(&ui, shell);
    }));
    ui.on_encoding_accept(handler!(|ui, shell| {
        accept_encoding(&ui, shell);
    }));
    ui.on_encoding_cancel(handler!(|ui, shell| {
        shell.encoding_for = None;
        ui.set_encoding_open(false);
        if shell.active_surface().is_some() {
            ui.invoke_focus_document();
        }
    }));
    ui.on_menu_reopen_encoding(handler!(|ui, shell| {
        let Some(id) = shell.tabs.active_id() else {
            return;
        };
        let Some(path) = shell.markdown(id).and_then(|editor| editor.path.clone()) else {
            return;
        };
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let readings = files::readings_of(&path);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| {
                        let strings = shell.language.strings();
                        let name = files::display_name(&path);
                        match readings {
                            Ok(readings) if !readings.is_empty() => show_encoding_dialog(
                                ui,
                                shell,
                                EncodingFor::Reopen(id, path),
                                readings,
                                strings.encoding_reopen_title.to_owned(),
                                i18n::fill(strings.encoding_reopen_body, "name", &name),
                            ),
                            Ok(_) => {
                                let title = i18n::fill(strings.open_failed, "name", &name);
                                show_dialog(ui, shell, 2, title, strings.not_utf8.to_owned());
                            }
                            Err(err) => {
                                let title = i18n::fill(strings.open_failed, "name", &name);
                                show_dialog(ui, shell, 2, title, err.to_string());
                            }
                        }
                    }),
                );
            });
        });
    }));
    ui.on_menu_convert_utf8(handler!(|ui, shell| {
        if let Some(editor) = shell.active_markdown() {
            editor.set_format(TextFormat {
                encoding: Encoding::Utf8,
                bom: false,
                ..editor.format
            });
        }
        after_edit(&ui, shell, true);
    }));
    ui.on_menu_line_endings(handler!(|ui, shell, crlf| {
        if let Some(editor) = shell.active_markdown() {
            let line_ending = if crlf {
                aster_markdown::LineEnding::CrLf
            } else {
                aster_markdown::LineEnding::Lf
            };
            editor.set_format(TextFormat {
                line_ending,
                mixed_line_endings: false,
                ..editor.format
            });
        }
        after_edit(&ui, shell, true);
    }));
    ui.on_menu_go_to_line(handler!(|ui, shell| {
        let Some(id) = shell.tabs.active_id() else {
            return;
        };
        if let Some(tab) = shell.active_pdf() {
            let count = tab.view.count();
            let current = tab.view.current() + 1;
            let strings = shell.language.strings();
            show_prompt(
                &ui,
                shell,
                Prompt::GoToPage(id),
                strings.pdf_goto_title.to_owned(),
                i18n::fill(strings.pdf_goto_label, "count", &group_digits(count)),
                current.to_string(),
            );
            return;
        }
        let Some(editor) = shell.markdown(id) else {
            return;
        };
        if !editor.view_mode.shows_source() {
            editor.set_view_mode(ViewMode::Split);
        }
        let count = editor.line_count();
        let strings = shell.language.strings();
        show_prompt(
            &ui,
            shell,
            Prompt::GoTo(id),
            strings.goto_title.to_owned(),
            i18n::fill(strings.goto_label, "count", &group_digits(count)),
            String::new(),
        );
        refresh_toolbar(&ui, shell);
    }));
    ui.on_prompt_accept(handler!(|ui, shell| {
        match shell.prompt.clone() {
            Some(Prompt::GoTo(id)) => {
                let strings = shell.language.strings();
                let Some(editor) = shell.markdown(id) else {
                    hide_prompt(&ui, shell);
                    return;
                };
                let count = editor.line_count();
                match content::parse_line_target(&ui.get_prompt_text(), count) {
                    Some((line, column)) => {
                        editor.go_to_line(line, column);
                        hide_prompt(&ui, shell);
                        after_edit(&ui, shell, false);
                    }
                    None => ui.set_prompt_problem(
                        i18n::fill(strings.goto_invalid, "count", &group_digits(count)).into(),
                    ),
                }
            }
            Some(Prompt::Rename(from)) => rename_entry(&ui, shell, from),
            Some(Prompt::PdfPassword(path)) => {
                let password = ui.get_prompt_text().to_string();
                hide_prompt(&ui, shell);
                shell.opening.push(path.clone());
                refresh_status(&ui, shell);
                start_pdf(&ui, shell, path, password);
            }
            Some(Prompt::GoToPage(id)) => {
                let strings = shell.language.strings();
                let Some(Content::Pdf(tab)) = shell.contents.get_mut(&id) else {
                    hide_prompt(&ui, shell);
                    return;
                };
                let count = tab.view.count();
                match pdf::parse_page(&ui.get_prompt_text(), count) {
                    Some(page) => {
                        tab.view.go_to(page);
                        hide_prompt(&ui, shell);
                        refresh_toolbar(&ui, shell);
                        refresh_status(&ui, shell);
                        present(&ui, shell);
                    }
                    None => ui.set_prompt_problem(
                        i18n::fill(strings.pdf_goto_invalid, "count", &group_digits(count)).into(),
                    ),
                }
            }
            Some(Prompt::RenameSheet(id, index)) => {
                let strings = shell.language.strings();
                let typed = ui.get_prompt_text().trim().to_owned();
                let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
                    hide_prompt(&ui, shell);
                    return;
                };
                match tab.rename_sheet(index, &typed) {
                    Ok(()) => {
                        hide_prompt(&ui, shell);
                        if shell.sync_modified() {
                            refresh_tabs(&ui, shell);
                        }
                        after_sheet_change(&ui, shell, Vec::new());
                    }
                    Err(problem) => {
                        ui.set_prompt_problem(sheet_name_problem(strings, &problem).into());
                    }
                }
            }
            Some(Prompt::CellSize(id, kind)) => sheet_cells_ui::accept_size(&ui, shell, id, kind),
            Some(Prompt::DocNumber(id)) => writer_styles::accept_number(&ui, shell, id),
            Some(Prompt::DocReply(id, comment)) => {
                let typed = ui.get_prompt_text().to_string();
                hide_prompt(&ui, shell);
                writer_ui::accept_reply(&ui, shell, id, comment, &typed);
            }
            Some(Prompt::DocComment(id, comment)) => {
                let typed = ui.get_prompt_text().to_string();
                hide_prompt(&ui, shell);
                writer_ui::accept_comment(&ui, shell, id, comment, &typed);
            }
            Some(Prompt::Comment(id)) => {
                let typed = ui.get_prompt_text().to_string();
                hide_prompt(&ui, shell);
                let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
                    return;
                };
                if let Err(refusal) = tab.set_comment(Some(&typed)) {
                    tab.refusal = Some(refusal);
                }
                if shell.sync_modified() {
                    refresh_tabs(&ui, shell);
                }
                after_sheet_change(&ui, shell, Vec::new());
            }
            Some(Prompt::Chart(id, what)) => sheet_objects_ui::accept(&ui, shell, id, what),
            None => hide_prompt(&ui, shell),
        }
    }));
    ui.on_prompt_cancel(handler!(|ui, shell| {
        hide_prompt(&ui, shell);
    }));
    ui.on_link_cancel(handler!(|ui, shell| {
        ui.set_link_open(false);
        shell.link_edit = None;
        shell.doc_link_for = None;
        ui.invoke_focus_document();
    }));
    ui.on_outline_toggled(handler!(|ui, shell, index| {
        if let Some(tab) = shell.active_pdf()
            && let Ok(row) = usize::try_from(index)
            && tab
                .outline
                .as_mut()
                .is_some_and(|outline| outline.toggle_row(row))
        {
            refresh_pdf_outline(&ui, shell);
        }
    }));
    ui.on_outline_clicked(handler!(|ui, shell, index| {
        if shell.active_doc().is_some() {
            writer_ui::outline_clicked(&ui, shell, index);
            return;
        }
        if let Some(tab) = shell.active_pdf() {
            // Items that go nowhere do nothing.
            if let Ok(row) = usize::try_from(index)
                && tab.go_to_row(row)
            {
                // The rows shown stay the rows the click was counted in.
                refresh_pdf_outline(&ui, shell);
                after_pdf_move(&ui, shell);
            }
            return;
        }
        let Some(offset) = usize::try_from(index)
            .ok()
            .and_then(|index| shell.outline.get(index))
            .map(|heading| heading.offset)
        else {
            return;
        };
        if let Some(editor) = shell.active_markdown() {
            editor.place_caret(offset);
            editor.scroll_caret_to_top();
        }
        after_edit(&ui, shell, false);
        present(&ui, shell);
    }));
    ui.on_ai_send(handler!(|ui, shell, text| {
        agent::send(&ui, shell, text.as_str());
    }));
    ui.on_ai_quick(handler!(|ui, shell, action| {
        agent::quick(&ui, shell, action);
    }));
    ui.on_ai_stop(handler!(|ui, shell| {
        agent::stop(&ui, shell);
    }));
    ui.on_mcp_disconnect_client(handler!(|ui, shell, index| {
        agent::disconnect_client(&ui, shell, index);
    }));
    ui.on_ai_switch_chat(handler!(|ui, shell, index| {
        agent::switch_chat(&ui, shell, index);
    }));
    ui.on_ai_reply_action(handler!(|ui, shell, row, action| {
        agent::reply_action(&ui, shell, row, action);
    }));
    ui.on_ai_new_chat(handler!(|ui, shell| {
        agent::new_chat(&ui, shell);
    }));
    ui.on_ai_set_access(handler!(|ui, shell, level| {
        agent::set_document_access(&ui, shell, level);
    }));
    ui.on_ai_answer(handler!(|ui, shell, id, choice| {
        agent::answer(&ui, shell, id, choice);
    }));
    ui.on_ai_add_provider(handler!(|ui, shell, kind| {
        agent::add_provider(&ui, shell, kind);
    }));
    ui.on_ai_remove_provider(handler!(|ui, shell| {
        agent::remove_provider(&ui, shell);
    }));
    ui.on_ai_set_protocol(handler!(|ui, shell, protocol| {
        agent::set_protocol(&ui, shell, protocol);
    }));
    ui.on_ai_set_context(handler!(|ui, shell, choice| {
        agent::set_context(&ui, shell, choice);
    }));
    ui.on_ai_set_thinking(handler!(|ui, shell, choice| {
        agent::set_thinking(&ui, shell, choice);
    }));
    ui.on_ai_test_connection(handler!(|ui, shell| {
        agent::test_connection(&ui, shell);
    }));
    ui.on_ai_set_provider(handler!(|ui, shell, index| {
        agent::set_provider(&ui, shell, index);
    }));
    ui.on_ai_set_base_url(handler!(|ui, shell, url| {
        agent::set_base_url(&ui, shell, url.as_str());
    }));
    ui.on_ai_set_model(handler!(|ui, shell, model| {
        agent::set_model(&ui, shell, model.as_str());
    }));
    ui.on_ai_save_key(handler!(|ui, shell, key| {
        agent::save_key(&ui, shell, key.as_str());
    }));
    ui.on_ai_delete_key(handler!(|ui, shell| {
        agent::delete_key(&ui, shell);
    }));
    ui.on_ai_set_redact(handler!(|ui, shell, on| {
        agent::set_redact(&ui, shell, on);
    }));
    ui.on_ai_set_untitled_level(handler!(|ui, shell, level| {
        agent::set_untitled_access(&ui, shell, level);
    }));
    ui.on_ai_set_folder_level(handler!(|ui, shell, level| {
        agent::set_folder_access(&ui, shell, level);
    }));
    ui.on_ai_set_allow_insecure(handler!(|ui, shell, on| {
        agent::set_allow_insecure(&ui, shell, on);
    }));
    ui.on_ai_pick_model(handler!(|ui, shell, id| {
        agent::set_model(&ui, shell, id.as_str());
    }));
    ui.on_ai_refresh_models(handler!(|ui, shell| {
        agent::list_models(&ui, shell);
    }));
    ui.on_mcp_set_enabled(handler!(|ui, shell, on| {
        agent::set_mcp(&ui, shell, on);
    }));

    ui.on_format(handler!(|ui, shell, code| {
        if slides_composing(shell) {
            return;
        }
        slides_dialogs::close_all(&ui, shell);
        if shell.active_doc().is_some() {
            writer_ui::format(&ui, shell, code);
            return;
        }
        if shell.active_slides().is_some() {
            // Format -> Link is the presentation's own dialog.
            if code == 8 {
                slides_links::open_dialog(&ui, shell);
                return;
            }
            slides_shapes::format(&ui, shell, code);
            return;
        }
        if let Some(format) = format_of_menu(code) {
            apply_format(&ui, shell, format);
        }
    }));
    // The same menu items on a workbook: bold, italic, underline and
    // strikethrough of the selected cells, as the toolbar does.
    ui.on_colour_edited({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                colour_dialog::edited(&ui);
            }
        }
    });
    ui.on_colour_picked({
        let weak = ui.as_weak();
        move |index| {
            if let Some(ui) = weak.upgrade() {
                colour_dialog::picked(&ui, index);
            }
        }
    });
    ui.on_colour_accept(handler!(|ui, shell| {
        colour_dialog::accept(&ui, shell);
    }));
    ui.on_colour_cancel(handler!(|ui, shell| {
        colour_dialog::cancel(&ui, shell);
    }));
    ui.on_spc_accept(handler!(|ui, shell| {
        slides_text::accept_spacing(&ui, shell);
    }));
    ui.on_spc_cancel(handler!(|ui, shell| {
        slides_text::cancel_spacing(&ui, shell);
    }));
    slides_form::wire(&ui, &shell);
    sheet_data::wire(&ui, &shell);
    ui.on_slide_command(handler!(|ui, shell, item| {
        if slides_composing(shell) {
            return;
        }
        slides_dialogs::close_all(&ui, shell);
        slides_ui::menu(&ui, shell, item);
    }));
    ui.on_slide_gallery(handler!(|ui, shell, family, index| {
        if slides_composing(shell) {
            return;
        }
        slides_dialogs::close_all(&ui, shell);
        slides_insert::insert(&ui, shell, family, index);
    }));
    ui.on_grad_accept(handler!(|ui, shell| {
        slides_fill::accept_gradient(&ui, shell);
    }));
    ui.on_grad_cancel(handler!(|ui, shell| {
        slides_fill::cancel_gradient(&ui, shell);
    }));
    ui.on_grad_edited(handler!(|ui, shell, row, field, text| {
        slides_fill::gradient_edited(&ui, shell, row, field, text.as_str());
    }));
    ui.on_grad_angle_edited(handler!(|ui, shell| {
        slides_fill::gradient_angle_edited(&ui, shell);
    }));
    ui.on_grad_focus(handler!(|_ui, shell, row| {
        slides_fill::gradient_focus(shell, row);
    }));
    ui.on_grad_add(handler!(|ui, shell| {
        slides_fill::gradient_button(&ui, shell, slides_fill::GradientButton::Add);
    }));
    ui.on_grad_remove(handler!(|ui, shell, row| {
        slides_fill::gradient_button(&ui, shell, slides_fill::GradientButton::Remove(row));
    }));
    ui.on_grad_direction(handler!(|ui, shell, index| {
        slides_fill::gradient_button(&ui, shell, slides_fill::GradientButton::Direction(index));
    }));
    ui.on_grad_pick(handler!(|ui, shell, index| {
        slides_fill::gradient_button(&ui, shell, slides_fill::GradientButton::Pick(index));
    }));
    ui.on_alp_accept(handler!(|ui, shell| {
        slides_fill::accept_alpha(&ui, shell);
    }));
    ui.on_alp_cancel(handler!(|ui, shell| {
        slides_fill::cancel_alpha(&ui, shell);
    }));
    ui.on_slide_reshape(handler!(|ui, shell, family, index| {
        if slides_composing(shell) {
            return;
        }
        slides_dialogs::close_all(&ui, shell);
        slides_reshape::reshape(&ui, shell, family, index);
    }));
    ui.on_pic_accept(handler!(|ui, shell| {
        slides_picture::accept_look(&ui, shell);
    }));
    ui.on_pic_cancel(handler!(|ui, shell| {
        slides_picture::cancel_look(&ui, shell);
    }));
    ui.on_adj_accept(handler!(|ui, shell| {
        slides_insert::accept_adjust(&ui, shell);
    }));
    ui.on_adj_cancel(handler!(|ui, shell| {
        slides_insert::cancel_adjust(&ui, shell);
    }));
    ui.on_adj_edited(handler!(|ui, shell, row, text| {
        slides_insert::adjust_edited(&ui, shell, row, text.as_str());
    }));
    ui.on_adj_reset(handler!(|ui, shell, row| {
        slides_insert::adjust_reset(&ui, shell, row);
    }));
    ui.on_notes_edited(handler!(|ui, shell, text| {
        slides_ui::notes_edited(&ui, shell, text.as_str());
    }));
    ui.on_show_key(handler!(|ui, shell, text, shift| {
        slides_show::key(&ui, shell, text.as_str(), shift);
    }));
    ui.on_show_click(handler!(|ui, shell, x, y| {
        slides_show::click(&ui, shell, x, y);
    }));
    ui.on_show_hover(handler!(|ui, shell, x, y| {
        slides_context::show_hover(&ui, shell, x, y);
    }));
    ui.on_context_requested(handler!(|ui, shell, x, y| {
        if shell.active_slides().is_some() {
            slides_context::requested(&ui, shell, x, y);
        } else if sheet_objects_ui::requested(&ui, shell, x, y) {
            // The menu of the picture or chart under the pointer.
        } else if shell.active_sheet().is_some() {
            sheet_cells_ui::context_requested(&ui, shell, x, y);
        } else {
            inline_ai_ui::requested(&ui, shell, x, y);
        }
    }));
    slides_deck::connect(&ui, &shell);
    slides_fill::connect(&ui, &shell);
    sheet_cells_ui::connect(&ui, &shell);
    sheet_objects_ui::connect(&ui, &shell);
    slides_presenter::connect(&ui, &shell);
    slides_anim::connect(&ui, &shell);
    activity_ui::connect(&ui, &shell);
    sheet_clip_ui::connect(&ui, &shell);
    ui.on_sheet_format(handler!(|ui, shell, code| {
        if slides_composing(shell) {
            return;
        }
        slides_dialogs::close_all(&ui, shell);
        if shell.active_doc().is_some() {
            writer_ui::format_menu(&ui, shell, code);
            return;
        }
        if shell.active_slides().is_some() {
            slides_ui::format_menu(&ui, shell, code);
            return;
        }
        let command = match code {
            0 => Command::Bold,
            1 => Command::Italic,
            2 => Command::Underline,
            _ => Command::Strikethrough,
        };
        if shell.run(command) {
            refresh_toolbar(&ui, shell);
            after_edit(&ui, shell, true);
        }
    }));

    for (command, register) in [
        (
            Command::ZoomOut,
            AppWindow::on_zoom_out as fn(&AppWindow, Box<dyn FnMut()>),
        ),
        (Command::ZoomReset, AppWindow::on_zoom_reset),
        (Command::ZoomIn, AppWindow::on_zoom_in),
        (Command::Undo, AppWindow::on_edit_undo),
        (Command::Redo, AppWindow::on_edit_redo),
    ] {
        register(
            &ui,
            Box::new(handler!(|ui, shell| {
                // Undo and redo change the document: not behind a dialog.
                if matches!(command, Command::Undo | Command::Redo) {
                    if slides_composing(shell) {
                        return;
                    }
                    slides_dialogs::close_all(&ui, shell);
                    // A number box of the animation pane shows the
                    // effect's value again, not what was typed.
                    slides_anim::show_fields_again(shell);
                }
                if shell.run(command) {
                    refresh_toolbar(&ui, shell);
                    after_edit(&ui, shell, true);
                    writer_ui::count_now(&ui, shell);
                }
            })),
        );
    }

    // --- Files ---

    ui.on_file_new(handler!(|ui, shell| {
        shell.open_untitled(DocKind::Markdown);
        after_tab_change(&ui, shell);
    }));

    ui.on_file_open({
        let shell = shell.clone();
        let weak = ui.as_weak();
        move || {
            // The shell is not borrowed while the system dialog is open.
            let Ok((strings, language)) = shell
                .try_borrow()
                .map(|shell| (shell.language.strings(), shell.language))
            else {
                return;
            };
            pick_and_open(
                weak.clone(),
                strings,
                open_file_types(strings, language).to_vec(),
            );
        }
    });

    for (ask, register) in [
        (
            false,
            AppWindow::on_file_save as fn(&AppWindow, Box<dyn FnMut()>),
        ),
        (true, AppWindow::on_file_save_as),
    ] {
        let shell = shell.clone();
        let weak = ui.as_weak();
        register(
            &ui,
            Box::new(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let Ok(id) = shell.try_borrow().map(|shell| shell.tabs.active_id()) else {
                    return;
                };
                if let Some(id) = id {
                    save_document(&ui, &shell, id, ask, AfterSave::Nothing);
                }
            }),
        );
    }

    {
        let shell = shell.clone();
        let weak = ui.as_weak();
        ui.on_file_export_html(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let Ok(mut borrowed) = shell.try_borrow_mut() else {
                return;
            };
            let strings = borrowed.language.strings();
            let Some(id) = borrowed.tabs.active_id() else {
                return;
            };
            let Some((existing, suggested)) = borrowed.save_target(id) else {
                return;
            };
            let title = borrowed
                .tabs
                .get(id)
                .map(|tab| tab.title.clone())
                .unwrap_or_default();
            let Some(editor) = borrowed.markdown(id) else {
                return;
            };
            let source = editor.document.text().to_string();
            drop(borrowed);
            let suggested = existing.unwrap_or(suggested).with_extension("html");
            let (weak, shell) = (ui.as_weak(), shell.clone());
            let _ = slint::spawn_local(async move {
                let types = [FileType {
                    name: strings.file_type_html,
                    extensions: &["html", "htm"],
                }];
                let Some(path) =
                    dialogs::pick_file_to_save(strings.menu_export_html, &suggested, &types).await
                else {
                    return;
                };
                let page = aster_markdown::export::page(&source, title.trim_end_matches(".md"));
                if let Err(err) = aster_storage::write_atomically(&path, page.as_bytes())
                    && let Some(ui) = weak.upgrade()
                    && let Ok(mut shell) = shell.try_borrow_mut()
                {
                    let title =
                        i18n::fill(strings.export_failed, "name", &files::display_name(&path));
                    show_dialog(&ui, &mut shell, 2, title, err.to_string());
                }
            });
        });
    }

    {
        let shell = shell.clone();
        let weak = ui.as_weak();
        ui.on_file_export_pdf(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let Ok(mut borrowed) = shell.try_borrow_mut() else {
                return;
            };
            if borrowed.active_doc().is_some() {
                writer_ui::export_pdf(&ui, &mut borrowed);
                return;
            }
            if borrowed.active_slides().is_some() {
                if !slides_composing(&mut borrowed) {
                    slides_export::open(&ui, &mut borrowed, false);
                }
                return;
            }
            if borrowed.active_sheet().is_some() {
                sheet_pdf_ui::open(&ui, &mut borrowed);
                return;
            }
            let strings = borrowed.language.strings();
            let Some(id) = borrowed.tabs.active_id() else {
                return;
            };
            let Some((existing, suggested)) = borrowed.save_target(id) else {
                return;
            };
            let Some(editor) = borrowed.markdown(id) else {
                return;
            };
            let source = editor.document.text().to_string();
            let base = editor
                .path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_owned);
            // On paper: the light colours, whatever the window shows, and
            // body text at a size for print.
            let style = aster_surface::preview::PreviewStyle {
                font_size: PDF_FONT_SIZE,
                ..content::preview_style(&theme::Tokens::of(ThemeMode::Light), strings)
            };
            drop(borrowed);
            // Letter where people print on it, A4 elsewhere.
            let page = match aster_platform::locale::region() {
                Some(region) if aster_platform::locale::uses_letter_paper(&region) => {
                    aster_surface::pdf::PdfPage::LETTER
                }
                _ => aster_surface::pdf::PdfPage::A4,
            };
            let suggested = existing.unwrap_or(suggested).with_extension("pdf");
            let weak = ui.as_weak();
            let _ = slint::spawn_local(async move {
                let types = [FileType {
                    name: strings.file_type_pdf,
                    extensions: &["pdf"],
                }];
                let Some(path) =
                    dialogs::pick_file_to_save(strings.menu_export_pdf, &suggested, &types).await
                else {
                    return;
                };
                // Laying out and writing a long document takes a moment.
                std::thread::spawn(move || {
                    let written =
                        aster_surface::pdf::export_pdf(&source, base.as_deref(), &style, page)
                            .and_then(|bytes| {
                                aster_storage::write_atomically(&path, &bytes)
                                    .map_err(|err| err.to_string())
                            });
                    if let Err(err) = written {
                        let _ = weak.upgrade_in_event_loop(move |ui| {
                            deliver(
                                ui,
                                Box::new(move |ui, shell| {
                                    let strings = shell.language.strings();
                                    let title = i18n::fill(
                                        strings.export_failed,
                                        "name",
                                        &files::display_name(&path),
                                    );
                                    show_dialog(ui, shell, 2, title, err);
                                }),
                            );
                        });
                    }
                });
            });
        });
    }

    ui.on_file_close(handler!(|ui, shell| {
        if let Some(index) = shell.tabs.active_index() {
            close_tab(&ui, shell, index);
        }
    }));

    ui.on_quit_requested(handler!(|ui, shell| {
        if request_quit(&ui, shell) {
            // Fails only when no event loop is running, and then there is
            // nothing to quit.
            let _ = slint::quit_event_loop();
        }
    }));

    ui.window().on_close_requested({
        let shell = shell.clone();
        let weak = ui.as_weak();
        move || {
            let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                return CloseRequestResponse::KeepWindowShown;
            };
            if request_quit(&ui, &mut shell) {
                CloseRequestResponse::HideWindow
            } else {
                CloseRequestResponse::KeepWindowShown
            }
        }
    });

    // --- Clipboard and selection ---

    ui.on_edit_cut(handler!(|ui, shell| {
        if slides_composing(shell) {
            return;
        }
        slides_dialogs::close_all(&ui, shell);
        if shell.active_doc().is_some() {
            writer_ui::cut(&ui, shell);
            return;
        }
        if slides_clip::edit(&ui, shell, slides_clip::Edit::Cut) {
            return;
        }
        if sheet_objects_ui::edit(&ui, shell, sheet_objects_ui::Edit::Cut) {
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            if let Some(text) = tab.copy(true) {
                ui.invoke_copy_to_clipboard(text.into());
            }
            return;
        }
        // The preview cannot be edited: cutting from it copies.
        if let Some(editor) = shell.active_markdown()
            && editor.preview_has_focus()
        {
            if let Some(text) = editor.preview.selected_text() {
                ui.invoke_copy_to_clipboard(text.into());
            }
            return;
        }
        if let Some(text) = shell.active_markdown().and_then(MarkdownEditor::cut) {
            ui.invoke_copy_to_clipboard(text.into());
            after_edit(&ui, shell, true);
        }
    }));

    ui.on_edit_copy(handler!(|ui, shell| {
        if slides_composing(shell) {
            return;
        }
        if slides_clip::edit(&ui, shell, slides_clip::Edit::Copy) {
            return;
        }
        if shell.active_doc().is_some() {
            writer_ui::copy(&ui, shell);
            return;
        }
        // A PDF copies the selected text, if there is any.
        if let Some(tab) = shell.active_pdf() {
            // The same rules as for titles: no bidirectional, zero-width or
            // separator characters on the clipboard.
            let text = aster_pdf::clean::lines(&tab.view.selected_text());
            if !text.is_empty() {
                ui.invoke_copy_to_clipboard(text.into());
            }
            return;
        }
        // A workbook copies the selected cells as tab-separated text, or
        // the picture or chart that is selected.
        if sheet_objects_ui::edit(&ui, shell, sheet_objects_ui::Edit::Copy) {
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            if let Some(text) = tab.copy(false) {
                ui.invoke_copy_to_clipboard(text.into());
            }
            return;
        }
        let text = shell.active_markdown().and_then(|editor| {
            if editor.preview_has_focus() {
                editor.preview.selected_text()
            } else {
                editor.copy()
            }
        });
        if let Some(text) = text {
            ui.invoke_copy_to_clipboard(text.into());
        }
    }));

    ui.on_edit_paste(handler!(|ui, shell| {
        if slides_composing(shell) {
            return;
        }
        slides_dialogs::close_all(&ui, shell);
        if shell.active_doc().is_some() {
            writer_ui::paste(&ui, shell);
            return;
        }
        if slides_clip::edit(&ui, shell, slides_clip::Edit::Paste) {
            return;
        }
        if sheet_objects_ui::edit(&ui, shell, sheet_objects_ui::Edit::Paste) {
            return;
        }
        if shell.active_sheet().is_some() {
            let text = ui.invoke_clipboard_text();
            let language = shell.language.tag();
            if let Some(tab) = shell.active_sheet() {
                let changes = tab.paste(text.as_str(), language);
                after_sheet_change(&ui, shell, changes);
            }
            return;
        }
        if shell
            .active_markdown()
            .is_none_or(|editor| editor.preview_has_focus())
        {
            return;
        }
        let text = ui.invoke_clipboard_text();
        // No text: a picture, such as a screenshot, becomes a file beside
        // the document and a reference to it.
        if text.is_empty()
            && let Some(picture) = aster_platform::clipboard::picture()
        {
            paste_picture(&ui, shell, picture);
            return;
        }
        if let Some(editor) = shell.active_markdown()
            && editor.paste(text.as_str())
        {
            after_edit(&ui, shell, true);
        }
    }));

    ui.on_edit_select_all(handler!(|ui, shell| {
        if slides_composing(shell) {
            return;
        }
        if slides_clip::edit(&ui, shell, slides_clip::Edit::SelectAll) {
            return;
        }
        if shell.active_doc().is_some() {
            writer_ui::select_all(&ui, shell);
            return;
        }
        // A PDF selects the text of the page in front.
        if let Some(tab) = shell.active_pdf() {
            if tab.view.select_all() {
                present(&ui, shell);
            }
            return;
        }
        if let Some(editor) = shell.active_markdown()
            && editor.preview_has_focus()
        {
            editor.preview.select_all();
            present(&ui, shell);
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            if tab.view.select_all() {
                after_sheet_change(&ui, shell, Vec::new());
            }
            return;
        }
        match shell.active_content() {
            Some(Content::Markdown(editor)) => editor.select_all(),
            _ => return,
        }
        after_edit(&ui, shell, false);
    }));

    ui.on_sheet_add(handler!(|ui, shell| {
        let base = office::sheet_base(shell.language.tag());
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        if tab.view.is_editing() {
            let language = shell.language.tag();
            if let Some(tab) = shell.active_sheet() {
                let changes = tab.commit(language);
                tab.recalc(&changes);
            }
        }
        if let Some(tab) = shell.active_sheet() {
            tab.add_sheet(base);
        }
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, Vec::new());
    }));
    ui.on_sheet_rename(handler!(|ui, shell, shown| {
        let Some(id) = shell.tabs.active_id() else {
            return;
        };
        let strings = shell.language.strings();
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let visible = tab.view.visible_sheets();
        let Some(&index) = usize::try_from(shown).ok().and_then(|i| visible.get(i)) else {
            return;
        };
        let name = tab.view.workbook().sheets[index].name.clone();
        show_prompt(
            &ui,
            shell,
            Prompt::RenameSheet(id, index),
            strings.sheet_rename_title.to_owned(),
            strings.sheet_name_label.to_owned(),
            name,
        );
    }));
    ui.on_sheet_move(handler!(|ui, shell, from, to| {
        let language = shell.language.tag();
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let changes = if tab.view.is_editing() {
            tab.commit(language)
        } else {
            Vec::new()
        };
        tab.recalc(&changes);
        // The tabs count the shown sheets; hidden ones keep their places.
        let visible = tab.view.visible_sheets();
        let index = |shown: i32| {
            usize::try_from(shown)
                .ok()
                .and_then(|i| visible.get(i).copied())
        };
        if let (Some(from), Some(to)) = (index(from), index(to)) {
            tab.move_sheet(from, to);
        }
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, changes);
    }));
    ui.on_sheet_move_copy(handler!(|ui, shell, shown| {
        let language = shell.language.tag();
        let strings = shell.language.strings();
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let changes = if tab.view.is_editing() {
            tab.commit(language)
        } else {
            Vec::new()
        };
        tab.recalc(&changes);
        let visible = tab.view.visible_sheets();
        let Some(&index) = usize::try_from(shown).ok().and_then(|i| visible.get(i)) else {
            return;
        };
        let mut places: Vec<Option<usize>> = visible.iter().map(|&i| Some(i)).collect();
        places.push(None);
        let names: Vec<SharedString> = visible
            .iter()
            .map(|&i| tab.view.workbook().sheets[i].name.as_str().into())
            .chain(std::iter::once(strings.copy_end.into()))
            .collect();
        // Where it is now, or the end after the last.
        let selected = places
            .iter()
            .position(|p| *p == Some(index))
            .map_or(0, |at| at + 1)
            .min(names.len() - 1);
        shell.move_copy = Some((index, places));
        ui.set_copy_title(strings.copy_title.into());
        ui.set_copy_label(strings.copy_label.into());
        ui.set_copy_places(model(names));
        ui.set_copy_selected(selected as i32);
        ui.set_copy_make_copy(false);
        ui.set_copy_open(true);
        after_sheet_change(&ui, shell, changes);
    }));
    ui.on_copy_cancel(handler!(|ui, shell| {
        shell.move_copy = None;
        ui.set_copy_open(false);
    }));
    ui.on_copy_accept(handler!(|ui, shell| {
        let copy = ui.get_copy_make_copy();
        let selected = ui.get_copy_selected();
        ui.set_copy_open(false);
        let Some((index, places)) = shell.move_copy.take() else {
            return;
        };
        let Some(&before) = usize::try_from(selected).ok().and_then(|i| places.get(i)) else {
            return;
        };
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        if copy {
            tab.copy_sheet(index, before);
        } else {
            tab.move_sheet_before(index, before);
        }
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, Vec::new());
    }));
    ui.on_sheet_delete(handler!(|ui, shell, shown| {
        let language = shell.language.tag();
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let changes = if tab.view.is_editing() {
            tab.commit(language)
        } else {
            Vec::new()
        };
        tab.recalc(&changes);
        let visible = tab.view.visible_sheets();
        let Some(&index) = usize::try_from(shown).ok().and_then(|i| visible.get(i)) else {
            return;
        };
        tab.refusal = tab.delete_sheet(index).err();
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, changes);
    }));
    record_tick.start(
        TimerMode::Repeated,
        std::time::Duration::from_secs(2),
        handler!(|_ui, shell| {
            shell.sync_sheet_records();
            shell.sync_slide_records();
            shell.sync_doc_records();
        }),
    );
    ui.on_sheet_sort(handler!(|ui, shell, descending| {
        let language = shell.language.tag();
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let mut changes = if tab.view.is_editing() {
            tab.commit(language)
        } else {
            Vec::new()
        };
        match tab.sort(descending) {
            Ok(sorted) => changes.extend(sorted),
            Err(refusal) => tab.refusal = Some(refusal),
        }
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, changes);
    }));
    ui.on_sheet_comment(handler!(|ui, shell| {
        let language = shell.language.tag();
        let strings = shell.language.strings();
        let Some(id) = shell.tabs.active().map(|tab| tab.id) else {
            return;
        };
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let changes = if tab.view.is_editing() {
            tab.commit(language)
        } else {
            Vec::new()
        };
        tab.recalc(&changes);
        if tab.comment().is_some_and(|c| c.threaded) {
            tab.refusal = Some(office::Refusal::Threaded);
            after_sheet_change(&ui, shell, changes);
            return;
        }
        let text = tab.comment().map(|c| c.text.clone()).unwrap_or_default();
        show_prompt(
            &ui,
            shell,
            Prompt::Comment(id),
            strings.comment_title.to_owned(),
            strings.comment_label.to_owned(),
            text,
        );
    }));
    ui.on_sheet_comment_delete(handler!(|ui, shell| {
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        if let Err(refusal) = tab.set_comment(None) {
            tab.refusal = Some(refusal);
        }
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, Vec::new());
    }));
    ui.on_sheet_filter(handler!(|ui, shell| {
        let language = shell.language.tag();
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let changes = if tab.view.is_editing() {
            tab.commit(language)
        } else {
            Vec::new()
        };
        tab.recalc(&changes);
        tab.toggle_filter();
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, changes);
    }));
    ui.on_sheet_print_area(handler!(|ui, shell, set| {
        let language = shell.language.tag();
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let changes = if tab.view.is_editing() {
            tab.commit(language)
        } else {
            Vec::new()
        };
        tab.recalc(&changes);
        if set {
            tab.set_print_area_to_selection();
        } else {
            tab.clear_print_area();
        }
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, changes);
    }));
    ui.on_hint_choose(handler!(|ui, shell, row| {
        choose_hint(&ui, shell, usize::try_from(row).ok());
    }));

    ui.on_dropdown_choose(handler!(|ui, shell, index| {
        let language = shell.language.tag();
        let Some((_, items)) = shell.dropdown.take() else {
            return;
        };
        let Some(item) = usize::try_from(index).ok().and_then(|i| items.get(i)) else {
            return;
        };
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let changes = tab.choose_from_list(item, language);
        after_sheet_change(&ui, shell, changes);
    }));

    ui.on_filter_toggle(handler!(|ui, shell, index| {
        let Some(list) = &mut shell.filter_list else {
            return;
        };
        list.toggle(index);
        show_filter_choices(&ui, list);
    }));
    ui.on_filter_apply(handler!(|ui, shell| {
        let Some(list) = shell.filter_list.take() else {
            return;
        };
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        if let Some(shown) = list.shown() {
            tab.filter_column(list.col, shown);
        }
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, Vec::new());
    }));
    ui.on_filter_sort(handler!(|ui, shell, descending| {
        let Some(list) = shell.filter_list.take() else {
            return;
        };
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let changes = match tab.sort_filter(list.col, descending) {
            Ok(changes) => changes,
            Err(refusal) => {
                tab.refusal = Some(refusal);
                Vec::new()
            }
        };
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, changes);
    }));
    ui.on_sheet_freeze(handler!(|ui, shell, how| {
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        match how {
            0 => tab.freeze(1, 0),
            1 => tab.freeze(0, 1),
            2 => tab.freeze_at_selection(),
            _ => tab.freeze(0, 0),
        };
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, Vec::new());
    }));
    ui.on_sheet_hide(handler!(|ui, shell, columns, hide| {
        let language = shell.language.tag();
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let changes = if tab.view.is_editing() {
            tab.commit(language)
        } else {
            Vec::new()
        };
        tab.recalc(&changes);
        tab.hide_lines(columns, hide);
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, changes);
    }));
    ui.on_sheet_lines(handler!(|ui, shell, columns, insert| {
        let language = shell.language.tag();
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let changes = if tab.view.is_editing() {
            tab.commit(language)
        } else {
            Vec::new()
        };
        tab.recalc(&changes);
        tab.refusal = tab.change_lines(columns, insert).err();
        if shell.sync_modified() {
            refresh_tabs(&ui, shell);
        }
        after_sheet_change(&ui, shell, changes);
    }));

    // --- Find and replace ---

    ui.on_menu_find(handler!(|ui, shell| {
        if writer_ui::find(&ui, shell, writer_ui::FindAction::Open)
            || slides_find::find(&ui, shell, slides_find::FindAction::Open)
        {
            ui.invoke_focus_find_query();
            return;
        }
        if let Some(tab) = shell.active_pdf() {
            tab.open_find();
            after_find(&ui, shell, None);
            ui.invoke_focus_find_query();
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            tab.open_find(false);
            let query = tab.find.query.clone();
            tab.set_query(query);
            after_sheet_find(&ui, shell, Vec::new());
            ui.invoke_focus_find_query();
            return;
        }
        let Some(editor) = shell.active_markdown() else {
            return;
        };
        editor.open_find(false);
        let job = (!editor.find.query.pattern.is_empty())
            .then(|| editor.search())
            .flatten();
        after_find(&ui, shell, job);
        ui.invoke_focus_find_query();
    }));

    ui.on_menu_replace(handler!(|ui, shell| {
        if writer_ui::find(&ui, shell, writer_ui::FindAction::OpenReplace)
            || slides_find::find(&ui, shell, slides_find::FindAction::OpenReplace)
        {
            ui.invoke_focus_find_query();
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            tab.open_find(true);
            let query = tab.find.query.clone();
            tab.set_query(query);
            after_sheet_find(&ui, shell, Vec::new());
            ui.invoke_focus_find_query();
            return;
        }
        let Some(editor) = shell.active_markdown() else {
            return;
        };
        editor.open_find(true);
        let job = (!editor.find.query.pattern.is_empty())
            .then(|| editor.search())
            .flatten();
        after_find(&ui, shell, job);
        ui.invoke_focus_find_query();
    }));

    ui.on_menu_find_selection(handler!(|ui, shell| {
        if writer_ui::find(&ui, shell, writer_ui::FindAction::OpenWithSelection)
            || slides_find::find(&ui, shell, slides_find::FindAction::OpenWithSelection)
        {
            return;
        }
        if let Some(tab) = shell.active_pdf() {
            // The first line of what is selected.
            let text = tab.view.selected_text();
            tab.open_find();
            if let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) {
                tab.set_query(line.to_owned());
            }
            after_find(&ui, shell, None);
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            // What the active cell holds, as the formula bar shows it.
            let text = tab
                .view
                .sheet()
                .and_then(|sheet| sheet.cell(tab.view.selected()))
                .map(|cell| tab.view.workbook().input_text(cell))
                .unwrap_or_default();
            if !text.is_empty() {
                let replace = tab.find.replace_open;
                tab.open_find(replace);
                let mut query = tab.find.query.clone();
                query.pattern = text;
                query.regex = false;
                tab.set_query(query);
            }
            after_sheet_find(&ui, shell, Vec::new());
            return;
        }
        let Some(editor) = shell.active_markdown() else {
            return;
        };
        let job = editor.find_selection();
        editor.open_find(editor.find.replace_open);
        after_find(&ui, shell, job);
    }));

    ui.on_find_query_edited(handler!(|ui, shell, text| {
        if writer_ui::find(&ui, shell, writer_ui::FindAction::Query(text.to_string()))
            || slides_find::find(&ui, shell, slides_find::FindAction::Query(text.to_string()))
        {
            return;
        }
        if let Some(tab) = shell.active_pdf() {
            tab.set_query(text.to_string());
            after_find(&ui, shell, None);
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            let mut query = tab.find.query.clone();
            query.pattern = text.to_string();
            tab.set_query(query);
            after_sheet_find(&ui, shell, Vec::new());
            return;
        }
        let Some(editor) = shell.active_markdown() else {
            return;
        };
        let mut query = editor.find.query.clone();
        query.pattern = text.to_string();
        let job = editor.set_query(query);
        after_find(&ui, shell, job);
    }));

    ui.on_find_replacement_edited(handler!(|ui, shell, text| {
        if writer_ui::find(
            &ui,
            shell,
            writer_ui::FindAction::Replacement(text.to_string()),
        ) || slides_find::find(
            &ui,
            shell,
            slides_find::FindAction::Replacement(text.to_string()),
        ) {
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            tab.find.replacement = text.to_string();
            return;
        }
        if let Some(editor) = shell.active_markdown() {
            editor.find.replacement = text.to_string();
        }
    }));

    ui.on_find_toggle(handler!(|ui, shell, option| {
        if shell.active_doc().is_some() {
            // Match case and whole words; a document has no patterns.
            let action = match option {
                0 => Some(writer_ui::FindAction::ToggleCase),
                1 => Some(writer_ui::FindAction::ToggleWholeWord),
                _ => None,
            };
            if let Some(action) = action {
                writer_ui::find(&ui, shell, action);
            }
            return;
        }
        if shell.active_slides().is_some() {
            // Match case and whole words; no patterns.
            let action = match option {
                0 => Some(slides_find::FindAction::ToggleCase),
                1 => Some(slides_find::FindAction::ToggleWholeWord),
                _ => None,
            };
            if let Some(action) = action {
                slides_find::find(&ui, shell, action);
            }
            return;
        }
        if let Some(tab) = shell.active_pdf() {
            // Only "match case" exists for a PDF.
            if option == 0 {
                tab.toggle_match_case();
            }
            after_find(&ui, shell, None);
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            let mut query = tab.find.query.clone();
            match option {
                0 => query.case_sensitive = !query.case_sensitive,
                1 => query.whole_word = !query.whole_word,
                3 => {
                    let whole = !tab.find.whole_cell;
                    tab.set_whole_cell(whole);
                }
                4 => {
                    let book = !tab.find.workbook;
                    tab.set_workbook_scope(book);
                }
                _ => query.regex = !query.regex,
            }
            if !matches!(option, 3 | 4) {
                tab.set_query(query);
            }
            after_sheet_find(&ui, shell, Vec::new());
            return;
        }
        let Some(editor) = shell.active_markdown() else {
            return;
        };
        let mut query = editor.find.query.clone();
        match option {
            0 => query.case_sensitive = !query.case_sensitive,
            1 => query.whole_word = !query.whole_word,
            _ => query.regex = !query.regex,
        }
        let job = editor.set_query(query);
        after_find(&ui, shell, job);
    }));

    ui.on_find_next(handler!(|ui, shell| {
        if writer_ui::find(&ui, shell, writer_ui::FindAction::Step(true))
            || slides_find::find(&ui, shell, slides_find::FindAction::Step(true))
        {
            return;
        }
        if let Some(tab) = shell.active_pdf() {
            tab.find_step(true);
            after_find(&ui, shell, None);
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            tab.find_step(true);
            after_sheet_find(&ui, shell, Vec::new());
            return;
        }
        let job = shell
            .active_markdown()
            .and_then(|editor| editor.find_step(true));
        after_find(&ui, shell, job);
    }));

    ui.on_find_previous(handler!(|ui, shell| {
        if writer_ui::find(&ui, shell, writer_ui::FindAction::Step(false))
            || slides_find::find(&ui, shell, slides_find::FindAction::Step(false))
        {
            return;
        }
        if let Some(tab) = shell.active_pdf() {
            tab.find_step(false);
            after_find(&ui, shell, None);
            return;
        }
        if let Some(tab) = shell.active_sheet() {
            tab.find_step(false);
            after_sheet_find(&ui, shell, Vec::new());
            return;
        }
        let job = shell
            .active_markdown()
            .and_then(|editor| editor.find_step(false));
        after_find(&ui, shell, job);
    }));

    ui.on_find_close(handler!(|ui, shell| {
        if writer_ui::find(&ui, shell, writer_ui::FindAction::Close)
            || slides_find::find(&ui, shell, slides_find::FindAction::Close)
        {
            ui.invoke_focus_document();
            return;
        }
        if let Some(tab) = shell.active_pdf() {
            tab.close_find();
        }
        if let Some(tab) = shell.active_sheet() {
            tab.close_find();
        }
        if let Some(editor) = shell.active_markdown() {
            editor.cancel_replace_all();
            editor.close_find();
        }
        after_find(&ui, shell, None);
        ui.invoke_focus_document();
    }));

    ui.on_replace_one(handler!(|ui, shell| {
        if slides_composing(shell) {
            return;
        }
        if writer_ui::find(&ui, shell, writer_ui::FindAction::ReplaceOne)
            || slides_find::find(&ui, shell, slides_find::FindAction::ReplaceOne)
        {
            return;
        }
        let language = shell.language.tag();
        if let Some(tab) = shell.active_sheet() {
            let changes = tab.replace_one(language);
            after_sheet_find(&ui, shell, changes);
            return;
        }
        let changed = shell
            .active_markdown()
            .is_some_and(MarkdownEditor::replace_one);
        after_edit(&ui, shell, changed);
        refresh_find(&ui, shell);
    }));

    ui.on_replace_all(handler!(|ui, shell| {
        if slides_composing(shell) {
            return;
        }
        if writer_ui::find(&ui, shell, writer_ui::FindAction::ReplaceAll)
            || slides_find::find(&ui, shell, slides_find::FindAction::ReplaceAll)
        {
            return;
        }
        let language = shell.language.tag();
        if let Some(tab) = shell.active_sheet() {
            let changes = tab.replace_all(language);
            after_sheet_find(&ui, shell, changes);
            return;
        }
        let Some(editor) = shell.active_markdown() else {
            return;
        };
        let before = editor.text_version();
        match editor.replace_all() {
            Some(job) => {
                spawn_replace(&ui, shell, job);
                refresh_find(&ui, shell);
                refresh_status(&ui, shell);
            }
            None => {
                let changed = shell
                    .active_markdown()
                    .is_some_and(|editor| editor.text_version() != before);
                after_edit(&ui, shell, changed);
                refresh_find(&ui, shell);
            }
        }
    }));

    // --- Answers to the question on screen ---

    ui.on_dialog_save({
        let shell = shell.clone();
        let weak = ui.as_weak();
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let pending = {
                let Ok(mut shell) = shell.try_borrow_mut() else {
                    return;
                };
                let pending = shell.pending.clone();
                hide_dialog(&ui, &mut shell);
                pending
            };
            match pending {
                Some(Pending::CloseTab(id)) => {
                    save_document(&ui, &shell, id, false, AfterSave::CloseTab);
                }
                // "Keep CSV".
                Some(Pending::CsvLoss { id, path, after }) => {
                    sheet_files::keep_csv(&ui, &shell, id, path, after);
                }
                _ => {}
            }
        }
    });

    ui.on_dialog_discard(handler!(|ui, shell| {
        let pending = shell.pending.clone();
        hide_dialog(&ui, shell);
        match pending {
            Some(Pending::MissingRecent(path)) => {
                shell.recent.remove(&path);
                shell.save_recent();
                refresh_sidebar(&ui, shell);
            }
            Some(Pending::CloseTab(id)) => {
                shell.force_close(id);
                after_tab_change(&ui, shell);
            }
            Some(Pending::Trash(path)) => trash_entry(&ui, path),
            Some(Pending::SaveInUtf8 { id, path, after }) => {
                if let Some(editor) = shell.markdown(id) {
                    editor.set_format(TextFormat {
                        encoding: Encoding::Utf8,
                        bom: false,
                        ..editor.format
                    });
                }
                if let Some(job) = shell.begin_save(id, path) {
                    spawn_save(&ui, job, after);
                }
            }
            Some(Pending::CsvUtf8 { id, path, after }) => {
                sheet_files::use_utf8(shell, id);
                start_sheet_save(&ui, shell, id, path, after);
            }
            Some(Pending::CsvLoss { id, after, .. }) => {
                // "Save as Excel workbook": ask for the name of one.
                sheet_files::save_as_workbook(&ui, shell, id, after);
            }
            Some(Pending::DiskChanged(id)) => {
                if let Some((loaded_id, loaded)) = shell.disk_loaded.take()
                    && loaded_id == id
                {
                    reload_document(&ui, shell, id, loaded, false);
                }
            }
            Some(Pending::Quit) => {
                // Quitting without saving is a decision, not a crash: nothing
                // is left to recover.
                shell.discard_all_records();
                let _ = slint::quit_event_loop();
            }
            None => {}
        }
    }));

    ui.on_dialog_cancel(handler!(|ui, shell| {
        let pending = shell.pending.clone();
        hide_dialog(&ui, shell);
        if let Some(Pending::DiskChanged(id)) = pending {
            // Kept: never written over without asking where.
            shell.disk_loaded = None;
            if let Some(editor) = shell.markdown(id) {
                editor.disk_warning = Some(DiskWarning::ChangedWhileOpen);
            }
            refresh_status(&ui, shell);
            check_disk(&ui, shell);
        }
    }));

    // --- The recovery question ---

    ui.on_recovery_restore(handler!(|ui, shell, index| {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        if index >= shell.candidates.len() || !shell.candidates[index].is_readable() {
            return;
        }
        let candidate = shell.candidates.remove(index);
        let workbook = candidate.workbook.is_some();
        if let Some(id) = shell.restore(candidate)
            && workbook
        {
            start_calc(&ui, shell, id);
        }
        refresh_recovery(&ui, shell);
        after_tab_change(&ui, shell);
    }));

    ui.on_recovery_discard(handler!(|ui, shell, index| {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        if index >= shell.candidates.len() {
            return;
        }
        let candidate = shell.candidates.remove(index);
        match &shell.writer {
            Some(writer) => writer.discard_found(candidate.record),
            None => {
                let _ = candidate.record.discard();
            }
        }
        refresh_recovery(&ui, shell);
    }));

    ui.on_recovery_restore_all(handler!(|ui, shell| {
        let (readable, unreadable): (Vec<Candidate>, Vec<Candidate>) =
            std::mem::take(&mut shell.candidates)
                .into_iter()
                .partition(Candidate::is_readable);
        // Unreadable records stay on the list: only the user may delete them.
        shell.candidates = unreadable;
        for candidate in readable {
            let workbook = candidate.workbook.is_some();
            if let Some(id) = shell.restore(candidate)
                && workbook
            {
                start_calc(&ui, shell, id);
            }
        }
        refresh_recovery(&ui, shell);
        after_tab_change(&ui, shell);
    }));

    ui.on_recovery_later(handler!(|ui, shell| {
        // The records stay on disk, unlocked, and are offered again at the
        // next start.
        shell.candidates.clear();
        refresh_recovery(&ui, shell);
    }));

    ui.on_drag_window({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                ui.window().with_winit_window(|window| {
                    // Fails when the platform cannot start a drag from here;
                    // the native title bar, where there is one, still works.
                    let _ = window.drag_window();
                });
            }
        }
    });

    ui.on_toggle_maximize({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                let window = ui.window();
                window.set_maximized(!window.is_maximized());
            }
        }
    });

    // Picks up resizes, scale changes and focus changes, and blinks the caret.
    let ticker = Timer::default();
    ticker.start(TimerMode::Repeated, Duration::from_millis(33), {
        let mut was_focused = false;
        let mut was_fullscreen = false;
        let mut native_ready = false;
        handler!(|ui, shell| {
            if !native_ready {
                native_ready = prepare_native_window(&ui, shell.tokens.mode);
            }
            let fullscreen = ui.window().is_fullscreen();
            if fullscreen != was_fullscreen && cfg!(target_os = "macos") {
                // A full-screen window has no window buttons to make room for.
                was_fullscreen = fullscreen;
                ui.set_leading_inset(if fullscreen {
                    0.0
                } else {
                    WINDOW_BUTTONS_INSET
                });
            }

            let scale = ui.window().scale_factor();
            let size = (
                to_px(ui.get_surface_width(), scale),
                to_px(ui.get_surface_height(), scale),
                scale,
            );
            let preview_size = (
                to_px(ui.get_preview_width(), scale),
                to_px(ui.get_preview_height(), scale),
                scale,
            );
            let mode = shell
                .active_markdown()
                .map_or(ViewMode::Edit, |editor| editor.view_mode);
            let preview_moved = shell.active_markdown().is_some_and(|editor| {
                mode.shows_preview() && editor.preview.size() != preview_size
            });
            let focused = ui.get_surface_focused();
            let blink_due = shell.last_blink.elapsed() >= CARET_BLINK;
            let caret_on = shell.caret_on;
            let Some(surface) = shell.active_surface() else {
                return;
            };
            // With the preview alone on screen, the source has no size and
            // no caret to blink.
            let editor_moved = mode.shows_source() && size != surface.size();
            let mut dirty = editor_moved || focused != was_focused || preview_moved;
            was_focused = focused;
            if blink_due {
                shell.last_blink = Instant::now();
                shell.caret_on = !caret_on;
                dirty = dirty || (focused && mode.shows_source());
            }
            if dirty {
                present(&ui, shell);
            }
        })
    });

    // Files named on the command line.
    for path in options.files {
        let path = std::path::absolute(&path).unwrap_or(path);
        spawn_load(&ui, path);
    }

    Ok(App {
        ui,
        #[cfg(test)]
        _release: Release(shell.clone()),
        shell,
        _timers: [record_tick, ticker],
    })
}

fn main() -> ExitCode {
    // A PDF child process is this program with a sub-command: it must run
    // before anything else starts.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = aster_pdf::child::run_if_child(&args) {
        std::process::exit(code);
    }
    let options = match cli::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(err) => {
            eprintln!("aster-shell: {err}\n{}", cli::USAGE);
            return ExitCode::FAILURE;
        }
    };
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("aster-shell: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_markdown::{EditCommand, LineEnding};

    #[test]
    fn renaming_waits_for_saves_under_the_name() {
        let mut shell = shell();
        let id = shell.open_untitled(DocKind::Markdown);
        let editor = shell.markdown(id).unwrap();
        editor.path = Some(PathBuf::from("/notes/sub/a.md"));
        assert!(!saving_under(&shell, Path::new("/notes/sub/a.md")));
        shell.markdown(id).unwrap().saving = true;
        assert!(saving_under(&shell, Path::new("/notes/sub/a.md")));
        // Its folder too, and not a folder beside it.
        assert!(saving_under(&shell, Path::new("/notes/sub")));
        assert!(!saving_under(&shell, Path::new("/notes/su")));
        assert!(!saving_under(&shell, Path::new("/other")));
    }

    fn shell() -> Shell {
        Shell::new(ThemeMode::Light, Language::ZhHans)
    }

    /// What the macOS Info.plist says the application opens must be what the
    /// open dialog offers, or Finder offers files the shell then refuses (or
    /// never offers ones it opens).
    #[test]
    fn the_macos_document_types_list_every_supported_extension() {
        let fragment = include_str!("../../../packaging/macos-document-types.plist");
        for extension in SUPPORTED_EXTENSIONS {
            let entry = format!("<string>{extension}</string>");
            assert!(
                fragment.contains(&entry),
                "packaging/macos-document-types.plist does not list .{extension}"
            );
        }
        // Every extension the fragment lists is one the shell opens.
        for line in fragment.lines().filter(|l| l.contains("<array>")) {
            if line.contains('.') {
                continue; // type identifiers
            }
            for part in line.split("<string>").skip(1) {
                let extension = part.split("</string>").next().unwrap_or("");
                assert!(
                    SUPPORTED_EXTENSIONS.contains(&extension),
                    ".{extension} is in the fragment but not in SUPPORTED_EXTENSIONS"
                );
            }
        }
        // The application is only offered, never made the default.
        let ranks = fragment.matches("<key>LSHandlerRank</key>").count();
        let alternates = fragment
            .matches("<key>LSHandlerRank</key><string>Alternate</string>")
            .count();
        assert!(ranks > 0 && ranks == alternates);
    }

    #[test]
    fn a_workbook_with_unsaved_changes_comes_back_from_its_record() {
        use aster_sheets::CellRef;
        use aster_surface::cell_editor::EditMode;

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("帳簿.xlsx");
        std::fs::write(&file, aster_ooxml::xlsx_save::blank("Sheet1", "Calibri")).unwrap();
        let root = RecoveryRoot::new(dir.path().join("records"));
        let mut shell = shell();
        shell.writer = Some(RecordWriter::spawn(root.clone(), |_| {}));
        let Ok(office::Loaded::Workbook(workbook, source)) = office::load(&file) else {
            panic!("the workbook loads");
        };
        let id = shell.open_office(file.clone(), office::Loaded::Workbook(workbook, source));
        let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
            panic!("a sheet tab");
        };
        tab.view.select(CellRef::parse("B2").unwrap());
        tab.view.begin_edit(EditMode::Enter, Some("未保存".into()));
        tab.commit("ja");
        shell.sync_sheet_records();
        // A burst of edits writes once; the next waits for the timer.
        let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
            panic!("a sheet tab");
        };
        assert!(tab.record.is_some());
        tab.view.select(CellRef::parse("C3").unwrap());
        tab.view.begin_edit(EditMode::Enter, Some("42".into()));
        tab.commit("ja");
        let version = tab.history.version();
        shell.sync_sheet_records();
        let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
            panic!("a sheet tab");
        };
        assert_ne!(tab.recorded.map(|(v, _)| v), Some(version));
        // Later the change is written.
        tab.recorded = tab.recorded.map(|(v, _)| {
            (
                v,
                std::time::Instant::now() - std::time::Duration::from_secs(3),
            )
        });
        shell.sync_sheet_records();
        if let Some(writer) = &shell.writer {
            writer.flush();
        }

        // As after a crash: a new run finds the record and restores it.
        drop(shell);
        let mut candidates = recovery::find(&root).unwrap();
        assert_eq!(candidates.len(), 1);
        let candidate = candidates.remove(0);
        assert!(candidate.is_readable());
        assert_eq!(
            candidate.info.as_ref().map(|i| i.path.clone()),
            Some(Some(file.clone()))
        );
        assert_eq!(candidate.disk, Some(FileState::Unchanged));
        let mut again = self::shell();
        again.writer = Some(RecordWriter::spawn(root.clone(), |_| {}));
        let id = again.restore(candidate).expect("restored");
        let Some(Content::Sheet(tab)) = again.contents.get(&id) else {
            panic!("a sheet tab");
        };
        assert!(tab.is_modified());
        assert_eq!(tab.path.as_deref(), Some(file.as_path()));
        let cell = |at: &str| {
            tab.view
                .sheet()
                .and_then(|s| s.cell(CellRef::parse(at).unwrap()))
                .map(|c| c.value.clone())
        };
        assert_eq!(cell("B2"), Some(aster_sheets::Value::Text("未保存".into())));
        assert_eq!(cell("C3"), Some(aster_sheets::Value::Number(42.0)));
        // Closing it is the user's choice: the record goes.
        again.force_close(id);
        if let Some(writer) = &again.writer {
            writer.flush();
        }
        assert!(recovery::find(&root).unwrap().is_empty());
    }

    #[test]
    fn a_csv_tab_with_unsaved_changes_comes_back_from_its_record_in_its_layout() {
        use aster_sheets::CellRef;
        use aster_surface::cell_editor::EditMode;

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("销售.csv");
        let original = "名称;数量\r\n苹果;3\r\n";
        std::fs::write(&file, original).unwrap();
        let root = RecoveryRoot::new(dir.path().join("records"));
        let mut shell = shell();
        shell.writer = Some(RecordWriter::spawn(root.clone(), |_| {}));
        let loaded = office::load(&file).expect("the file reads");
        let id = shell.open_office(file.clone(), loaded);
        let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
            panic!("a sheet tab");
        };
        tab.view.select(CellRef::parse("B2").unwrap());
        tab.view.begin_edit(EditMode::Enter, Some("7".into()));
        tab.commit("en");
        shell.sync_sheet_records();
        if let Some(writer) = &shell.writer {
            writer.flush();
        }

        // As after a crash: a new run finds the record and restores it.
        drop(shell);
        let mut candidates = recovery::find(&root).unwrap();
        assert_eq!(candidates.len(), 1);
        let candidate = candidates.remove(0);
        assert!(candidate.is_readable());
        let mut again = self::shell();
        again.writer = Some(RecordWriter::spawn(root.clone(), |_| {}));
        let id = again.restore(candidate).expect("restored");
        let Some(Content::Sheet(tab)) = again.contents.get_mut(&id) else {
            panic!("a sheet tab");
        };
        assert!(tab.is_modified());
        let state = tab.csv.as_ref().expect("still a file of fields");
        assert_eq!(state.layout.delimiter, ';');
        assert_eq!(state.layout.eol, aster_sheets::csv::Eol::CrLf);
        // Saving writes the file as it was, with the change.
        let job = tab.begin_save_to(Some(&file)).expect("a job");
        job.write(&file).expect("written");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "名称;数量\r\n苹果;7\r\n"
        );
    }

    #[test]
    fn a_presentation_with_unsaved_changes_comes_back_from_its_record() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("発表.pptx");
        std::fs::write(&file, office::blank_presentation(&i18n::JA)).unwrap();
        let root = RecoveryRoot::new(dir.path().join("records"));
        let mut shell = shell();
        shell.writer = Some(RecordWriter::spawn(root.clone(), |_| {}));
        let Ok(loaded) = office::load(&file) else {
            panic!("the presentation loads");
        };
        let id = shell.open_office(file.clone(), loaded);
        let Some(Content::Slides(tab)) = shell.contents.get_mut(&id) else {
            panic!("a slides tab");
        };
        // Into the title placeholder, and a new slide.
        tab.view.resize(1600, 1000, 1.0);
        tab.view.render();
        tab.view.select_shape(0);
        assert!(tab.view.type_text("未保存のタイトル"));
        assert!(tab.view.add_slide(1));
        assert!(tab.view.set_notes("メモ"));
        shell.sync_slide_records();
        if let Some(writer) = &shell.writer {
            writer.flush();
        }

        // As after a crash: a new run finds the record and restores it.
        drop(shell);
        let mut candidates = recovery::find(&root).unwrap();
        assert_eq!(candidates.len(), 1);
        let candidate = candidates.remove(0);
        assert!(candidate.is_readable());
        assert!(candidate.info.as_ref().is_some_and(|i| i.presentation));
        assert_eq!(candidate.disk, Some(FileState::Unchanged));
        let mut again = self::shell();
        again.writer = Some(RecordWriter::spawn(root.clone(), |_| {}));
        let id = again.restore(candidate).expect("restored");
        let Some(Content::Slides(tab)) = again.contents.get(&id) else {
            panic!("a slides tab");
        };
        assert!(tab.is_modified());
        assert_eq!(tab.path.as_deref(), Some(file.as_path()));
        let presentation = tab.view.presentation();
        assert_eq!(presentation.slides.len(), 2);
        assert_eq!(
            presentation.slides[0].title().as_deref(),
            Some("未保存のタイトル")
        );
        assert_eq!(presentation.slides[1].notes.as_deref(), Some("メモ"));
        // Closing it is the user's choice: the record goes.
        again.force_close(id);
        if let Some(writer) = &again.writer {
            writer.flush();
        }
        assert!(recovery::find(&root).unwrap().is_empty());
    }

    #[test]
    fn a_word_document_with_unsaved_changes_comes_back_from_its_record() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("報告.docx");
        std::fs::write(&file, docx_sample::sample()).unwrap();
        let root = RecoveryRoot::new(dir.path().join("records"));
        let mut shell = shell();
        shell.writer = Some(RecordWriter::spawn(root.clone(), |_| {}));
        let Ok(loaded) = office::load(&file) else {
            panic!("the document loads");
        };
        let id = shell.open_office(file.clone(), loaded);
        shell.sync_doc_records();
        assert!(shell.writer.is_some());
        {
            let Some(Content::Doc(tab)) = shell.contents.get_mut(&id) else {
                panic!("a Word tab");
            };
            assert!(tab.record.is_none(), "nothing changed, no record");
            assert!(tab.view.type_text("未保存の変更 "));
        }
        shell.sync_doc_records();
        if let Some(writer) = &shell.writer {
            writer.flush();
        }
        let Some(Content::Doc(tab)) = shell.contents.get(&id) else {
            panic!("a Word tab");
        };
        assert!(tab.record.is_some());

        // As after a crash: a new run finds the record and restores it.
        drop(shell);
        let mut candidates = recovery::find(&root).unwrap();
        assert_eq!(candidates.len(), 1);
        let candidate = candidates.remove(0);
        assert!(candidate.is_readable());
        assert!(candidate.info.as_ref().is_some_and(|i| i.document));
        assert_eq!(candidate.disk, Some(FileState::Unchanged));
        let mut again = self::shell();
        again.writer = Some(RecordWriter::spawn(root.clone(), |_| {}));
        let id = again.restore(candidate).expect("restored");
        let Some(Content::Doc(tab)) = again.contents.get(&id) else {
            panic!("a Word tab");
        };
        assert!(tab.is_modified());
        assert_eq!(tab.path.as_deref(), Some(file.as_path()));
        assert!(
            tab.view
                .document()
                .plain_text()
                .starts_with("未保存の変更 ")
        );
        // Saving it starts from the bytes the record held.
        let job = again
            .contents
            .get_mut(&id)
            .and_then(|c| match c {
                Content::Doc(tab) => tab.begin_save(),
                _ => None,
            })
            .expect("a save job");
        assert!(job.bytes().is_ok());
        // Closing it is the user's choice: the record goes.
        again.force_close(id);
        if let Some(writer) = &again.writer {
            writer.flush();
        }
        assert!(recovery::find(&root).unwrap().is_empty());
    }

    fn decoded(text: &str) -> Opened {
        content::open(files::Loaded {
            decoded: aster_markdown::decode(text.as_bytes()).expect("valid UTF-8"),
            fingerprint: aster_storage::Fingerprint {
                len: text.len() as u64,
                checksum: aster_storage::checksum(text.as_bytes()),
                modified_nanos: None,
            },
        })
    }

    fn written() -> Option<Fingerprint> {
        Some(Fingerprint {
            len: 0,
            checksum: 0,
            modified_nanos: None,
        })
    }

    fn type_into_active(shell: &mut Shell, text: &str) {
        let editor = shell.active_markdown().expect("a Markdown tab in front");
        assert!(editor.edit(EditCommand::Type(text.to_owned())));
    }

    #[test]
    fn placeholder_tabs_have_no_content() {
        let mut shell = shell();
        // A new presentation is a real one: one title slide, ready to edit.
        shell.open_untitled(DocKind::Slides);
        let tab = shell.active_slides().unwrap();
        assert_eq!(tab.view.count(), 1);
        assert!(tab.path.is_none() && !tab.is_modified());
        let (existing, suggested) = shell.save_target(shell.tabs.active_id().unwrap()).unwrap();
        assert!(existing.is_none());
        assert_eq!(suggested.extension().and_then(|e| e.to_str()), Some("pptx"));
        shell.open_untitled(DocKind::Pdf);
        assert!(shell.active_content().is_none());
        // A new workbook is a real one: one empty sheet, ready to edit.
        shell.open_untitled(DocKind::Sheets);
        let tab = shell.active_sheet().unwrap();
        assert_eq!(tab.view.workbook().sheets[0].name, "Sheet1");
        assert!(tab.path.is_none() && !tab.is_modified());
        let (existing, suggested) = shell.save_target(shell.tabs.active_id().unwrap()).unwrap();
        assert!(existing.is_none());
        assert_eq!(suggested.extension().and_then(|e| e.to_str()), Some("xlsx"));
        shell.open_untitled(DocKind::Writer);
        assert!(shell.active_doc().is_some());
        assert!(shell.active_markdown().is_none());
        shell.open_untitled(DocKind::Markdown);
        assert!(shell.active_markdown().is_some());
        assert!(shell.active_doc().is_none());
        shell.show_start_page();
        assert!(shell.active_surface().is_none());
        assert_eq!(shell.contents.len(), 4);
    }

    #[test]
    fn closing_a_tab_drops_its_content() {
        let mut shell = shell();
        shell.open_untitled(DocKind::Writer);
        shell.open_untitled(DocKind::Markdown);
        assert_eq!(shell.close(0), Closing::Closed);
        assert_eq!(shell.contents.len(), 1);
        assert!(shell.active_markdown().is_some());
        assert_eq!(shell.close(0), Closing::Closed);
        assert!(shell.contents.is_empty());
        assert!(shell.tabs.showing_start_page());
        assert_eq!(shell.close(5), Closing::NoSuchTab);
    }

    #[test]
    fn a_modified_document_is_not_closed_without_an_answer() {
        let mut shell = shell();
        let id = shell.open_untitled(DocKind::Markdown);
        type_into_active(&mut shell, "draft");
        assert_eq!(shell.close(0), Closing::NeedsAnswer(id));
        assert_eq!(shell.tabs.len(), 1);
        assert!(shell.sync_modified());
        assert_eq!(shell.tabs.modified_count(), 1);
        // Undoing the edit makes it safe to close again.
        assert!(shell.run(Command::Undo));
        assert!(shell.sync_modified());
        assert_eq!(shell.close(0), Closing::Closed);
        // And the user can always insist.
        let id = shell.open_untitled(DocKind::Markdown);
        type_into_active(&mut shell, "x");
        shell.force_close(id);
        assert!(shell.tabs.is_empty() && shell.contents.is_empty());
    }

    #[test]
    fn a_changed_workbook_asks_before_closing_and_undoes_through_the_shell() {
        let mut shell = shell();
        let mut sheet =
            aster_sheets::SheetBuilder::new("Sheet1", aster_sheets::SheetKind::Worksheet);
        sheet.push(
            0,
            aster_sheets::Cell::new(0, aster_sheets::Value::Number(1.0)),
        );
        let workbook = aster_sheets::Workbook {
            sheets: vec![sheet.finish()],
            ..aster_sheets::Workbook::default()
        };
        let id = shell.open_office(
            PathBuf::from("/tmp/表.xlsx"),
            office::Loaded::Workbook(workbook, Arc::new(Vec::new())),
        );
        assert!(Command::Undo.is_available(DocKind::Sheets));
        assert!(!shell.run(Command::Undo));
        let tab = shell.active_sheet().unwrap();
        tab.view.select(aster_sheets::CellRef::new(0, 1));
        tab.view.begin_edit(EditMode::Enter, Some("2".into()));
        tab.commit("en");
        assert!(shell.sync_modified());
        assert_eq!(shell.close(0), Closing::NeedsAnswer(id));
        assert!(shell.run(Command::Undo));
        assert!(shell.sync_modified());
        assert_eq!(shell.close(0), Closing::Closed);
    }

    #[test]
    fn a_file_is_remembered_once_however_it_was_reached() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("議事録.md");
        std::fs::write(&path, "x").unwrap();
        let other = dir.path().join("b.txt");
        std::fs::write(&other, "y").unwrap();

        let mut shell = shell();
        shell.remember_file(&path);
        shell.remember_file(&other);
        shell.remember_file(&dir.path().join(".").join("議事録.md"));
        let names: Vec<String> = shell
            .recent
            .files()
            .iter()
            .map(|file| files::display_name(&file.path))
            .collect();
        assert_eq!(names, ["議事録.md", "b.txt"]);
    }

    #[test]
    fn opening_a_folder_reads_it_and_its_expanded_folders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("第1章")).unwrap();
        std::fs::write(dir.path().join("第1章").join("草稿.md"), "").unwrap();

        let mut shell = shell();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let wanted = shell.open_folder(dir.path(), vec![root.join("第1章")]);
        assert_eq!(wanted, std::slice::from_ref(&root));
        let tree = shell.tree.as_mut().unwrap();
        assert_eq!(tree.root(), root);
        tree.finished(root.clone(), read_folder(&root));
        assert_eq!(tree.wanted(), [root.join("第1章")]);
    }

    #[test]
    fn a_file_is_opened_in_one_tab_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "# 笔记\r\n").unwrap();

        let mut shell = shell();
        let first = shell.open_file(path.clone(), decoded("# 笔记\r\n"));
        assert_eq!(
            shell.tabs.active().map(|tab| tab.title.as_str()),
            Some("notes.md")
        );
        let editor = shell.active_markdown().expect("opened as Markdown");
        assert_eq!(editor.document.text(), "# 笔记\n");
        assert_eq!(editor.format.line_ending, LineEnding::CrLf);
        assert!(!editor.document.is_modified());

        // The same file through another spelling of its path, after an edit.
        type_into_active(&mut shell, "x");
        shell.show_start_page();
        let again = shell.open_file(dir.path().join(".").join("notes.md"), decoded("ignored"));
        assert_eq!(again, first);
        assert_eq!(shell.tabs.len(), 1);
        assert_eq!(
            shell
                .active_markdown()
                .map(|editor| editor.document.text().to_string()),
            Some("x# 笔记\n".to_owned())
        );
    }

    #[test]
    fn saving_ties_an_untitled_document_to_its_file() {
        let mut shell = shell();
        let id = shell.open_untitled(DocKind::Markdown);
        type_into_active(&mut shell, "内容");
        shell.sync_modified();

        let (existing, suggested) = shell.save_target(id).expect("a Markdown tab");
        assert_eq!(existing, None);
        assert_eq!(suggested, PathBuf::from("未命名笔记 1.md"));

        let path = PathBuf::from("/tmp/会议.md");
        let job = shell
            .begin_save(id, path.clone())
            .expect("nothing is saving");
        assert_eq!(job.text, "内容");
        // A second save cannot start while the first is running.
        assert!(shell.begin_save(id, path.clone()).is_none());

        shell.finish_save(id, &path, job.point, written());
        assert_eq!(
            shell.tabs.get(id).map(|tab| tab.title.as_str()),
            Some("会议.md")
        );
        assert_eq!(shell.tabs.modified_count(), 0);
        assert_eq!(
            shell.save_target(id),
            Some((Some(path.clone()), path.clone()))
        );
        assert_eq!(shell.close(0), Closing::Closed);
    }

    #[test]
    fn a_failed_save_leaves_the_document_modified_and_untitled() {
        let mut shell = shell();
        let id = shell.open_untitled(DocKind::Markdown);
        type_into_active(&mut shell, "内容");
        let path = PathBuf::from("/no/such/folder/a.md");
        let job = shell
            .begin_save(id, path.clone())
            .expect("nothing is saving");
        shell.finish_save(id, &path, job.point, None);
        let editor = shell.markdown(id).expect("still open");
        assert!(editor.document.is_modified());
        assert_eq!(editor.path, None);
        assert!(!editor.saving);
        assert_eq!(shell.close(0), Closing::NeedsAnswer(id));
    }

    #[test]
    fn typing_during_a_save_keeps_the_document_modified() {
        let mut shell = shell();
        let id = shell.open_untitled(DocKind::Markdown);
        type_into_active(&mut shell, "a");
        let path = PathBuf::from("/tmp/a.md");
        let job = shell
            .begin_save(id, path.clone())
            .expect("nothing is saving");
        type_into_active(&mut shell, "b");
        shell.finish_save(id, &path, job.point, written());
        assert_eq!(shell.tabs.modified_count(), 1);
    }

    #[test]
    fn switching_tabs_abandons_a_composition() {
        for kind in [DocKind::Writer, DocKind::Markdown] {
            let mut shell = shell();
            let first = shell.open_untitled(kind);
            let preedit = ImeEvent::Preedit {
                text: "nihao".to_owned(),
                cursor: None,
            };
            let before = match shell.active_content().expect("a text tab") {
                Content::Doc(tab) => {
                    tab.view.ime(preedit);
                    assert!(tab.view.is_composing());
                    tab.view.text()
                }
                Content::Markdown(editor) => {
                    editor.ime(preedit);
                    editor.document.text().to_string()
                }
                Content::Sheet(_) | Content::Slides(_) | Content::Pdf(_) => {
                    unreachable!("not a text tab")
                }
            };
            shell.open_untitled(DocKind::Writer);
            let surface = shell
                .contents
                .get_mut(&first)
                .expect("still open")
                .surface();
            assert!(!surface.is_composing(), "{kind:?}");
            assert_eq!(surface.text(), before, "{kind:?}");
        }
    }

    #[test]
    fn zoom_commands_act_on_writer_markdown_and_sheets_tabs() {
        let mut shell = shell();
        assert!(!shell.run(Command::ZoomIn));
        shell.open_untitled(DocKind::Sheets);
        assert!(shell.run(Command::ZoomIn), "Sheets zoom now acts");
        shell.open_untitled(DocKind::Markdown);
        assert!(shell.run(Command::ZoomIn));
        assert_eq!(shell.active_markdown().expect("markdown").zoom_percent, 110);
        assert!(shell.run(Command::ZoomReset));
        assert!(!shell.run(Command::ZoomReset));
        shell.open_untitled(DocKind::Writer);
        assert!(shell.run(Command::ZoomReset));
        assert!(shell.run(Command::ZoomIn));
        assert_eq!(
            shell.active_doc().expect("writer tab").view.zoom_percent(),
            125.0
        );
        assert!(shell.run(Command::ZoomOut));
        assert_eq!(
            shell.active_doc().expect("writer tab").view.zoom_percent(),
            100.0
        );
        // A command with nothing to act on changes nothing.
        assert!(!shell.run(Command::Undo));
        assert!(!shell.run(Command::Print));
    }

    #[test]
    fn zoom_is_kept_per_document() {
        let mut shell = shell();
        shell.open_untitled(DocKind::Writer);
        shell.run(Command::ZoomReset);
        shell.run(Command::ZoomIn);
        shell.open_untitled(DocKind::Writer);
        assert_eq!(
            shell.active_doc().expect("second").view.zoom(),
            aster_surface::doc_view::Zoom::FitWidth
        );
        shell.activate(0);
        assert_eq!(
            shell.active_doc().expect("first").view.zoom_percent(),
            125.0
        );
    }

    #[test]
    fn undo_and_redo_run_through_the_shell() {
        let mut shell = shell();
        shell.open_untitled(DocKind::Markdown);
        assert!(!shell.run(Command::Undo));
        type_into_active(&mut shell, "abc");
        assert!(shell.run(Command::Undo));
        assert_eq!(
            shell
                .active_markdown()
                .map(|e| e.document.text().to_string()),
            Some(String::new())
        );
        assert!(shell.run(Command::Redo));
        assert_eq!(
            shell
                .active_markdown()
                .map(|e| e.document.text().to_string()),
            Some("abc".to_owned())
        );
        assert!(!shell.run(Command::Redo));
    }

    #[test]
    fn shortcuts_need_the_primary_modifier() {
        assert_eq!(shell_shortcut("=", true), Some(Command::ZoomIn));
        assert_eq!(shell_shortcut("-", true), Some(Command::ZoomOut));
        assert_eq!(shell_shortcut("0", true), Some(Command::ZoomReset));
        assert_eq!(shell_shortcut("=", false), None);
        assert_eq!(shell_shortcut("a", true), None);
    }

    #[test]
    fn new_documents_are_named_in_the_interface_language() {
        let mut shell = shell();
        shell.open_untitled(DocKind::Writer);
        shell.language = Language::En;
        let english = shell.open_untitled(DocKind::Writer);
        shell.language = Language::Ja;
        shell.open_untitled(DocKind::Sheets);
        let titles: Vec<_> = shell
            .tabs
            .tabs()
            .iter()
            .map(|tab| tab.title.as_str())
            .collect();
        assert_eq!(
            titles,
            ["未命名文档 1", "Untitled document 2", "無題のシート 1"]
        );
        // A new Writer document is a real, empty one.
        let surface = shell.contents.get_mut(&english).expect("open").surface();
        assert_eq!(surface.text(), "");
        // A new Markdown document is empty.
        shell.open_untitled(DocKind::Markdown);
        assert_eq!(shell.active_markdown().map(|e| e.document.len()), Some(0));
    }

    #[test]
    fn the_status_bar_names_encoding_and_line_endings() {
        assert_eq!(format_label(&TextFormat::default()), "UTF-8 · LF");
        let windows = TextFormat {
            line_ending: LineEnding::CrLf,
            encoding: Encoding::Utf8,
            bom: true,
            mixed_line_endings: false,
        };
        assert_eq!(format_label(&windows), "UTF-8 BOM · CRLF");
        let japanese = TextFormat {
            encoding: Encoding::ShiftJis,
            // Ignored: Shift_JIS has no byte-order mark.
            bom: true,
            ..TextFormat::default()
        };
        assert_eq!(format_label(&japanese), "Shift_JIS · LF");
    }

    #[test]
    fn what_stops_a_change_is_said_in_plain_words() {
        let strings = i18n::Language::ZhHans.strings();
        assert_eq!(blocker_label(strings, "vmlDrawing"), "批注");
        assert_eq!(blocker_label(strings, "comments"), "批注");
        assert_eq!(blocker_label(strings, "table"), "Excel 表");
        assert_eq!(blocker_label(strings, "extLst"), strings.blocker_newer);
        assert!(blocker_label(strings, "scenarios").contains("scenarios"));
    }

    #[test]
    fn every_control_maps_to_a_ui_item() {
        for kind in DocKind::ALL {
            for item in toolbar::toolbar(kind, ViewState::default(), &i18n::ZH_HANS) {
                let ui_item = tool_item(&item);
                assert!((0..=6).contains(&ui_item.control));
                assert_eq!(ui_item.enabled, item.enabled);
                if let Some(command) = item.command {
                    assert_eq!(Command::from_id(ui_item.command), Some(command));
                } else {
                    assert_eq!(ui_item.command, -1);
                }
            }
        }
    }
}

/// The window driven as a user would, on Slint's headless backend: what the
/// background tools on a real desktop cannot reach (a click in a list while
/// a text field has the keyboard, shortcuts, drags).
#[cfg(test)]
mod ui_tests {
    use super::*;
    use i_slint_backend_testing::ElementHandle;
    use slint::platform::{Key, PointerEventButton, WindowEvent};
    use slint::{LogicalPosition, LogicalSize};

    thread_local! {
        /// The folder this thread's apps keep their switches in.
        pub(crate) static SETTINGS_DIR: std::cell::RefCell<Option<tempfile::TempDir>> =
            const { std::cell::RefCell::new(None) };
    }

    /// The app with a new workbook in front, its data kept out of the
    /// user's folders.
    fn app() -> App {
        app_opening(DocKind::Sheets)
    }

    /// The application started with one new document of `kind` asked for on
    /// the command line.
    fn app_opening(kind: DocKind) -> App {
        static DATA: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            // SAFETY: set once, before any test reads it, under the lock.
            unsafe { std::env::set_var(aster_platform::paths::DATA_DIR_ENV, dir.path()) };
            dir
        });
        SETTINGS_DIR.with(|dir| {
            dir.borrow_mut()
                .get_or_insert_with(|| tempfile::tempdir().unwrap());
        });
        i_slint_backend_testing::init_no_event_loop();
        let app = setup(cli::Options {
            open: vec![kind],
            ..cli::Options::default()
        })
        .expect("the window is made");
        app.ui.window().set_size(LogicalSize::new(1200.0, 800.0));
        app.ui.show().unwrap();
        app
    }

    fn center(element: &ElementHandle) -> (f32, f32) {
        let at = element.absolute_position();
        let size = element.size();
        (at.x + size.width / 2.0, at.y + size.height / 2.0)
    }

    /// A click on an element, sent to the window it is in (a list's
    /// popup has its own).
    fn click(element: &ElementHandle) {
        element.mock_single_click(PointerEventButton::Left);
    }

    fn type_text(ui: &AppWindow, text: &str) {
        for c in text.chars() {
            let text = slint::SharedString::from(c.to_string());
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text });
        }
    }

    /// A key with the platform's command key held (Cmd on a Mac).
    fn command(ui: &AppWindow, key: &str) {
        let control = slint::SharedString::from(Key::Control);
        let window = ui.window();
        window.dispatch_event(WindowEvent::KeyPressed {
            text: control.clone(),
        });
        window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
        window.dispatch_event(WindowEvent::KeyReleased { text: control });
    }

    /// The toolbar's control for a command. A command the bar has no room
    /// for is in the panel of the "more" button: the panel is opened (a
    /// click on the button) and its control is returned.
    fn tool(ui: &AppWindow, command: Command) -> ElementHandle {
        // The change handlers (the toolbar tells the shell how wide it is
        // from one) run as the event loop would run them.
        slint::platform::update_timers_and_animations();
        let items = ui.get_toolbar_items();
        let index = (0..items.row_count())
            .position(|i| {
                items
                    .row_data(i)
                    .is_some_and(|item| item.command == command.id())
            })
            .expect("the command is on the toolbar");
        let place_of = |ui: &AppWindow| {
            let panel = ui.get_toolbar_overflow();
            (0..panel.row_count()).position(|i| {
                panel
                    .row_data(i)
                    .is_some_and(|placed| placed.item.command == command.id())
            })
        };
        if place_of(ui).is_some() {
            if ElementHandle::find_by_element_id(ui, "Toolbar::panel-control")
                .next()
                .is_none()
            {
                let more = ElementHandle::find_by_accessible_label(ui, "更多工具")
                    .next()
                    .expect("a button for the items that do not fit");
                click(&more);
                // The click lets time pass (the side panels slide), which
                // may change the room: the panel is made again.
                slint::platform::update_timers_and_animations();
            }
            let place = place_of(ui).expect("the command stays in the panel");
            // In reading order, the order of the model.
            let mut controls: Vec<ElementHandle> =
                ElementHandle::find_by_element_id(ui, "Toolbar::panel-control").collect();
            controls.sort_by(|a, b| {
                let (a, b) = (a.absolute_position(), b.absolute_position());
                (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap()
            });
            return controls.swap_remove(place);
        }
        let panel = ui.get_toolbar_overflow();
        // A bar that does not hold everything draws no spacer.
        let spacers = if panel.row_count() > 0 {
            (0..index)
                .filter(|i| items.row_data(*i).is_some_and(|item| item.control == 5))
                .count()
        } else {
            0
        };
        ElementHandle::find_by_element_id(ui, "Toolbar::bar-control")
            .nth(index - spacers)
            .expect("a control for each item")
    }

    fn with_sheet<T>(app: &App, f: impl FnOnce(&mut SheetTab) -> T) -> T {
        let mut shell = app.shell.borrow_mut();
        let tab = shell.active_sheet().expect("a workbook in front");
        f(tab)
    }

    fn cell_style(app: &App, cell: &str) -> aster_sheets::CellStyle {
        with_sheet(app, |tab| {
            let at = aster_sheets::CellRef::parse(cell).unwrap();
            let sheet = tab.view.sheet().unwrap();
            tab.view.workbook().style(sheet.style_at(at))
        })
    }

    #[test]
    fn command_b_i_and_u_format_the_selected_cell() {
        let app = app();
        let ui = &app.ui;
        with_sheet(&app, |tab| {
            let at = aster_sheets::CellRef::parse("B2").unwrap();
            tab.type_cells(at, &[vec!["x".to_owned()]], "en");
            tab.view.select(at);
        });
        ui.invoke_focus_document();
        command(ui, "b");
        command(ui, "i");
        command(ui, "u");
        let font = cell_style(&app, "B2").font;
        assert!(font.bold && font.italic && font.underline, "{font:?}");
        // The toolbar shows it, as after a click.
        let items = ui.get_toolbar_items();
        let bold = (0..items.row_count())
            .filter_map(|i| items.row_data(i))
            .find(|item| item.command == Command::Bold.id())
            .unwrap();
        assert!(bold.active);
        // And the Format menu's item takes it off again.
        ui.invoke_sheet_format(0);
        assert!(!cell_style(&app, "B2").font.bold);
    }

    #[test]
    fn command_a_and_v_work_in_a_dialog() {
        let app = app();
        let ui = &app.ui;
        // The rename dialog, its name selected.
        ui.invoke_sheet_rename(0);
        assert!(ui.get_prompt_open());
        let before = with_sheet(&app, |tab| tab.view.workbook().sheets[0].name.clone());
        command(ui, "a");
        type_text(ui, "数据");
        assert_eq!(
            ui.get_prompt_text(),
            "数据",
            "Cmd+A selected the whole name"
        );
        // Copy it and paste it after itself, in the field.
        command(ui, "a");
        command(ui, "c");
        type_text(ui, &char::from(Key::RightArrow).to_string());
        command(ui, "v");
        assert_eq!(ui.get_prompt_text(), "数据数据");
        // The sheet behind it was not touched.
        with_sheet(&app, |tab| {
            assert_eq!(tab.view.workbook().sheets[0].name, before);
            assert!(tab.view.sheet().unwrap().cell_count() == 0);
        });
        ui.invoke_prompt_accept();
        assert_eq!(
            with_sheet(&app, |tab| tab.view.workbook().sheets[0].name.clone()),
            "数据数据"
        );
    }

    /// A control key as the window reports it.
    fn press(ui: &AppWindow, key: Key) {
        type_text(ui, &char::from(key).to_string());
    }

    fn typed(app: &App) -> Option<String> {
        with_sheet(app, |tab| tab.view.editor().map(|e| e.text().to_owned()))
    }

    fn hint_names(ui: &AppWindow) -> Vec<String> {
        let items = ui.get_hint_items();
        (0..items.row_count())
            .filter_map(|i| items.row_data(i))
            .map(|item| item.name.to_string())
            .collect()
    }

    #[test]
    fn typing_a_function_name_lists_it_and_the_keys_choose() {
        let app = app();
        let ui = &app.ui;
        ui.invoke_focus_document();
        type_text(ui, "=su");
        let names = hint_names(ui);
        assert!(names.contains(&"SUM".to_owned()) && names.contains(&"SUMIF".to_owned()));
        assert!(names.iter().all(|n| n.starts_with("SU")));
        assert_eq!(ui.get_hint_selected(), 0);
        assert!(
            ui.get_hint_call_before().is_empty(),
            "not inside a call yet"
        );
        // Down moves the choice, Up moves back, both wrap.
        press(ui, Key::DownArrow);
        assert_eq!(ui.get_hint_selected(), 1);
        press(ui, Key::UpArrow);
        press(ui, Key::UpArrow);
        let shown = hint_names(ui);
        assert_eq!(ui.get_hint_selected() as usize, shown.len() - 1);
        press(ui, Key::DownArrow);
        press(ui, Key::DownArrow);
        let chosen = hint_names(ui)[ui.get_hint_selected() as usize].clone();
        // Tab puts the name and the parenthesis in, and goes on to the arguments.
        press(ui, Key::Tab);
        assert_eq!(typed(&app), Some(format!("={chosen}(")));
        assert!(hint_names(ui).is_empty());
        assert!(ui.get_hint_call_before().starts_with(&format!("{chosen}(")));
        // The cell is still being typed into: nothing was entered or moved.
        with_sheet(&app, |tab| {
            assert_eq!(tab.view.selected(), aster_sheets::CellRef::default());
            assert!(tab.view.sheet().unwrap().cell_count() == 0);
        });
    }

    #[test]
    fn enter_enters_the_cell_even_while_the_list_is_open() {
        let app = app();
        let ui = &app.ui;
        let input = |app: &App, cell: &str| {
            with_sheet(app, |tab| {
                let cell = tab
                    .view
                    .sheet()
                    .unwrap()
                    .cell(aster_sheets::CellRef::parse(cell).unwrap());
                cell.map(|c| tab.view.workbook().input_text(c))
            })
        };
        ui.invoke_focus_document();
        // `=A1+B` offers B... functions, and Enter still enters the formula
        // and moves down.
        type_text(ui, "=A1+B");
        assert!(!hint_names(ui).is_empty());
        press(ui, Key::Return);
        assert_eq!(typed(&app), None, "entered");
        assert_eq!(input(&app, "A1").as_deref(), Some("=A1+B"));
        assert_eq!(ui.get_cell_address(), "A2");
        assert!(hint_names(ui).is_empty());
        // Tab inserts; then the call is finished and entered with Enter.
        type_text(ui, "=sumi");
        assert_eq!(hint_names(ui), ["SUMIF", "SUMIFS"]);
        press(ui, Key::Tab);
        assert_eq!(typed(&app).as_deref(), Some("=SUMIF("));
        type_text(ui, "1,2)");
        press(ui, Key::Return);
        assert_eq!(typed(&app), None);
        assert_eq!(ui.get_cell_address(), "A3");
        // Plain text never opens the list.
        type_text(ui, "sum");
        assert!(hint_names(ui).is_empty());
        press(ui, Key::Return);
        assert_eq!(input(&app, "A3").as_deref(), Some("sum"));
    }

    #[test]
    fn escape_closes_the_list_first_and_the_entry_second() {
        let app = app();
        let ui = &app.ui;
        ui.invoke_focus_document();
        type_text(ui, "=ab");
        assert!(!hint_names(ui).is_empty());
        press(ui, Key::Escape);
        assert!(hint_names(ui).is_empty());
        assert_eq!(typed(&app).as_deref(), Some("=ab"), "still typing");
        // More typing brings it back; Esc again, then Esc cancels the entry.
        type_text(ui, "s");
        assert!(hint_names(ui).contains(&"ABS".to_owned()));
        press(ui, Key::Escape);
        press(ui, Key::Escape);
        assert_eq!(typed(&app), None);
    }

    #[test]
    fn the_signature_shows_the_argument_being_typed() {
        let app = app();
        let ui = &app.ui;
        ui.invoke_focus_document();
        type_text(ui, "=VLOOKUP(");
        let parts = || {
            (
                ui.get_hint_call_before().to_string(),
                ui.get_hint_call_current().to_string(),
                ui.get_hint_call_after().to_string(),
            )
        };
        assert_eq!(parts().0, "VLOOKUP(");
        assert_eq!(parts().1, "lookup_value");
        type_text(ui, "A1,");
        assert_eq!(parts().1, "table_array");
        type_text(ui, "B:C,2,");
        assert_eq!(parts().1, "[range_lookup]");
        assert_eq!(parts().2, ")");
        // Closed: gone.
        type_text(ui, "0)");
        assert_eq!(parts().0, "");
    }

    #[test]
    fn defined_names_are_offered_with_the_functions() {
        let app = app();
        let ui = &app.ui;
        with_sheet(&app, |tab| {
            tab.view
                .workbook_mut()
                .names
                .push(aster_sheets::model::DefinedName {
                    name: "TaxRate".into(),
                    local: None,
                    formula: "Sheet1!$B$1".into(),
                });
        });
        ui.invoke_focus_document();
        type_text(ui, "=ta");
        let items = ui.get_hint_items();
        let found: Vec<(String, bool)> = (0..items.row_count())
            .filter_map(|i| items.row_data(i))
            .map(|i| (i.name.to_string(), i.is_name))
            .collect();
        assert!(found.contains(&("TaxRate".to_owned(), true)));
        assert!(found.contains(&("TAN".to_owned(), false)));
        // A name takes no parenthesis.
        while hint_names(ui)[ui.get_hint_selected() as usize] != "TaxRate" {
            press(ui, Key::DownArrow);
        }
        press(ui, Key::Tab);
        assert_eq!(typed(&app).as_deref(), Some("=TaxRate"));
    }

    #[test]
    fn nothing_is_offered_and_no_key_taken_while_composing() {
        let app = app();
        let ui = &app.ui;
        ui.invoke_focus_document();
        type_text(ui, "=SUM(su");
        assert!(!hint_names(ui).is_empty() && !ui.get_hint_call_before().is_empty());
        // The input method starts composing: the list and signature go.
        with_sheet(&app, |tab| {
            tab.view.ime(ImeEvent::Preedit {
                text: "ごう".into(),
                cursor: None,
            })
        });
        {
            let mut shell = app.shell.borrow_mut();
            refresh_viewer(ui, &mut shell);
        }
        assert!(hint_names(ui).is_empty());
        assert!(ui.get_hint_call_before().is_empty());
        // So the arrow keys and Enter belong to the composition's owner:
        // here, with the list closed, Down is the cell's own key and Enter
        // enters the cell (the method would have taken both first).
        press(ui, Key::DownArrow);
        assert_eq!(
            with_sheet(&app, |tab| tab.view.editor().map(|e| e.text().to_owned())),
            None,
            "an arrow with nothing to choose enters the cell as usual"
        );
    }

    #[test]
    fn a_click_on_a_row_chooses_it() {
        let app = app();
        let ui = &app.ui;
        ui.invoke_focus_document();
        type_text(ui, "=sumi");
        ui.invoke_hint_choose(1);
        assert_eq!(typed(&app).as_deref(), Some("=SUMIFS("));
    }

    #[test]
    fn the_find_bar_looks_through_the_workbook_and_switches_sheets() {
        let app = app();
        let ui = &app.ui;
        with_sheet(&app, |tab| {
            let at = |c: &str| aster_sheets::CellRef::parse(c).unwrap();
            tab.add_sheet("S");
            tab.add_sheet("S");
            for (sheet, cell, text) in [
                (0, "A1", "Apple"),
                (0, "B2", "apple pie"),
                (1, "C3", "apple"),
                (2, "A1", "APPLE"),
            ] {
                tab.view.set_sheet(sheet);
                tab.type_cells(at(cell), &[vec![text.to_owned()]], "en");
            }
            tab.view.set_sheet(0);
            tab.view.select(at("A1"));
        });
        {
            let mut shell = app.shell.borrow_mut();
            refresh_viewer(ui, &mut shell);
        }
        ui.invoke_menu_find();
        assert!(ui.get_find_open());
        ui.invoke_find_query_edited("apple".into());
        // This sheet: two matches, the case ignored.
        assert_eq!(ui.get_find_position(), "1 / 2");
        assert!(!ui.get_find_workbook());
        // The whole workbook: four, counted across the sheets.
        ui.invoke_find_toggle(4);
        assert!(ui.get_find_workbook());
        assert_eq!(ui.get_find_position(), "1 / 4");
        ui.invoke_find_next();
        ui.invoke_find_next();
        assert_eq!(ui.get_find_position(), "3 / 4");
        assert_eq!(ui.get_sheet_index(), 1, "the second sheet is in front");
        assert_eq!(ui.get_cell_address(), "C3");
        ui.invoke_find_next();
        assert_eq!(ui.get_sheet_index(), 2);
        ui.invoke_find_next();
        assert_eq!(
            (ui.get_sheet_index(), ui.get_find_position().as_str()),
            (0, "1 / 4")
        );
        ui.invoke_find_previous();
        assert_eq!(ui.get_sheet_index(), 2);
        // Match case and whole cell narrow it.
        ui.invoke_find_toggle(0);
        assert_eq!(ui.get_find_position().split(" / ").nth(1), Some("2"));
        ui.invoke_find_toggle(0);
        ui.invoke_find_toggle(3);
        assert!(ui.get_find_whole_cell());
        assert_eq!(ui.get_find_position().split(" / ").nth(1), Some("3"));
        // Replace all, in every sheet, is one step.
        ui.invoke_find_toggle(3);
        ui.invoke_find_replacement_edited("pear".into());
        ui.invoke_replace_all();
        let texts = with_sheet(&app, |tab| {
            let book = tab.view.workbook();
            book.sheets
                .iter()
                .flat_map(|s| s.rows().iter().flat_map(|r| &r.cells))
                .map(|c| book.input_text(c))
                .collect::<Vec<_>>()
        });
        assert_eq!(texts, ["pear", "pear pie", "pear", "pear"]);
        ui.invoke_edit_undo();
        let texts = with_sheet(&app, |tab| {
            let book = tab.view.workbook();
            book.sheets
                .iter()
                .flat_map(|s| s.rows().iter().flat_map(|r| &r.cells))
                .map(|c| book.input_text(c))
                .collect::<Vec<_>>()
        });
        assert_eq!(texts, ["Apple", "apple pie", "apple", "APPLE"]);
    }

    #[test]
    fn the_data_menu_sets_and_clears_the_print_area() {
        let app = app();
        let ui = &app.ui;
        let at = |c: &str| aster_sheets::CellRef::parse(c).unwrap();
        with_sheet(&app, |tab| {
            tab.view.select(at("B2"));
            tab.view.extend_to(at("C4"));
        });
        {
            let mut shell = app.shell.borrow_mut();
            refresh_viewer(ui, &mut shell);
        }
        assert!(!ui.get_sheet_has_print_area());
        ui.invoke_sheet_print_area(true);
        assert!(ui.get_sheet_has_print_area());
        with_sheet(&app, |tab| {
            let area = aster_sheets::CellRange::parse("B2:C4").unwrap();
            assert_eq!(tab.view.sheet().unwrap().print_area, [area]);
            assert!(tab.is_modified());
        });
        // Undo takes it away, redo puts it back, the item follows.
        ui.invoke_edit_undo();
        assert!(!ui.get_sheet_has_print_area());
        ui.invoke_edit_redo();
        assert!(ui.get_sheet_has_print_area());
        // A typed entry in progress is entered first.
        ui.invoke_focus_document();
        type_text(ui, "7");
        ui.invoke_sheet_print_area(false);
        assert!(!ui.get_sheet_has_print_area());
        with_sheet(&app, |tab| {
            assert!(tab.view.sheet().unwrap().print_area.is_empty());
            assert!(!tab.view.is_editing());
        });
    }

    /// A drag with the left button through `points` (window coordinates).
    fn drag(ui: &AppWindow, points: &[(f32, f32)]) {
        let window = ui.window();
        let at = |(x, y): (f32, f32)| LogicalPosition::new(x, y);
        window.dispatch_event(WindowEvent::PointerMoved {
            position: at(points[0]),
        });
        window.dispatch_event(WindowEvent::PointerPressed {
            position: at(points[0]),
            button: PointerEventButton::Left,
        });
        for &point in &points[1..] {
            window.dispatch_event(WindowEvent::PointerMoved {
                position: at(point),
            });
        }
        window.dispatch_event(WindowEvent::PointerReleased {
            position: at(*points.last().unwrap()),
            button: PointerEventButton::Left,
        });
    }

    #[test]
    fn dragging_the_fill_handle_continues_a_series() {
        let app = app();
        let ui = &app.ui;
        with_sheet(&app, |tab| {
            let at = |c: &str| aster_sheets::CellRef::parse(c).unwrap();
            tab.type_cells(
                at("B2"),
                &[vec!["1".to_owned()], vec!["2".to_owned()]],
                "en",
            );
            tab.view.select(at("B2"));
            tab.view.extend_to(at("B3"));
        });
        present(ui, &mut app.shell.borrow_mut());
        let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
            .next()
            .expect("the document pane");
        let origin = pane.absolute_position();
        let scale = ui.window().scale_factor();
        let (hx, hy) = with_sheet(&app, |tab| tab.view.fill_handle_point());
        let start = (
            origin.x + hx as f32 / scale - 1.0,
            origin.y + hy as f32 / scale - 1.0,
        );
        // Three rows further down.
        let row = 20.0;
        drag(
            ui,
            &[
                start,
                (start.0, start.1 + 10.0),
                (start.0, start.1 + 2.0 * row),
                (start.0, start.1 + 3.0 * row - 4.0),
            ],
        );
        let value = |cell: &str| {
            with_sheet(&app, |tab| {
                tab.view
                    .sheet()
                    .and_then(|s| s.cell(aster_sheets::CellRef::parse(cell).unwrap()))
                    .map(|c| c.value.clone())
            })
        };
        assert_eq!(value("B4"), Some(aster_sheets::Value::Number(3.0)));
        assert_eq!(value("B6"), Some(aster_sheets::Value::Number(5.0)));
        assert_eq!(value("B7"), None);
    }

    /// The app with a new presentation in front.
    fn slides_app() -> App {
        let app = app();
        app.shell.borrow_mut().open_untitled(DocKind::Slides);
        {
            let mut shell = app.shell.borrow_mut();
            after_tab_change(&app.ui, &mut shell);
        }
        app
    }

    fn with_slides<T>(app: &App, f: impl FnOnce(&mut SlidesTab) -> T) -> T {
        let mut shell = app.shell.borrow_mut();
        let tab = shell.active_slides().expect("a presentation in front");
        f(tab)
    }

    /// Where a point of the current slide (EMU) is in the window.
    fn on_slide(app: &App, x: i64, y: i64) -> (f32, f32) {
        let ui = &app.ui;
        present(ui, &mut app.shell.borrow_mut());
        let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
            .next()
            .expect("the document pane");
        let origin = pane.absolute_position();
        let scale = ui.window().scale_factor();
        let (px, py) = with_slides(app, |tab| tab.view.screen_point(x, y));
        (origin.x + px as f32 / scale, origin.y + py as f32 / scale)
    }

    fn click_at(ui: &AppWindow, (x, y): (f32, f32)) {
        drag(ui, &[(x, y)]);
    }

    fn slide_title(app: &App) -> String {
        with_slides(app, |tab| {
            let slide = &tab.view.presentation().slides[tab.view.current()];
            slide.shapes[0].text.as_ref().unwrap().plain_text()
        })
    }

    #[test]
    fn a_click_in_a_new_slide_title_types_formats_and_undoes() {
        let app = slides_app();
        let ui = &app.ui;
        // The middle of the title placeholder of the new title slide.
        let title = on_slide(&app, 6_096_000, 2_316_000);
        click_at(ui, title);
        assert!(with_slides(&app, |tab| tab.view.is_editing_text()));
        type_text(ui, "Hello 東京");
        assert_eq!(slide_title(&app), "Hello 東京");
        // Return makes a new paragraph; Backspace joins it again.
        type_text(ui, &char::from(Key::Return).to_string());
        type_text(ui, "x");
        assert_eq!(slide_title(&app), "Hello 東京\nx");
        type_text(ui, &char::from(Key::Backspace).to_string());
        type_text(ui, &char::from(Key::Backspace).to_string());
        assert_eq!(slide_title(&app), "Hello 東京");
        // Select all and make it bold, as from the Format menu; Cmd+I.
        command(ui, "a");
        ui.invoke_sheet_format(0);
        command(ui, "i");
        let look = with_slides(&app, |tab| tab.view.look().unwrap());
        assert!(look.bold && look.italic, "{look:?}");
        // The tab shows unsaved changes; undo goes back to nothing typed.
        assert!(with_slides(&app, |tab| tab.is_modified()));
        for _ in 0..9 {
            ui.invoke_edit_undo();
        }
        assert_eq!(slide_title(&app), "");
        assert!(!with_slides(&app, |tab| tab.is_modified()));
    }

    #[test]
    fn a_shape_is_inserted_dragged_and_ordered() {
        let app = slides_app();
        let ui = &app.ui;
        ui.invoke_toolbar_option(Command::InsertShape.id(), 2);
        let (index, frame) = with_slides(&app, |tab| {
            let index = tab.view.selection().shape().unwrap();
            (index, tab.view.presentation().slides[0].shapes[index].frame)
        });
        let middle = on_slide(&app, frame.x + frame.width / 2, frame.y + frame.height / 2);
        drag(
            ui,
            &[
                middle,
                (middle.0 + 10.0, middle.1),
                (middle.0 + 60.0, middle.1 + 30.0),
            ],
        );
        let moved = with_slides(&app, |tab| {
            tab.view.presentation().slides[0].shapes[index].frame
        });
        assert!(
            moved.x > frame.x && moved.y > frame.y,
            "{frame:?} {moved:?}"
        );
        assert_eq!(moved.width, frame.width);
        // Send to back: behind the placeholders.
        ui.invoke_slide_command(6);
        let first = with_slides(&app, |tab| {
            tab.view.presentation().slides[0].shapes[0].geometry.clone()
        });
        assert_eq!(first, aster_slides::Geometry::Ellipse);
        // The arrow keys nudge it; Delete takes it away.
        ui.invoke_focus_document();
        type_text(ui, &char::from(Key::RightArrow).to_string());
        let nudged = with_slides(&app, |tab| {
            tab.view.presentation().slides[0].shapes[0].frame
        });
        assert_eq!(nudged.x, moved.x + 76_200);
        type_text(ui, &char::from(Key::Delete).to_string());
        assert_eq!(
            with_slides(&app, |tab| tab.view.presentation().slides[0].shapes.len()),
            2
        );
    }

    #[test]
    fn slides_notes_and_the_show() {
        let app = slides_app();
        let ui = &app.ui;
        ui.invoke_slide_command(0);
        ui.invoke_slide_command(1);
        assert_eq!(
            with_slides(&app, |tab| (tab.view.count(), tab.view.current())),
            (3, 2)
        );
        ui.invoke_notes_edited("話すこと".into());
        assert_eq!(
            with_slides(&app, |tab| tab.view.presentation().slides[2].notes.clone()),
            Some("話すこと".to_owned())
        );
        // From the first slide: the show moves on with keys and clicks, and
        // Esc leaves it.
        with_slides(&app, |tab| tab.view.go_to(0));
        ui.invoke_slide_command(9);
        assert!(ui.get_presenting());
        ui.invoke_show_key(char::from(Key::RightArrow).to_string().into(), false);
        assert_eq!(with_slides(&app, |tab| tab.view.current()), 1);
        ui.invoke_show_click(0.0, 0.0);
        assert_eq!(with_slides(&app, |tab| tab.view.current()), 2);
        ui.invoke_show_key(char::from(Key::Escape).to_string().into(), false);
        assert!(!ui.get_presenting());
        assert!(!with_slides(&app, |tab| tab.view.is_presenting()));
    }

    #[test]
    fn a_filter_list_shows_only_the_values_ticked() {
        let app = app();
        let ui = &app.ui;
        let at = |c: &str| aster_sheets::CellRef::parse(c).unwrap();
        with_sheet(&app, |tab| {
            let rows: Vec<Vec<String>> = [
                ["城市", "人口"],
                ["大阪", "270"],
                ["東京", "1400"],
                ["札幌", "197"],
            ]
            .iter()
            .map(|r| r.iter().map(|s| s.to_string()).collect())
            .collect();
            tab.type_cells(at("B2"), &rows, "ja");
            tab.view.select(at("C3"));
        });
        ui.invoke_sheet_filter();
        assert!(ui.get_sheet_filtered(), "the Data menu shows the filter on");
        // Scrolled to the top, the header row under the column letters.
        with_sheet(&app, |tab| tab.view.select(at("A1")));
        present(ui, &mut app.shell.borrow_mut());
        // A click on B2's button opens its list.
        let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
            .next()
            .expect("the document pane");
        let origin = pane.absolute_position();
        let scale = ui.window().scale_factor();
        let (x0, x1, bottom) =
            with_sheet(&app, |tab| tab.view.filter_button_point(1)).expect("a button on B2");
        let button = (
            origin.x + ((x0 + x1) / 2.0) as f32 / scale,
            origin.y + bottom as f32 / scale - 6.0,
        );
        drag(ui, &[button]);
        assert_eq!(ui.get_filter_choices().row_count(), 3);
        assert!(ui.get_filter_all_on());
        let row = |label: &str| {
            ElementHandle::find_by_accessible_label(ui, label)
                .next()
                .unwrap_or_else(|| panic!("a row for {label}"))
        };
        // Everything off, then Tokyo on.
        let all = ui.global::<Strings>().get_filter_select_all();
        click(&row(&all));
        assert!(!ui.get_filter_all_on() && !ui.get_filter_some_on());
        click(&row("東京"));
        assert!(ui.get_filter_some_on());
        let ok = ElementHandle::find_by_element_id(ui, "FilterList::ok")
            .next()
            .expect("the OK button");
        click(&ok);
        let hidden: Vec<u32> = with_sheet(&app, |tab| {
            let sheet = tab.view.sheet().unwrap();
            (0..6).filter(|&r| sheet.row_sizes.size(r) == 0.0).collect()
        });
        assert_eq!(hidden, [2, 4], "Osaka and Sapporo are hidden");
        // The menu takes it off again.
        ui.invoke_sheet_filter();
        assert!(!ui.get_sheet_filtered());
        with_sheet(&app, |tab| {
            let sheet = tab.view.sheet().unwrap();
            assert!((0..6).all(|r| sheet.row_sizes.size(r) > 0.0));
        });
    }

    #[test]
    fn a_note_is_written_shown_on_hover_changed_and_taken_away() {
        let app = app();
        let ui = &app.ui;
        let at = |c: &str| aster_sheets::CellRef::parse(c).unwrap();
        with_sheet(&app, |tab| {
            tab.type_cells(at("B2"), &[vec!["x".to_owned()]], "en");
            tab.view.select(at("A1"));
            tab.view.select(at("B2"));
        });
        ui.invoke_sheet_comment();
        assert!(ui.get_prompt_open(), "the note dialog opens");
        assert!(ui.get_prompt_multiline());
        ui.set_prompt_text("看这里\n第二行".into());
        ui.invoke_prompt_accept();
        assert!(ui.get_cell_has_comment());
        assert_eq!(ui.get_comment_text(), "看这里\n第二行");
        // Elsewhere, the selection shows none; the pointer over B2 does.
        with_sheet(&app, |tab| tab.view.select(at("D5")));
        refresh_viewer(ui, &mut app.shell.borrow_mut());
        assert_eq!(ui.get_comment_text(), "");
        let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
            .next()
            .expect("the document pane");
        let origin = pane.absolute_position();
        let scale = ui.window().scale_factor();
        let (x0, y0, x1, y1) =
            with_sheet(&app, |tab| tab.view.cell_box(at("B2"))).expect("B2 is on screen");
        let over = LogicalPosition::new(
            origin.x + ((x0 + x1) / 2.0) as f32 / scale,
            origin.y + ((y0 + y1) / 2.0) as f32 / scale,
        );
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position: over });
        assert_eq!(ui.get_comment_text(), "看这里\n第二行", "shown on hover");
        ui.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(origin.x + 600.0, origin.y + 400.0),
        });
        assert_eq!(ui.get_comment_text(), "");
        // Changed, then undone and redone.
        with_sheet(&app, |tab| tab.view.select(at("B2")));
        ui.invoke_sheet_comment();
        assert_eq!(ui.get_prompt_text(), "看这里\n第二行");
        ui.set_prompt_text("新的".into());
        ui.invoke_prompt_accept();
        assert_eq!(ui.get_comment_text(), "新的");
        with_sheet(&app, |tab| {
            tab.undo();
            assert_eq!(tab.comment().unwrap().text, "看这里\n第二行");
            tab.redo();
            assert_eq!(tab.comment().unwrap().text, "新的");
        });
        // Taken away by the menu; the checkbox state follows.
        ui.invoke_sheet_comment_delete();
        assert!(!ui.get_cell_has_comment());
        assert_eq!(ui.get_comment_text(), "");
        with_sheet(&app, |tab| {
            assert!(tab.view.sheet().unwrap().comments.is_empty())
        });
        // A threaded comment is refused with a message, and kept.
        with_sheet(&app, |tab| {
            let mut thread = aster_sheets::Comment::note("她", "问题");
            thread.threaded = true;
            tab.view.workbook_mut().sheets[0]
                .comments
                .insert(at("B2"), thread);
        });
        ui.invoke_sheet_comment();
        assert!(!ui.get_prompt_open(), "no dialog for a thread");
        ui.invoke_sheet_comment_delete();
        with_sheet(&app, |tab| {
            assert!(tab.view.sheet().unwrap().comments.contains_key(&at("B2")));
        });
    }

    #[test]
    fn a_list_cell_has_an_arrow_that_offers_values_and_refuses_others() {
        use aster_sheets::{ErrorStyle, ListSource, Validation};
        let app = app();
        let ui = &app.ui;
        let at = |c: &str| aster_sheets::CellRef::parse(c).unwrap();
        with_sheet(&app, |tab| {
            tab.view.workbook_mut().sheets[0]
                .validations
                .push(Validation {
                    ranges: vec![aster_sheets::CellRange::parse("B2:B4").unwrap()],
                    source: ListSource::Items(vec!["是".into(), "否".into(), "待定".into()]),
                    allow_blank: true,
                    show_arrow: true,
                    show_error: true,
                    style: ErrorStyle::Stop,
                    error_title: String::new(),
                    error: String::new(),
                    allow: aster_sheets::validation::Allow::List,
                    ..Validation::default()
                });
            tab.view.select(at("D6"));
        });
        // Away from the rule: no arrow.
        assert!(with_sheet(&app, |tab| tab.view.dropdown_button_point()).is_none());
        with_sheet(&app, |tab| tab.view.select(at("B2")));
        refresh_viewer(ui, &mut app.shell.borrow_mut());
        present(ui, &mut app.shell.borrow_mut());
        let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
            .next()
            .expect("the document pane");
        let origin = pane.absolute_position();
        let scale = ui.window().scale_factor();
        let (x0, x1, bottom) =
            with_sheet(&app, |tab| tab.view.dropdown_button_point()).expect("an arrow on B2");
        let arrow = (
            origin.x + ((x0 + x1) / 2.0) as f32 / scale,
            origin.y + bottom as f32 / scale - 6.0,
        );
        drag(ui, &[arrow]);
        assert_eq!(ui.get_dropdown_items().row_count(), 3);
        let row = ElementHandle::find_by_accessible_label(ui, "待定")
            .next()
            .expect("a row for the third value");
        click(&row);
        let value = |tab: &SheetTab, cell: &str| {
            tab.view
                .sheet()
                .and_then(|s| s.cell(at(cell)))
                .map(|c| tab.view.workbook().input_text(c))
        };
        assert_eq!(
            with_sheet(&app, |tab| value(tab, "B2")).as_deref(),
            Some("待定")
        );
        // One undo step.
        with_sheet(&app, |tab| {
            tab.undo();
            assert_eq!(value(tab, "B2"), None);
            tab.redo();
        });
        // Typing a value that is not on the list: Enter is refused with a
        // message, the entry stays open and the selection stays.
        with_sheet(&app, |tab| tab.view.select(at("B3")));
        ui.invoke_focus_document();
        type_text(ui, "也许");
        type_text(ui, &char::from(Key::Return).to_string());
        with_sheet(&app, |tab| {
            assert!(tab.view.is_editing(), "the entry stays open");
            assert_eq!(tab.view.selected(), at("B3"));
            assert_eq!(value(tab, "B3"), None);
        });
        let refused = app.shell.borrow().language.strings().list_refused;
        assert_eq!(ui.get_status_notice(), refused);
        // Fixed to a value on the list, Enter takes it and moves down.
        for _ in 0..2 {
            type_text(ui, &char::from(Key::Backspace).to_string());
        }
        type_text(ui, "否");
        type_text(ui, &char::from(Key::Return).to_string());
        with_sheet(&app, |tab| {
            assert!(!tab.view.is_editing());
            assert_eq!(value(tab, "B3").as_deref(), Some("否"));
            assert_eq!(tab.view.selected(), at("B4"));
        });
        // Escape drops a refused entry and the notice.
        type_text(ui, "x");
        type_text(ui, &char::from(Key::Return).to_string());
        assert!(with_sheet(&app, |tab| tab.view.is_editing()));
        type_text(ui, &char::from(Key::Escape).to_string());
        with_sheet(&app, |tab| {
            assert!(!tab.view.is_editing());
            assert_eq!(value(tab, "B4"), None);
            assert!(tab.refusal.is_none());
        });
    }

    #[test]
    fn move_or_copy_asks_where_and_copies_or_moves() {
        let app = app();
        let ui = &app.ui;
        let at = |c: &str| aster_sheets::CellRef::parse(c).unwrap();
        with_sheet(&app, |tab| {
            tab.type_cells(at("B2"), &[vec!["7".to_owned()]], "en");
            tab.add_sheet("Sheet");
            tab.add_sheet("Sheet");
        });
        let names = |app: &App| -> Vec<String> {
            with_sheet(app, |tab| {
                tab.view
                    .workbook()
                    .sheets
                    .iter()
                    .map(|s| s.name.clone())
                    .collect()
            })
        };
        let first = names(&app)[0].clone();
        // The tab's menu item opens the question: the sheets, then "end".
        ui.invoke_sheet_move_copy(0);
        assert!(ui.get_copy_open());
        assert_eq!(ui.get_copy_places().row_count(), 4);
        assert_eq!(ui.get_copy_selected(), 1, "before the next sheet");
        // Without "create a copy" it is a move, to the end.
        ui.set_copy_selected(3);
        ui.invoke_copy_accept();
        assert!(!ui.get_copy_open());
        let moved = names(&app);
        assert_eq!(moved.len(), 3);
        assert_eq!(moved[2], first);
        // Copy the (now last) sheet before the first one.
        ui.invoke_sheet_move_copy(2);
        ui.set_copy_make_copy(true);
        ui.set_copy_selected(0);
        ui.invoke_copy_accept();
        let copied = names(&app);
        assert_eq!(copied.len(), 4);
        assert_eq!(copied[0], format!("{first} (2)"));
        assert_eq!(
            with_sheet(&app, |tab| {
                let sheet = &tab.view.workbook().sheets[0];
                sheet
                    .cell(at("B2"))
                    .map(|c| tab.view.workbook().input_text(c))
            })
            .as_deref(),
            Some("7")
        );
        // The tabs show it, and one undo takes it away again.
        assert_eq!(ui.get_sheet_names().row_count(), 4);
        with_sheet(&app, |tab| {
            tab.undo();
        });
        assert_eq!(names(&app).len(), 3);
        // Cancelling does nothing.
        ui.invoke_sheet_move_copy(0);
        ui.invoke_copy_cancel();
        assert!(!ui.get_copy_open());
        assert_eq!(names(&app).len(), 3);
    }

    #[test]
    fn dragging_a_sheet_tab_moves_the_sheet() {
        let app = app();
        let ui = &app.ui;
        {
            let mut shell = app.shell.borrow_mut();
            let tab = shell.active_sheet().unwrap();
            tab.add_sheet("Sheet");
            tab.add_sheet("Sheet");
            after_sheet_change(ui, &mut shell, Vec::new());
        }
        let tabs: Vec<ElementHandle> =
            ElementHandle::find_by_element_id(ui, "SheetBar::tab").collect();
        assert_eq!(tabs.len(), 3);
        let (x0, y) = center(&tabs[0]);
        let (x2, _) = center(&tabs[2]);
        let steps: Vec<(f32, f32)> = (0..=10)
            .map(|i| (x0 + (x2 - x0) * i as f32 / 10.0, y))
            .collect();
        drag(ui, &steps);
        let names = with_sheet(&app, |tab| {
            tab.view
                .workbook()
                .sheets
                .iter()
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(names, ["Sheet2", "Sheet3", "Sheet1"]);
    }

    #[test]
    fn a_colour_from_the_palette_arrives_while_the_find_field_has_the_keyboard() {
        let app = app();
        let ui = &app.ui;
        with_sheet(&app, |tab| {
            let at = aster_sheets::CellRef::parse("A3").unwrap();
            tab.type_cells(at, &[vec!["東京".to_owned()]], "zh-Hans");
        });
        ui.invoke_menu_find();
        type_text(ui, "京");
        assert_eq!(
            with_sheet(&app, |tab| tab.view.selected()),
            aster_sheets::CellRef::parse("A3").unwrap(),
            "typing in the find field selects the match"
        );
        click(&tool(ui, Command::FillColor));
        let swatches: Vec<ElementHandle> =
            ElementHandle::find_by_element_id(ui, "ToolControl::swatch").collect();
        assert_eq!(swatches.len(), 16, "the palette is open");
        // Yellow, the twelfth colour.
        click(&swatches[11]);
        assert_eq!(cell_style(&app, "A3").fill, Some([0xFF, 0xFF, 0x00, 0xFF]));
    }

    #[test]
    fn new_document_cards_open_real_documents_and_pdf_asks_for_a_file() {
        let app = app();
        let ui = &app.ui;
        let count = || app.shell.borrow().tabs.len();
        let before = count();
        ui.invoke_new_document(DocKind::Slides.index() as i32);
        assert_eq!(count(), before + 1);
        assert!(app.shell.borrow_mut().active_slides().is_some());
        ui.invoke_new_document(DocKind::Sheets.index() as i32);
        assert_eq!(count(), before + 2);
        assert!(app.shell.borrow_mut().active_sheet().is_some());
        // The PDF card opens the file dialog (skipped in tests) and no tab.
        ui.invoke_new_document(DocKind::Pdf.index() as i32);
        assert_eq!(count(), before + 2);
    }

    /// The File menu's items call `new-document` with the kinds the window
    /// holds in properties (the menu items themselves cannot be activated
    /// from a test), so this goes through the same callback and properties.
    #[test]
    fn the_file_menu_makes_word_excel_and_powerpoint_documents() {
        let app = app();
        let ui = &app.ui;
        let kind_of_front_tab = || app.shell.borrow().tabs.active().unwrap().kind;
        let before = app.shell.borrow().tabs.len();
        ui.invoke_new_document(ui.get_writer_kind());
        assert_eq!(kind_of_front_tab(), DocKind::Writer);
        assert!(app.shell.borrow_mut().active_doc().is_some());
        ui.invoke_new_document(ui.get_sheets_kind());
        assert_eq!(kind_of_front_tab(), DocKind::Sheets);
        ui.invoke_new_document(ui.get_slides_kind());
        assert_eq!(kind_of_front_tab(), DocKind::Slides);
        assert_eq!(app.shell.borrow().tabs.len(), before + 3);
        // The labels are set in every language.
        for language in Language::ALL {
            let strings = language.strings();
            assert!(!strings.menu_new_writer.is_empty());
            assert!(!strings.menu_new_sheets.is_empty());
            assert!(!strings.menu_new_slides.is_empty());
        }
    }

    /// A document asked for on the command line is ready for typing when the
    /// window appears, like one made from the start page.
    #[test]
    fn a_word_document_opened_at_start_takes_the_keyboard() {
        assert!(app_opening(DocKind::Writer).ui.get_surface_focused());
    }

    #[test]
    fn a_markdown_document_opened_at_start_takes_the_keyboard() {
        assert!(app_opening(DocKind::Markdown).ui.get_surface_focused());
    }

    /// The sample DOCX opened as a tab, the way a loaded file is.
    fn open_document(app: &App) -> TabId {
        // One folder for the whole run, written once.
        static DOCS: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        let dir = DOCS.get_or_init(|| tempfile::tempdir().unwrap());
        let path = dir.path().join("报告.docx");
        if !path.exists() {
            std::fs::write(&path, docx_sample::sample()).unwrap();
        }
        let loaded = office::load(&path).expect("the document loads");
        let mut shell = app.shell.borrow_mut();
        let id = shell.open_office(path, loaded);
        after_tab_change(&app.ui, &mut shell);
        id
    }

    fn with_doc<T>(app: &App, f: impl FnOnce(&mut DocTab) -> T) -> T {
        let mut shell = app.shell.borrow_mut();
        let tab = shell.active_doc().expect("a Word document in front");
        f(tab)
    }

    fn key(ui: &AppWindow, key: Key) {
        let text = slint::SharedString::from(key);
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }

    #[test]
    fn a_word_document_opens_in_an_editable_tab() {
        let app = app();
        let ui = &app.ui;
        open_document(&app);
        assert_eq!(
            app.shell.borrow().tabs.active().unwrap().kind,
            DocKind::Writer
        );
        assert_eq!(ui.get_viewer(), 4);
        // It can be saved; the editing buttons work, printing does not.
        assert!(ui.get_can_save());
        let items = ui.get_toolbar_items();
        let enabled: Vec<i32> = (0..items.row_count())
            .filter_map(|i| items.row_data(i))
            .filter(|item| item.enabled && item.command >= 0)
            .map(|item| item.command)
            .collect();
        for command in [
            Command::Bold,
            Command::Italic,
            Command::Underline,
            Command::ParagraphStyle,
            Command::FontFamily,
            Command::FontSize,
            Command::TextColor,
            Command::Highlight,
            Command::AlignCenter,
            Command::BulletList,
            Command::IndentMore,
            Command::ZoomIn,
        ] {
            assert!(enabled.contains(&command.id()), "{command:?}");
        }
        assert!(!enabled.contains(&Command::Print.id()));
        assert!(
            !enabled.contains(&Command::Undo.id()),
            "nothing to undo yet"
        );
        // The status bar says the page, the counts, the format and the zoom,
        // and no longer says "read-only".
        assert!(
            ui.get_status_words().contains("1"),
            "{}",
            ui.get_status_words()
        );
        assert_eq!(ui.get_status_format().as_str(), "DOCX");
        assert!(ui.get_status_zoom().ends_with('%'));
        assert!(ui.get_zoom_enabled());
        assert!(
            !ui.get_status_note()
                .contains(app.shell.borrow().language.strings().read_only_note)
        );
        // The outline lists the headings.
        let headings = with_doc(&app, |tab| tab.view.outline().len());
        assert!(headings > 0);
        assert_eq!(ui.get_outline().row_count(), headings);
        // Opening it again goes to the tab it has.
        let before = app.shell.borrow().tabs.len();
        let path = with_doc(&app, |tab| tab.path.clone().expect("a file"));
        let loaded = office::load(&path).expect("it loads again");
        app.shell.borrow_mut().open_office(path, loaded);
        assert_eq!(app.shell.borrow().tabs.len(), before);
    }

    #[test]
    fn typing_in_a_word_document_changes_it_and_marks_the_tab() {
        let app = app();
        let ui = &app.ui;
        open_document(&app);
        ui.invoke_focus_document();
        let document = with_doc(&app, |tab| tab.view.document().clone());
        key(ui, Key::RightArrow);
        key(ui, Key::RightArrow);
        let caret = with_doc(&app, |tab| tab.view.caret().cloned().unwrap());
        assert_eq!(caret.offset, 2);
        key(ui, Key::DownArrow);
        let lower = with_doc(&app, |tab| tab.view.caret().cloned().unwrap());
        assert!(lower > caret);
        assert!(!app.shell.borrow().tabs.active().unwrap().modified);
        type_text(ui, "typed");
        assert!(app.shell.borrow().tabs.active().unwrap().modified);
        assert!(with_doc(&app, |tab| tab
            .view
            .document()
            .plain_text()
            .contains("typed")));
        // The undo buttons come alive; undo goes back to the opened text.
        let items = ui.get_toolbar_items();
        let undo = (0..items.row_count())
            .filter_map(|i| items.row_data(i))
            .find(|item| item.command == Command::Undo.id())
            .unwrap();
        assert!(undo.enabled);
        ui.invoke_edit_undo();
        assert!(aster_writer::edit::same_content(
            &with_doc(&app, |tab| tab.view.document().clone()),
            &document
        ));
        ui.invoke_edit_redo();
        key(ui, Key::Backspace);
        key(ui, Key::Return);
        assert!(with_doc(&app, |tab| !tab
            .view
            .document()
            .plain_text()
            .is_empty()));
        // Select all, copy, and the Format menu's bold.
        command(ui, "a");
        assert!(with_doc(&app, |tab| tab.view.selected_text().len() > 200));
        ui.invoke_sheet_format(0);
        assert!(with_doc(&app, |tab| tab.look().bold));
        key(ui, Key::Escape);
        assert!(!with_doc(&app, |tab| tab.view.has_selection()));
    }

    #[test]
    fn a_new_writer_document_saves_through_the_save_dialog_path() {
        let app = app();
        let ui = &app.ui;
        ui.invoke_new_document(DocKind::Writer.index() as i32);
        ui.invoke_focus_document();
        type_text(ui, "hello");
        let id = app.shell.borrow().tabs.active_id().unwrap();
        let (existing, suggested) = app.shell.borrow_mut().save_target(id).unwrap();
        assert!(existing.is_none());
        assert_eq!(suggested.extension().and_then(|e| e.to_str()), Some("docx"));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("新建.docx");
        {
            let mut shell = app.shell.borrow_mut();
            writer_ui::start_save(ui, &mut shell, id, path.clone(), AfterSave::Nothing);
        }
        // The write runs on a worker thread and comes back through the
        // event loop, which the headless tests do not run: do what it does.
        let job = {
            let mut shell = app.shell.borrow_mut();
            let Some(Content::Doc(tab)) = shell.contents.get_mut(&id) else {
                panic!("a document");
            };
            tab.saving = false;
            tab.begin_save().unwrap()
        };
        let written = job.write(&path).expect("it writes");
        {
            let mut shell = app.shell.borrow_mut();
            let Some(Content::Doc(tab)) = shell.contents.get_mut(&id) else {
                panic!("a document");
            };
            tab.finish_save(&job, &path, Some(written));
            shell.sync_modified();
        }
        assert!(!app.shell.borrow().tabs.active().unwrap().modified);
        let again = aster_ooxml::docx::read(std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(again.plain_text(), "hello");
    }

    #[test]
    fn typed_text_and_enter_wait_for_a_composition_in_a_writer_tab() {
        let app = app();
        let ui = &app.ui;
        ui.invoke_new_document(DocKind::Writer.index() as i32);
        ui.invoke_focus_document();
        type_text(ui, "ab");
        with_doc(&app, |tab| {
            tab.view.ime(ImeEvent::Preedit {
                text: "ni".into(),
                cursor: Some((2, 2)),
            });
        });
        let before = with_doc(&app, |tab| tab.view.document().clone());
        // The keys an automation delivers while the input method has the
        // composition open: letters, Enter, Backspace, Tab.
        type_text(ui, "xy");
        key(ui, Key::Return);
        key(ui, Key::Backspace);
        key(ui, Key::Tab);
        command(ui, "b");
        assert!(with_doc(&app, |tab| tab.view.is_composing()));
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
        // The commit is the only way composed text gets in.
        with_doc(&app, |tab| tab.view.ime(ImeEvent::Commit("你".into())));
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().plain_text()),
            "ab你"
        );
        type_text(ui, "c");
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().plain_text()),
            "ab你c"
        );
    }

    #[test]
    fn a_double_click_on_the_document_does_not_zoom_the_window() {
        let app = app();
        let ui = &app.ui;
        open_document(&app);
        let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
            .next()
            .expect("the document pane");
        let origin = pane.absolute_position();
        // Below the top strip of the page: a double click in the strip enters
        // the header instead of picking a word.
        let at = LogicalPosition::new(origin.x + 200.0, origin.y + 260.0);
        let window = ui.window();
        let before = window.is_maximized();
        window.dispatch_event(WindowEvent::PointerMoved { position: at });
        for _ in 0..2 {
            window.dispatch_event(WindowEvent::PointerPressed {
                position: at,
                button: PointerEventButton::Left,
            });
            window.dispatch_event(WindowEvent::PointerReleased {
                position: at,
                button: PointerEventButton::Left,
            });
        }
        assert_eq!(window.is_maximized(), before);
        // The double click selected a word.
        assert!(with_doc(&app, |tab| tab.view.has_selection()));
    }

    #[test]
    fn find_and_the_outline_work_in_a_word_document() {
        let app = app();
        let ui = &app.ui;
        open_document(&app);
        ui.invoke_menu_find();
        assert!(ui.get_find_open());
        assert!(!ui.get_find_replace());
        ui.invoke_menu_replace();
        assert!(ui.get_find_replace());
        ui.invoke_find_query_edited("the".into());
        let position = ui.get_find_position().to_string();
        assert!(position.contains('9') || position.chars().any(|c| c.is_ascii_digit()));
        let first = with_doc(&app, |tab| tab.view.current_hit());
        ui.invoke_find_next();
        let second = with_doc(&app, |tab| tab.view.current_hit());
        assert_ne!(first, second);
        ui.invoke_find_toggle(0);
        assert!(ui.get_find_case());
        ui.invoke_find_toggle(1);
        assert!(ui.get_find_whole());
        ui.invoke_find_close();
        assert!(!ui.get_find_open());
        assert_eq!(with_doc(&app, |tab| tab.view.hit_count()), 0);
        // A heading in the outline: the caret goes there.
        let last = ui.get_outline().row_count() - 1;
        ui.invoke_outline_clicked(last as i32);
        let (caret, wanted) = with_doc(&app, |tab| {
            (
                tab.view.caret().cloned().unwrap(),
                tab.view.outline().last().unwrap().pos.clone(),
            )
        });
        assert_eq!(caret, wanted);
        let current = ui.get_outline().row_data(last).unwrap();
        assert!(current.current);
    }

    #[test]
    fn zoom_scroll_and_clicks_work_in_a_word_document() {
        let app = app();
        let ui = &app.ui;
        open_document(&app);
        let before = ui.get_status_zoom().to_string();
        ui.invoke_toolbar_command(Command::ZoomIn.id());
        assert_ne!(ui.get_status_zoom().to_string(), before);
        ui.invoke_toolbar_command(Command::ZoomReset.id());
        assert_eq!(ui.get_status_zoom().as_str(), "100%");
        // A drag over the page selects text.
        let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
            .next()
            .expect("the document pane");
        let origin = pane.absolute_position();
        let (x, y) = with_doc(&app, |tab| {
            let scale = f64::from(tab.view.size().2);
            let pos = tab.view.document().start().unwrap();
            let (cx, cy, _, ch) = tab.view.caret_rect().unwrap();
            let _ = pos;
            ((cx / scale) as f32, ((cy + ch / 2.0) / scale) as f32)
        });
        drag(
            ui,
            &[
                (origin.x + x, origin.y + y),
                (origin.x + x + 40.0, origin.y + y),
                (origin.x + x + 200.0, origin.y + y + 2.0),
            ],
        );
        assert!(with_doc(&app, |tab| tab.view.has_selection()));
        assert!(with_doc(&app, |tab| !tab.view.selected_text().is_empty()));
    }

    // --- Tables, links, pictures, export and saving in a Word document ---

    /// A 1 by 1 pixel PNG file.
    const DOT_PNG: [u8; 70] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64,
        0x60, 0xf8, 0x5f, 0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    /// A new Word document in front, with the keyboard.
    fn new_writer(app: &App) {
        app.ui.invoke_new_document(DocKind::Writer.index() as i32);
        app.ui.invoke_focus_document();
    }

    /// Save the Word document in front the way the save path does (the
    /// write runs on a worker thread in the window, here it is done at
    /// once), and read the file back.
    fn save_and_read(app: &App, dir: &std::path::Path, name: &str) -> aster_writer::Document {
        let path = dir.join(name);
        let id = app.shell.borrow().tabs.active_id().unwrap();
        let job = {
            let mut shell = app.shell.borrow_mut();
            let Some(Content::Doc(tab)) = shell.contents.get_mut(&id) else {
                panic!("a document");
            };
            tab.saving = false;
            tab.begin_save().unwrap()
        };
        let written = job.write(&path).expect("it writes");
        {
            let mut shell = app.shell.borrow_mut();
            let Some(Content::Doc(tab)) = shell.contents.get_mut(&id) else {
                panic!("a document");
            };
            tab.finish_save(&job, &path, Some(written));
            shell.sync_modified();
        }
        let mut document = aster_ooxml::docx::read(std::fs::read(&path).unwrap()).unwrap();
        document.renumber();
        document
    }

    fn first_table(document: &aster_writer::Document) -> Option<&aster_writer::Table> {
        document.body.blocks.iter().find_map(|b| b.as_table())
    }

    fn tab_modified(app: &App) -> bool {
        app.shell.borrow().tabs.active().unwrap().modified
    }

    #[test]
    fn the_insert_table_dialog_makes_a_table_and_the_table_menu_follows_the_caret() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "hello");
        assert!(!ui.get_in_table());
        // The toolbar button is on, and opens the dialog with a start.
        let items = ui.get_toolbar_items();
        let enabled: Vec<i32> = (0..items.row_count())
            .filter_map(|i| items.row_data(i))
            .filter(|item| item.enabled)
            .map(|item| item.command)
            .collect();
        for command in [
            Command::InsertTable,
            Command::InsertLink,
            Command::InsertImage,
        ] {
            assert!(enabled.contains(&command.id()), "{command:?}");
        }
        ui.invoke_toolbar_command(Command::InsertTable.id());
        assert!(ui.get_table_open());
        assert_eq!(ui.get_table_rows().as_str(), "3");
        assert_eq!(ui.get_table_columns().as_str(), "3");
        // Something that is not a number, or 0, keeps it open; Escape (its
        // cancel) closes it and does nothing.
        // The dialog says why, with the Word limits.
        let said = i18n::fill(
            &i18n::fill(
                app.shell.borrow().language.strings().table_err_size,
                "rows",
                "10000",
            ),
            "columns",
            "63",
        );
        ui.set_table_rows("x".into());
        ui.invoke_table_accept();
        assert!(ui.get_table_open());
        assert_eq!(ui.get_table_problem().as_str(), said);
        ui.set_table_problem("".into());
        ui.set_table_rows("0".into());
        ui.invoke_table_accept();
        assert!(ui.get_table_open());
        assert_eq!(ui.get_table_problem().as_str(), said);
        ui.invoke_table_cancel();
        assert!(!ui.get_table_open());
        assert!(with_doc(&app, |tab| first_table(tab.view.document()).is_none()));
        // The menu item opens it too.
        ui.invoke_format(10);
        assert!(ui.get_table_open());
        ui.set_table_rows("2".into());
        ui.set_table_columns("4".into());
        ui.invoke_table_accept();
        assert!(!ui.get_table_open());
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).expect("a table");
            assert_eq!((table.rows.len(), table.columns.len()), (2, 4));
            assert!(tab.view.in_table());
        });
        assert!(ui.get_in_table(), "the table items of the menu are on");
        assert!(tab_modified(&app));

        // Rows and columns from the menu (codes 30 to 35, 39).
        ui.invoke_format(31);
        ui.invoke_format(33);
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).unwrap();
            assert_eq!((table.rows.len(), table.columns.len()), (3, 5));
        });
        ui.invoke_format(30);
        ui.invoke_format(32);
        ui.invoke_format(34);
        ui.invoke_format(35);
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).unwrap();
            assert_eq!((table.rows.len(), table.columns.len()), (3, 5));
        });

        // Tab walks the cells, and in the last one adds a row.
        ui.invoke_edit_undo();
        ui.invoke_edit_undo();
        ui.invoke_edit_undo();
        ui.invoke_edit_undo();
        ui.invoke_edit_undo();
        ui.invoke_edit_undo();
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).unwrap();
            assert_eq!((table.rows.len(), table.columns.len()), (2, 4));
        });
        ui.invoke_edit_redo();
        ui.invoke_edit_undo();
        let cells = 2 * 4;
        for _ in 0..cells - 1 {
            key(ui, Key::Tab);
        }
        with_doc(&app, |tab| {
            assert_eq!(first_table(tab.view.document()).unwrap().rows.len(), 2);
        });
        key(ui, Key::Tab);
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).unwrap();
            assert_eq!(table.rows.len(), 3, "Tab in the last cell adds a row");
            let caret = tab.view.caret().cloned().unwrap();
            assert_eq!(
                caret.path.in_cell().map(|(_, r, c, _)| (r, c)),
                Some((2, 0))
            );
        });

        // It is saved and read back.
        let dir = tempfile::tempdir().unwrap();
        let read = save_and_read(&app, dir.path(), "表.docx");
        let table = first_table(&read).expect("the table is in the file");
        assert_eq!((table.rows.len(), table.columns.len()), (3, 4));
        assert!(aster_writer::edit::check_table(table).is_ok());

        // The whole table goes, and comes back with undo; with the caret
        // out of the table the items are off.
        ui.invoke_format(39);
        assert!(with_doc(&app, |tab| first_table(tab.view.document()).is_none()));
        assert!(!ui.get_in_table());
        ui.invoke_edit_undo();
        assert!(ui.get_in_table());
        ui.invoke_format(39);
        key(ui, Key::RightArrow);
        // No table at the caret: the items do nothing.
        let before = with_doc(&app, |tab| tab.view.document().clone());
        for code in [30, 31, 32, 33, 34, 35, 39] {
            ui.invoke_format(code);
        }
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
    }

    #[test]
    fn the_link_dialog_sets_changes_and_removes_a_link_in_a_word_document() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "see the site now");
        with_doc(&app, |tab| {
            let a = tab.view.document().start().unwrap();
            let mut b = a.clone();
            let mut c = a.clone();
            b.offset = 4;
            c.offset = 12;
            tab.view.set_selection(b, c);
        });
        // Ctrl+K is the menu item (code 8); the dialog starts from the
        // selected text.
        ui.invoke_format(8);
        assert!(ui.get_link_open());
        assert!(!ui.get_link_image());
        assert_eq!(ui.get_link_label().as_str(), "the site");
        assert_eq!(ui.get_link_address().as_str(), "");
        // Cancel does nothing.
        let before = with_doc(&app, |tab| tab.view.document().clone());
        ui.invoke_link_cancel();
        assert!(!ui.get_link_open());
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
        ui.invoke_toolbar_command(Command::InsertLink.id());
        assert!(ui.get_link_open());
        ui.set_link_address("https://example.com/".into());
        ui.invoke_link_accept();
        assert!(!ui.get_link_open());
        assert!(tab_modified(&app));
        let link = |app: &App| {
            with_doc(app, |tab| {
                tab.view
                    .document()
                    .paragraphs()
                    .iter()
                    .flat_map(|(_, p)| p.runs.iter())
                    .filter(|r| r.link.is_some())
                    .map(|r| (r.text.clone(), r.link.as_ref().unwrap().target.clone()))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            link(&app),
            vec![("the site".to_owned(), "https://example.com/".to_owned())]
        );
        // Reopened with the caret inside the link: text and address are the
        // link's. Changing both rewrites it.
        with_doc(&app, |tab| {
            let mut at = tab.view.document().start().unwrap();
            at.offset = 6;
            tab.view.go_to(&at);
        });
        ui.invoke_format(8);
        assert_eq!(ui.get_link_label().as_str(), "the site");
        assert_eq!(ui.get_link_address().as_str(), "https://example.com/");
        ui.set_link_label("the docs".into());
        ui.set_link_address("https://docs.example.com/".into());
        ui.invoke_link_accept();
        assert_eq!(
            link(&app),
            vec![(
                "the docs".to_owned(),
                "https://docs.example.com/".to_owned()
            )]
        );
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().plain_text()),
            "see the docs now"
        );
        let dir = tempfile::tempdir().unwrap();
        let read = save_and_read(&app, dir.path(), "链接.docx");
        let saved: Vec<String> = read
            .paragraphs()
            .iter()
            .flat_map(|(_, p)| p.runs.iter())
            .filter_map(|r| r.link.as_ref().map(|l| l.target.clone()))
            .collect();
        assert_eq!(saved, ["https://docs.example.com/"]);
        // An empty address removes it.
        with_doc(&app, |tab| {
            let mut at = tab.view.document().start().unwrap();
            at.offset = 6;
            tab.view.go_to(&at);
        });
        ui.invoke_format(8);
        ui.set_link_address("".into());
        ui.invoke_link_accept();
        assert!(link(&app).is_empty());
        assert!(tab_modified(&app));
        ui.invoke_edit_undo();
        assert_eq!(link(&app).len(), 1);
        assert!(!tab_modified(&app), "back to what was saved");
        // A link dialog of a Markdown tab is not taken for this one.
        ui.invoke_new_document(DocKind::Markdown.index() as i32);
        ui.invoke_format(8);
        assert!(ui.get_link_open());
        ui.invoke_link_cancel();
    }

    #[test]
    fn links_open_only_where_the_platform_allows_and_bookmarks_do_nothing() {
        assert!(writer_ui::open_address("#section").is_ok());
        assert!(matches!(
            writer_ui::open_address("file:///etc/hosts"),
            Err(aster_platform::links::OpenError::Refused)
        ));
    }

    #[test]
    fn a_picture_file_is_put_in_the_document_or_refused_with_the_reason() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "ab");
        let id = app.shell.borrow().tabs.active_id().unwrap();
        let path = std::path::Path::new("点.png");
        let size = aster_shell::writer_tab::read_picture(&DOT_PNG).expect("a picture");
        assert_eq!(size, (1, 1));
        {
            let mut shell = app.shell.borrow_mut();
            writer_ui::place_picture(ui, &mut shell, id, path, Ok((DOT_PNG.to_vec(), size)));
        }
        let text = with_doc(&app, |tab| tab.view.document().plain_text());
        assert_eq!(text, "ab\u{FFFC}");
        assert!(tab_modified(&app));
        let dir = tempfile::tempdir().unwrap();
        let read = save_and_read(&app, dir.path(), "图.docx");
        let drawings = read
            .paragraphs()
            .iter()
            .flat_map(|(_, p)| p.runs.iter())
            .filter(|r| matches!(r.kind, aster_writer::Inline::Drawing(_)))
            .count();
        assert_eq!(drawings, 1);
        // Undo takes it out and the tab is as saved before it.
        ui.invoke_edit_undo();
        assert_eq!(with_doc(&app, |tab| tab.view.document().plain_text()), "ab");
        // Why not: the strings are the document's own.
        type Said = fn(&i18n::Strings) -> &'static str;
        let cases: [(aster_shell::writer_tab::PictureProblem, Said); 2] = [
            (aster_shell::writer_tab::PictureProblem::NotAPicture, |s| {
                s.doc_picture_failed_body
            }),
            (aster_shell::writer_tab::PictureProblem::TooLarge, |s| {
                s.picture_too_large_body
            }),
        ];
        for (problem, expected) in cases {
            {
                let mut shell = app.shell.borrow_mut();
                writer_ui::place_picture(ui, &mut shell, id, path, Err(problem));
            }
            let strings = app.shell.borrow().language.strings();
            assert_eq!(ui.get_dialog_kind(), 2);
            assert_eq!(ui.get_dialog_body().as_str(), expected(strings));
            assert!(ui.get_dialog_title().contains("点.png"));
            ui.invoke_dialog_cancel();
        }
        assert!(
            ui.get_dialog_kind() == 0,
            "the message is dismissed for the next one"
        );
    }

    #[test]
    fn a_word_document_exports_as_a_pdf_file() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "你好 hello");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("导出.pdf");
        // The dialog and the worker thread need the event loop; this is
        // what the worker does with what the dialog gave.
        let job = with_doc(&app, |tab| tab.pdf_job("导出"));
        writer_ui::write_pdf(&job, &path).expect("it exports");
        let bytes = std::fs::read(&path).unwrap();
        assert!(
            bytes.starts_with(b"%PDF"),
            "{:?}",
            &bytes[..8.min(bytes.len())]
        );
        assert!(bytes.len() > 500);
        // A folder that is not there is an error, as the export of a
        // Markdown document reports it.
        let missing = dir.path().join("无").join("x.pdf");
        assert!(writer_ui::write_pdf(&job, &missing).is_err());
        {
            let mut shell = app.shell.borrow_mut();
            writer_ui::export_failed(ui, &mut shell, &missing, "disk".into());
        }
        assert_eq!(ui.get_dialog_kind(), 2);
        assert_eq!(ui.get_dialog_body().as_str(), "disk");
        ui.invoke_dialog_cancel();
        // The suggestion for the dialog is the document's name with .pdf.
        let id = app.shell.borrow().tabs.active_id().unwrap();
        let (existing, suggested) = app.shell.borrow_mut().save_target(id).unwrap();
        assert!(existing.is_none());
        assert_eq!(
            suggested
                .with_extension("pdf")
                .extension()
                .and_then(|e| e.to_str()),
            Some("pdf")
        );
    }

    #[test]
    fn saving_keeps_the_undo_history_and_undoing_to_the_saved_state_clears_the_mark() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "one");
        assert!(tab_modified(&app));
        let dir = tempfile::tempdir().unwrap();
        let read = save_and_read(&app, dir.path(), "存.docx");
        assert_eq!(read.plain_text(), "one");
        assert!(!tab_modified(&app));
        assert!(
            with_doc(&app, |tab| tab.view.can_undo()),
            "saving keeps the history"
        );
        key(ui, Key::Return);
        type_text(ui, "two");
        assert!(tab_modified(&app));
        // Undo goes back through typing and Enter to the saved text: the
        // mark goes; one step further it is back.
        ui.invoke_edit_undo();
        ui.invoke_edit_undo();
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().plain_text()),
            "one"
        );
        assert!(!tab_modified(&app));
        ui.invoke_edit_undo();
        assert!(tab_modified(&app), "before the save is not the saved file");
        ui.invoke_edit_redo();
        assert!(!tab_modified(&app));
        // Saving again goes on from the same bytes and writes what is there.
        ui.invoke_edit_redo();
        ui.invoke_edit_redo();
        assert!(tab_modified(&app));
        let read = save_and_read(&app, dir.path(), "存.docx");
        assert_eq!(read.plain_text(), "one\ntwo");
        assert!(!tab_modified(&app));
        assert!(with_doc(&app, |tab| tab.view.can_undo()));
    }

    /// The text the status bar shows after the kind of document.
    fn status_note(ui: &AppWindow) -> String {
        ui.get_status_note().to_string()
    }

    #[test]
    fn headers_footers_and_notes_are_entered_from_the_menus_and_named_in_the_status_bar() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "body text");
        let strings = app.shell.borrow().language.strings();
        assert_eq!(ui.get_doc_story(), 0);
        assert_eq!(status_note(ui), "");
        // Edit header: the caret is in the header, which says so.
        ui.invoke_format(40);
        assert_eq!(ui.get_doc_story(), 1);
        assert_eq!(status_note(ui), strings.story_header);
        type_text(ui, "Top");
        // A page number goes in there too, and a footnote does not.
        ui.invoke_format(43);
        let notes = with_doc(&app, |tab| tab.view.document().footnotes.notes.len());
        ui.invoke_format(14);
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().footnotes.notes.len()),
            notes,
            "no footnotes in a header"
        );
        let header = with_doc(&app, |tab| {
            tab.view
                .document()
                .marginals
                .iter()
                .map(|story| {
                    aster_writer::paragraphs_of(&story.blocks)
                        .iter()
                        .map(|(_, p)| p.text())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
        });
        assert!(
            header.iter().any(|text| text.starts_with("Top")),
            "{header:?}"
        );
        assert!(
            with_doc(&app, |tab| tab.view.document().plain_text()) == "body text",
            "the body is as it was"
        );
        // The menu's back to the body, and Esc, both leave.
        ui.invoke_format(42);
        assert_eq!(ui.get_doc_story(), 0);
        assert_eq!(status_note(ui), "");
        ui.invoke_format(41);
        assert_eq!(ui.get_doc_story(), 1);
        assert_eq!(status_note(ui), strings.story_footer);
        key(ui, Key::Escape);
        assert_eq!(ui.get_doc_story(), 0);
        assert!(with_doc(&app, |tab| !tab.view.in_marginal()));
        // Back in the body a footnote takes the caret into the note.
        ui.invoke_format(14);
        assert_eq!(ui.get_doc_story(), 2);
        assert_eq!(status_note(ui), strings.story_footnote);
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().footnotes.notes.len()),
            notes + 1
        );
        // Not another one from inside the note, and no page number either.
        let in_note = with_doc(&app, |tab| tab.view.document().clone());
        ui.invoke_format(14);
        ui.invoke_format(43);
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), in_note);
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().footnotes.notes.len()),
            notes + 1
        );
        // A click in the body is back in it.
        with_doc(&app, |tab| {
            let at = tab.view.document().start().unwrap();
            tab.view.go_to(&at);
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        assert_eq!(ui.get_doc_story(), 0);
        assert_eq!(status_note(ui), "");
        // Back to the body does nothing in the body.
        let before = with_doc(&app, |tab| tab.view.document().clone());
        ui.invoke_format(42);
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
        assert!(tab_modified(&app));
    }

    #[test]
    fn merging_splitting_and_unmerging_cells_from_the_table_menu() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        ui.invoke_format(10);
        ui.set_table_rows("2".into());
        ui.set_table_columns("2".into());
        ui.invoke_table_accept();
        let table_index = with_doc(&app, |tab| {
            tab.view
                .document()
                .body
                .blocks
                .iter()
                .position(|b| b.as_table().is_some())
                .expect("a table")
        });
        let cell = |row: usize, column: usize| {
            aster_writer::Pos::new(
                aster_writer::Path::body(table_index).cell_block(row, column, 0),
                0,
            )
        };
        let select = |from: aster_writer::Pos, to: aster_writer::Pos| {
            with_doc(&app, |tab| tab.view.set_selection(from, to));
            writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        };
        // In one cell: nothing to merge, a split is possible, nothing to
        // unmerge.
        select(cell(0, 0), cell(0, 0));
        assert!(ui.get_in_table());
        assert!(!ui.get_doc_can_merge());
        assert!(ui.get_doc_can_split());
        assert!(!ui.get_doc_can_unmerge());
        ui.invoke_format(44);
        ui.invoke_format(46);
        // Two cells side by side: merged into one.
        select(cell(0, 0), cell(0, 1));
        assert!(ui.get_doc_can_merge());
        ui.invoke_format(44);
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).unwrap();
            assert_eq!(table.rows[0].cells.len(), 1);
            assert_eq!(table.rows[0].cells[0].span, 2);
        });
        assert!(ui.get_doc_can_unmerge(), "the caret is in the merged cell");
        assert!(!ui.get_doc_can_merge());
        // Unmerging takes it apart again.
        ui.invoke_format(46);
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).unwrap();
            assert_eq!(table.rows[0].cells.len(), 2);
        });
        assert!(!ui.get_doc_can_unmerge());
        // Split cell asks how: nothing happens for numbers that are not
        // numbers; cancel leaves the table as it is.
        select(cell(1, 0), cell(1, 0));
        let before = with_doc(&app, |tab| tab.view.document().clone());
        ui.invoke_format(45);
        assert!(ui.get_split_open());
        assert_eq!(ui.get_split_columns().as_str(), "2");
        assert_eq!(ui.get_split_rows().as_str(), "1");
        ui.set_split_columns("x".into());
        ui.invoke_split_accept();
        assert!(ui.get_split_open());
        ui.set_split_columns("0".into());
        ui.invoke_split_accept();
        assert!(ui.get_split_open());
        ui.invoke_split_cancel();
        assert!(!ui.get_split_open());
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
        // Three columns by two rows.
        ui.invoke_format(45);
        ui.set_split_columns("3".into());
        ui.set_split_rows("2".into());
        ui.invoke_split_accept();
        assert!(!ui.get_split_open());
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).unwrap();
            assert!(table.rows.len() > 2, "rows were added");
        });
        // One undo step for it.
        ui.invoke_edit_undo();
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
        // Outside a table the split dialog does not open, and nothing is
        // merged.
        with_doc(&app, |tab| {
            tab.view
                .move_caret(aster_surface::doc_view::Move::DocEnd, false);
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        for code in [44, 45, 46] {
            ui.invoke_format(code);
        }
        assert!(!ui.get_split_open() || !ui.get_in_table());
        ui.invoke_split_cancel();
    }

    #[test]
    fn the_cell_items_follow_the_views_queries_while_tracking() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        ui.invoke_format(10);
        ui.set_table_rows("2".into());
        ui.set_table_columns("2".into());
        ui.invoke_table_accept();
        with_doc(&app, |tab| tab.view.set_tracking(true));
        let table_index = with_doc(&app, |tab| {
            tab.view
                .document()
                .body
                .blocks
                .iter()
                .position(|b| b.as_table().is_some())
                .expect("a table")
        });
        for (from, to) in [((0, 0), (0, 0)), ((0, 0), (0, 1)), ((0, 0), (1, 1))] {
            let at = |(row, column): (usize, usize)| {
                aster_writer::Pos::new(
                    aster_writer::Path::body(table_index).cell_block(row, column, 0),
                    0,
                )
            };
            with_doc(&app, |tab| tab.view.set_selection(at(from), at(to)));
            writer_ui::after_move(ui, &mut app.shell.borrow_mut());
            let (merge, split, unmerge) = with_doc(&app, |tab| {
                (
                    tab.view.can_merge_cells(),
                    tab.view.can_split_cell(2, 1) || tab.view.can_split_cell(1, 2),
                    tab.view.can_unmerge_cell(),
                )
            });
            assert_eq!(ui.get_doc_can_merge(), merge, "{from:?} {to:?}");
            assert_eq!(ui.get_doc_can_split(), split, "{from:?} {to:?}");
            assert_eq!(ui.get_doc_can_unmerge(), unmerge, "{from:?} {to:?}");
            // What the view refuses does nothing.
            let before = with_doc(&app, |tab| tab.view.revision());
            for (code, allowed) in [(44, merge), (46, unmerge)] {
                if !allowed {
                    ui.invoke_format(code);
                    assert_eq!(with_doc(&app, |tab| tab.view.revision()), before);
                }
            }
        }
    }

    #[test]
    fn the_wrap_menu_follows_the_selected_picture_and_changes_how_it_sits() {
        use aster_surface::doc_view::PictureLayout;
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "ab");
        let id = app.shell.borrow().tabs.active_id().unwrap();
        let size = aster_shell::writer_tab::read_picture(&DOT_PNG).unwrap();
        {
            let mut shell = app.shell.borrow_mut();
            writer_ui::place_picture(
                ui,
                &mut shell,
                id,
                std::path::Path::new("点.png"),
                Ok((DOT_PNG.to_vec(), size)),
            );
        }
        let object = |app: &App| {
            with_doc(app, |tab| {
                let start = tab.view.document().start().unwrap();
                let mut a = start.clone();
                let mut b = start;
                a.offset = 2;
                b.offset = 2 + aster_writer::OBJECT.len();
                tab.view.set_selection(a, b);
            });
            writer_ui::after_move(&app.ui, &mut app.shell.borrow_mut());
        };
        // Nothing selected: no wrap is marked or can be asked for.
        assert_eq!(ui.get_doc_wrap(), -1);
        object(&app);
        assert_eq!(ui.get_doc_wrap(), 0, "a new picture is in the line");
        let layouts = [
            PictureLayout::Inline,
            PictureLayout::Square,
            PictureLayout::Tight,
            PictureLayout::TopAndBottom,
            PictureLayout::BehindText,
            PictureLayout::InFrontOfText,
        ];
        for (index, layout) in layouts.into_iter().enumerate().skip(1) {
            ui.invoke_format(50 + index as i32);
            assert_eq!(ui.get_doc_wrap(), index as i32);
            assert_eq!(
                with_doc(&app, |tab| tab.view.picture_layout()),
                Some(layout)
            );
        }
        ui.invoke_format(50);
        assert_eq!(ui.get_doc_wrap(), 0);
        // Undo goes step by step; the check mark follows.
        ui.invoke_edit_undo();
        assert_eq!(ui.get_doc_wrap(), 5);
        // With the caret in the text, the menu is off again, and a wrap
        // asked for anyway changes nothing.
        with_doc(&app, |tab| {
            let at = tab.view.document().start().unwrap();
            tab.view.go_to(&at);
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        assert_eq!(ui.get_doc_wrap(), -1);
        let before = with_doc(&app, |tab| tab.view.document().clone());
        ui.invoke_format(51);
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
    }

    /// The text the toolbar's font size box shows.
    fn shown_font_size(app: &App) -> String {
        use slint::Model;
        let items = app.ui.get_toolbar_items();
        (0..items.row_count())
            .filter_map(|i| items.row_data(i))
            .find(|item| item.command == Command::FontSize.id())
            .expect("a font size box")
            .text
            .to_string()
    }

    #[test]
    fn the_toolbar_follows_a_click_into_a_paragraph_with_another_look() {
        use aster_writer::{Block, Paragraph, Path, Pos, Run, RunLook};
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        let paragraph = |size: f32| {
            let look = RunLook {
                size,
                ..RunLook::default()
            };
            Block::paragraph(Paragraph {
                runs: vec![Run::text("some text", look.clone())],
                base: look.clone(),
                mark: look,
                ..Paragraph::default()
            })
        };
        with_doc(&app, |tab| {
            tab.view.edit_document(|doc, _| {
                doc.body.blocks = vec![paragraph(12.0), paragraph(30.0)];
                doc.renumber();
                Some(aster_writer::edit::Selection::caret(Pos::new(
                    Path::body(0),
                    0,
                )))
            });
        });
        writer_ui::after_edit(ui, &mut app.shell.borrow_mut());
        assert_eq!(shown_font_size(&app), "12");
        // Where each paragraph's caret is (moved without scrolling), with
        // the caret back in the first one and the window not told.
        let place = |app: &App, n: usize| {
            with_doc(app, |tab| {
                let at = Pos::new(Path::body(n), 2);
                tab.view.set_selection(at.clone(), at);
                let (x, y, _, h) = tab.view.caret_rect().expect("a caret");
                (x, y + h / 2.0)
            })
        };
        let (first, second) = (place(&app, 0), place(&app, 1));
        assert!(second.1 > first.1 + 5.0, "{first:?} {second:?}");
        with_doc(&app, |tab| {
            let at = Pos::new(Path::body(0), 0);
            tab.view.set_selection(at.clone(), at);
        });
        // A press in the second, and no key at all.
        click_document(&app, second);
        assert_eq!(shown_font_size(&app), "30");
        // And back.
        click_document(&app, first);
        assert_eq!(shown_font_size(&app), "12");
    }

    /// The six check marks of the picture wrap menu.
    fn wrap_marks(ui: &AppWindow) -> [bool; 6] {
        [
            ui.get_mark_wrap_0(),
            ui.get_mark_wrap_1(),
            ui.get_mark_wrap_2(),
            ui.get_mark_wrap_3(),
            ui.get_mark_wrap_4(),
            ui.get_mark_wrap_5(),
        ]
    }

    /// Flip the check mark of the wrap item `index` as Slint does when the
    /// item is chosen (`checked` is set to its opposite before `activated`
    /// runs). The test window has no native menu to choose from, so this is
    /// done by hand here, in the properties the items are bound to.
    fn slint_flips_wrap_mark(ui: &AppWindow, index: usize) {
        match index {
            0 => ui.set_mark_wrap_0(!ui.get_mark_wrap_0()),
            1 => ui.set_mark_wrap_1(!ui.get_mark_wrap_1()),
            2 => ui.set_mark_wrap_2(!ui.get_mark_wrap_2()),
            3 => ui.set_mark_wrap_3(!ui.get_mark_wrap_3()),
            4 => ui.set_mark_wrap_4(!ui.get_mark_wrap_4()),
            _ => ui.set_mark_wrap_5(!ui.get_mark_wrap_5()),
        }
    }

    #[test]
    fn the_menu_marks_follow_the_state_whatever_the_menu_item_did() {
        use aster_surface::doc_view::PictureLayout;
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "ab");
        let id = app.shell.borrow().tabs.active_id().unwrap();
        let size = aster_shell::writer_tab::read_picture(&DOT_PNG).unwrap();
        {
            let mut shell = app.shell.borrow_mut();
            writer_ui::place_picture(
                ui,
                &mut shell,
                id,
                std::path::Path::new("点.png"),
                Ok((DOT_PNG.to_vec(), size)),
            );
        }
        with_doc(&app, |tab| {
            let start = tab.view.document().start().unwrap();
            let mut a = start.clone();
            let mut b = start;
            a.offset = 2;
            b.offset = 2 + aster_writer::OBJECT.len();
            tab.view.set_selection(a, b);
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        let epoch = |ui: &AppWindow| ui.get_menu_epoch().to_rgba8().map(|b| b.as_slice()[0]);
        // In the line, then square, top and bottom, tight, and tight again
        // (which changes nothing): one mark, the picture's layout.
        let layouts = [
            PictureLayout::Inline,
            PictureLayout::Square,
            PictureLayout::Tight,
            PictureLayout::TopAndBottom,
        ];
        for index in [0usize, 1, 3, 2, 2] {
            let before = epoch(ui);
            slint_flips_wrap_mark(ui, index);
            ui.invoke_format(50 + index as i32);
            ui.invoke_menu_marks();
            let marks = wrap_marks(ui);
            assert_eq!(marks.iter().filter(|m| **m).count(), 1, "{marks:?}");
            assert!(marks[index], "{marks:?} after {index}");
            assert_eq!(
                with_doc(&app, |tab| tab.view.picture_layout()),
                Some(layouts[[0usize, 1, 2, 3].iter().position(|i| *i == index).unwrap()])
            );
            assert_ne!(
                epoch(ui),
                before,
                "every activation makes the native items be built anew"
            );
        }
        // With nothing selected, a wrap item asked for anyway is refused and
        // no mark is left on.
        with_doc(&app, |tab| {
            let at = tab.view.document().start().unwrap();
            tab.view.go_to(&at);
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        assert_eq!(wrap_marks(ui), [false; 6]);
        slint_flips_wrap_mark(ui, 4);
        ui.invoke_format(54);
        ui.invoke_menu_marks();
        assert_eq!(wrap_marks(ui), [false; 6]);
    }

    #[test]
    fn the_comments_mark_follows_the_panel_and_its_close_button() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        make_reviewed(&app);
        assert!(!ui.get_mark_comments());
        // Chosen in the menu: Slint flips the mark (done by hand here, see
        // `slint_flips_wrap_mark`), the command opens the panel.
        let choose = |ui: &AppWindow| {
            ui.set_mark_comments(!ui.get_mark_comments());
            ui.invoke_review(7);
            ui.invoke_menu_marks();
        };
        choose(ui);
        assert!(ui.get_comments_open());
        assert!(ui.get_mark_comments());
        // Closed by the panel's own button: the mark goes off.
        ui.invoke_comments_close();
        assert!(!ui.get_comments_open());
        assert!(!ui.get_mark_comments());
        // And the menu opens it again, and closes it.
        choose(ui);
        assert!(ui.get_comments_open());
        assert!(ui.get_mark_comments());
        choose(ui);
        assert!(!ui.get_comments_open());
        assert!(!ui.get_mark_comments());
        // The markup item is a mark of its own.
        assert!(ui.get_mark_markup());
        ui.set_mark_markup(!ui.get_mark_markup());
        ui.invoke_review(0);
        ui.invoke_menu_marks();
        assert!(!ui.get_mark_markup());
        assert!(!with_doc(&app, |tab| tab.view.show_markup()));
    }

    #[test]
    fn the_comments_panel_scrolls_to_the_comment_that_was_clicked_in_the_text() {
        use aster_writer::{
            Annotation, Block, Comment, Inline, Paragraph, Path, Pos, Run, RunLook,
        };
        use std::sync::Arc;
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        let look = RunLook {
            size: 12.0,
            ..RunLook::default()
        };
        let marker = |annotation: Annotation| {
            let mut run = Run::object(Inline::Marker, look.clone());
            run.annotation = Some(annotation);
            run
        };
        let count = 12;
        with_doc(&app, |tab| {
            tab.view.edit_document(|doc, _| {
                doc.body.blocks = (0..count)
                    .map(|i| {
                        Block::paragraph(Paragraph {
                            runs: vec![
                                marker(Annotation::CommentStart(i + 1)),
                                Run::text(format!("text {i}"), look.clone()),
                                marker(Annotation::CommentEnd(i + 1)),
                                marker(Annotation::CommentReference(i + 1)),
                            ],
                            base: look.clone(),
                            mark: look.clone(),
                            ..Paragraph::default()
                        })
                    })
                    .collect();
                doc.comments = (0..count)
                    .map(|i| {
                        Arc::new(Comment {
                            id: i + 1,
                            author: "Cy".into(),
                            initials: "C".into(),
                            date: None,
                            // Rows of different heights.
                            paragraphs: vec![
                                "a comment that is long enough to wrap "
                                    .repeat(1 + (i as usize % 3) * 3),
                            ],
                            rich: false,
                        })
                    })
                    .collect();
                doc.renumber();
                Some(aster_writer::edit::Selection::caret(Pos::new(
                    Path::body(0),
                    0,
                )))
            });
        });
        writer_ui::after_edit(ui, &mut app.shell.borrow_mut());
        ui.invoke_review(7);
        assert_eq!(ui.get_comments().row_count(), count as usize);
        let settle = || slint::platform::update_timers_and_animations();
        settle();
        assert_eq!(ui.get_comments_scroll(), 0.0);
        let click_comment = |id: i64| {
            let at = find_point(&app, |view, x, y| view.comment_at(x, y) == Some(id));
            click_document(&app, at);
            settle();
        };
        // The last comment's row is below the fold: the list goes there.
        click_comment(count);
        let down = ui.get_comments_scroll();
        assert!(down < 0.0, "the list scrolled: {down}");
        // One that is in view is not scrolled to.
        click_comment(count - 1);
        let near = ui.get_comments_scroll();
        assert!(near >= down && near <= 0.0, "{near} after {down}");
        // The first: back at the top.
        click_comment(1);
        assert_eq!(ui.get_comments_scroll(), 0.0);
        // And the next one on the first screen leaves it there.
        click_comment(2);
        assert_eq!(ui.get_comments_scroll(), 0.0);
    }

    #[test]
    fn the_links_of_a_comment_lie_inside_its_card() {
        use aster_writer::{
            Annotation, Block, Comment, Inline, Paragraph, Path, Pos, Run, RunLook,
        };
        use std::sync::Arc;
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        let look = RunLook {
            size: 12.0,
            ..RunLook::default()
        };
        let marker = |annotation: Annotation| {
            let mut run = Run::object(Inline::Marker, look.clone());
            run.annotation = Some(annotation);
            run
        };
        let count = 3;
        with_doc(&app, |tab| {
            tab.view.edit_document(|doc, _| {
                doc.body.blocks = (0..count)
                    .map(|i| {
                        Block::paragraph(Paragraph {
                            runs: vec![
                                marker(Annotation::CommentStart(i + 1)),
                                Run::text(format!("text {i}"), look.clone()),
                                marker(Annotation::CommentEnd(i + 1)),
                                marker(Annotation::CommentReference(i + 1)),
                            ],
                            base: look.clone(),
                            mark: look.clone(),
                            ..Paragraph::default()
                        })
                    })
                    .collect();
                // A short comment, a long one, and one of two lines.
                let texts = [
                    "Short".to_owned(),
                    "a comment that is long enough to wrap ".repeat(8),
                    "two\nlines".to_owned(),
                ];
                doc.comments = texts
                    .iter()
                    .enumerate()
                    .map(|(i, text)| {
                        Arc::new(Comment {
                            id: i as i64 + 1,
                            author: "Cy".into(),
                            initials: "C".into(),
                            date: None,
                            paragraphs: text.split('\n').map(str::to_owned).collect(),
                            rich: false,
                        })
                    })
                    .collect();
                doc.renumber();
                Some(aster_writer::edit::Selection::caret(Pos::new(
                    Path::body(0),
                    0,
                )))
            });
        });
        writer_ui::after_edit(ui, &mut app.shell.borrow_mut());
        ui.invoke_review(7);
        // The panel slides open; once it has, a frame has made the rows.
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(500));
        slint::platform::update_timers_and_animations();
        let rows: Vec<_> = ElementHandle::find_by_element_type_name(ui, "CommentRow").collect();
        let links: Vec<_> = ElementHandle::find_by_element_type_name(ui, "ActionLink").collect();
        assert_eq!(rows.len(), count as usize);
        assert_eq!(
            links.len(),
            4 * count as usize,
            "Reply and Resolve on one line, Edit and Delete on the next, on each"
        );
        for row in &rows {
            let (top, bottom) = (
                row.absolute_position().y,
                row.absolute_position().y + row.size().height,
            );
            let inside: Vec<_> = links
                .iter()
                .filter(|link| {
                    let y = link.absolute_position().y;
                    y >= top && y < bottom
                })
                .collect();
            assert_eq!(inside.len(), 4);
            let padding = ui.global::<Tokens>().get_space_sm();
            let lowest = inside
                .iter()
                .map(|l| l.absolute_position().y + l.size().height)
                .fold(f32::MIN, f32::max);
            // The last line of links has the same padding below as the card
            // has above its first line; no link is lower, none is outside.
            assert!(
                (bottom - lowest - padding).abs() < 1.0,
                "a link ends at {lowest}, the card at {bottom}"
            );
            let (left, right) = (
                row.absolute_position().x,
                row.absolute_position().x + row.size().width,
            );
            for link in &inside {
                let x = link.absolute_position().x;
                assert!(x >= left && x + link.size().width <= right);
            }
        }
    }

    /// A document with, in its first paragraph, text inserted by Ann and
    /// deleted by Bob, and in its second a comment of Cy on "cd".
    fn make_reviewed(app: &App) {
        use aster_writer::{
            Annotation, Block, Change, Comment, Inline, Paragraph, Path, Pos, Run, RunLook,
        };
        use std::sync::Arc;
        let look = RunLook {
            size: 12.0,
            ..RunLook::default()
        };
        let text = |s: &str| Run::text(s, look.clone());
        let change = |id: i64, author: &str| Change {
            id,
            author: Arc::from(author),
            date: None,
            moved: false,
        };
        let marker = |annotation: Annotation| {
            let mut run = Run::object(Inline::Marker, look.clone());
            run.annotation = Some(annotation);
            run
        };
        let mut inserted = text("two ");
        inserted.annotation = Some(Annotation::Inserted(Arc::new(change(1, "Ann"))));
        let paragraph = |runs: Vec<Run>| {
            Block::paragraph(Paragraph {
                runs,
                base: look.clone(),
                mark: look.clone(),
                ..Paragraph::default()
            })
        };
        with_doc(app, |tab| {
            tab.view.edit_document(|doc, _| {
                doc.body.blocks = vec![
                    paragraph(vec![text("one "), inserted.clone(), text("three")]),
                    paragraph(vec![
                        text("ab "),
                        marker(Annotation::CommentStart(7)),
                        text("cd"),
                        marker(Annotation::CommentEnd(7)),
                        marker(Annotation::CommentReference(7)),
                        text(" ef"),
                    ]),
                    paragraph(vec![text("plain")]),
                ];
                doc.comments.push(Arc::new(Comment {
                    id: 7,
                    author: "Cy".into(),
                    initials: "C".into(),
                    date: Some("2024-05-01T09:30:00Z".into()),
                    paragraphs: vec!["Check this".into(), "twice".into()],
                    rich: false,
                }));
                doc.renumber();
                Some(aster_writer::edit::Selection::caret(Pos::new(
                    Path::body(0),
                    0,
                )))
            });
        });
        writer_ui::after_edit(&app.ui, &mut app.shell.borrow_mut());
    }

    /// A point of the document pane (physical pixels, as the view has
    /// them) where `test` holds.
    fn find_point(
        app: &App,
        test: impl Fn(&aster_surface::doc_view::DocView, f64, f64) -> bool,
    ) -> (f64, f64) {
        with_doc(app, |tab| {
            let (w, h, _) = tab.view.size();
            for y in (0..h as i32).step_by(3) {
                for x in (0..w as i32).step_by(3) {
                    if test(&tab.view, f64::from(x), f64::from(y)) {
                        return (f64::from(x), f64::from(y));
                    }
                }
            }
            panic!("no such point on the pages");
        })
    }

    /// Click on the document at a point of the view (a left click, as the
    /// window sends it).
    fn click_document(app: &App, (x, y): (f64, f64)) {
        let pane = ElementHandle::find_by_element_id(&app.ui, "AppWindow::editor-pane")
            .next()
            .expect("the document pane");
        let origin = pane.absolute_position();
        let scale = f64::from(app.ui.window().scale_factor());
        let at = LogicalPosition::new(origin.x + (x / scale) as f32, origin.y + (y / scale) as f32);
        let window = app.ui.window();
        window.dispatch_event(WindowEvent::PointerMoved { position: at });
        window.dispatch_event(WindowEvent::PointerPressed {
            position: at,
            button: PointerEventButton::Left,
        });
        window.dispatch_event(WindowEvent::PointerReleased {
            position: at,
            button: PointerEventButton::Left,
        });
    }

    #[test]
    fn the_review_menu_steps_through_and_settles_tracked_changes() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        // A document with nothing to review: the items stay off.
        assert!(!ui.get_doc_has_changes());
        assert!(!ui.get_doc_has_comments());
        let before = with_doc(&app, |tab| tab.view.document().clone());
        for code in 1..=6 {
            ui.invoke_review(code);
        }
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
        make_reviewed(&app);
        assert!(ui.get_doc_has_changes());
        assert!(ui.get_doc_has_comments());
        assert!(ui.get_doc_markup());
        // Next change selects the insertion.
        ui.invoke_review(2);
        assert_eq!(
            with_doc(&app, |tab| tab.view.selected_text()),
            "two ",
            "the next change is selected"
        );
        // Reject this change takes the insertion out, as one step of undo.
        ui.invoke_review(4);
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().plain_text()),
            "one three\nab cd ef\nplain"
        );
        assert!(!ui.get_doc_has_changes());
        ui.invoke_edit_undo();
        assert!(ui.get_doc_has_changes());
        // Accept this one keeps the text and ends the change.
        ui.invoke_review(2);
        ui.invoke_review(3);
        assert!(!ui.get_doc_has_changes());
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().plain_text()),
            "one two three\nab cd ef\nplain"
        );
        ui.invoke_edit_undo();
        // All of them at once.
        ui.invoke_review(5);
        assert!(!ui.get_doc_has_changes());
        ui.invoke_edit_undo();
        ui.invoke_review(6);
        assert!(!ui.get_doc_has_changes());
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().plain_text()),
            "one three\nab cd ef\nplain"
        );
        ui.invoke_edit_undo();
        // Previous change wraps round to the last one.
        ui.invoke_review(1);
        assert_eq!(with_doc(&app, |tab| tab.view.selected_text()), "two ");
        // The markup switch: the check mark follows, the pages change, and
        // the PDF export follows the switch.
        let shown = with_doc(&app, |tab| tab.pdf_job("t"));
        assert!(shown.show_markup);
        ui.invoke_review(0);
        assert!(!ui.get_doc_markup());
        assert!(!with_doc(&app, |tab| tab.view.show_markup()));
        let hidden = with_doc(&app, |tab| tab.pdf_job("t"));
        assert!(!hidden.show_markup);
        assert!(shown.bytes().is_ok() && hidden.bytes().is_ok());
        ui.invoke_review(0);
        assert!(ui.get_doc_markup());
        // The markup is a view setting: it does not make the tab modified.
    }

    #[test]
    fn the_comments_panel_lists_comments_and_clicks_go_both_ways() {
        use slint::Model;
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        make_reviewed(&app);
        assert!(!ui.get_comments_open());
        assert_eq!(ui.get_comments().row_count(), 0);
        ui.invoke_review(7);
        assert!(ui.get_comments_open());
        assert_eq!(ui.get_comments().row_count(), 1);
        let row = ui.get_comments().row_data(0).unwrap();
        assert_eq!(row.author.as_str(), "Cy");
        assert_eq!(row.date.as_str(), "2024-05-01 09:30");
        assert_eq!(row.text.as_str(), "Check this\ntwice");
        assert!(!row.current);
        let colour = row.color;
        assert_ne!(colour.alpha(), 0, "the author's colour");
        // A click on the entry goes to the text and marks it.
        ui.invoke_comment_clicked(0);
        assert_eq!(with_doc(&app, |tab| tab.view.selected_text()), "cd");
        assert!(ui.get_comments().row_data(0).unwrap().current);
        // A click elsewhere in the text clears the mark; a click on the
        // commented text marks it again.
        let plain = find_point(&app, |view, x, y| {
            view.is_over_page(x, y)
                && view.comment_at(x, y).is_none()
                && view.link_at(x, y).is_none()
        });
        click_document(&app, plain);
        assert!(!ui.get_comments().row_data(0).unwrap().current);
        let commented = find_point(&app, |view, x, y| view.comment_at(x, y) == Some(7));
        click_document(&app, commented);
        assert!(ui.get_comments().row_data(0).unwrap().current);
        // The panel closes from the menu.
        ui.invoke_review(7);
        assert!(!ui.get_comments_open());
        // With the panel closed, a click marks nothing.
        click_document(&app, commented);
        ui.invoke_review(7);
        assert!(!ui.get_comments().row_data(0).unwrap().current);
        // Another tab (a new document) has none of these comments.
        new_writer(&app);
        assert_eq!(ui.get_comments().row_count(), 0);
        assert!(!ui.get_doc_has_comments());
    }

    #[test]
    fn a_picture_alone_is_copied_cut_and_pasted() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "ab");
        let id = app.shell.borrow().tabs.active_id().unwrap();
        let size = aster_shell::writer_tab::read_picture(&DOT_PNG).unwrap();
        {
            let mut shell = app.shell.borrow_mut();
            writer_ui::place_picture(
                ui,
                &mut shell,
                id,
                std::path::Path::new("点.png"),
                Ok((DOT_PNG.to_vec(), size)),
            );
        }
        let pictures = |app: &App| {
            with_doc(app, |tab| {
                tab.view
                    .document()
                    .paragraphs()
                    .iter()
                    .flat_map(|(_, p)| p.runs.iter())
                    .filter(|r| matches!(r.kind, aster_writer::Inline::Drawing(_)))
                    .count()
            })
        };
        let select_picture = |app: &App| {
            with_doc(app, |tab| {
                let start = tab.view.document().start().unwrap();
                let mut a = start.clone();
                let mut b = start;
                a.offset = 2;
                b.offset = 2 + aster_writer::OBJECT.len();
                tab.view.set_selection(a, b);
            });
        };
        assert_eq!(pictures(&app), 1);
        select_picture(&app);
        let strings = app.shell.borrow().language.strings();
        // Copy: the system clipboard gets the stand-in, the picture stays.
        ui.invoke_edit_copy();
        assert_eq!(
            ui.invoke_clipboard_text().as_str(),
            strings.clipboard_picture
        );
        assert_eq!(pictures(&app), 1);
        // Paste at the end of the text: a second picture.
        with_doc(&app, |tab| {
            tab.view
                .move_caret(aster_surface::doc_view::Move::DocEnd, false);
        });
        ui.invoke_edit_paste();
        assert_eq!(pictures(&app), 2);
        // Cut takes the picture out and it can be pasted again; undo
        // brings it back.
        select_picture(&app);
        ui.invoke_edit_cut();
        assert_eq!(pictures(&app), 1);
        assert_eq!(
            ui.invoke_clipboard_text().as_str(),
            strings.clipboard_picture
        );
        ui.invoke_edit_paste();
        assert_eq!(pictures(&app), 2);
        // The same words typed by hand are only words once something else
        // replaced the clipboard.
        ui.invoke_copy_to_clipboard("plain words".into());
        ui.invoke_edit_paste();
        assert_eq!(pictures(&app), 2);
        assert!(with_doc(&app, |tab| tab.view.document().plain_text()).contains("plain words"));
        // The picture is saved in the file with the others.
        let dir = tempfile::tempdir().unwrap();
        let read = save_and_read(&app, dir.path(), "图.docx");
        let drawings = read
            .paragraphs()
            .iter()
            .flat_map(|(_, p)| p.runs.iter())
            .filter(|r| matches!(r.kind, aster_writer::Inline::Drawing(_)))
            .count();
        assert_eq!(drawings, 2);
    }

    #[test]
    fn hovering_over_a_link_says_how_to_follow_it_in_the_status_bar() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "see the site now");
        with_doc(&app, |tab| {
            let a = tab.view.document().start().unwrap();
            let mut b = a.clone();
            let mut c = a.clone();
            b.offset = 4;
            c.offset = 12;
            tab.view.set_selection(b, c);
        });
        ui.invoke_format(8);
        ui.set_link_address("https://example.com/".into());
        ui.invoke_link_accept();
        // Click away from the text so that nothing is selected.
        with_doc(&app, |tab| {
            let at = tab.view.document().start().unwrap();
            tab.view.go_to(&at);
        });
        let over = find_point(&app, |view, x, y| {
            view.link_at(x, y).as_deref() == Some("https://example.com/")
        });
        let off = find_point(&app, |view, x, y| {
            view.is_over_page(x, y) && view.link_at(x, y).is_none()
        });
        let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
            .next()
            .expect("the document pane");
        let origin = pane.absolute_position();
        let scale = f64::from(ui.window().scale_factor());
        let at = |(x, y): (f64, f64)| {
            LogicalPosition::new(origin.x + (x / scale) as f32, origin.y + (y / scale) as f32)
        };
        // The pointer, as a real window sends it.
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position: at(over) });
        let strings = app.shell.borrow().language.strings();
        let key_name = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        let expected = i18n::fill(
            &i18n::fill(strings.link_follow, "key", key_name),
            "address",
            "https://example.com/",
        );
        assert_eq!(ui.get_status_notice().as_str(), expected);
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position: at(off) });
        assert_eq!(ui.get_status_notice().as_str(), "");
    }

    #[test]
    fn read_word_also_lists_headers_footers_notes_comments_and_tracked_changes() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        make_reviewed(&app);
        ui.invoke_format(40);
        type_text(ui, "Running head");
        ui.invoke_format(42);
        ui.invoke_format(14);
        type_text(ui, "A note");
        let read = with_doc(&app, |tab| {
            aster_shell::doc_tools::run(tab, "read_word", &serde_json::json!({}))
                .unwrap()
                .0
        });
        let value: serde_json::Value = serde_json::from_str(&read).unwrap();
        assert_eq!(value["headers"][0], "Running head");
        assert!(value["footnotes"][0].as_str().unwrap().contains("A note"));
        assert!(value["tracked_changes"].is_string());
        assert_eq!(value["comments"][0]["author"], "Cy");
        assert_eq!(value["comments"][0]["text"], "Check this\ntwice");
        assert!(
            value["note"]
                .as_str()
                .unwrap()
                .contains("only the body can be edited")
        );
    }

    #[test]
    fn every_language_has_the_words_for_tables_links_and_pictures() {
        for language in Language::ALL {
            let s = language.strings();
            for text in [
                s.table_delete_table,
                s.table_dialog_title,
                s.table_rows,
                s.table_columns,
                s.picture_too_large_body,
                s.doc_picture_failed_body,
            ] {
                assert!(!text.is_empty(), "{}", language.tag());
            }
            let hint = i18n::fill(
                &i18n::fill(s.link_follow, "key", "Cmd"),
                "address",
                "https://x.org/",
            );
            assert!(
                hint.contains("Cmd") && hint.contains("https://x.org/"),
                "{hint}"
            );
            assert!(!hint.contains('{'), "{hint}");
        }
    }

    // --- Batch 4: review, text boxes, page setup, breaks, spacing, cells ---

    /// Flip a check mark as Slint does when its item is chosen, run the
    /// menu's command and let Rust write the truth into the marks.
    fn choose_review(ui: &AppWindow, code: i32, flip: impl FnOnce(&AppWindow)) {
        flip(ui);
        ui.invoke_review(code);
        ui.invoke_menu_marks();
    }

    fn set_reviewer(app: &App, name: &str, initials: &str) {
        app.shell.borrow_mut().reviewer = review::Reviewer {
            name: name.into(),
            initials: initials.into(),
        };
    }

    #[test]
    fn the_track_changes_item_follows_the_state_and_typing_is_recorded_for_the_reviewer() {
        review::fix_clock(Some("2030-01-02T03:04:05Z"));
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        let strings = app.shell.borrow().language.strings();
        set_reviewer(&app, "Ann Lee", "AL");
        type_text(ui, "base ");
        assert!(with_doc(&app, |tab| tab.view.changes().is_empty()));
        assert!(!ui.get_mark_tracking());
        assert_eq!(status_note(ui), "");
        // Chosen in the menu: on, the mark and the status bar say so.
        choose_review(ui, 8, |ui| ui.set_mark_tracking(!ui.get_mark_tracking()));
        assert!(ui.get_mark_tracking());
        assert!(ui.get_doc_tracking());
        assert!(with_doc(&app, |tab| tab.view.is_tracking()));
        assert_eq!(status_note(ui), strings.status_tracking);
        // Typing is recorded under the reviewer, at the clock's date.
        type_text(ui, "new");
        let changes = with_doc(&app, |tab| tab.view.changes());
        assert!(!changes.is_empty());
        for change in &changes {
            assert_eq!(change.author.as_deref(), Some("Ann Lee"));
            assert_eq!(change.date.as_deref(), Some("2030-01-02T03:04:05Z"));
        }
        // In a header the note names the place and the tracking.
        ui.invoke_format(40);
        assert_eq!(
            status_note(ui),
            format!("{} · {}", strings.story_header, strings.status_tracking)
        );
        ui.invoke_format(42);
        // The assistant is told its own edits are recorded too.
        let read = with_doc(&app, |tab| {
            aster_shell::doc_tools::run(tab, "read_word", &serde_json::json!({}))
                .unwrap()
                .0
        });
        let value: serde_json::Value = serde_json::from_str(&read).unwrap();
        assert!(
            value["tracking"]
                .as_str()
                .unwrap()
                .contains("are recorded as tracked changes")
        );
        // Off again: the mark, the note, and no more changes.
        let recorded = changes.len();
        choose_review(ui, 8, |ui| ui.set_mark_tracking(!ui.get_mark_tracking()));
        assert!(!ui.get_mark_tracking());
        assert!(!with_doc(&app, |tab| tab.view.is_tracking()));
        // The caret is at the end of the change just typed: the note names it.
        assert!(status_note(ui).starts_with("修订：Ann Lee"));
        assert!(!status_note(ui).contains(strings.status_tracking));
        type_text(ui, "more");
        assert_eq!(with_doc(&app, |tab| tab.view.changes().len()), recorded);
        let read = with_doc(&app, |tab| {
            aster_shell::doc_tools::run(tab, "read_word", &serde_json::json!({}))
                .unwrap()
                .0
        });
        assert!(!read.contains("\"tracking\""));
        // Without a name the file says "Author".
        set_reviewer(&app, "", "");
        choose_review(ui, 8, |ui| ui.set_mark_tracking(!ui.get_mark_tracking()));
        type_text(ui, "!");
        let last = with_doc(&app, |tab| tab.view.changes().pop().unwrap());
        assert_eq!(last.author.as_deref(), Some("Author"));
        // The setting is saved with the file: tracking is a document setting.
        let dir = tempfile::tempdir().unwrap();
        let read = save_and_read(&app, dir.path(), "记录.docx");
        assert!(read.settings.track_changes);
        review::fix_clock(None);
    }

    #[test]
    fn the_reviewer_dialog_sets_the_name_for_every_document_and_it_survives_a_restart() {
        review::fix_clock(Some("2031-03-04T05:06:07Z"));
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        set_reviewer(&app, "", "");
        ui.invoke_review(10);
        assert!(ui.get_reviewer_open());
        ui.set_reviewer_name("  Ann\nLee ".into());
        ui.set_reviewer_initials("".into());
        ui.invoke_reviewer_accept();
        assert!(!ui.get_reviewer_open());
        // Cleaned, and the initials made from the name.
        let reviewer = app.shell.borrow().reviewer.clone();
        assert_eq!(reviewer.name, "Ann Lee");
        assert_eq!(reviewer.initials, "AL");
        // Cancel leaves it.
        ui.invoke_review(10);
        assert_eq!(ui.get_reviewer_name().as_str(), "Ann Lee");
        ui.set_reviewer_name("Other".into());
        ui.invoke_reviewer_cancel();
        assert_eq!(app.shell.borrow().reviewer.name, "Ann Lee");
        // Every Word document gets it, a second tab too.
        new_writer(&app);
        type_text(ui, "a word");
        with_doc(&app, |tab| {
            assert_eq!(tab.view.reviewer(), ("Ann Lee", "AL"));
        });
        let made = with_doc(&app, |tab| tab.view.add_comment("hello"));
        assert!(made.is_some());
        let comments = with_doc(&app, |tab| tab.view.comments());
        assert_eq!(comments[0].author, "Ann Lee");
        assert_eq!(comments[0].initials, "AL");
        assert_eq!(comments[0].date.as_deref(), Some("2031-03-04T05:06:07Z"));
        // Kept in the data folder (written by the store's thread), and read
        // by the next start of the shell.
        let file = aster_platform::paths::reviewer().expect("a data folder");
        let wanted = review::Reviewer {
            name: "Ann Lee".into(),
            initials: "AL".into(),
        };
        let started = std::time::Instant::now();
        while review::Reviewer::load(&file) != wanted {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "the reviewer was written"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        // What the next start reads (`setup` calls the same function).
        assert_eq!(load_reviewer(), wanted);
        review::fix_clock(None);
    }

    #[test]
    fn comments_are_added_edited_and_deleted_through_the_dialog_and_the_panel() {
        review::fix_clock(Some("2032-05-06T07:08:09Z"));
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        let strings = app.shell.borrow().language.strings();
        set_reviewer(&app, "Cy", "C");
        type_text(ui, "alpha beta");
        assert!(ui.get_doc_can_comment());
        // New comment: a multi-line question; an empty text adds nothing.
        ui.invoke_review(9);
        assert!(ui.get_prompt_open());
        assert!(ui.get_prompt_multiline());
        assert_eq!(ui.get_prompt_title().as_str(), strings.doc_comment_new);
        ui.set_prompt_text("   ".into());
        ui.invoke_prompt_accept();
        assert!(!ui.get_prompt_open());
        assert!(with_doc(&app, |tab| tab.view.comments().is_empty()));
        // A text: the comment is on the word at the caret, the panel opens
        // and marks it.
        assert!(!ui.get_comments_open());
        ui.invoke_review(9);
        ui.set_prompt_text("Check this\ntwice".into());
        ui.invoke_prompt_accept();
        assert!(!ui.get_prompt_open());
        let comments = with_doc(&app, |tab| tab.view.comments());
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].author, "Cy");
        assert_eq!(comments[0].date.as_deref(), Some("2032-05-06T07:08:09Z"));
        assert_eq!(comments[0].text, "Check this\ntwice");
        assert!(ui.get_comments_open());
        assert!(ui.get_mark_comments());
        let rows = ui.get_comments();
        assert_eq!(rows.row_count(), 1);
        let row = rows.row_data(0).unwrap();
        assert!(row.current && row.can_edit && row.can_delete);
        assert_eq!(row.text.as_str(), "Check this\ntwice");
        assert!(ui.get_doc_has_comments());
        // Edit from the panel: the question has the text; cancel leaves it.
        ui.invoke_comment_edit(0);
        assert!(ui.get_prompt_open());
        assert_eq!(ui.get_prompt_title().as_str(), strings.doc_comment_edit);
        assert_eq!(ui.get_prompt_text().as_str(), "Check this\ntwice");
        ui.invoke_prompt_cancel();
        assert_eq!(
            with_doc(&app, |tab| tab.view.comments()[0].text.clone()),
            "Check this\ntwice"
        );
        ui.invoke_comment_edit(0);
        ui.set_prompt_text("Done".into());
        ui.invoke_prompt_accept();
        assert_eq!(
            with_doc(&app, |tab| tab.view.comments()[0].text.clone()),
            "Done"
        );
        assert_eq!(ui.get_comments().row_data(0).unwrap().text.as_str(), "Done");
        // The new comment button of the panel asks the same question.
        ui.invoke_comment_new();
        assert!(ui.get_prompt_open());
        ui.invoke_prompt_cancel();
        // Delete from the panel; one step of undo brings it back.
        ui.invoke_comment_delete(0);
        assert!(with_doc(&app, |tab| tab.view.comments().is_empty()));
        assert_eq!(ui.get_comments().row_count(), 0);
        assert!(!ui.get_doc_has_comments());
        ui.invoke_edit_undo();
        assert_eq!(with_doc(&app, |tab| tab.view.comments().len()), 1);
        assert_eq!(ui.get_comments().row_count(), 1);
        // Not in a header: the item is off and the question does not open.
        ui.invoke_format(40);
        assert!(!ui.get_doc_can_comment());
        ui.invoke_review(9);
        assert!(!ui.get_prompt_open());
        ui.invoke_format(42);
        assert!(ui.get_doc_can_comment());
        review::fix_clock(None);
    }

    #[test]
    fn a_new_comment_shows_in_the_panel_even_below_the_fold() {
        use aster_writer::{
            Annotation, Block, Comment, Inline, Paragraph, Path, Pos, Run, RunLook,
        };
        use std::sync::Arc;
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        set_reviewer(&app, "Cy", "C");
        let look = RunLook {
            size: 12.0,
            ..RunLook::default()
        };
        let marker = |annotation: Annotation| {
            let mut run = Run::object(Inline::Marker, look.clone());
            run.annotation = Some(annotation);
            run
        };
        let count = 12;
        with_doc(&app, |tab| {
            tab.view.edit_document(|doc, _| {
                let mut blocks: Vec<Block> = (0..count)
                    .map(|i| {
                        Block::paragraph(Paragraph {
                            runs: vec![
                                marker(Annotation::CommentStart(i + 1)),
                                Run::text(format!("text {i}"), look.clone()),
                                marker(Annotation::CommentEnd(i + 1)),
                                marker(Annotation::CommentReference(i + 1)),
                            ],
                            base: look.clone(),
                            mark: look.clone(),
                            ..Paragraph::default()
                        })
                    })
                    .collect();
                blocks.push(Block::paragraph(Paragraph {
                    runs: vec![Run::text("the last words", look.clone())],
                    base: look.clone(),
                    mark: look.clone(),
                    ..Paragraph::default()
                }));
                doc.body.blocks = blocks;
                doc.comments = (0..count)
                    .map(|i| {
                        Arc::new(Comment {
                            id: i + 1,
                            author: "Cy".into(),
                            initials: "C".into(),
                            date: None,
                            paragraphs: vec![
                                "a comment that is long enough to wrap "
                                    .repeat(1 + (i as usize % 3) * 3),
                            ],
                            rich: false,
                        })
                    })
                    .collect();
                doc.renumber();
                Some(aster_writer::edit::Selection::caret(Pos::new(
                    Path::body(count as usize),
                    2,
                )))
            });
        });
        writer_ui::after_edit(ui, &mut app.shell.borrow_mut());
        assert!(!ui.get_comments_open());
        ui.invoke_review(9);
        ui.set_prompt_text("The newest".into());
        ui.invoke_prompt_accept();
        assert!(ui.get_comments_open());
        let rows = ui.get_comments();
        assert_eq!(rows.row_count(), count as usize + 1);
        assert!(rows.row_data(count as usize).unwrap().current);
        // The panel slides open; once it has, a frame has made the rows.
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(500));
        slint::platform::update_timers_and_animations();
        let panel = ElementHandle::find_by_element_id(ui, "AppWindow::comments-panel")
            .next()
            .expect("the panel");
        assert!(panel.size().width > 0.0);
        slint::platform::update_timers_and_animations();
        assert!(
            ui.get_comments_scroll() < 0.0,
            "the list shows the new comment: {}",
            ui.get_comments_scroll()
        );
    }

    /// A document whose first paragraph anchors a floating text box that
    /// holds "alpha" and "beta"; the caret is in the paragraph.
    fn text_box_document(app: &App) -> aster_writer::StoryId {
        use aster_writer::{
            Block, Drawing, DrawingContent, Float, FloatAt, FloatAxis, FloatFrom, Inline,
            Paragraph, Path, Pos, Run, RunLook, TextBox, TextBoxHost, TextBoxId, Wrap, WrapText,
        };
        use std::sync::Arc;
        let look = RunLook {
            size: 10.0,
            ..RunLook::default()
        };
        let paragraph = |text: &str| Paragraph {
            runs: vec![Run::text(text, look.clone())],
            base: look.clone(),
            mark: look.clone(),
            ..Paragraph::default()
        };
        let drawing = Drawing {
            size: (120 * 12_700, 60 * 12_700),
            content: DrawingContent::TextBox(TextBox {
                blocks: vec![
                    Block::paragraph(paragraph("alpha")),
                    Block::paragraph(paragraph("beta")),
                ],
                fill: None,
                line: None,
                insets: [0; 4],
                autofit: false,
                shape: None,
                direction: Default::default(),
            }),
            float: Some(Float {
                wrap_text: WrapText::BothSides,
                x: FloatAxis {
                    from: FloatFrom::Margin,
                    at: FloatAt::Offset(100 * 12_700),
                },
                y: FloatAxis {
                    from: FloatFrom::Paragraph,
                    at: FloatAt::Offset(5 * 12_700),
                },
                wrap: Wrap::None,
                behind: false,
                distance: [0; 4],
                polygon: None,
            }),
            alt: None,
            vml: false,
        };
        let mut anchor = paragraph("anchor");
        anchor.runs.push(Run::object(
            Inline::Drawing(Arc::new(drawing)),
            look.clone(),
        ));
        with_doc(app, |tab| {
            tab.view.edit_document(|doc, _| {
                doc.body.blocks = vec![
                    Block::paragraph(anchor.clone()),
                    Block::paragraph(paragraph("tail")),
                ];
                doc.renumber();
                Some(aster_writer::edit::Selection::caret(Pos::new(
                    Path::body(1),
                    0,
                )))
            });
        });
        writer_ui::after_edit(&app.ui, &mut app.shell.borrow_mut());
        aster_writer::StoryId::TextBox(TextBoxId {
            host: TextBoxHost::Body,
            nth: 0,
        })
    }

    #[test]
    fn esc_leaves_a_text_box_and_the_status_bar_names_it() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        let strings = app.shell.borrow().language.strings();
        let story = text_box_document(&app);
        assert_eq!(status_note(ui), "");
        with_doc(&app, |tab| {
            let at = aster_writer::Pos::new(aster_writer::Path::in_story(story, 0), 2);
            assert!(tab.view.go_to(&at));
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        assert_eq!(with_doc(&app, |tab| tab.view.in_text_box()), Some(story));
        assert_eq!(ui.get_doc_story(), 3);
        assert_eq!(status_note(ui), strings.story_textbox);
        // Page, section, endnote, comment and column items are off in a box
        // (as the view says), and "back to the body" leaves it.
        assert!(!ui.get_doc_can_page());
        assert!(!ui.get_doc_can_section());
        assert!(!ui.get_doc_can_endnote());
        // A comment can be made in a box (batch 5), so that item is on.
        assert!(ui.get_doc_can_comment());
        let before = with_doc(&app, |tab| tab.view.document().clone());
        for code in [14, 15, 16, 60, 64] {
            ui.invoke_format(code);
        }
        ui.invoke_file_page_setup();
        assert!(!ui.get_page_open());
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
        // Typing goes into the box; Esc leaves it, just after its anchor.
        type_text(ui, "X");
        assert_eq!(
            with_doc(&app, |tab| tab
                .view
                .document()
                .paragraphs_in(story)
                .iter()
                .map(|(_, p)| p.text())
                .collect::<Vec<_>>()),
            ["alXpha", "beta"]
        );
        // The first Esc (batch 5) makes the box the selected object, the
        // caret is out of it; the status bar still names it.
        key(ui, Key::Escape);
        assert_eq!(with_doc(&app, |tab| tab.view.in_text_box()), None);
        assert_eq!(
            with_doc(&app, |tab| tab.view.selected_text_box()),
            Some(story)
        );
        assert_eq!(ui.get_doc_story(), 0);
        assert_eq!(
            status_note(ui),
            app.shell.borrow().language.strings().story_textbox
        );
        assert!(ui.get_doc_can_page());
        assert!(ui.get_doc_can_endnote());
        // Another Esc clears that selection and nothing else is left to do.
        key(ui, Key::Escape);
        assert_eq!(with_doc(&app, |tab| tab.view.selected_text_box()), None);
        assert_eq!(status_note(ui), "");
        assert!(!with_doc(&app, |tab| tab.view.has_selection()));
        // The menu's "back to the body" leaves a box too.
        with_doc(&app, |tab| {
            let at = aster_writer::Pos::new(aster_writer::Path::in_story(story, 0), 1);
            tab.view.go_to(&at);
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        assert_eq!(ui.get_doc_story(), 3);
        ui.invoke_format(42);
        assert_eq!(ui.get_doc_story(), 0);
    }

    #[test]
    fn read_word_lists_the_text_of_text_boxes() {
        let app = app();
        new_writer(&app);
        text_box_document(&app);
        let read = with_doc(&app, |tab| {
            aster_shell::doc_tools::run(tab, "read_word", &serde_json::json!({}))
                .unwrap()
                .0
        });
        let value: serde_json::Value = serde_json::from_str(&read).unwrap();
        assert_eq!(value["text_boxes"][0], "alpha\nbeta");
        assert!(
            value["note"]
                .as_str()
                .unwrap()
                .contains("text of text boxes in the body")
        );
        // A document without a box has no such list.
        new_writer(&app);
        let read = with_doc(&app, |tab| {
            aster_shell::doc_tools::run(tab, "read_word", &serde_json::json!({}))
                .unwrap()
                .0
        });
        assert!(!read.contains("text_boxes"));
    }

    #[test]
    fn the_page_setup_dialog_reads_the_setup_applies_a_change_and_refuses_a_bad_value() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "page");
        let strings = app.shell.borrow().language.strings();
        let base = with_doc(&app, |tab| tab.view.page_setup().unwrap());
        assert!(ui.get_doc_can_page());
        ui.invoke_file_page_setup();
        assert!(ui.get_page_open());
        assert!(!ui.get_page_sections(), "one section: no scope to choose");
        let form = aster_shell::page_form::PageForm::of(&base);
        assert_eq!(ui.get_page_width().as_str(), form.width);
        assert_eq!(ui.get_page_height().as_str(), form.height);
        assert_eq!(ui.get_page_top().as_str(), form.top);
        assert_eq!(ui.get_page_left().as_str(), form.left);
        assert_eq!(ui.get_page_columns().as_str(), "1");
        assert_eq!(
            ui.get_page_paper(),
            aster_shell::page_form::paper_of(base.width, base.height) as i32
        );
        assert_eq!(ui.get_page_papers().row_count(), 6);
        // Cancel changes nothing.
        ui.invoke_page_cancel();
        assert!(!ui.get_page_open());
        // Not a number, then out of limits: the dialog stays and says which.
        ui.invoke_file_page_setup();
        ui.set_page_top("many".into());
        ui.invoke_page_accept();
        assert!(ui.get_page_open());
        assert!(ui.get_page_problem().contains(strings.page_margin_top));
        ui.set_page_top("1".into());
        ui.set_page_width("0.5".into());
        ui.invoke_page_accept();
        assert!(ui.get_page_open());
        assert!(ui.get_page_problem().contains(strings.page_width));
        ui.set_page_width(form.width.as_str().into());
        ui.set_page_left("30".into());
        ui.invoke_page_accept();
        assert!(ui.get_page_open());
        assert!(!ui.get_page_problem().is_empty());
        ui.set_page_left(form.left.as_str().into());
        ui.set_page_columns("9".into());
        ui.invoke_page_accept();
        assert!(ui.get_page_open());
        assert!(ui.get_page_problem().contains("4"));
        assert_eq!(
            with_doc(&app, |tab| tab.view.page_setup().unwrap()),
            base,
            "nothing changed while it was refused"
        );
        // A good change: one margin and two columns with a line between.
        ui.set_page_columns("2".into());
        ui.set_page_space("1,5".into());
        ui.set_page_separator(1);
        ui.set_page_top("3".into());
        ui.invoke_page_accept();
        assert!(!ui.get_page_open());
        let now = with_doc(&app, |tab| tab.view.page_setup().unwrap());
        assert_eq!(now.margins.top, 1_701);
        assert_eq!(now.margins.bottom, base.margins.bottom, "kept exactly");
        assert_eq!(now.margins.left, base.margins.left);
        assert_eq!(now.margins.header, base.margins.header);
        assert_eq!(now.columns.count, 2);
        assert_eq!(now.columns.space, 850);
        assert!(now.columns.separator);
        assert!(tab_modified(&app));
        // The dialog shows what is there now.
        ui.invoke_file_page_setup();
        assert_eq!(ui.get_page_top().as_str(), "3");
        assert_eq!(ui.get_page_columns().as_str(), "2");
        assert_eq!(ui.get_page_space().as_str(), "1.5");
        assert_eq!(ui.get_page_separator(), 1);
        // Letter, held across: the paper's sides follow and the sizes read
        // back as that paper; the page keeps its way up.
        ui.invoke_page_paper_chosen(3);
        assert_eq!(ui.get_page_paper(), 3);
        assert_eq!(ui.get_page_width().as_str(), "21.59");
        assert_eq!(ui.get_page_height().as_str(), "27.94");
        ui.invoke_page_orientation_chosen(true);
        assert!(ui.get_page_landscape());
        assert_eq!(ui.get_page_width().as_str(), "27.94");
        assert_eq!(ui.get_page_paper(), 3);
        // Typing a size that is no paper makes it custom.
        ui.set_page_width("20".into());
        ui.invoke_page_size_edited();
        assert_eq!(ui.get_page_paper(), 5);
        ui.set_page_width("27.94".into());
        ui.invoke_page_size_edited();
        assert_eq!(ui.get_page_paper(), 3);
        ui.invoke_page_accept();
        let landscape = with_doc(&app, |tab| tab.view.page_setup().unwrap());
        assert_eq!((landscape.width, landscape.height), (15_840, 12_240));
        // Undo takes the setup back in one step.
        ui.invoke_edit_undo();
        assert_eq!(
            with_doc(&app, |tab| tab.view.page_setup().unwrap()),
            now,
            "one step"
        );
        // Esc and Return: the dialog's keys.
        ui.invoke_file_page_setup();
        key(ui, Key::Escape);
        assert!(!ui.get_page_open());
    }

    #[test]
    fn page_setup_can_be_for_one_section_or_the_whole_document() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "one");
        // A section break (next page): the caret is in the second section.
        ui.invoke_format(60);
        type_text(ui, "two");
        assert_eq!(with_doc(&app, |tab| tab.view.section_count()), 2);
        ui.invoke_file_page_setup();
        assert!(ui.get_page_sections());
        assert_eq!(ui.get_page_scope(), 0);
        ui.set_page_top("4".into());
        ui.invoke_page_accept();
        let (first, second) = with_doc(&app, |tab| {
            (
                tab.view.page_setup_of(0).unwrap(),
                tab.view.page_setup_of(1).unwrap(),
            )
        });
        assert_ne!(first.margins.top, second.margins.top);
        assert_eq!(second.margins.top, 2_268);
        // The whole document: both get it.
        ui.invoke_file_page_setup();
        ui.invoke_page_scope_chosen(1);
        assert_eq!(ui.get_page_scope(), 1);
        ui.set_page_top("2".into());
        ui.invoke_page_accept();
        let (first, second) = with_doc(&app, |tab| {
            (
                tab.view.page_setup_of(0).unwrap(),
                tab.view.page_setup_of(1).unwrap(),
            )
        });
        assert_eq!(first.margins.top, 1_134);
        assert_eq!(second.margins.top, 1_134);
    }

    #[test]
    fn section_break_endnote_and_column_break_items() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        let strings = app.shell.borrow().language.strings();
        type_text(ui, "abcdef");
        assert!(ui.get_doc_can_section());
        assert!(ui.get_doc_can_endnote());
        assert!(!ui.get_doc_has_break());
        // Remove with no break there: nothing.
        let before = with_doc(&app, |tab| tab.view.document().clone());
        ui.invoke_format(64);
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
        // A continuous break in the middle of the text.
        with_doc(&app, |tab| {
            tab.view
                .move_caret(aster_surface::doc_view::Move::DocStart, false);
            tab.view
                .move_caret(aster_surface::doc_view::Move::Right, false);
            tab.view
                .move_caret(aster_surface::doc_view::Move::Right, false);
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        ui.invoke_format(61);
        assert_eq!(with_doc(&app, |tab| tab.view.section_count()), 2);
        assert_eq!(with_doc(&app, |tab| tab.view.current_section()), Some(1));
        assert!(tab_modified(&app));
        // Right after inserting it, in the first paragraph of the new
        // section, the item is on: it removes the break before the caret.
        assert!(ui.get_doc_has_break());
        // The paragraph before carries the break: the item is on there.
        key(ui, Key::UpArrow);
        assert_eq!(with_doc(&app, |tab| tab.view.current_section()), Some(0));
        assert!(ui.get_doc_has_break());
        ui.invoke_format(64);
        assert_eq!(with_doc(&app, |tab| tab.view.section_count()), 1);
        assert!(!ui.get_doc_has_break());
        ui.invoke_edit_undo();
        assert_eq!(with_doc(&app, |tab| tab.view.section_count()), 2);
        // Even and odd page breaks are breaks as well.
        for code in [62, 63] {
            ui.invoke_format(code);
        }
        assert!(with_doc(&app, |tab| tab.view.section_count()) >= 3);
        // An endnote takes the caret into the note and names it; not another
        // one from inside it.
        let notes = with_doc(&app, |tab| tab.view.document().endnotes.notes.len());
        ui.invoke_format(15);
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().endnotes.notes.len()),
            notes + 1
        );
        assert_eq!(status_note(ui), strings.story_endnote);
        assert_eq!(ui.get_doc_story(), 2);
        assert!(!ui.get_doc_can_endnote());
        assert!(!ui.get_doc_can_section());
        let in_note = with_doc(&app, |tab| tab.view.document().clone());
        for code in [15, 16, 60] {
            ui.invoke_format(code);
        }
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), in_note);
        // A column break goes in the body.
        ui.invoke_format(42);
        with_doc(&app, |tab| {
            tab.view.go_to(&tab.view.document().start().unwrap());
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        assert_eq!(ui.get_doc_story(), 0);
        let before = with_doc(&app, |tab| tab.view.document().clone());
        ui.invoke_format(16);
        assert_ne!(with_doc(&app, |tab| tab.view.document().clone()), before);
        // Not in a header.
        ui.invoke_format(40);
        let in_header = with_doc(&app, |tab| tab.view.document().clone());
        ui.invoke_format(16);
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), in_header);
    }

    #[test]
    fn the_paragraph_dialog_starts_mixed_values_empty_and_applies_only_what_is_set() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        type_text(ui, "one");
        key(ui, Key::Return);
        type_text(ui, "two");
        // The first paragraph has space before, the second not.
        with_doc(&app, |tab| {
            tab.view
                .move_caret(aster_surface::doc_view::Move::DocStart, false);
            assert!(tab.view.set_space_before(12.0));
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        // The caret paragraph alone: its own values.
        ui.invoke_format(65);
        assert!(ui.get_para_open());
        assert_eq!(ui.get_para_before().as_str(), "12");
        assert!(ui.get_para_break_allowed());
        ui.invoke_para_cancel();
        assert!(!ui.get_para_open());
        // Both paragraphs: the space before differs (empty), the rest does
        // not.
        ui.invoke_edit_select_all();
        ui.invoke_format(65);
        assert_eq!(ui.get_para_before().as_str(), "");
        let after = ui.get_para_after().to_string();
        assert!(!after.is_empty());
        assert_eq!(ui.get_para_break(), 0);
        // Accept as it is: nothing changes, not even an undo step.
        let before_doc = with_doc(&app, |tab| tab.view.document().clone());
        let steps = |app: &App| with_doc(app, |tab| tab.view.revision());
        let revision = steps(&app);
        ui.invoke_para_accept();
        assert!(!ui.get_para_open());
        assert_eq!(
            with_doc(&app, |tab| tab.view.document().clone()),
            before_doc
        );
        assert_eq!(steps(&app), revision);
        // A bad number keeps the dialog open and names the field.
        ui.invoke_format(65);
        ui.set_para_after("abc".into());
        ui.invoke_para_accept();
        assert!(ui.get_para_open());
        assert!(!ui.get_para_problem().is_empty());
        ui.set_para_after("5000".into());
        ui.invoke_para_accept();
        assert!(ui.get_para_open());
        // Set both, with a comma for the decimals; one step of undo.
        ui.set_para_before("3".into());
        ui.set_para_after("10,5".into());
        ui.invoke_para_accept();
        assert!(!ui.get_para_open());
        let spacing = with_doc(&app, |tab| tab.view.paragraph_spacing());
        assert_eq!(spacing.before, Some(3.0));
        assert_eq!(spacing.after, Some(10.5));
        ui.invoke_edit_undo();
        let spacing = with_doc(&app, |tab| tab.view.paragraph_spacing());
        assert_eq!(spacing.before, None, "back to the mixed values");
        assert_ne!(spacing.after, Some(10.5));
        // The page break before: the box starts off, set it on.
        ui.invoke_format(65);
        assert_eq!(ui.get_para_break(), 0);
        ui.set_para_break(1);
        ui.invoke_para_accept();
        assert_eq!(
            with_doc(&app, |tab| tab.view.paragraph_spacing().page_break_before),
            Some(true)
        );
        // Only the paragraph the caret is in differs: the box shows a dash.
        with_doc(&app, |tab| {
            tab.view
                .move_caret(aster_surface::doc_view::Move::DocEnd, false);
            assert!(tab.view.set_page_break_before(false));
            tab.view.select_all();
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        ui.invoke_format(65);
        assert_eq!(ui.get_para_break(), 2);
        // Left as a dash it changes nothing.
        ui.invoke_para_accept();
        assert_eq!(
            with_doc(&app, |tab| tab.view.paragraph_spacing().page_break_before),
            None
        );
        // In a header there is no page break to set.
        ui.invoke_format(40);
        ui.invoke_format(65);
        assert!(ui.get_para_open());
        assert!(!ui.get_para_break_allowed());
        ui.invoke_para_cancel();
    }

    #[test]
    fn cell_shading_borders_and_alignment_work_on_the_selected_cells() {
        use aster_writer::CellAlign;
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        // Outside a table the items are off and nothing happens.
        assert!(!ui.get_doc_can_cells());
        assert_eq!(ui.get_doc_valign(), -1);
        let before = with_doc(&app, |tab| tab.view.document().clone());
        for code in [70, 71, 80, 90] {
            ui.invoke_format(code);
        }
        assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
        ui.invoke_format(10);
        ui.set_table_rows("2".into());
        ui.set_table_columns("2".into());
        ui.invoke_table_accept();
        let table_index = with_doc(&app, |tab| {
            tab.view
                .document()
                .body
                .blocks
                .iter()
                .position(|b| b.as_table().is_some())
                .expect("a table")
        });
        let cell = |row: usize, column: usize| {
            aster_writer::Pos::new(
                aster_writer::Path::body(table_index).cell_block(row, column, 0),
                0,
            )
        };
        let select = |from: aster_writer::Pos, to: aster_writer::Pos| {
            with_doc(&app, |tab| tab.view.set_selection(from, to));
            writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        };
        select(cell(0, 0), cell(0, 1));
        assert!(ui.get_doc_can_cells());
        // Shading: a fill on both, none takes it away again.
        ui.invoke_format(72);
        let fill = aster_shell::writer_tab::SHADES[1];
        assert_eq!(
            with_doc(&app, |tab| tab.view.cell_look().unwrap().shading),
            Some(Some(fill))
        );
        select(cell(1, 0), cell(1, 0));
        assert_eq!(
            with_doc(&app, |tab| tab.view.cell_look().unwrap().shading),
            Some(None),
            "the other row is not shaded"
        );
        select(cell(0, 0), cell(0, 1));
        ui.invoke_format(70);
        assert_eq!(
            with_doc(&app, |tab| tab.view.cell_look().unwrap().shading),
            Some(None)
        );
        // Borders: none, then outside, inside and all of the selected cells.
        ui.invoke_format(81);
        assert!(with_doc(&app, |tab| tab
            .view
            .cell_look()
            .unwrap()
            .borders
            .none));
        ui.invoke_format(82);
        let borders = with_doc(&app, |tab| tab.view.cell_look().unwrap().borders);
        assert!(borders.outside && !borders.none);
        ui.invoke_format(80);
        assert!(with_doc(&app, |tab| tab
            .view
            .cell_look()
            .unwrap()
            .borders
            .all));
        ui.invoke_format(83);
        assert!(with_doc(&app, |tab| tab
            .view
            .cell_look()
            .unwrap()
            .borders
            .inside));
        // Vertical alignment: one mark, whatever the item did.
        let marks = |ui: &AppWindow| {
            [
                ui.get_mark_valign_0(),
                ui.get_mark_valign_1(),
                ui.get_mark_valign_2(),
            ]
        };
        let flip = |ui: &AppWindow, index: usize| match index {
            0 => ui.set_mark_valign_0(!ui.get_mark_valign_0()),
            1 => ui.set_mark_valign_1(!ui.get_mark_valign_1()),
            _ => ui.set_mark_valign_2(!ui.get_mark_valign_2()),
        };
        assert_eq!(marks(ui), [true, false, false], "the default is the top");
        for (index, want) in [
            (1usize, CellAlign::Center),
            (2, CellAlign::Bottom),
            (2, CellAlign::Bottom),
            (0, CellAlign::Top),
        ] {
            flip(ui, index);
            ui.invoke_format(90 + index as i32);
            ui.invoke_menu_marks();
            let mut expected = [false; 3];
            expected[index] = true;
            assert_eq!(marks(ui), expected, "after {index}");
            assert_eq!(
                with_doc(&app, |tab| tab.view.cell_look().unwrap().align),
                Some(want)
            );
        }
        // Cells that differ have no mark; outside the table none either.
        select(cell(1, 0), cell(1, 0));
        ui.invoke_format(91);
        select(cell(0, 0), cell(1, 0));
        assert_eq!(ui.get_doc_valign(), -1);
        ui.invoke_menu_marks();
        assert_eq!(marks(ui), [false; 3]);
        with_doc(&app, |tab| {
            tab.view
                .move_caret(aster_surface::doc_view::Move::DocEnd, false);
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        if !ui.get_in_table() {
            assert!(!ui.get_doc_can_cells());
            assert_eq!(marks(ui), [false; 3]);
        }
    }

    #[test]
    fn a_merged_cell_can_be_split_from_the_dialog() {
        let app = app();
        let ui = &app.ui;
        new_writer(&app);
        ui.invoke_format(10);
        ui.set_table_rows("2".into());
        ui.set_table_columns("3".into());
        ui.invoke_table_accept();
        let table_index = with_doc(&app, |tab| {
            tab.view
                .document()
                .body
                .blocks
                .iter()
                .position(|b| b.as_table().is_some())
                .expect("a table")
        });
        let cell = |row: usize, column: usize| {
            aster_writer::Pos::new(
                aster_writer::Path::body(table_index).cell_block(row, column, 0),
                0,
            )
        };
        with_doc(&app, |tab| tab.view.set_selection(cell(0, 0), cell(0, 2)));
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
        ui.invoke_format(44);
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).unwrap();
            assert_eq!(table.rows[0].cells.len(), 1);
            assert_eq!(table.rows[0].cells[0].span, 3);
        });
        assert!(ui.get_doc_can_unmerge());
        // The caret is in the merged cell: the split item is on and the
        // dialog opens.
        assert!(ui.get_doc_can_split());
        ui.invoke_format(45);
        assert!(ui.get_split_open());
        ui.set_split_columns("3".into());
        ui.set_split_rows("1".into());
        ui.invoke_split_accept();
        assert!(!ui.get_split_open());
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).unwrap();
            assert_eq!(table.rows[0].cells.len(), 3);
            assert!(table.rows[0].cells.iter().all(|c| c.span == 1));
        });
        ui.invoke_edit_undo();
        with_doc(&app, |tab| {
            let table = first_table(tab.view.document()).unwrap();
            assert_eq!(table.rows[0].cells.len(), 1);
        });
    }

    #[test]
    fn every_language_has_the_words_for_the_review_page_and_cell_items() {
        for language in Language::ALL {
            let s = language.strings();
            for text in [
                s.review_track,
                s.review_new_comment,
                s.review_reviewer,
                s.reviewer_title,
                s.reviewer_name,
                s.reviewer_initials,
                s.reviewer_hint,
                s.status_tracking,
                s.story_textbox,
                s.doc_comment_new,
                s.doc_comment_edit,
                s.doc_comment_label,
                s.comment_edit,
                s.comment_delete,
                s.menu_page_setup,
                s.page_title,
                s.page_this_section,
                s.page_whole_document,
                s.page_paper,
                s.page_custom,
                s.page_width,
                s.page_height,
                s.page_portrait,
                s.page_landscape,
                s.page_margin_top,
                s.page_margin_bottom,
                s.page_margin_left,
                s.page_margin_right,
                s.page_columns,
                s.page_column_space,
                s.page_separator,
                s.page_unit,
                s.format_endnote,
                s.menu_column_break,
                s.menu_section_break,
                s.section_next_page,
                s.section_continuous,
                s.section_even,
                s.section_odd,
                s.menu_section_remove,
                s.menu_paragraph,
                s.para_title,
                s.menu_show_marks,
                s.toolbar_more,
                s.menu_font,
                s.table_align_menu,
                s.tbl_left,
                s.table_distribute_columns,
                s.table_borders_shading,
                s.table_size,
                s.bs_title,
                s.sz_title,
                s.font_title,
                s.page_margin_header,
                s.page_margin_footer,
                s.page_margin_gutter,
                s.mark_page_break,
                s.mark_section_next_column,
                s.spacing_before,
                s.spacing_after,
                s.spacing_page_break,
                s.spacing_mixed_hint,
                s.cells_mixed_hint,
                s.text_mixed_hint,
                s.cell_shading,
                s.shade_none,
                s.shade_light_gray,
                s.shade_gray,
                s.shade_orange,
                s.shade_yellow,
                s.shade_green,
                s.shade_blue,
                s.cell_borders,
                s.border_all,
                s.border_none,
                s.border_outside,
                s.border_inside,
                s.cell_valign,
                s.valign_top,
                s.valign_center,
                s.valign_bottom,
            ] {
                assert!(!text.is_empty(), "{}", language.tag());
            }
            let said = i18n::fill(s.form_err_color, "field", s.bs_color);
            assert!(!said.contains('{'), "{said}");
        }
    }

    mod activity_tests;
    mod assistant_daily_tests;
    mod assistant_layout_tests;
    mod assistant_local_tests;
    mod assistant_panel_tests;
    mod dialog_stability_tests;
    mod format_mark_tests;
    mod frame_tests;
    mod inline_ai_tests;
    mod sheet_cells_tests;
    mod sheet_csv_tests;
    mod sheet_data_tests;
    mod sheet_object_tests;
    mod sheet_pdf_tests;
    mod sheets_cells_tests;
    mod sheets_fix_tests;
    mod slides_anim_tests;
    mod slides_assistant_tests;
    mod slides_cells_tests;
    mod slides_chars_tests;
    mod slides_clip_text_tests;
    mod slides_clock_tests;
    mod slides_composing_tests;
    mod slides_context_tests;
    mod slides_deck_tests;
    mod slides_dialog_tests;
    mod slides_export_tests;
    mod slides_fill4_tests;
    mod slides_links_tests;
    mod slides_marks_tests;
    mod slides_picture_tests;
    mod slides_presenter_tests;
    mod slides_reshape_tests;
    mod slides_shape3_tests;
    mod slides_shape_tests;
    mod slides_show_ime_tests;
    mod slides_show_tests;
    mod slides_table_tests;
    mod slides_text_tests;
    mod toolbar_tests;
    mod writer_border_tests;
    mod writer_dialog_tests;
    mod writer_list_tests;
    mod writer_nav_tests;
    mod writer_object_tests;
    mod writer_paste_tests;
    mod writer_shape_tests;
    mod writer_style_tests;
}
