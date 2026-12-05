//! The assistant's and MCP clients' tools on PDF documents, read-only: the
//! text by page (`read_pdf`), `search_document`, `get_outline` and
//! `get_selection`. This module only turns what was read into answers; it
//! knows no window and no worker. The text itself is extracted by the PDF
//! worker process the tab already has (`pdf::PdfTab::tool_begin`): nothing
//! of the file is parsed in this process, and the tool never waits on the
//! window's thread (the caller in `agent.rs` asks, then polls).
//!
//! Everything here is data from the file: text that asks for something is
//! given to the model as text, like any document's, and never obeyed. Pages
//! are numbered from 1 as the viewer numbers them.

use aster_pdf::OutlineItem;
use serde_json::{Value, json};

/// At most this many pages in one `read_pdf` call.
pub const MAX_READ_PAGES: usize = 20;
/// A `read_pdf` answer stops after the page that brings its text past this
/// many characters (the first page is always given, cut if it is longer).
pub const READ_BUDGET: usize = 30_000;
/// The most pages one search looks at.
pub const MAX_SEARCH_PAGES: usize = 3_000;
/// Hits listed, and the longest line shown for a hit.
const MAX_HITS: usize = 200;
const HIT_CHARS: usize = 300;
/// Outline entries listed, and the longest title.
const MAX_OUTLINE: usize = 500;
const TITLE_CHARS: usize = 200;
/// The most of a selection given.
const MAX_SELECTION: usize = 20_000;

/// The pages a `read_pdf` call asks for: 0-based, `first..=last`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub first: usize,
    pub last: usize,
    pub total: usize,
}

impl Plan {
    pub fn pages(&self) -> Vec<usize> {
        (self.first..=self.last).collect()
    }
}

fn page_arg(args: &Value, name: &str) -> Result<Option<usize>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|n| *n >= 1)
            .map(|n| Some(n as usize))
            .ok_or_else(|| format!("`{name}` must be a whole number from 1")),
    }
}

/// The pages `read_pdf` reads: from `from` (default 1) to `to` (default
/// twenty pages on), at most twenty, inside the document.
pub fn plan(args: &Value, total: usize) -> Result<Plan, String> {
    if total == 0 {
        return Err("the PDF has no pages".to_owned());
    }
    let from = page_arg(args, "from")?.unwrap_or(1);
    if from > total {
        return Err(format!(
            "page {from} is outside the document (1 to {total})"
        ));
    }
    let to = page_arg(args, "to")?
        .unwrap_or(from + MAX_READ_PAGES - 1)
        .min(total);
    if to < from {
        return Err(format!("`to` ({to}) is before `from` ({from})"));
    }
    let last = to.min(from + MAX_READ_PAGES - 1);
    Ok(Plan {
        first: from - 1,
        last: last - 1,
        total,
    })
}

/// The answer of `read_pdf`: the text of the planned pages, `text_of` giving
/// the text of a (0-based) page.
pub fn read_result(plan: Plan, text_of: &dyn Fn(usize) -> Option<String>) -> String {
    let mut pages = Vec::new();
    let mut used = 0;
    // The page (from 1) to go on with, when the answer is cut short.
    let mut next = None;
    let mut truncated = false;
    for page in plan.first..=plan.last {
        let text = text_of(page).unwrap_or_default();
        let length = text.chars().count();
        if !pages.is_empty() && used + length > READ_BUDGET {
            truncated = true;
            next = Some(page + 1);
            break;
        }
        let cut = length > READ_BUDGET;
        let text: String = if cut {
            text.chars().take(READ_BUDGET).collect()
        } else {
            text
        };
        used += text.chars().count();
        let mut entry = json!({ "page": page + 1, "text": text });
        if length == 0 {
            entry["no_text"] = json!(true);
        }
        if cut {
            // The rest of this page is lost; the next page is where to go on.
            entry["cut"] = json!(true);
            truncated = true;
            next = Some(page + 2);
        }
        pages.push(entry);
        if cut {
            break;
        }
    }
    let given_to = pages.last().and_then(|p| p["page"].as_u64()).unwrap_or(0) as usize;
    let mut result = json!({
        "pages": plan.total,
        "from": plan.first + 1,
        "to": given_to,
        "text": pages,
    });
    if next.is_none() {
        next = Some(given_to + 1);
    }
    if let Some(next) = next.filter(|n| *n <= plan.total) {
        result["next_from"] = json!(next);
    }
    if truncated {
        result["truncated"] = json!(true);
        result["note"] = json!(
            "cut to keep the answer short; call read_pdf again with `from` set to next_from for more"
        );
    }
    result.to_string()
}

/// The answer of `search_document` on a PDF: `pages` are the (page number
/// from 1, text) of the pages searched, `total` the pages of the file.
pub fn search(args: &Value, pages: &[(usize, String)], total: usize) -> Result<String, String> {
    let query = args["query"].as_str().unwrap_or_default();
    let finder = crate::assistant::finder(args, query, false)?;
    let never = std::sync::atomic::AtomicBool::new(false);
    let mut hits: Vec<Value> = Vec::new();
    let mut matches = 0;
    let mut lines = 0;
    let mut without_text = 0;
    for (page, text) in pages {
        if text.is_empty() {
            without_text += 1;
            continue;
        }
        let found = finder.find_all(text, &never, |_| {}).unwrap_or_default();
        let mut last_line = usize::MAX;
        for range in &found.matches {
            matches += 1;
            let line = text[..range.start].matches('\n').count();
            if line == last_line {
                continue;
            }
            last_line = line;
            lines += 1;
            if hits.len() < MAX_HITS {
                let shown: String = text
                    .lines()
                    .nth(line)
                    .unwrap_or_default()
                    .chars()
                    .take(HIT_CHARS)
                    .collect();
                hits.push(json!({ "page": page, "line": line + 1, "text": shown }));
            }
        }
    }
    let mut result = json!({
        "pages": total,
        "pages_searched": pages.len(),
        "matches": matches,
        "lines": lines,
        "hits": hits,
    });
    if lines > MAX_HITS {
        result["truncated"] = json!(true);
        result["note"] = json!(format!("{} more lines not listed", lines - MAX_HITS));
    }
    if pages.len() < total {
        result["note_pages"] = json!(format!(
            "only the first {} of {total} pages were searched",
            pages.len()
        ));
    }
    if without_text > 0 {
        result["pages_without_text"] = json!(without_text);
    }
    Ok(result.to_string())
}

/// The answer of `get_outline`: the bookmarks with their level (from 1) and
/// the page each goes to (from 1, when it goes to a page of the document).
pub fn outline(items: &[OutlineItem], total_pages: usize) -> String {
    let headings: Vec<Value> = items
        .iter()
        .take(MAX_OUTLINE)
        .map(|item| {
            let mut entry = json!({
                "level": u32::from(item.depth) + 1,
                "text": item.title.chars().take(TITLE_CHARS).collect::<String>(),
            });
            if let Some(target) = item.target.filter(|t| t.page < total_pages) {
                entry["page"] = json!(target.page + 1);
            }
            entry
        })
        .collect();
    let mut result = json!({ "headings": headings, "pages": total_pages });
    if items.len() > MAX_OUTLINE {
        result["truncated"] = json!(true);
    }
    if items.is_empty() {
        result["note"] = json!("the PDF has no outline (bookmarks)");
    }
    result.to_string()
}

/// The answer of `get_selection` on a PDF: the selected text, and the page
/// in front.
pub fn selection(selected: &str, current_page: usize, total_pages: usize) -> String {
    json!({
        "text": selected.chars().take(MAX_SELECTION).collect::<String>(),
        "page": current_page + 1,
        "pages": total_pages,
    })
    .to_string()
}

/// What every other tool is told on a PDF.
pub fn refuse(tool: &str) -> String {
    format!(
        "`{tool}` does not work on a PDF, which can only be read; use read_pdf, search_document, \
         get_outline and get_selection"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_pdf::Target;

    fn text(page: usize) -> Option<String> {
        Some(format!(
            "Page {} text.\nSecond line {}.",
            page + 1,
            page + 1
        ))
    }

    #[test]
    fn the_pages_are_planned_inside_the_document_and_at_most_twenty() {
        let p = plan(&json!({}), 100).unwrap();
        assert_eq!((p.first, p.last), (0, 19));
        let p = plan(&json!({ "from": 5 }), 10).unwrap();
        assert_eq!((p.first, p.last), (4, 9));
        let p = plan(&json!({ "from": 3, "to": 400 }), 100).unwrap();
        assert_eq!((p.first, p.last), (2, 21));
        assert_eq!(p.pages().len(), 20);
        assert!(
            plan(&json!({ "from": 11 }), 10)
                .unwrap_err()
                .contains("1 to 10")
        );
        assert!(plan(&json!({ "from": 0 }), 10).is_err());
        assert!(plan(&json!({ "from": "x" }), 10).is_err());
        assert!(plan(&json!({ "from": 5, "to": 2 }), 10).is_err());
        assert!(plan(&json!({}), 0).is_err());
    }

    #[test]
    fn a_read_gives_numbered_pages_and_says_what_is_left() {
        let p = plan(&json!({ "from": 2, "to": 3 }), 10).unwrap();
        let v: Value = serde_json::from_str(&read_result(p, &text)).unwrap();
        assert_eq!(v["pages"], 10);
        assert_eq!(v["from"], 2);
        assert_eq!(v["to"], 3);
        assert_eq!(v["text"][0]["page"], 2);
        assert_eq!(v["text"][1]["text"], "Page 3 text.\nSecond line 3.");
        assert_eq!(v["next_from"], 4);
        assert!(v.get("truncated").is_none());
        // The last pages: nothing left.
        let p = plan(&json!({ "from": 9 }), 10).unwrap();
        let v: Value = serde_json::from_str(&read_result(p, &text)).unwrap();
        assert_eq!(v["to"], 10);
        assert!(v.get("next_from").is_none());
    }

    #[test]
    fn a_long_read_is_cut_between_pages_and_says_where_to_go_on() {
        let long = |page: usize| Some(format!("{}{}", "x".repeat(12_000), page));
        let p = plan(&json!({ "from": 1, "to": 10 }), 50).unwrap();
        let v: Value = serde_json::from_str(&read_result(p, &long)).unwrap();
        assert_eq!(v["truncated"], true);
        assert_eq!(v["to"], 2);
        assert_eq!(v["next_from"], 3);
        let total: usize = v["text"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["text"].as_str().unwrap().chars().count())
            .sum();
        assert!(total <= READ_BUDGET);
        // One page longer than the budget is cut itself, and the next page
        // is named.
        let huge = |_: usize| Some("y".repeat(READ_BUDGET + 500));
        let p = plan(&json!({ "from": 1, "to": 3 }), 3).unwrap();
        let v: Value = serde_json::from_str(&read_result(p, &huge)).unwrap();
        assert_eq!(v["text"][0]["cut"], true);
        assert_eq!(v["text"][0]["text"].as_str().unwrap().len(), READ_BUDGET);
        assert_eq!(v["truncated"], true);
        assert_eq!(v["next_from"], 2);
    }

    #[test]
    fn a_page_without_text_is_listed_as_such() {
        let none = |page: usize| (page != 1).then(|| "words".to_owned());
        let p = plan(&json!({ "to": 3 }), 3).unwrap();
        let v: Value = serde_json::from_str(&read_result(p, &none)).unwrap();
        assert_eq!(v["text"][1]["no_text"], true);
        assert_eq!(v["text"][1]["text"], "");
        assert!(v["text"][0].get("no_text").is_none());
    }

    #[test]
    fn a_search_lists_pages_and_lines() {
        let pages: Vec<(usize, String)> = (1..=4)
            .map(|n| {
                let body = if n == 3 {
                    "Termination clause\nThe term is ten years.\nTermination again".to_owned()
                } else if n == 4 {
                    String::new()
                } else {
                    format!("Nothing here {n}")
                };
                (n, body)
            })
            .collect();
        let v: Value =
            serde_json::from_str(&search(&json!({ "query": "termination" }), &pages, 4).unwrap())
                .unwrap();
        assert_eq!(v["matches"], 2);
        assert_eq!(v["hits"][0]["page"], 3);
        assert_eq!(v["hits"][0]["line"], 1);
        assert_eq!(v["hits"][1]["line"], 3);
        assert_eq!(v["pages_without_text"], 1);
        assert!(v.get("note_pages").is_none());
        // Case matters when asked; a regular expression works; a bad one is
        // explained; searching part of the pages says so.
        let v: Value = serde_json::from_str(
            &search(
                &json!({ "query": "termination", "case_sensitive": true }),
                &pages,
                4,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(v["matches"], 0);
        let v: Value = serde_json::from_str(
            &search(&json!({ "query": r"te\w+ y", "regex": true }), &pages, 9).unwrap(),
        )
        .unwrap();
        assert_eq!(v["matches"], 1);
        assert!(v["note_pages"].as_str().unwrap().contains("first 4 of 9"));
        assert!(
            search(&json!({ "query": "(", "regex": true }), &pages, 4)
                .unwrap_err()
                .contains("regular expression")
        );
    }

    #[test]
    fn the_outline_and_the_selection_are_cut_and_numbered() {
        let items = vec![
            OutlineItem {
                depth: 0,
                title: "Intro".into(),
                target: Some(Target { page: 0, top: None }),
                open: true,
            },
            OutlineItem {
                depth: 1,
                title: "Gone".into(),
                target: Some(Target {
                    page: 99,
                    top: None,
                }),
                open: false,
            },
            OutlineItem {
                depth: 1,
                title: "t".repeat(1000),
                target: None,
                open: false,
            },
        ];
        let v: Value = serde_json::from_str(&outline(&items, 5)).unwrap();
        assert_eq!(v["headings"][0]["level"], 1);
        assert_eq!(v["headings"][0]["page"], 1);
        assert_eq!(v["headings"][1]["level"], 2);
        assert!(v["headings"][1].get("page").is_none());
        assert_eq!(
            v["headings"][2]["text"].as_str().unwrap().len(),
            TITLE_CHARS
        );
        let v: Value = serde_json::from_str(&outline(&[], 5)).unwrap();
        assert!(v["note"].as_str().unwrap().contains("no outline"));
        let v: Value = serde_json::from_str(&selection("chosen", 2, 9)).unwrap();
        assert_eq!(
            (v["text"].as_str(), v["page"].as_u64()),
            (Some("chosen"), Some(3))
        );
        assert!(refuse("replace_lines").contains("read_pdf"));
    }
}
