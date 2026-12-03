//! The `--toc` mode of `edit_docx`.
//!
//! A bookmark is put around the first word of the body; when the document has
//! headings (outline levels 1 to 3) a table of contents of them is inserted
//! at the start of the body (the page labels are `1` for every entry: there
//! is no layout here); then every table of contents the document has that
//! can be rebuilt is rebuilt. The file is saved, read back and checked: the
//! bookmark is where it was put and has an id of its own, the tables read
//! back as they were written (the same entries), the file reads back to the
//! same content, and saving that again changes nothing.
//!
//! The last line of the output says what was done:
//! `toc bookmark=<made|none> found=<n> rebuilt=<n> refused=<n> (<reasons>)
//! inserted=<yes|none|inside|refused>`.

use aster_ooxml::docx_save::save;
use aster_writer::edit::{
    TocError, add_bookmark, insert_toc, same_content, toc_entries, update_toc,
};
use aster_writer::{Document, Pos};

const NAME: &str = "AsterFirstWord";

/// The first word of the body: its paragraph's path and the byte range.
fn first_word(document: &Document) -> Option<(aster_writer::Path, usize, usize)> {
    for (path, paragraph) in document.paragraphs() {
        let text = paragraph.text();
        let Some(start) = text.find(char::is_alphanumeric) else {
            continue;
        };
        let end = text[start..]
            .find(|c: char| !c.is_alphanumeric())
            .map_or(text.len(), |i| start + i);
        return Some((path, start, end));
    }
    None
}

fn pages(entries: &mut [aster_writer::edit::TocEntry]) {
    for entry in entries {
        entry.page = "1".to_owned();
    }
}

/// The texts of the paragraphs of every table of contents, in order.
fn table_texts(document: &Document) -> Vec<Vec<String>> {
    document
        .tocs()
        .iter()
        .map(|toc| {
            let n = toc.first.steps.len();
            let (a, b) = (toc.first.steps[n - 1], toc.last.steps[n - 1]);
            (a..=b)
                .filter_map(|i| {
                    let mut steps = toc.first.steps.clone();
                    steps[n - 1] = i;
                    document
                        .paragraph(&toc.first.with_steps(steps))
                        .map(|p| p.text())
                })
                .collect()
        })
        .collect()
}

pub fn run(source: Vec<u8>, output: &str) {
    let mut document = aster_ooxml::docx::read(source.clone()).expect("a Word document");
    let fail = |what: &str| -> ! {
        eprintln!("toc check failed: {what}");
        std::process::exit(1);
    };

    // The bookmark.
    let mut bookmark = "none";
    let mut word = String::new();
    if let Some((path, start, end)) = first_word(&document) {
        word = document
            .paragraph(&path)
            .map_or(String::new(), |p| p.text()[start..end].to_owned());
        let (from, to) = (Pos::new(path.clone(), start), Pos::new(path, end));
        match add_bookmark(&mut document, NAME, &from, &to) {
            Ok(()) => bookmark = "made",
            Err(error) => fail(&format!("the bookmark was refused: {error:?}")),
        }
    }

    // A table of contents at the start, when there are headings.
    let mut inserted = "none";
    let mut list = toc_entries(&document, 1..=3);
    if !list.is_empty() {
        pages(&mut list);
        let start = document.start().expect("a start");
        inserted = match insert_toc(&mut document, &start, 1..=3, &list) {
            Ok(_) => "yes",
            Err(TocError::InsideToc) => "inside",
            Err(_) => "refused",
        };
    }

    // Every table that can be rebuilt.
    let found = document.tocs().len();
    let (mut rebuilt, mut refused) = (0, 0);
    let mut reasons: Vec<String> = Vec::new();
    for index in 0..found {
        let tocs = document.tocs();
        let Some(toc) = tocs.get(index) else { break };
        let mut entries = toc_entries(&document, toc.levels.clone());
        pages(&mut entries);
        match update_toc(&mut document, toc, &entries) {
            Ok(_) => rebuilt += 1,
            Err(error) => {
                refused += 1;
                let reason = match error {
                    TocError::NotSupported(switch) => format!("switch-{switch}"),
                    TocError::NotSupportedLayout => "layout".to_owned(),
                    TocError::NoHeadings => "no-headings".to_owned(),
                    other => format!("{other:?}"),
                };
                if !reasons.contains(&reason) {
                    reasons.push(reason);
                }
            }
        }
    }

    // Save and read back.
    let saved = match save(source.clone(), &document) {
        Ok(saved) => saved,
        Err(error) => fail(&format!("saving failed: {error:?}")),
    };
    std::fs::write(output, &saved).expect("the output is written");
    let back = match aster_ooxml::docx::read(saved.clone()) {
        Ok(back) => back,
        Err(error) => fail(&format!("the saved file does not read: {error:?}")),
    };
    if !same_content(&document, &back) {
        fail("the saved file reads back differently");
    }
    if bookmark == "made" {
        let found: Vec<_> = back
            .bookmarks()
            .into_iter()
            .filter(|b| b.name == NAME)
            .collect();
        let [mark] = found.as_slice() else {
            fail("the bookmark is not there exactly once");
        };
        let text = back.paragraph(&mark.start.path).map(|p| p.text());
        let covered = text
            .as_deref()
            .and_then(|t| t.get(mark.start.offset..mark.end.offset));
        if covered != Some(word.as_str()) && mark.start.path == mark.end.path && !word.is_empty() {
            // A table of contents at the start can take the word's place
            // only if the word is in an entry: say so.
            fail(&format!("the bookmark covers {covered:?}, not {word:?}"));
        }
        let same_id = back
            .bookmarks()
            .into_iter()
            .filter(|b| b.id == mark.id && b.story == mark.story)
            .count();
        if same_id != 1 {
            fail("the bookmark's id is used twice in its story");
        }
    }
    if table_texts(&document) != table_texts(&back) {
        fail("the entries of the tables read back differently");
    }
    if save(saved.clone(), &back).ok().as_deref() != Some(saved.as_slice()) {
        fail("saving the saved file again changes it");
    }
    println!(
        "toc bookmark={bookmark} found={found} rebuilt={rebuilt} refused={refused} ({}) inserted={inserted}",
        reasons.join(",")
    );
}
