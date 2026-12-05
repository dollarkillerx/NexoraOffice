//! Hyperlinks in cells: what the file's `<hyperlinks>` say (an address
//! outside the workbook, or a place in it), the `HYPERLINK()` function, and
//! where following a link goes.
//!
//! A link covers a range (usually one cell) and has an address, a place
//! (`location`, such as `Sheet2!A1`) or both, the text it was made with
//! (`display`) and a tooltip. Following is decided here and carried out by
//! the window: [`Hyperlink::goal`] says whether the link opens a web or
//! mail address (the only addresses ever handed to the system), jumps to a
//! cell, or cannot be followed.

use crate::address::{CellRange, CellRef};
use crate::model::{Sheet, Value, Workbook};
use crate::structure::Lines;
use crate::validation::parse_range;

/// More links than this on one sheet are not read.
pub const MAX_LINKS: usize = 100_000;

/// One link of a sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hyperlink {
    pub range: CellRange,
    /// An address outside the workbook: a web or mail address, a file.
    pub address: Option<String>,
    /// A place in a workbook: `Sheet2!A1`, `'My sheet'!B2:C3`, a name.
    pub location: Option<String>,
    /// The text the cell was given with the link.
    pub display: Option<String>,
    pub tooltip: Option<String>,
}

/// Where following a link goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkGoal {
    /// An `http`, `https` or `mailto` address, for the system to open.
    Open(String),
    /// A cell range, on a named sheet or (`None`) the sheet the link is on.
    Jump(Option<String>, CellRange),
    /// A file, a name or anything else: shown, not followed.
    Shown(String),
}

impl Hyperlink {
    /// A link on one cell to an outside address.
    pub fn to_address(at: CellRef, address: &str) -> Self {
        Self {
            range: CellRange::single(at),
            address: Some(address.to_owned()),
            location: None,
            display: None,
            tooltip: None,
        }
    }

    /// A link on one cell to a place in the workbook.
    pub fn to_place(at: CellRef, location: &str) -> Self {
        Self {
            range: CellRange::single(at),
            address: None,
            location: Some(location.to_owned()),
            display: None,
            tooltip: None,
        }
    }

    /// What the link says, for the status bar: its address, else its place.
    pub fn shown(&self) -> String {
        match (&self.address, &self.location) {
            (Some(address), Some(location)) if !location.is_empty() => {
                format!("{address}#{location}")
            }
            (Some(address), _) => address.clone(),
            (None, Some(location)) => location.clone(),
            (None, None) => String::new(),
        }
    }

    /// Where following it goes.
    pub fn goal(&self) -> LinkGoal {
        if let Some(address) = self.address.as_deref().filter(|a| !a.is_empty()) {
            return goal_of_address(address);
        }
        match self.location.as_deref() {
            Some(location) => match parse_range(location) {
                Some((sheet, range)) => LinkGoal::Jump(sheet, range),
                None => LinkGoal::Shown(location.to_owned()),
            },
            None => LinkGoal::Shown(String::new()),
        }
    }

    /// Moved with inserted or deleted lines; `None` when all of it is
    /// deleted.
    pub fn moved(&self, lines: &Lines) -> Option<Hyperlink> {
        Some(Hyperlink {
            range: lines.moved_range(self.range)?,
            ..self.clone()
        })
    }
}

/// An address as a goal: only web and mail addresses are opened.
pub fn goal_of_address(address: &str) -> LinkGoal {
    if is_openable(address) {
        LinkGoal::Open(address.to_owned())
    } else {
        LinkGoal::Shown(address.to_owned())
    }
}

/// The rule of the other tabs: an absolute `http` or `https` address, or
/// `mailto`, without control characters or spaces at its ends.
pub fn is_openable(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    if url.chars().any(char::is_control) || url.trim() != url || url.starts_with('-') {
        return false;
    }
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => rest.len() > 2 && rest.starts_with("//") && !rest[2..].starts_with('/'),
        "mailto" => !rest.is_empty(),
        _ => false,
    }
}

impl Sheet {
    /// The links, sorted by their first cell.
    pub fn links(&self) -> &[Hyperlink] {
        &self.hyperlinks
    }

    /// Replace the links (sorted by place here; the rest of a link that
    /// would not fit the sheet is dropped).
    pub fn set_links(&mut self, mut links: Vec<Hyperlink>) {
        links.truncate(MAX_LINKS);
        links.sort_by_key(|l| (l.range.first.row, l.range.first.col));
        self.link_span = links
            .iter()
            .map(|l| l.range.rows())
            .max()
            .unwrap_or(1)
            .max(1);
        self.hyperlinks = links;
    }

    /// The link on a cell, if any.
    pub fn link_at(&self, at: CellRef) -> Option<&Hyperlink> {
        if self.hyperlinks.is_empty() {
            return None;
        }
        // Links start at or above the cell, within the tallest link's rows.
        let low = at.row.saturating_sub(self.link_span - 1);
        let from = self.hyperlinks.partition_point(|l| l.range.first.row < low);
        self.hyperlinks[from..]
            .iter()
            .take_while(|l| l.range.first.row <= at.row)
            .find(|l| l.range.contains(at))
    }

    /// The link of a cell or of the merged area it is part of.
    pub fn link_of(&self, at: CellRef) -> Option<&Hyperlink> {
        self.link_at(at)
            .or_else(|| self.merge_at(at).and_then(|m| self.link_at(m.first)))
    }
}

/// The text of a string literal at the start of `text`, and what follows
/// it. `""` inside is a quote.
fn literal(text: &str) -> Option<(String, &str)> {
    let rest = text.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.char_indices();
    while let Some((i, c)) = chars.next() {
        if c == '"' {
            if rest[i + 1..].starts_with('"') {
                out.push('"');
                chars.next();
                continue;
            }
            return Some((out, &rest[i + 1..]));
        }
        out.push(c);
    }
    None
}

/// The arguments of a call of `HYPERLINK`, as written, if `formula` is
/// one (and nothing else): `HYPERLINK("http://x","name")`.
pub fn hyperlink_call(formula: &str) -> Option<Vec<String>> {
    let text = formula.trim();
    let head = text.get(..10)?;
    if !head.eq_ignore_ascii_case("HYPERLINK(") || !text.ends_with(')') {
        return None;
    }
    let inner = &text[10..text.len() - 1];
    let mut args = Vec::new();
    let mut depth = 0i32;
    let mut quoted = false;
    let mut start = 0;
    for (i, c) in inner.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ',' if !quoted && depth == 0 => {
                args.push(inner[start..i].trim().to_owned());
                start = i + 1;
            }
            _ => {}
        }
    }
    if quoted || depth != 0 {
        return None;
    }
    args.push(inner[start..].trim().to_owned());
    (1..=2).contains(&args.len()).then_some(args)
}

impl Workbook {
    /// The text of an argument of `HYPERLINK`: string literals and cells
    /// joined with `&`. `None` for anything else.
    fn link_text(&self, sheet: usize, expression: &str) -> Option<String> {
        let mut out = String::new();
        let mut rest = expression.trim();
        loop {
            if let Some((text, after)) = literal(rest) {
                out.push_str(&text);
                rest = after.trim_start();
            } else {
                let end = rest.find('&').unwrap_or(rest.len());
                let (name, range) = parse_range(&rest[..end])?;
                if range.first != range.last {
                    return None;
                }
                let host = match name {
                    Some(name) => self
                        .sheets
                        .iter()
                        .find(|s| s.name.eq_ignore_ascii_case(&name))?,
                    None => self.sheets.get(sheet)?,
                };
                match host.cell(range.first).map(|c| &c.value) {
                    Some(Value::Text(text)) => out.push_str(text),
                    Some(Value::Number(n)) => out.push_str(&crate::format::general(*n)),
                    Some(Value::Empty) | None => {}
                    _ => return None,
                }
                rest = rest[end..].trim_start();
            }
            match rest.strip_prefix('&') {
                Some(more) => rest = more.trim_start(),
                None if rest.is_empty() => return Some(out),
                None => return None,
            }
        }
    }

    /// What a cell holding `=HYPERLINK(address, name)` links to, if it
    /// does and the address can be worked out from literals and cells: a
    /// link on that one cell.
    pub fn formula_link(&self, sheet: usize, at: CellRef) -> Option<Hyperlink> {
        let cell = self.sheets.get(sheet)?.cell(at)?;
        let args = hyperlink_call(cell.formula.as_deref()?)?;
        let target = self.link_text(sheet, &args[0])?;
        let mut link = match target.strip_prefix('#') {
            Some(place) => Hyperlink::to_place(at, place),
            None => Hyperlink::to_address(at, &target),
        };
        link.display = args.get(1).and_then(|a| self.link_text(sheet, a));
        Some(link)
    }

    /// The link a cell has: its own, or the one its `HYPERLINK()` formula
    /// makes.
    pub fn link_for(&self, sheet: usize, at: CellRef) -> Option<Hyperlink> {
        let target = self.sheets.get(sheet)?;
        if let Some(link) = target.link_of(at) {
            return Some(link.clone());
        }
        self.formula_link(sheet, at)
    }

    /// Whether a cell shows as a link: it has one, or its formula is a
    /// call of `HYPERLINK`.
    pub fn is_link(&self, sheet: usize, at: CellRef) -> bool {
        let Some(target) = self.sheets.get(sheet) else {
            return false;
        };
        target.link_of(at).is_some()
            || target
                .cell(at)
                .and_then(|c| c.formula.as_deref())
                .is_some_and(|f| hyperlink_call(f).is_some())
    }
}

/// The text of a link's place made for the sheet list: `Sheet2!A1`, with
/// the name quoted when it needs it.
pub fn place_text(sheet: &str, range: CellRange) -> String {
    let plain = !sheet.is_empty()
        && sheet
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        && !sheet.starts_with(|c: char| c.is_ascii_digit());
    if plain {
        format!("{sheet}!{range}")
    } else {
        format!("'{}'!{range}", sheet.replace('\'', "''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cell, SheetBuilder, SheetKind};
    use std::sync::Arc;

    fn at(text: &str) -> CellRef {
        CellRef::parse(text).unwrap()
    }

    #[test]
    fn only_web_and_mail_addresses_are_opened() {
        let go = |a: &str| Hyperlink::to_address(at("A1"), a).goal();
        assert_eq!(
            go("https://example.com/a"),
            LinkGoal::Open("https://example.com/a".into())
        );
        assert_eq!(
            go("mailto:a@b.example"),
            LinkGoal::Open("mailto:a@b.example".into())
        );
        assert_eq!(
            go("file:///etc/passwd"),
            LinkGoal::Shown("file:///etc/passwd".into())
        );
        assert_eq!(
            go("javascript:alert(1)"),
            LinkGoal::Shown("javascript:alert(1)".into())
        );
        assert_eq!(go("report.xlsx"), LinkGoal::Shown("report.xlsx".into()));
        assert_eq!(
            go(" https://a.example"),
            LinkGoal::Shown(" https://a.example".into())
        );
    }

    #[test]
    fn a_place_is_a_jump() {
        let goal = |l: &str| Hyperlink::to_place(at("A1"), l).goal();
        assert_eq!(
            goal("Sheet2!B3"),
            LinkGoal::Jump(Some("Sheet2".into()), CellRange::single(at("B3")))
        );
        assert_eq!(
            goal("'My 表'!$A$1:$B$2"),
            LinkGoal::Jump(Some("My 表".into()), CellRange::parse("A1:B2").unwrap())
        );
        assert_eq!(
            goal("C4"),
            LinkGoal::Jump(None, CellRange::single(at("C4")))
        );
        assert_eq!(goal("TaxRate"), LinkGoal::Shown("TaxRate".into()));
        assert_eq!(
            place_text("My 表", CellRange::single(at("A1"))),
            "'My 表'!A1"
        );
        assert_eq!(place_text("Data", CellRange::single(at("A1"))), "Data!A1");
    }

    #[test]
    fn links_are_found_by_cell_and_by_range() {
        let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet).finish();
        let mut tall = Hyperlink::to_address(at("C2"), "https://a.example");
        tall.range = CellRange::parse("C2:D4").unwrap();
        sheet.set_links(vec![
            Hyperlink::to_address(at("B9"), "https://b.example"),
            tall,
            Hyperlink::to_address(at("A1"), "https://c.example"),
        ]);
        assert_eq!(sheet.links()[0].range.first, at("A1"));
        assert!(sheet.link_at(at("A1")).is_some());
        assert!(sheet.link_at(at("D4")).is_some());
        assert!(sheet.link_at(at("D5")).is_none());
        assert!(sheet.link_at(at("B2")).is_none());
        assert_eq!(
            sheet.link_at(at("B9")).unwrap().address.as_deref(),
            Some("https://b.example")
        );
    }

    #[test]
    fn the_function_gives_a_link() {
        assert_eq!(
            hyperlink_call("HYPERLINK(\"https://x.example/?a=1,2\",\"名前\")").unwrap(),
            vec!["\"https://x.example/?a=1,2\"", "\"名前\""]
        );
        assert_eq!(hyperlink_call("hyperlink(B1)").unwrap(), vec!["B1"]);
        assert!(hyperlink_call("SUM(A1:A2)").is_none());
        assert!(hyperlink_call("HYPERLINK(A1,B1,C1)").is_none());
        assert!(hyperlink_call("HYPERLINK(\"a\")+1").is_none());

        let mut builder = SheetBuilder::new("表", SheetKind::Worksheet);
        builder.push(0, Cell::new(0, Value::Text(Arc::from("example.com/p"))));
        let mut call = Cell::new(1, Value::Text(Arc::from("開く")));
        call.formula = Some(Arc::from("HYPERLINK(\"https://\"&A1,\"開く\")"));
        builder.push(0, call);
        let mut odd = Cell::new(2, Value::Empty);
        odd.formula = Some(Arc::from("HYPERLINK(IF(A1=\"\",\"a\",\"b\"))"));
        builder.push(0, odd);
        let book = Workbook {
            sheets: vec![builder.finish()],
            ..Workbook::default()
        };
        let link = book.link_for(0, at("B1")).unwrap();
        assert_eq!(link.address.as_deref(), Some("https://example.com/p"));
        assert_eq!(link.display.as_deref(), Some("開く"));
        assert!(book.is_link(0, at("C1")));
        assert!(book.link_for(0, at("C1")).is_none());
        assert!(!book.is_link(0, at("A1")));
    }
}
