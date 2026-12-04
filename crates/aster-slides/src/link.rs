//! Links on text and on shapes (`a:hlinkClick`).
//!
//! A [`Link`] is what a click on linked text or on a linked shape does: open
//! an address, go to a slide, step through the show, end it. It sits on a
//! [`Run`](crate::Run) and on a [`Shape`](crate::Shape).
//!
//! A slide a link points at is named by its [`Slide::id`], which stays the
//! same while slides move, so that moving slides does not break the link.
//! Ids are given by the reader (and by [`Presentation::assign_slide_ids`] to
//! slides made since); a slide that is deleted takes the links to it with
//! it ([`drop_links_to`], done by the view in the same step of the history).
//!
//! Addresses are data from a file: [`LinkKind::Address`] holds whatever the
//! file says, but only `http`, `https` and `mailto` addresses are ever opened
//! ([`LinkKind::openable`]); a file path or another scheme is
//! [`LinkKind::Other`], shown in a hint and never followed. Addresses typed
//! by the user pass [`LinkKind::address`], which refuses everything else.

use std::collections::HashSet;

use crate::{Paragraph, Presentation, Shape, Slide, TextBody};

/// The longest address that is written, as browsers take it.
pub const MAX_ADDRESS: usize = 2083;
/// The longest tooltip, in characters.
pub const MAX_TOOLTIP: usize = 255;

/// What a link does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// An address with a scheme of the web or of e-mail, as the file has it.
    Address(String),
    /// A slide of the presentation, by [`Slide::id`].
    Slide(u64),
    Next,
    Previous,
    First,
    Last,
    /// End the show (`hlinkshowjump?jump=endshow`).
    EndShow,
    /// Anything else the file links to: a file path, another scheme, a
    /// slide it does not have, an action this program does not know. The
    /// text is for a hint; it is never followed.
    Other(String),
}

/// A link on a run or a shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub kind: LinkKind,
    /// The words shown when the pointer rests on it in the show (`tooltip`).
    pub tooltip: Option<String>,
    /// Linked text keeps the run's own colour instead of the theme's
    /// hyperlink colour (the `hlinkClr` extension, `val="tx"`).
    pub own_color: bool,
}

impl Link {
    pub fn new(kind: LinkKind) -> Self {
        Self {
            kind,
            tooltip: None,
            own_color: false,
        }
    }

    pub fn with_tooltip(mut self, tooltip: Option<String>) -> Self {
        self.tooltip = tooltip.and_then(|t| clean_tooltip(&t));
        self
    }

    /// The same link with the target another one.
    pub fn retargeted(&self, kind: LinkKind) -> Self {
        Self {
            kind,
            ..self.clone()
        }
    }
}

/// Why an address typed by the user is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError {
    Empty,
    /// Longer than [`MAX_ADDRESS`].
    TooLong,
    /// A control character or a space inside.
    BadCharacter,
    /// Not a web or e-mail address.
    Scheme,
}

/// A tooltip as one line without control characters, at most
/// [`MAX_TOOLTIP`] characters; `None` when nothing is left.
pub fn clean_tooltip(text: &str) -> Option<String> {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_TOOLTIP)
        .collect();
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// Whether `url` has the scheme of the web or of e-mail, with something
/// after it. Case does not matter.
pub fn has_web_scheme(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    ["http://", "https://"]
        .iter()
        .any(|s| lower.starts_with(s) && lower.len() > s.len())
        || (lower.starts_with("mailto:") && lower.len() > "mailto:".len())
}

impl LinkKind {
    /// The address typed by the user, made into a link: `www.` gets
    /// `http://`, a bare e-mail address gets `mailto:`, a bare host
    /// (`example.com/a`, `example.com:8080`) gets `https://`; only web and e-mail
    /// addresses are taken, without spaces or control characters.
    pub fn address(text: &str) -> Result<LinkKind, LinkError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(LinkError::Empty);
        }
        if text.chars().count() > MAX_ADDRESS {
            return Err(LinkError::TooLong);
        }
        if text.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(LinkError::BadCharacter);
        }
        let lower = text.to_ascii_lowercase();
        let full = if has_web_scheme(text) {
            text.to_owned()
        } else if lower.starts_with("www.") && lower.len() > 4 {
            format!("http://{text}")
        } else if looks_like_email(text) {
            format!("mailto:{text}")
        } else if looks_like_bare_host(text) {
            format!("https://{text}")
        } else {
            return Err(LinkError::Scheme);
        };
        Ok(LinkKind::Address(full))
    }

    /// The address to hand to the system's browser or mail program: only
    /// `http`, `https` and `mailto` addresses without control characters.
    pub fn openable(&self) -> Option<&str> {
        match self {
            LinkKind::Address(url)
                if has_web_scheme(url)
                    && url.len() <= MAX_ADDRESS
                    && !url.chars().any(|c| c.is_control())
                    && url.trim() == url
                    && !url.starts_with('-') =>
            {
                Some(url)
            }
            _ => None,
        }
    }

    /// An address read from a file: a web or e-mail address becomes
    /// [`LinkKind::Address`], anything else [`LinkKind::Other`].
    pub fn from_file_address(text: &str) -> LinkKind {
        let text: String = text.chars().take(MAX_ADDRESS).collect();
        if has_web_scheme(&text) {
            LinkKind::Address(text)
        } else {
            LinkKind::Other(text)
        }
    }

    /// The `ppaction` jump a kind that is not an address or a slide is
    /// written as, and read from.
    pub fn jump_action(&self) -> Option<&'static str> {
        Some(match self {
            LinkKind::Next => "ppaction://hlinkshowjump?jump=nextslide",
            LinkKind::Previous => "ppaction://hlinkshowjump?jump=previousslide",
            LinkKind::First => "ppaction://hlinkshowjump?jump=firstslide",
            LinkKind::Last => "ppaction://hlinkshowjump?jump=lastslide",
            LinkKind::EndShow => "ppaction://hlinkshowjump?jump=endshow",
            _ => return None,
        })
    }

    /// The kind a `ppaction://hlinkshowjump` action stands for.
    pub fn from_jump_action(action: &str) -> Option<LinkKind> {
        Some(match action.trim().rsplit('=').next()? {
            "nextslide" if action.contains("hlinkshowjump") => LinkKind::Next,
            "previousslide" if action.contains("hlinkshowjump") => LinkKind::Previous,
            "firstslide" if action.contains("hlinkshowjump") => LinkKind::First,
            "lastslide" if action.contains("hlinkshowjump") => LinkKind::Last,
            "endshow" if action.contains("hlinkshowjump") => LinkKind::EndShow,
            _ => return None,
        })
    }
}

/// A host typed without a scheme: labels of letters, digits and hyphens
/// (not starting or ending with a hyphen) with at least one dot and a last
/// label of two or more letters (so an IP address and `localhost` are not
/// taken), then optionally `:port` and a path, query or fragment.
fn looks_like_bare_host(text: &str) -> bool {
    let end = text.find(['/', '?', '#']).unwrap_or(text.len());
    let authority = &text[..end];
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if let Some(port) = port
        && (port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let valid = |label: &&str| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let last = labels[labels.len() - 1];
    // `report.pdf` is a file name, not an address, unless a port or a path
    // (`example.pdf/a`) says it is one.
    if port.is_none()
        && end == text.len()
        && FILE_EXTENSIONS.contains(&last.to_ascii_lowercase().as_str())
    {
        return false;
    }
    labels.iter().all(valid) && last.len() >= 2 && last.bytes().all(|b| b.is_ascii_alphabetic())
}

/// Last labels that make a bare `name.ext` a file name rather than a host
/// (a few are also top-level domains, `md` and `app` among them: typed
/// bare, they are taken for files; with `www.`, a path, a port or
/// `https://` they are addresses as ever).
const FILE_EXTENSIONS: &[&str] = &[
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "rtf", "csv", "md", "png", "jpg",
    "jpeg", "gif", "bmp", "svg", "zip", "rar", "7z", "mp3", "mp4", "mov", "avi", "html", "htm",
    "exe", "dmg", "app", "odt", "ods", "odp", "key", "pages", "numbers", "tar", "gz", "json",
    "xml", "wav", "flac", "mkv", "webp", "heic", "tif", "tiff", "psd", "bat", "msi", "pkg", "iso",
    "log", "ini",
];

fn looks_like_email(text: &str) -> bool {
    let Some((name, domain)) = text.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && !name.contains('@')
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}

// --- Slides and their ids ---

impl Presentation {
    /// The place of the slide with this id.
    pub fn slide_index(&self, id: u64) -> Option<usize> {
        (id != 0)
            .then(|| self.slides.iter().position(|slide| slide.id == id))
            .flatten()
    }

    /// Give every slide an id of its own: slides without one (new ones),
    /// and later slides that repeat an id (a copy), get the next free
    /// numbers. Returns whether anything changed.
    pub fn assign_slide_ids(&mut self) -> bool {
        assign_ids(&mut self.slides)
    }

    /// Whether every slide has an id of its own already.
    pub fn has_slide_ids(&self) -> bool {
        let mut seen = HashSet::new();
        self.slides
            .iter()
            .all(|slide| slide.id != 0 && seen.insert(slide.id))
    }
}

/// See [`Presentation::assign_slide_ids`].
pub fn assign_ids(slides: &mut [Slide]) -> bool {
    let mut seen = HashSet::new();
    let mut next = slides.iter().map(|s| s.id).max().unwrap_or(0) + 1;
    let mut changed = false;
    for slide in slides {
        if slide.id == 0 || !seen.insert(slide.id) {
            slide.id = next;
            seen.insert(next);
            next += 1;
            changed = true;
        }
    }
    changed
}

// --- Walking the links of a slide ---

/// Every text body of a slide's own shapes: shapes' texts and table cells'.
fn bodies_mut(slide: &mut Slide) -> impl Iterator<Item = &mut TextBody> {
    slide
        .shapes
        .iter_mut()
        .filter(|shape| !shape.inherited)
        .flat_map(|shape| {
            let table = shape
                .table
                .iter_mut()
                .flat_map(|t| t.rows.iter_mut())
                .flat_map(|r| r.cells.iter_mut())
                .filter_map(|c| c.text.as_mut());
            shape.text.iter_mut().chain(table)
        })
}

fn bodies(slide: &Slide) -> impl Iterator<Item = &TextBody> {
    slide
        .shapes
        .iter()
        .filter(|shape| !shape.inherited)
        .flat_map(|shape| {
            let table = shape
                .table
                .iter()
                .flat_map(|t| t.rows.iter())
                .flat_map(|r| r.cells.iter())
                .filter_map(|c| c.text.as_ref());
            shape.text.iter().chain(table)
        })
}

/// Every link on a slide's own shapes: on shapes, and on the runs of their
/// texts and of their table cells.
pub fn links_of(slide: &Slide) -> Vec<&Link> {
    let mut out: Vec<&Link> = Vec::new();
    for shape in slide.shapes.iter().filter(|s| !s.inherited) {
        out.extend(shape.link.as_ref());
    }
    for body in bodies(slide) {
        for paragraph in &body.paragraphs {
            out.extend(paragraph.runs.iter().filter_map(|r| r.link.as_ref()));
        }
    }
    out
}

/// Call `f` on the link slot of every shape and run of a slide's own
/// shapes (not the paragraph end marks).
pub fn each_link_mut(slide: &mut Slide, mut f: impl FnMut(&mut Option<Link>)) {
    for shape in slide.shapes.iter_mut().filter(|s| !s.inherited) {
        if shape.link.is_some() {
            f(&mut shape.link);
        }
    }
    for body in bodies_mut(slide) {
        for paragraph in &mut body.paragraphs {
            for run in &mut paragraph.runs {
                if run.link.is_some() {
                    f(&mut run.link);
                }
            }
        }
    }
}

/// Take the links to the slides with these ids out of `slides`: the links
/// that pointed at them are gone, the text stays. Returns whether any link
/// was taken out.
pub fn drop_links_to(slides: &mut [Slide], gone: &HashSet<u64>) -> bool {
    if gone.is_empty() {
        return false;
    }
    let mut changed = false;
    for slide in slides {
        each_link_mut(slide, |link| {
            if matches!(link, Some(Link { kind: LinkKind::Slide(id), .. }) if gone.contains(id)) {
                *link = None;
                changed = true;
            }
        });
    }
    changed
}

/// Take every link to a slide out of a slide (for a slide that goes to
/// another presentation, where those slides are not). Jumps to the next
/// slide and the like stay.
pub fn drop_slide_links(slide: &mut Slide) -> bool {
    let mut changed = false;
    each_link_mut(slide, |link| {
        if matches!(
            link,
            Some(Link {
                kind: LinkKind::Slide(_),
                ..
            })
        ) {
            *link = None;
            changed = true;
        }
    });
    changed
}

/// Take every link to a slide out of a shape (see [`drop_slide_links`]).
pub fn drop_slide_links_in_shape(shape: &mut Shape) -> bool {
    drop_links_in_shape(shape, |_| true)
}

/// Take the links out of a shape that point at a slide that is not among
/// `ids`.
pub fn drop_dead_slide_links_in_shape(shape: &mut Shape, ids: &HashSet<u64>) -> bool {
    drop_links_in_shape(shape, |id| !ids.contains(&id))
}

fn drop_links_in_shape(shape: &mut Shape, dead: impl Fn(u64) -> bool) -> bool {
    let mut changed = false;
    let mut visit = |link: &mut Option<Link>| {
        if let Some(Link {
            kind: LinkKind::Slide(id),
            ..
        }) = link
            && dead(*id)
        {
            *link = None;
            changed = true;
        }
    };
    visit(&mut shape.link);
    let table = shape
        .table
        .iter_mut()
        .flat_map(|t| t.rows.iter_mut())
        .flat_map(|r| r.cells.iter_mut())
        .filter_map(|c| c.text.as_mut());
    for body in shape.text.iter_mut().chain(table) {
        for paragraph in &mut body.paragraphs {
            for run in &mut paragraph.runs {
                visit(&mut run.link);
            }
        }
    }
    changed
}

// --- Text ---

impl Paragraph {
    /// The link of the character at byte `offset` (the one it starts at).
    pub fn link_at(&self, offset: usize) -> Option<&Link> {
        let mut start = 0;
        for run in &self.runs {
            let end = start + run.text.len();
            if offset >= start && offset < end {
                return run.link.as_ref();
            }
            start = end;
        }
        None
    }
}

impl TextBody {
    /// The extent of the link the caret at `at` is inside of: the neighbouring
    /// runs with the same link, in the paragraph. A caret at the very start
    /// or end of a link is not inside it (typing there does not extend it).
    pub fn link_range(
        &self,
        at: crate::edit::TextPos,
    ) -> Option<(crate::edit::TextPos, crate::edit::TextPos)> {
        let at = self.clamp(at);
        let paragraph = self.paragraphs.get(at.para)?;
        let mut spans: Vec<(usize, usize, &Option<Link>)> = Vec::new();
        let mut start = 0;
        for run in &paragraph.runs {
            let end = start + run.text.len();
            match spans.last_mut() {
                Some(last) if last.2.is_some() && *last.2 == run.link && last.1 == start => {
                    last.1 = end;
                }
                _ => spans.push((start, end, &run.link)),
            }
            start = end;
        }
        spans
            .into_iter()
            .find(|(from, to, link)| link.is_some() && at.offset > *from && at.offset < *to)
            .map(|(from, to, _)| {
                (
                    crate::edit::TextPos::new(at.para, from),
                    crate::edit::TextPos::new(at.para, to),
                )
            })
    }

    /// The links of the runs between two positions (of the run at a caret),
    /// in order, `None` for a run without one.
    pub fn links_in(
        &self,
        start: crate::edit::TextPos,
        end: crate::edit::TextPos,
    ) -> Vec<Option<&Link>> {
        self.runs_in(start, end)
            .into_iter()
            .map(|run| run.link.as_ref())
            .collect()
    }

    /// Give the characters between two positions this link (`None` takes
    /// the link off). A range with no characters changes nothing.
    pub fn set_link(
        &mut self,
        start: crate::edit::TextPos,
        end: crate::edit::TextPos,
        link: Option<Link>,
    ) {
        let (start, end) = (self.clamp(start.min(end)), self.clamp(start.max(end)));
        if start == end {
            return;
        }
        // Not through `format`: an empty range there means the word.
        self.format(start, end, |run| run.link = link.clone());
        // An empty paragraph in the range keeps its end mark plain: text
        // typed there is not linked.
        for paragraph in &mut self.paragraphs {
            paragraph.end.link = None;
        }
    }
}

// --- An address typed as text ---

/// The address that ends `text` (ignoring what follows the last space is the
/// caller's business): the last word when it starts with `http://`,
/// `https://` or `www.`, with the marks that end a sentence taken off.
/// Returns its byte range.
pub fn address_before(text: &str) -> Option<std::ops::Range<usize>> {
    let trimmed_end = text.len();
    let start = text
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let mut end = trimmed_end;
    while end > start {
        let Some(c) = text[start..end].chars().next_back() else {
            break;
        };
        if matches!(
            c,
            '.' | ','
                | ';'
                | ':'
                | '!'
                | '?'
                | ')'
                | ']'
                | '}'
                | '"'
                | '\''
                | '>'
                | '。'
                | '、'
                | '，'
                | '！'
                | '？'
                | '）'
                | '」'
                | '』'
        ) {
            end -= c.len_utf8();
        } else {
            break;
        }
    }
    let word = &text[start..end];
    let lower = word.to_ascii_lowercase();
    let ok = (lower.starts_with("http://") && lower.len() > 7)
        || (lower.starts_with("https://") && lower.len() > 8)
        || (lower.starts_with("www.") && lower.len() > 4 && lower[4..].contains('.'));
    (ok && !word.chars().any(|c| c.is_control())).then_some(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::TextPos;
    use crate::{Run, default_levels};
    use std::sync::Arc;

    #[test]
    fn a_bare_host_gets_https() {
        for (typed, full) in [
            ("example.com/a", "https://example.com/a"),
            ("Example.com", "https://Example.com"),
            (
                "sub.example.co.uk:8080/x?y=1#z",
                "https://sub.example.co.uk:8080/x?y=1#z",
            ),
            ("my-site.org?q=1", "https://my-site.org?q=1"),
        ] {
            let link = LinkKind::address(typed).unwrap();
            assert_eq!(link, LinkKind::Address(full.into()), "{typed}");
            assert_eq!(link.openable(), Some(full));
        }
        // Everything else is still refused; an IP address without a scheme too.
        for typed in [
            "ftp://x.com",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "C:\\Users\\x.txt",
            "localhost",
            "localhost:3000/a",
            "127.0.0.1",
            "127.0.0.1:80/a",
            "example.c",
            "example.c0m",
            "-a.example.com",
            "a..com",
            "example.com:",
            "example.com:80x",
            "example.com:123456",
            "exa_mple.com",
            "a.com@b",
        ] {
            assert_eq!(LinkKind::address(typed), Err(LinkError::Scheme), "{typed}");
        }
    }

    #[test]
    fn a_file_name_is_not_an_address() {
        for typed in [
            "report.pdf",
            "Report.PDF",
            "notes.md",
            "my-photo.jpeg",
            "sub.folder.xlsx",
            "setup.exe",
            "index.html",
            "Foo.app",
        ] {
            assert_eq!(LinkKind::address(typed), Err(LinkError::Scheme), "{typed}");
        }
        // A path, a port, www. or a scheme makes it an address.
        for (typed, full) in [
            ("example.pdf/a", "https://example.pdf/a"),
            ("example.pdf:8080", "https://example.pdf:8080"),
            ("example.pdf?x=1", "https://example.pdf?x=1"),
            ("www.report.pdf", "http://www.report.pdf"),
            ("https://report.pdf", "https://report.pdf"),
            ("http://notes.md", "http://notes.md"),
            ("example.com", "https://example.com"),
            ("docs.example.org", "https://docs.example.org"),
        ] {
            assert_eq!(
                LinkKind::address(typed),
                Ok(LinkKind::Address(full.into())),
                "{typed}"
            );
        }
    }

    #[test]
    fn typed_addresses_are_checked() {
        assert_eq!(
            LinkKind::address(" www.example.com "),
            Ok(LinkKind::Address("http://www.example.com".into()))
        );
        assert_eq!(
            LinkKind::address("a@b.cn"),
            Ok(LinkKind::Address("mailto:a@b.cn".into()))
        );
        assert_eq!(
            LinkKind::address("file:///etc/passwd"),
            Err(LinkError::Scheme)
        );
        assert_eq!(
            LinkKind::address("javascript:alert(1)"),
            Err(LinkError::Scheme)
        );
        assert_eq!(
            LinkKind::address("https://a b"),
            Err(LinkError::BadCharacter)
        );
        assert_eq!(LinkKind::address(""), Err(LinkError::Empty));
        let long = format!("https://a.cn/{}", "x".repeat(MAX_ADDRESS));
        assert_eq!(LinkKind::address(&long), Err(LinkError::TooLong));
    }

    #[test]
    fn only_web_and_mail_addresses_open() {
        assert_eq!(
            LinkKind::from_file_address("HTTPS://a.cn/x").openable(),
            Some("HTTPS://a.cn/x")
        );
        assert!(matches!(
            LinkKind::from_file_address("C:\\docs\\a.xlsx"),
            LinkKind::Other(_)
        ));
        assert!(matches!(
            LinkKind::from_file_address("file:///tmp/a"),
            LinkKind::Other(_)
        ));
        assert_eq!(LinkKind::Address("http:".into()).openable(), None);
        assert_eq!(LinkKind::Other("https://a.cn".into()).openable(), None);
        assert_eq!(
            LinkKind::Address("https://a.cn/\u{1}".into()).openable(),
            None
        );
    }

    #[test]
    fn jump_actions_round_trip() {
        for kind in [
            LinkKind::Next,
            LinkKind::Previous,
            LinkKind::First,
            LinkKind::Last,
            LinkKind::EndShow,
        ] {
            let action = kind.jump_action().unwrap();
            assert_eq!(LinkKind::from_jump_action(action), Some(kind));
        }
        assert_eq!(LinkKind::from_jump_action("ppaction://hlinksldjump"), None);
        assert_eq!(
            LinkKind::from_jump_action("ppaction://program?jump=nextslide"),
            None
        );
    }

    #[test]
    fn ids_are_made_unique() {
        let mut slides = vec![
            Slide {
                id: 3,
                ..Slide::default()
            },
            Slide::default(),
            Slide {
                id: 3,
                ..Slide::default()
            },
        ];
        assert!(assign_ids(&mut slides));
        let ids: Vec<u64> = slides.iter().map(|s| s.id).collect();
        assert_eq!(ids, [3, 4, 5]);
        assert!(!assign_ids(&mut slides));
    }

    #[test]
    fn an_address_at_the_end_of_text() {
        assert_eq!(address_before("see https://a.cn/x."), Some(4..18));
        assert_eq!(address_before("go to www.a.cn"), Some(6..14));
        assert_eq!(address_before("www.cn"), None);
        assert_eq!(address_before("see https://"), None);
        assert_eq!(address_before("plain words"), None);
    }

    fn body() -> TextBody {
        let mut body = TextBody {
            levels: Some(Arc::new(default_levels())),
            ..TextBody::default()
        };
        let mut paragraph = Paragraph::new_at(0, &default_levels());
        paragraph.runs.push(Run::new("abc ", 18.0));
        paragraph.runs.push(Run::new("link", 18.0));
        body.paragraphs.push(paragraph);
        body
    }

    #[test]
    fn setting_a_link_splits_runs_and_typing_at_its_ends_does_not_extend_it() {
        let mut b = body();
        let link = Link::new(LinkKind::Address("https://a.cn".into()));
        b.set_link(TextPos::new(0, 4), TextPos::new(0, 8), Some(link.clone()));
        assert_eq!(b.paragraphs[0].runs.len(), 2);
        assert_eq!(b.paragraphs[0].runs[1].link.as_ref(), Some(&link));
        // At the end: not extended.
        b.insert(TextPos::new(0, 8), "!");
        assert_eq!(b.paragraphs[0].text(), "abc link!");
        assert_eq!(b.paragraphs[0].runs.last().unwrap().link, None);
        // At the start: not extended.
        b.insert(TextPos::new(0, 4), "<");
        assert_eq!(b.paragraphs[0].text(), "abc <link!");
        assert_eq!(b.paragraphs[0].link_at(4), None);
        assert_eq!(b.paragraphs[0].link_at(5), Some(&link));
        // Inside: extended.
        b.insert(TextPos::new(0, 7), "-");
        assert_eq!(b.paragraphs[0].text(), "abc <li-nk!");
        assert_eq!(b.paragraphs[0].link_at(7), Some(&link));
        assert_eq!(
            b.link_range(TextPos::new(0, 7)),
            Some((TextPos::new(0, 5), TextPos::new(0, 10)))
        );
        assert_eq!(b.link_range(TextPos::new(0, 5)), None);
        assert_eq!(b.link_range(TextPos::new(0, 10)), None);
    }

    #[test]
    fn deleting_a_slide_takes_the_links_to_it() {
        let mut shape = Shape::new(
            crate::Frame::new(0, 0, 10, 10),
            crate::Geometry::Rect,
            crate::Role::Shape,
        );
        shape.link = Some(Link::new(LinkKind::Slide(7)));
        let mut body = body();
        body.paragraphs[0].runs[1].link = Some(Link::new(LinkKind::Slide(8)));
        body.paragraphs[0].runs[0].link = Some(Link::new(LinkKind::Next));
        shape.text = Some(body);
        let mut slides = vec![Slide {
            shapes: vec![shape],
            ..Slide::default()
        }];
        assert!(drop_links_to(&mut slides, &HashSet::from([7])));
        assert_eq!(links_of(&slides[0]).len(), 2);
        assert!(drop_links_to(&mut slides, &HashSet::from([8])));
        assert_eq!(links_of(&slides[0]).len(), 1);
        assert!(!drop_links_to(&mut slides, &HashSet::from([8])));
    }
}
