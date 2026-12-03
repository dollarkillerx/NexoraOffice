//! Open a document, make a few visible edits as the Writer tab would, and
//! save a copy that can be looked at in other programs.
//!
//! `cargo run -p aster-ooxml --example edit_docx -- in.docx out.docx`
//!
//! The edits: a sentence typed at the end of the first paragraph, the first
//! words of the second made bold, the third paragraph split in two, and a
//! bullet list of three items added at the end; then, in the first table of
//! the document if it has one, a row and a column added and the last row
//! removed (its text is gone with it); a link on the first two words of the
//! first paragraph that has them; a small picture at the end of the first
//! paragraph; and a table of two rows and three columns after the first
//! paragraph. `blank` as the input starts from a new document.
//!
//! With `shape` as a third argument the document also gets: in the first
//! table, the first two cells of the first row merged, a column border
//! moved, the first row made taller and the last cell of the last row split
//! in two; and the first drawing it has made to float with the text
//! wrapping around it, moved a little, and made a little larger.
//!
//! With `--stories` as a third argument nothing but the end of the first
//! header and of the first footnote is typed into, and the saved file is
//! checked: it reads back with that text in the same story, the text of the
//! body is as it was, and no part but the header's and the footnotes' part
//! differs from the file that was opened (byte for byte). The last line says
//! what was done: `stories header=<part or -> footnote=<id or ->`.
//!
//! With `--page` the last section gets another paper size, landscape and two
//! columns (and header and footer distances and a gutter), a continuous section break is made in the last paragraph, an
//! endnote at the end of the body (typed into), the first table's first
//! cell is shaded and given a box of lines (the whole table gets an outside
//! border and is centred), and the first two paragraphs
//! get space before and a page break before (the first also gets indents, line
//! spacing, keep options and a small-caps, double-strike, subscript, spaced and
//! lowered look); the file is saved, read back,
//! and checked: the values read back, the text of the body, and that no part
//! differs from the file that was opened but the main part, the content types,
//! the main part's relationships, the endnotes part and, where it was made,
//! `word/settings.xml` with nothing but the `endnotePr` element put in. The
//! last line says what was done: `page sections=<n> endnote=<id or -> table=<yes or no>
//! settings=<spliced, kept or none> refused=<0 or 1> options=<letters>`. The
//! last section also gets a different first page (`t`), page numbers in upper
//! Roman numerals from 3 (`n`), a header of its own that is a copy of the one
//! it showed with a mark typed in (`u`), and the document gets different odd
//! and even pages (`e`); the letters of what changed something are listed
//! (`-` for none), and the settings part may then differ by that element, and
//! a header part may be new.
//!
//! With `--boxes` nothing but the end of the first paragraph of the first
//! text box (of any story) is typed into, and the saved file is checked: it
//! reads back with that text in that box and the other boxes and the body
//! as they were, every copy of the box's text in the part holds the new text
//! (the DrawingML one and the VML fallback), the other boxes' copies are the
//! same bytes, no part but the one that holds the box differs from the file
//! that was opened, and saving the result again changes nothing. The last
//! line says what was done: `boxes <story> copies=<n or ?> of <boxes in the
//! story>`, or `boxes none` for a file without a text box. Where the file has
//! a text box inside a text box, the first of those is typed into instead (the
//! copies counted are those of the box that holds it, and the line says
//! `boxes nested <story> ...`).
//!
//! With `--objects` the first text box of the body is moved and made larger,
//! the first floating object with a square or tight wrap gets the other side
//! for the text, the first DrawingML picture is cropped, and a new text box
//! with a word in it is put at the start of the first paragraph (outside
//! tables); the file is saved, read back, and checked: the values read back
//! (each edit is skipped, and said so, where the file has nothing it applies
//! to or it was read from VML), the body's text is as it was but for the new
//! box's anchor, no part but the main part differs from the file that was
//! opened, and saving the result again changes nothing. The last line says
//! what was done: `objects box=<moved|none|vml> side=<set|none> crop=<set|none>
//! new=<made|refused>`.
//!
//! With `--toc` a bookmark is put around the first word, a table of contents
//! is inserted when there are headings, every table that can be rebuilt is
//! rebuilt, and the file is saved and read back (see `edit_docx/toc.rs`).
//!
//! With `--borders` the first paragraph of the body gets a box and a shading and the
//! second a bottom border; the file is saved and checked (see `edit_docx/borders.rs`).
//!
//! With `--styles` the style of the first paragraph is changed (a point larger, 6 points
//! of space after), a style is made from the second paragraph, two tab stops are set on the first,
//! the first paragraph with text outside tables becomes a list of kind `a.` with its numbering
//! restarted, and the formatting of the first run with direct formatting is cleared; the file is saved, read
//! back and checked: the styles and every paragraph read back as the model has them, and only the main part,
//! the styles, the numbering and what a new numbering part needs differ. The last line says what was
//! done: `styles modify=<done|same|none> add=<made|refused> tabs=<set|none> list=<set|restarted|none> clear=<done|none>`.
//!
//! With `--new` a header is made (or the first section's default one is
//! used, if it has one) and typed into, and a footnote is made at the end
//! of the body and typed into; the file is checked as above, with the parts
//! a new header, footer or footnote needs allowed to differ besides.

#[path = "edit_docx/borders.rs"]
mod borders;
#[path = "edit_docx/styles_more.rs"]
mod styles_more;
#[path = "edit_docx/toc.rs"]
mod toc;

use aster_ooxml::docx_save::{blank, save};
use aster_writer::NumberFormat;
use aster_writer::edit::{
    BorderLook, BorderPreset, BorderScope, ListKind, Orientation, PageScope, ParagraphFormat,
    PictureLayout, apply_run_patch, cell_look_in, delete_rows, ensure_marginal, insert_columns,
    insert_endnote, insert_footnote, insert_picture, insert_rows, insert_section_break,
    insert_table, insert_text, insert_text_box, merge_cells, move_column_border,
    move_floating_drawing, page_setup, paragraph_format, resize_drawing, same_content,
    set_cell_borders, set_cell_shading, set_link, set_list, set_page_break_before, set_page_setup,
    set_paragraph_format, set_picture_layout, set_row_height, set_space_before, set_table_align,
    split_cell, split_paragraph, table_align,
};
use aster_writer::edit::{
    PageNumbering, different_odd_even, is_linked, page_numbering, set_different_odd_even,
    set_page_numbering, set_title_page, title_page, unlink,
};
use aster_writer::{
    Block, Document, Inline, Link, MarginalKind, MarginalSlot, Path, Pos, RowHeight, RunPatch,
    StoryId, paragraphs_of,
};

/// The text typed by `--stories`.
const HEADER_MARK: &str = " [header edited]";
const NOTE_MARK: &str = " [note edited]";

/// The text `--boxes` types.
const BOX_MARK: &str = " [box edited]";

/// The byte ranges of the outermost `txbxContent` elements of a part, in
/// order (whatever the prefix).
fn txbx_copies(xml: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (at, _) in xml.match_indices("txbxContent") {
        let Some(open) = xml[..at].rfind('<') else {
            continue;
        };
        let between = &xml[open + 1..at];
        let closing = between.starts_with('/');
        let name = between.trim_start_matches('/');
        if !(name.is_empty() || name.ends_with(':')) || name.contains(|c: char| c.is_whitespace()) {
            continue;
        }
        let Some(end) = xml[at..].find('>').map(|i| at + i) else {
            continue;
        };
        let empty = !closing && xml[..end].ends_with('/');
        if closing {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                out.push((start, end + 1));
            }
        } else if !empty {
            if depth == 0 {
                start = open;
            }
            depth += 1;
        }
    }
    out
}

/// Type into the first text box, save, and check the file.
fn boxes(source: Vec<u8>, output: &str) {
    let mut document = aster_ooxml::docx::read(source.clone()).expect("a Word document");
    let original = document.clone();
    let fail = |what: &str| -> ! {
        eprintln!("boxes check failed: {what}");
        std::process::exit(1);
    };
    let sites = document.text_box_sites();
    // The first box that is in a box, if there is one; else the first box.
    let Some(site) = sites
        .iter()
        .find(|s| s.host.story.is_text_box())
        .or(sites.first())
        .cloned()
    else {
        println!("boxes none");
        return;
    };
    let nested = site.host.story.is_text_box();
    let Some((path, paragraph)) = document.paragraphs_in(site.id).first().cloned() else {
        println!("boxes empty");
        return;
    };
    let at = Pos::new(path.clone(), paragraph.len());
    insert_text(&mut document, &at, BOX_MARK, None);
    let saved = save(source.clone(), &document).expect("the document saves");
    let back = aster_ooxml::docx::read(saved.clone()).expect("the saved file reads");

    // The model: the box has the text, the other boxes and the body do not
    // change.
    if back.text_box_sites().len() != sites.len() {
        fail("the number of text boxes changed");
    }
    match back.paragraph(&path) {
        Some(p) if p.text().ends_with(BOX_MARK) => {}
        _ => fail("the box does not read back with the edit"),
    }
    for other in sites.iter().filter(|o| o.id != site.id) {
        if back.text_box_texts(other.id.enclosing())
            != document.text_box_texts(other.id.enclosing())
        {
            fail("another box changed");
        }
    }
    if back.plain_text() != original.plain_text() {
        fail("the body changed");
    }
    // The bytes: only the part that holds the box differs.
    let mut before = aster_ooxml::Package::open(source.clone()).expect("a package");
    let mut after = aster_ooxml::Package::open(saved.clone()).expect("a package");
    let main = before
        .expect(aster_ooxml::Kind::Docx)
        .unwrap_or_else(|_| fail("not a Word document"));
    let host = site.id.enclosing();
    let part = match host {
        StoryId::Body => Some(main.clone()),
        StoryId::Marginal(i) => original.marginals[i].part.as_deref().map(str::to_owned),
        StoryId::Footnote(_) => original.footnotes.part.as_deref().map(str::to_owned),
        StoryId::Endnote(_) => original.endnotes.part.as_deref().map(str::to_owned),
        StoryId::TextBox(_) => None,
    };
    let Some(part) = part else {
        fail("the box's part is unknown");
    };
    let mut names = before.part_names();
    names.extend(after.part_names());
    names.sort();
    names.dedup();
    let differing: Vec<String> = names
        .into_iter()
        .filter(|name| before.read(name).ok() != after.read(name).ok())
        .collect();
    if differing != [part.clone()] {
        fail(&format!(
            "parts that differ: {differing:?}, expected {part}"
        ));
    }
    // Every copy of the box's text, and the copies of the other boxes.
    let (old, new) = (
        String::from_utf8_lossy(&before.read(&part).expect("the part")).into_owned(),
        String::from_utf8_lossy(&after.read(&part).expect("the part")).into_owned(),
    );
    let (old_copies, new_copies) = (txbx_copies(&old), txbx_copies(&new));
    // The boxes anchored in the host's own paragraphs: the copies of box
    // text the part holds are theirs (a box in a box is inside its copy).
    let tops: Vec<StoryId> = sites
        .iter()
        .filter(|s| s.host.story == host)
        .map(|s| s.id)
        .collect();
    let in_host = tops.len();
    // The one of them the edit is in.
    let mut top = site.id;
    while let Some(up) = document
        .text_box_site(top)
        .filter(|s| s.host.story.is_text_box())
    {
        top = up.host.story;
    }
    let Some(top_index) = tops.iter().position(|id| *id == top) else {
        fail("the box's outermost box is not found");
    };
    let per_box = match host {
        StoryId::Body | StoryId::Marginal(_)
            if in_host > 0 && old_copies.len() % in_host == 0 && old_copies.len() >= in_host =>
        {
            Some(old_copies.len() / in_host)
        }
        _ => None,
    };
    if !site.id.is_text_box() {
        fail("not a text box");
    }
    match per_box {
        Some(copies) => {
            if new_copies.len() != old_copies.len() {
                fail("the number of copies of box text changed");
            }
            let mine = top_index * copies..(top_index + 1) * copies;
            for (k, (a, b)) in old_copies.iter().zip(&new_copies).enumerate() {
                let (was, now) = (&old[a.0..a.1], &new[b.0..b.1]);
                if mine.contains(&k) {
                    if !now.contains(BOX_MARK) {
                        fail(&format!("copy {k} of the box does not have the edit"));
                    }
                } else if was != now {
                    fail(&format!("copy {k}, of another box, changed"));
                }
            }
        }
        None => {
            if !new.contains(BOX_MARK) {
                fail("the part does not have the edit");
            }
        }
    }
    // Saving again without edits changes nothing.
    if save(saved.clone(), &back).expect("saves again") != saved {
        fail("a second save changed bytes");
    }
    std::fs::write(output, saved).expect("the output file is written");
    println!(
        "boxes {}{} copies={} of {in_host}",
        if nested { "nested " } else { "" },
        match host {
            StoryId::Body => "body",
            StoryId::Marginal(_) => "marginal",
            StoryId::Footnote(_) => "footnote",
            StoryId::Endnote(_) => "endnote",
            StoryId::TextBox(_) => "box",
        },
        per_box.map_or("?".to_owned(), |c| c.to_string()),
    );
}

/// The word `--objects` puts in the new box.
const NEW_BOX_WORD: &str = "Boxed";

/// Every drawing of the body's own paragraphs (not those in boxes), in
/// reading order, with the position before its object.
fn body_drawings(document: &Document) -> Vec<(Pos, aster_writer::Drawing)> {
    let mut out = Vec::new();
    for (path, p) in document.paragraphs() {
        if path.story != StoryId::Body {
            continue;
        }
        let mut start = 0;
        for run in &p.runs {
            if let Inline::Drawing(d) = &run.kind {
                out.push((Pos::new(path.clone(), start), (**d).clone()));
            }
            start += run.text.len();
        }
    }
    out
}

/// The colour `--objects` gives the first shape.
const SHAPE_FILL: aster_writer::Rgba = [0xc0, 0x39, 0x2b, 0xff];

/// Two places are the same but for the wrap side (it may have been set on
/// the same drawing afterwards).
fn same_float(a: &Option<aster_writer::Float>, b: &Option<aster_writer::Float>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            aster_writer::Float {
                wrap_text: b.wrap_text,
                ..*a
            } == *b
        }
        (a, b) => a == b,
    }
}

/// Move, resize, choose a wrap side, crop, restyle shapes and add a text box
/// and a rectangle; save and check.
fn objects(source: Vec<u8>, output: &str) {
    use aster_writer::edit::{
        FillState, GraphicKind, SHAPE_SIZE, ShapeKind, can_insert_shape, graphic_kind,
        insert_shape, set_shape_fill, shape_fill,
    };
    use aster_writer::edit::{drawing_at, set_picture_crop, set_wrap_side, wrap_side};
    use aster_writer::{DrawingContent, WrapText};
    let mut document = aster_ooxml::docx::read(source.clone()).expect("a Word document");
    let original = document.clone();
    let fail = |what: &str| -> ! {
        eprintln!("objects check failed: {what}");
        std::process::exit(1);
    };
    let before = body_drawings(&document);
    // (index among the drawings, what to expect after reading back)
    let mut moved = None;
    let mut sided = None;
    let mut cropped = None;
    let mut box_state = "none";
    if let Some(k) = before
        .iter()
        .position(|(_, d)| matches!(d.content, DrawingContent::TextBox(_)))
    {
        let (at, d) = &before[k];
        if d.vml {
            box_state = "vml";
        } else {
            let size = (d.size.0 + d.size.0 / 10, d.size.1 + d.size.1 / 10);
            if d.float.is_some() {
                move_floating_drawing(&mut document, at, (91_440, 45_720), (0, 0));
            }
            resize_drawing(&mut document, at, size);
            let now = drawing_at(&document, at).expect("the drawing");
            moved = Some((k, now.size, now.float));
            box_state = "moved";
        }
    }
    if let Some(k) = before.iter().position(|(_, d)| {
        !d.vml
            && d.float.as_ref().is_some_and(|f| {
                matches!(
                    f.wrap,
                    aster_writer::Wrap::Square | aster_writer::Wrap::Tight
                )
            })
            && wrap_side(d).is_some()
    }) {
        let (at, d) = &before[k];
        let other = if wrap_side(d) == Some(WrapText::Left) {
            WrapText::Right
        } else {
            WrapText::Left
        };
        if set_wrap_side(&mut document, at, other) {
            sided = Some((k, other));
        }
    }
    if let Some(k) = before
        .iter()
        .position(|(_, d)| !d.vml && matches!(d.content, DrawingContent::Picture(_)))
    {
        let (at, _) = &before[k];
        let crop = [0.1, 0.05, 0.1, 0.05];
        if set_picture_crop(&mut document, at, crop) {
            cropped = Some((k, crop, drawing_at(&document, at).expect("drawing").size));
        }
    }
    // The first shape, group and chart: moved (if they float) and made
    // larger; the shape also gets a fill. What reads back must be what the
    // model had after the edits.
    type Moved = (usize, (i64, i64), Option<aster_writer::Float>, bool);
    let mut graphics: Vec<Moved> = Vec::new();
    let mut graphic_marks = [false; 3];
    let mut shape_filled = false;
    for (slot, wanted) in [GraphicKind::Shape, GraphicKind::Group, GraphicKind::Chart]
        .into_iter()
        .enumerate()
    {
        let Some(k) = before
            .iter()
            .position(|(_, d)| !d.vml && graphic_kind(d) == Some(wanted))
        else {
            continue;
        };
        let (at, d) = &before[k];
        let size = (d.size.0 + d.size.0 / 10, d.size.1 + d.size.1 / 10);
        if d.float.is_some() {
            move_floating_drawing(&mut document, at, (91_440, 45_720), (0, 0));
        }
        resize_drawing(&mut document, at, size);
        let mut filled = false;
        if wanted == GraphicKind::Shape {
            filled = set_shape_fill(&mut document, at, Some(SHAPE_FILL));
            shape_filled = filled;
        }
        let now = drawing_at(&document, at).expect("the drawing");
        graphics.push((k, now.size, now.float, filled));
        graphic_marks[slot] = true;
    }
    // The new box and rectangle last: they renumber boxes and shift offsets
    // in their paragraph.
    let first = document.paragraphs().into_iter().find_map(|(path, _)| {
        let at = Pos::new(path, 0);
        aster_writer::edit::can_insert_text_box(&document, &at).then_some(at)
    });
    let mut made = false;
    if let Some(at) = &first
        && let Some(story) = insert_text_box(&mut document, at)
        && let Some(start) = document.story_start(story)
    {
        insert_text(&mut document, &start, NEW_BOX_WORD, None);
        made = true;
    }
    let mut rect = false;
    if let Some(at) = &first
        && can_insert_shape(&document, at)
        && insert_shape(&mut document, at, ShapeKind::Rectangle).is_some()
    {
        rect = true;
    }
    let saved = save(source.clone(), &document).expect("the document saves");
    let back = aster_ooxml::docx::read(saved.clone()).expect("the saved file reads");
    let mut after = body_drawings(&back);
    if after.len() != before.len() + usize::from(made) + usize::from(rect) {
        fail("the number of drawings changed");
    }
    if rect {
        let is_rect = |d: &aster_writer::Drawing| match &d.content {
            DrawingContent::Graphic(aster_writer::Graphic::Shape(s)) => {
                d.float.is_some()
                    && d.size == (SHAPE_SIZE, SHAPE_SIZE)
                    && matches!(&s.look.geometry,
                        aster_writer::graphic::Geometry::Preset { name, .. } if name == "rect")
            }
            _ => false,
        };
        let Some(at) = after.iter().position(|(_, d)| is_rect(d)) else {
            fail("the new rectangle is not in the saved file");
        };
        after.remove(at);
    }
    // The new box is the one that holds only the word; take it out, so that
    // the others are where they were.
    if made {
        let is_new = |d: &aster_writer::Drawing| match &d.content {
            DrawingContent::TextBox(t) => {
                let text: String = t
                    .blocks
                    .iter()
                    .filter_map(|b| b.as_paragraph())
                    .map(|p| p.text())
                    .collect();
                text == NEW_BOX_WORD && d.float.is_some() && t.autofit
            }
            _ => false,
        };
        // Search from the first paragraph that took it, which is where the
        // reading order puts it.
        let Some(at) = after.iter().position(|(_, d)| is_new(d)) else {
            fail("the new box is not in the saved file");
        };
        let (_, new) = after.remove(at);
        let DrawingContent::TextBox(t) = &new.content else {
            fail("the new box is not a text box");
        };
        if t.blocks.len() != 1 {
            fail("the new box has more than one paragraph");
        }
    }
    let shift = 0;
    if let Some((k, size, float)) = &moved {
        let d = &after[k + shift].1;
        if d.size != *size || !same_float(float, &d.float) {
            eprintln!(
                "expected {size:?} {float:?}\n   found {:?} {:?}",
                d.size, d.float
            );
            fail("the moved box reads back differently");
        }
    }
    if let Some((k, side)) = &sided
        && wrap_side(&after[k + shift].1) != Some(*side)
    {
        fail("the wrap side reads back differently");
    }
    if let Some((k, crop, size)) = &cropped {
        let d = &after[k + shift].1;
        let DrawingContent::Picture(pic) = &d.content else {
            fail("the picture is not one any more");
        };
        let ok = pic.crop.iter().zip(crop).all(|(a, b)| (a - b).abs() < 1e-4);
        if !ok || d.size != *size {
            eprintln!(
                "expected {crop:?} {size:?}\n   found {:?} {:?}",
                pic.crop, d.size
            );
            fail("the crop reads back differently");
        }
    }
    for (k, size, float, filled) in &graphics {
        let d = &after[k + shift].1;
        if d.size != *size || !same_float(float, &d.float) {
            eprintln!(
                "expected {size:?} {float:?}\n   found {:?} {:?}",
                d.size, d.float
            );
            fail("a moved or resized shape, group or chart reads back differently");
        }
        if *filled && shape_fill(d) != Some(FillState::Solid(SHAPE_FILL)) {
            fail("the shape's fill reads back differently");
        }
    }
    let strip = |d: &Document| d.plain_text().replace('\u{fffc}', "");
    if strip(&back).replace(NEW_BOX_WORD, "") != strip(&original) {
        fail("the body's text changed");
    }
    let mut was = aster_ooxml::Package::open(source.clone()).expect("a package");
    let mut now = aster_ooxml::Package::open(saved.clone()).expect("a package");
    let main = was
        .expect(aster_ooxml::Kind::Docx)
        .unwrap_or_else(|_| fail("not a Word document"));
    let mut names = was.part_names();
    names.extend(now.part_names());
    names.sort();
    names.dedup();
    let differing: Vec<String> = names
        .into_iter()
        .filter(|name| was.read(name).ok() != now.read(name).ok())
        .collect();
    if !differing.is_empty() && differing != [main.clone()] {
        fail(&format!(
            "parts that differ: {differing:?}, expected {main}"
        ));
    }
    if save(saved.clone(), &back).expect("saves again") != saved {
        fail("a second save changed bytes");
    }
    std::fs::write(output, saved).expect("the output file is written");
    println!(
        "objects box={box_state} side={} crop={} new={} shape={} group={} chart={} fill={} rect={}",
        if sided.is_some() { "set" } else { "none" },
        if cropped.is_some() { "set" } else { "none" },
        if made { "made" } else { "refused" },
        if graphic_marks[0] { "moved" } else { "none" },
        if graphic_marks[1] { "moved" } else { "none" },
        if graphic_marks[2] { "moved" } else { "none" },
        if shape_filled { "set" } else { "none" },
        if rect { "made" } else { "refused" },
    );
}

/// The index of the first header (not footer) any section shows.
fn first_header(document: &Document) -> Option<usize> {
    document.sections().iter().find_map(|(_, section)| {
        [
            section.headers.default,
            section.headers.first,
            section.headers.even,
        ]
        .into_iter()
        .flatten()
        .find(|index| *index < document.marginals.len())
    })
}

const NEW_HEADER_MARK: &str = "Header made with Aster Office";
/// The text `--page` types into the header it unlinks.
const OPTION_MARK: &str = " [own header]";
const NEW_NOTE_MARK: &str = "Note made with Aster Office";

/// The parts a save may change besides the edited story parts when headers
/// and footnotes are made: the main part, its relationships, the content
/// types, and parts of headers, footers and footnotes.
fn may_differ(name: &str, main: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name == main
        || name == "[Content_Types].xml"
        || name == aster_ooxml::package::rels_name(main)
        || (lower.starts_with("word/")
            && ["header", "footer", "footnotes"]
                .iter()
                .any(|stem| lower.contains(stem)))
}

/// `after` is `before` with a `footnotePr` element put into the settings.
fn footnote_pr_only(before: &[u8], after: &[u8]) -> bool {
    let (Ok(a), Ok(b)) = (std::str::from_utf8(before), std::str::from_utf8(after)) else {
        return false;
    };
    let Some(open) = b.find("<w:footnotePr") else {
        return false;
    };
    let Some(close) = b[open..].find("</w:footnotePr>").map(|i| open + i) else {
        return false;
    };
    let joined = format!("{}{}", &b[..open], &b[close + "</w:footnotePr>".len()..]);
    joined == a || joined.replacen("></w:settings>", "/>", 1) == a
}

/// Make a header and a footnote, type into them, save, and check the file.
fn creations(source: Vec<u8>, output: &str) {
    let mut document = aster_ooxml::docx::read(source.clone()).expect("a Word document");
    let original = document.clone();
    let fail = |what: &str| -> ! {
        eprintln!("new stories check failed: {what}");
        std::process::exit(1);
    };
    let story = ensure_marginal(
        &mut document,
        0,
        MarginalKind::Header,
        MarginalSlot::Default,
    )
    .unwrap_or_else(|| fail("no first section"));
    let made = original.marginals.len() < document.marginals.len();
    let end = document
        .story_end(story)
        .unwrap_or_else(|| fail("an empty header"));
    insert_text(&mut document, &end, NEW_HEADER_MARK, None);
    // A body with no paragraph has nowhere for the reference: only the
    // header is made.
    let mut id = None;
    if let Some(end) = document.end() {
        let selection = insert_footnote(&mut document, &end)
            .unwrap_or_else(|| fail("no footnote could be made"));
        insert_text(&mut document, &selection.focus, NEW_NOTE_MARK, None);
        let StoryId::Footnote(made) = selection.focus.path.story else {
            fail("the caret is not in the note");
        };
        id = Some(made);
    }
    let saved = save(source.clone(), &document).expect("the document saves");
    let back = aster_ooxml::docx::read(saved.clone()).expect("the saved file reads");
    let Some(index) = back.sections()[0].1.headers.default else {
        fail("the section has no header");
    };
    let text = |back: &Document, story| {
        back.paragraphs_in(story)
            .last()
            .map(|(_, p)| p.text())
            .unwrap_or_default()
    };
    if !text(&back, StoryId::Marginal(index)).ends_with(NEW_HEADER_MARK) {
        fail("the header does not read back with the text");
    }
    let reference = if id.is_some() {
        aster_writer::OBJECT
    } else {
        ""
    };
    if let Some(id) = id
        && !text(&back, StoryId::Footnote(id)).ends_with(NEW_NOTE_MARK)
    {
        fail("the footnote does not read back with the text");
    }
    if back.plain_text() != format!("{}{reference}", original.plain_text()) {
        fail("the body is not the old one with the reference at its end");
    }
    let mut before = aster_ooxml::Package::open(source.clone()).expect("a package");
    let mut after = aster_ooxml::Package::open(saved.clone()).expect("a package");
    let main = before
        .expect(aster_ooxml::Kind::Docx)
        .unwrap_or_else(|_| fail("not a Word document"));
    let mut names = before.part_names();
    names.extend(after.part_names());
    names.sort();
    names.dedup();
    for name in names {
        let (a, b) = (before.read(&name).ok(), after.read(&name).ok());
        if a == b || may_differ(&name, &main) {
            continue;
        }
        // The settings of a file that had no footnotes part get a
        // `footnotePr` element and nothing else.
        let only_footnote_pr = name.to_ascii_lowercase().ends_with("/settings.xml")
            && matches!((&a, &b), (Some(a), Some(b)) if footnote_pr_only(a, b));
        if !only_footnote_pr {
            fail(&format!("{name} changed"));
        }
    }
    std::fs::write(output, saved).expect("the output file is written");
    println!(
        "new header={} footnote={}",
        if made { "made" } else { "existing" },
        id.map_or("-".to_owned(), |id| id.to_string())
    );
}

/// Type into the first header and the first footnote, save, and check the
/// file. Exits with an error message when something does not hold.
fn stories(source: Vec<u8>, output: &str) {
    let mut document = aster_ooxml::docx::read(source.clone()).expect("a Word document");
    let original = document.clone();
    let mut header_part = None;
    if let Some(index) = first_header(&document)
        && let Some(end) = document.story_end(StoryId::Marginal(index))
    {
        insert_text(&mut document, &end, HEADER_MARK, None);
        header_part = original.marginals[index].part.as_deref().map(str::to_owned);
    }
    let mut note = None;
    if let Some(first) = document.footnotes.notes.first() {
        let id = first.id;
        if let Some(end) = document.story_end(StoryId::Footnote(id)) {
            insert_text(&mut document, &end, NOTE_MARK, None);
            note = Some(id);
        }
    }
    let saved = save(source.clone(), &document).expect("the document saves");

    let back = aster_ooxml::docx::read(saved.clone()).expect("the saved file reads");
    let fail = |what: &str| -> ! {
        eprintln!("stories check failed: {what}");
        std::process::exit(1);
    };
    if let Some(part) = &header_part {
        let found = back
            .marginals
            .iter()
            .position(|m| m.part.as_deref() == Some(part.as_str()))
            .unwrap_or_else(|| fail("the header is gone"));
        let text = back
            .paragraphs_in(StoryId::Marginal(found))
            .last()
            .map(|(_, p)| p.text())
            .unwrap_or_default();
        if !text.ends_with(HEADER_MARK) {
            fail("the header does not read back with the edit");
        }
    }
    if let Some(id) = note {
        let text = back
            .paragraphs_in(StoryId::Footnote(id))
            .last()
            .map(|(_, p)| p.text())
            .unwrap_or_default();
        if !text.ends_with(NOTE_MARK) {
            fail("the footnote does not read back with the edit");
        }
    }
    if back.plain_text() != original.plain_text() {
        fail("the body changed");
    }
    // Only the parts that were edited differ.
    let mut expected: Vec<String> = Vec::new();
    expected.extend(header_part.clone());
    if note.is_some() {
        expected.extend(original.footnotes.part.as_deref().map(str::to_owned));
    }
    let mut before = aster_ooxml::Package::open(source.clone()).expect("a package");
    let mut after = aster_ooxml::Package::open(saved.clone()).expect("a package");
    let mut names = before.part_names();
    names.extend(after.part_names());
    names.sort();
    names.dedup();
    let mut differing = Vec::new();
    for name in names {
        let (a, b) = (before.read(&name).ok(), after.read(&name).ok());
        if a != b {
            differing.push(name);
        }
    }
    expected.sort();
    if differing != expected {
        fail(&format!(
            "parts that differ: {differing:?}, expected {expected:?}"
        ));
    }
    std::fs::write(output, saved).expect("the output file is written");
    println!(
        "stories header={} footnote={}",
        header_part.as_deref().unwrap_or("-"),
        note.map_or("-".to_owned(), |id| id.to_string())
    );
}

/// The page checks of `--page`: see the top of the file.
fn page(source: Vec<u8>, output: &str) {
    let fail = |what: &str| -> ! {
        eprintln!("page check failed: {what}");
        std::process::exit(1);
    };
    let mut document = aster_ooxml::docx::read(source.clone()).expect("a Word document");
    let original = document.clone();
    let last = document.sections().len() - 1;

    // Another paper, landscape, two columns: Letter unless it is that
    // already, then A4.
    let mut setup = page_setup(&document, last).unwrap_or_else(|| fail("no last section"));
    let (a, b) = (setup.width.min(setup.height), setup.width.max(setup.height));
    setup = if (a, b) == (12_240, 15_840) {
        setup.with_paper(11_906, 16_838)
    } else {
        setup.with_paper(12_240, 15_840)
    };
    setup = setup.with_orientation(Orientation::Landscape);
    setup.columns.count = 2;
    setup.columns.space = 360;
    setup.columns.equal = true;
    // The distances of the header and footer and a gutter.
    (
        setup.margins.header,
        setup.margins.footer,
        setup.margins.gutter,
    ) = (500, 600, 200);
    let mut refused = false;
    let mut result = set_page_setup(&mut document, PageScope::Section(last), &setup);
    if result.is_err() {
        // Margins a strange file has: the ordinary ones.
        let m = &mut setup.margins;
        (m.top, m.bottom, m.left, m.right, m.gutter) = (1_440, 1_440, 1_440, 1_440, 200);
        (m.header, m.footer) = (500, 600);
        result = set_page_setup(&mut document, PageScope::Section(last), &setup);
        refused = true;
    }
    if result.is_err() {
        fail("a setup of ordinary margins was refused");
    }
    let sections_before = document.sections().len();

    // A continuous break in the middle of the last paragraph of the body
    // outside tables.
    let blocks = document.body.blocks.len();
    let mut broke = false;
    if let Some(index) = (0..blocks)
        .rev()
        // (A paragraph that has a recorded formatting change loses the
        // record on the half that is written new when it is cut: the same
        // as for Enter, so it is left alone here.)
        .find(|i| {
            document.body.blocks[*i]
                .as_paragraph()
                .is_some_and(|p| p.changes == aster_writer::ParaChanges::default())
        })
    {
        let len = document
            .paragraph(&Path::body(index))
            .map_or(0, |p| p.len());
        broke = insert_section_break(
            &mut document,
            &Pos::new(Path::body(index), len / 2),
            aster_writer::SectionStart::Continuous,
        )
        .is_some();
    }
    if broke && document.sections().len() != sections_before + 1 {
        fail("the break made no section");
    }

    // An endnote at the end of the body.
    let mut note = None;
    if let Some(end) = document.end()
        && let Some(selection) = insert_endnote(&mut document, &end)
    {
        insert_text(&mut document, &selection.focus, NEW_NOTE_MARK, None);
        let StoryId::Endnote(id) = selection.focus.path.story else {
            fail("the caret is not in the endnote");
        };
        note = Some(id);
    }

    // The first cell of the first table.
    let table = document
        .body
        .blocks
        .iter()
        .position(|b| matches!(b, Block::Table(_)));
    let shade = [255, 200, 0, 255];
    let mut whole = false;
    if let Some(table) = table
        && let Some(at) = in_table(&document, table, 0, 0)
    {
        // The whole table: a box of lines and the middle of the page.
        whole = set_cell_borders(
            &mut document,
            &at,
            &at,
            BorderScope::Table,
            BorderPreset::Outside,
            &BorderLook {
                width: 2.25,
                color: Some([0, 128, 0, 255]),
            },
        );
        set_table_align(&mut document, &at, aster_writer::Align::Center);
        set_cell_shading(&mut document, &at, &at, Some(shade));
        set_cell_borders(
            &mut document,
            &at,
            &at,
            BorderScope::Cells,
            BorderPreset::All,
            &BorderLook {
                width: 1.5,
                color: Some([0, 0, 255, 255]),
            },
        );
    }

    // Space before the first paragraph and a page break before the second.
    let paragraphs: Vec<_> = document.paragraphs().into_iter().map(|(p, _)| p).collect();
    if let Some(first) = paragraphs.first() {
        let at = Pos::new(first.clone(), 0);
        set_space_before(&mut document, &at, &at, 240);
    }
    if let Some(second) = paragraphs.get(1) {
        let at = Pos::new(second.clone(), 0);
        set_page_break_before(&mut document, &at, &at, true);
    }

    // The paragraph dialog and the font dialog on the first paragraph.
    let mut formatted = None;
    if let Some(first) = paragraphs.first() {
        let len = document.paragraph(first).map_or(0, |p| p.len());
        let (from, to) = (Pos::new(first.clone(), 0), Pos::new(first.clone(), len));
        let patch = ParagraphFormat {
            left_indent: Some(360),
            right_indent: Some(120),
            first_line: Some(-180),
            line: Some(aster_writer::LineSpacing::Multiple(1.5)),
            keep_with_next: Some(true),
            keep_lines_together: Some(true),
            widow_control: Some(false),
            ..ParagraphFormat::default()
        };
        if set_paragraph_format(&mut document, &from, &to, &patch).is_err() {
            fail("the paragraph format was refused");
        }
        apply_run_patch(
            &mut document,
            &from,
            &to,
            &RunPatch {
                small_caps: Some(true),
                double_strike: Some(true),
                subscript: Some(true),
                spacing: Some(20),
                raise: Some(-1.5),
                ..RunPatch::default()
            },
        );
        formatted = Some((from, to));
    }

    // The options of headers and footers and the numbering of pages.
    let mut options = String::new();
    let section = document.sections().len() - 1;
    if set_title_page(&mut document, section, true) {
        options.push('t');
    }
    let numbering = PageNumbering {
        format: NumberFormat::UpperRoman,
        start: Some(3),
    };
    if matches!(
        set_page_numbering(&mut document, section, &numbering),
        Ok(true)
    ) {
        options.push('n');
    }
    if unlink(
        &mut document,
        section,
        MarginalKind::Header,
        MarginalSlot::Default,
    ) && let Some(story) = ensure_marginal(
        &mut document,
        section,
        MarginalKind::Header,
        MarginalSlot::Default,
    ) && let Some(at) = document.story_end(story)
    {
        insert_text(&mut document, &at, OPTION_MARK, None);
        options.push('u');
    }
    if set_different_odd_even(&mut document, true) {
        options.push('e');
    }
    if options.is_empty() {
        options.push('-');
    }

    let saved = save(source.clone(), &document).expect("the document saves");
    let back = aster_ooxml::docx::read(saved.clone()).expect("the saved file reads");
    if title_page(&back, section) != title_page(&document, section)
        || page_numbering(&back, section) != page_numbering(&document, section)
        || different_odd_even(&back) != different_odd_even(&document)
        || is_linked(&back, section, MarginalKind::Header, MarginalSlot::Default)
            != is_linked(
                &document,
                section,
                MarginalKind::Header,
                MarginalSlot::Default,
            )
    {
        fail("the header and footer options do not read back");
    }
    if options.contains('u') {
        let own = aster_writer::edit::existing_marginal(
            &back,
            section,
            MarginalKind::Header,
            MarginalSlot::Default,
        )
        .and_then(|story| back.paragraphs_in(story).last().map(|(_, p)| p.text()));
        if !own.is_some_and(|t| t.ends_with(OPTION_MARK)) {
            fail("the header of its own does not read back with the text");
        }
    }
    if let Some((from, to)) = &formatted
        && paragraph_format(&document, from, to) != paragraph_format(&back, from, to)
    {
        fail("the paragraph format does not read back");
    }
    if let Some((from, _)) = &formatted {
        let looks = |d: &Document| {
            d.paragraph(&from.path)
                .and_then(|p| p.runs.iter().find(|r| !r.text.is_empty()))
                .map(|r| r.look.clone())
        };
        if let (Some(mine), Some(read)) = (looks(&document), looks(&back))
            && (mine.small_caps != read.small_caps
                || mine.double_strike != read.double_strike
                || mine.position != read.position
                || mine.spacing != read.spacing
                || mine.raise != read.raise)
        {
            fail("the character format does not read back");
        }
    }
    if let Some(table) = table
        && let Some(at) = in_table(&document, table, 0, 0)
    {
        if table_align(&document, &at) != table_align(&back, &at) {
            fail("the table alignment does not read back");
        }
        if whole
            && cell_look_in(&document, &at, &at, BorderScope::Table).map(|l| l.borders)
                != cell_look_in(&back, &at, &at, BorderScope::Table).map(|l| l.borders)
        {
            fail("the borders of the whole table do not read back");
        }
    }
    // Headers and footers come back in the order the sections name them, which
    // is not always the order they were made in: with a header of its own the
    // check goes by what every section shows.
    let shown_texts = |d: &Document| -> Vec<Option<String>> {
        let mut out = Vec::new();
        for section in 0..d.sections().len() {
            for kind in [MarginalKind::Header, MarginalKind::Footer] {
                for slot in [
                    MarginalSlot::Default,
                    MarginalSlot::First,
                    MarginalSlot::Even,
                ] {
                    out.push(
                        aster_writer::edit::existing_marginal(d, section, kind, slot).map(
                            |story| {
                                d.paragraphs_in(story)
                                    .into_iter()
                                    .map(|(_, p)| p.text())
                                    .collect()
                            },
                        ),
                    );
                }
            }
        }
        out
    };
    let same_but_the_order = options.contains('u')
        && aster_writer::edit::same_blocks(&document.body.blocks, &back.body.blocks)
        && document.settings == back.settings
        && document.marginals.len() == back.marginals.len()
        && shown_texts(&document) == shown_texts(&back);
    if !same_but_the_order && !same_content(&document, &back) {
        let which = if document.body.blocks.len() != back.body.blocks.len() {
            "block count"
        } else if document.plain_text() != back.plain_text() {
            "text"
        } else if document.endnotes.notes.len() != back.endnotes.notes.len() {
            "endnotes"
        } else if document.sections().len() != back.sections().len() {
            "sections"
        } else if (0..document.body.blocks.len()).any(|i| {
            !aster_writer::edit::same_blocks(&document.body.blocks[i..=i], &back.body.blocks[i..=i])
        }) {
            "a block"
        } else {
            "properties"
        };
        fail(
            &(format!(
                "the saved file does not read back as edited ({which}; options {options}; body {} settings {} marginals {}/{} shown {})",
                aster_writer::edit::same_blocks(&document.body.blocks, &back.body.blocks),
                document.settings == back.settings,
                document.marginals.len(),
                back.marginals.len(),
                shown_texts(&document) == shown_texts(&back)
            ) + &format!(
                " first difference at {:?}",
                shown_texts(&document)
                    .iter()
                    .zip(shown_texts(&back).iter())
                    .position(|(a, b)| a != b)
                    .map(|i| (
                        i / 6,
                        (i % 6) / 3,
                        i % 3,
                        shown_texts(&document)[i].clone(),
                        shown_texts(&back)[i].clone()
                    ))
            )),
        );
    }
    for i in 0..document.sections().len() {
        if page_setup(&back, i) != page_setup(&document, i) {
            fail(&format!("the setup of section {i} does not read back"));
        }
    }
    if back.sections().len() != document.sections().len() {
        fail("the sections do not read back");
    }
    let last_section = back.last_section.clone();
    if last_section.columns.count != 2 || last_section.page.0 <= last_section.page.1 {
        fail("two columns and landscape do not read back");
    }
    if let Some(id) = note
        && !back
            .paragraphs_in(StoryId::Endnote(id))
            .last()
            .is_some_and(|(_, p)| p.text().ends_with(NEW_NOTE_MARK))
    {
        fail("the endnote does not read back with the text");
    }
    // The cell that was shaded (the first paragraph of the first cell may
    // be in a table inside it): found by the same place in both.
    if let Some(table) = table
        && let Some(at) = in_table(&document, table, 0, 0)
    {
        let find = |d: &Document| {
            let cp = aster_writer::edit::cell_at(d, &at)?;
            let cell = d
                .block(&cp.table)?
                .as_table()?
                .rows
                .get(cp.row)?
                .cells
                .get(cp.cell)?
                .clone();
            Some(cell)
        };
        match (find(&document), find(&back)) {
            (Some(mine), Some(read))
                if mine.shading == Some(shade)
                    && (read.shading != mine.shading || read.borders != mine.borders) =>
            {
                fail("the shading and borders do not read back")
            }
            (Some(mine), _) if mine.shading != Some(shade) => fail("the cell was not shaded"),
            (_, None) => fail("the shaded cell is gone"),
            _ => {}
        }
    }

    // The parts: which differ, and what the settings got.
    let mut before = aster_ooxml::Package::open(source.clone()).expect("a package");
    let mut after = aster_ooxml::Package::open(saved.clone()).expect("a package");
    let main = before
        .expect(aster_ooxml::Kind::Docx)
        .unwrap_or_else(|_| fail("not a Word document"));
    let mut names = before.part_names();
    names.extend(after.part_names());
    names.sort();
    names.dedup();
    let mut settings = "none";
    for name in names {
        let (a, b) = (before.read(&name).ok(), after.read(&name).ok());
        if a == b {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let settings_part = lower.ends_with("/settings.xml");
        let allowed = name == main
            || name == "[Content_Types].xml"
            || name == aster_ooxml::package::rels_name(&main)
            || (lower.starts_with("word/") && lower.contains("endnotes"))
            || (settings_part && note.is_some() && original.endnotes.part.is_none())
            || (settings_part && options.contains('e'))
            || (a.is_none()
                && (lower.starts_with("word/header") || lower.starts_with("word/footer"))
                && lower.ends_with(".xml"))
            || (a.is_none() && lower.starts_with("word/media/") && options.contains('u'))
            || (a.is_none() && lower.starts_with("word/_rels/header") && options.contains('u'))
            || (a.is_none() && lower.starts_with("word/_rels/footer") && options.contains('u'));
        if !allowed {
            fail(&format!("{name} changed"));
        }
        if settings_part {
            // Nothing but the element that names the separator notes.
            let (a, b) = match (a, b) {
                (Some(a), Some(b)) => (a, b),
                // A file with no settings part gets one for the odd and even
                // pages.
                (None, Some(b))
                    if options.contains('e')
                        && String::from_utf8_lossy(&b).contains("evenAndOddHeaders") =>
                {
                    settings = "made";
                    continue;
                }
                _ => fail("the settings part appeared or went"),
            };
            let (a, b) = (String::from_utf8_lossy(&a), String::from_utf8_lossy(&b));
            // What turning on different odd and even pages put in (or
            // changed): without the element the parts are as they were.
            let without = |text: &str| -> String {
                let mut text = text.to_owned();
                while let Some(end) = text.find("evenAndOddHeaders") {
                    let Some(start) = text[..end].rfind('<') else {
                        break;
                    };
                    let Some(close) = text[end..].find("/>") else {
                        break;
                    };
                    text.replace_range(start..end + close + 2, "");
                }
                text
            };
            let (a, b) = if options.contains('e') {
                (without(&a), without(&b))
            } else {
                (a.into_owned(), b.into_owned())
            };
            if b == a || b.replacen("></w:settings>", "/>", 1) == a {
                settings = "spliced";
                continue;
            }
            let Some(open) = b.find("endnotePr>").and_then(|i| b[..i].rfind('<')) else {
                fail("the settings have no endnotePr");
            };
            let tail = b[open..]
                .find("endnotePr>")
                .map(|i| open + i + "endnotePr>".len());
            let Some(close) = tail.and_then(|t| b[t..].find("endnotePr>").map(|i| t + i)) else {
                fail("the settings' endnotePr has no end");
            };
            let end = close + "endnotePr>".len();
            // An empty `<w:settings/>` has to be opened to hold the element.
            let opened = format!("{}{}", &b[..open], &b[end..]).replacen("></w:settings>", "/>", 1);
            if opened != a && format!("{}{}", &b[..open], &b[end..]) != a {
                fail("the settings changed by more than the endnotePr element");
            }
            settings = "spliced";
        }
    }
    if settings == "none"
        && after
            .part_names()
            .iter()
            .any(|n| n.to_ascii_lowercase().ends_with("/settings.xml"))
    {
        settings = "kept";
    }
    std::fs::write(output, saved).expect("the output file is written");
    println!(
        "page sections={} endnote={} table={} settings={settings} refused={} options={options}",
        back.sections().len(),
        note.map_or("-".to_owned(), |id| id.to_string()),
        if table.is_some() { "yes" } else { "no" },
        u8::from(refused)
    );
}

/// A small RGB PNG (a gradient), written with stored deflate blocks.
fn png(width: u32, height: u32) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut checked = kind.to_vec();
        checked.extend(data);
        out.extend(&checked);
        out.extend(crc32(&checked).to_be_bytes());
    }
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.extend([
                (x * 255 / width.max(1)) as u8,
                (y * 255 / height.max(1)) as u8,
                160,
            ]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend((block.len() as u16).to_le_bytes());
        z.extend((!(block.len() as u16)).to_le_bytes());
        z.extend(*block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// The start of the first paragraph of the table that is body block `table`.
fn in_table(
    document: &aster_writer::Document,
    table: usize,
    row: usize,
    cell: usize,
) -> Option<Pos> {
    let t = document.body.blocks.get(table)?.as_table()?;
    let blocks = &t.rows.get(row)?.cells.get(cell)?.blocks;
    let (inner, _) = paragraphs_of(blocks).into_iter().next()?;
    let mut steps = Path::body(table).steps;
    steps.extend([row as u32, cell as u32]);
    steps.extend(inner.steps);
    Some(Pos::new(Path::from(steps), 0))
}

/// The look of every paragraph of the body: properties, base look, marks,
/// runs and labels, for comparing a model with the file it was saved as.
fn looks(document: &Document) -> Vec<String> {
    document
        .paragraphs()
        .into_iter()
        .map(|(path, p)| {
            // Runs without text and without a mark of any kind in them (only
            // properties) are not content: a paragraph written again from
            // the model leaves them out.
            let runs: Vec<_> = p
                .runs
                .iter()
                .filter(|r| !(r.text.is_empty() && r.annotation.is_none()))
                .map(|r| (&r.text, &r.look))
                .collect();
            format!(
                "{path:?} {:?} {:?} {:?} {:?} {runs:?}",
                p.props, p.base, p.mark, p.label
            )
        })
        .collect()
}

/// `--styles`: change the style of the first paragraph, add a style from the
/// second, set tab stops on the first, make the first paragraph with text
/// outside tables a list of kind `a.` and restart its numbering, clear the
/// formatting of the first run that has any; save, read back, compare.
fn styles(source: Vec<u8>, output: &str) {
    use aster_writer::edit::list::{self, ListKind};
    use aster_writer::edit::style::{self, StylePatch};
    use aster_writer::edit::{clear_formatting, set_tab_stops};
    use aster_writer::{TabAlign, TabLeader, TabStop};

    let mut document = aster_ooxml::docx::read(source.clone()).expect("a Word document");
    let fail = |what: &str| -> ! {
        eprintln!("styles check failed: {what}");
        std::process::exit(1);
    };
    let paths: Vec<_> = document
        .paragraphs()
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    let at = |i: usize| paths.get(i).map(|path| Pos::new(path.clone(), 0));
    let mut modified = "none";
    let mut modified_id = None;
    if let Some(first) = at(0)
        && let Some(id) = document.paragraph(&first.path).and_then(|p| {
            p.props
                .style
                .clone()
                .or(document.styles.default_style.clone())
        })
    {
        let size = document
            .paragraph(&first.path)
            .map_or(10.0, |p| p.base.size);
        let patch = StylePatch {
            size: Some(size + 1.0),
            space_after: Some(120),
            ..StylePatch::default()
        };
        match style::modify_style(&mut document, &id, &patch) {
            Ok(true) => modified = "done",
            Ok(false) => modified = "same",
            Err(_) => {}
        }
        modified_id = Some(id);
    }
    let mut added = "refused";
    let mut added_id = None;
    if let Some(second) = at(1)
        && let Ok(id) = style::add_style(&mut document, "Aster Edit Style", None, Some(&second))
    {
        added = "made";
        added_id = Some(id);
    }
    let mut tabs = "none";
    if let Some(first) = at(0) {
        let stops = [
            TabStop {
                position: 2000,
                align: TabAlign::Left,
                leader: TabLeader::None,
            },
            TabStop {
                position: 6000,
                align: TabAlign::Right,
                leader: TabLeader::Dots,
            },
        ];
        if matches!(
            set_tab_stops(&mut document, &first, &first, &stops),
            Ok(true)
        ) {
            tabs = "set";
        }
    }
    let mut listed = "none";
    let candidate = document
        .paragraphs()
        .into_iter()
        .find(|(path, p)| path.in_cell().is_none() && !p.is_empty())
        .map(|(path, _)| Pos::new(path, 0));
    if let Some(item) = &candidate
        && list::set_list_kind(&mut document, item, item, ListKind::LowerLetter)
    {
        listed = "set";
        if list::restart_numbering(&mut document, item) {
            listed = "restarted";
        }
    }
    let mut cleared = "none";
    let direct = document.paragraphs().into_iter().find_map(|(path, p)| {
        let at = p.runs.iter().position(|r| {
            !r.text.is_empty() && r.look != p.base && matches!(r.kind, Inline::Text)
        })?;
        let start: usize = p.runs[..at].iter().map(|r| r.text.len()).sum();
        let end = start + p.runs[at].text.len();
        Some((Pos::new(path.clone(), start), Pos::new(path, end)))
    });
    if let Some((from, to)) = direct
        && clear_formatting(&mut document, &from, &to)
    {
        cleared = "done";
    }

    let more = styles_more::run(&mut document);
    let saved = save(source.clone(), &document).expect("the document saves");
    // Written first, so that a file that fails a check can be looked at.
    std::fs::write(output, &saved).expect("the output file is written");
    let back = aster_ooxml::docx::read(saved.clone()).expect("the saved file reads");
    if back.plain_text() != document.plain_text() {
        fail("the text changed");
    }
    if let Err(what) = styles_more::verify(&more, &document, &back) {
        fail(&what);
    }
    for id in [&modified_id, &added_id].into_iter().flatten() {
        let (a, b) = (
            style::style_format(&document, id),
            style::style_format(&back, id),
        );
        if a != b {
            fail(&format!("style {id} reads back as {b:?}, not {a:?}"));
        }
    }
    let (a, b) = (looks(&document), looks(&back));
    if a.len() != b.len() {
        fail("the paragraphs are not the same number");
    }
    for (x, y) in a.iter().zip(&b) {
        if x != y {
            fail(&format!("a paragraph reads back differently:\n{x}\n{y}"));
        }
    }
    // The other parts are as they were (a style change leaves headers, notes
    // and every paragraph that only followed the style as they were).
    let mut before = aster_ooxml::Package::open(source).expect("a package");
    let mut after = aster_ooxml::Package::open(saved.clone()).expect("a package");
    let mut names = before.part_names();
    names.extend(after.part_names());
    names.sort();
    names.dedup();
    for name in names {
        if before.read(&name).ok() == after.read(&name).ok() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let allowed = lower.ends_with("styles.xml")
            || lower.ends_with("numbering.xml")
            || lower == "[content_types].xml"
            || lower.ends_with("settings.xml")
            || (lower.starts_with("word/_rels/") && lower.ends_with(".rels"))
            || original_main(&document, &lower);
        if !allowed {
            fail(&format!("the part {name} differs"));
        }
    }
    println!(
        "styles modify={modified} add={added} tabs={tabs} list={listed} clear={cleared} {}",
        more.summary
    );
}

/// The main part of the document (by its name).
fn original_main(document: &Document, lower: &str) -> bool {
    document
        .body
        .part
        .as_deref()
        .is_some_and(|p| p.eq_ignore_ascii_case(lower))
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        eprintln!(
            "usage: edit_docx in.docx out.docx [--stories | --new | --page | --boxes | --objects | --toc | --styles | --borders]"
        );
        std::process::exit(2);
    };
    let mode = args.next();
    let source = if input == "blank" {
        blank()
    } else {
        std::fs::read(&input).expect("the input file reads")
    };
    match mode.as_deref() {
        Some("--stories") => return stories(source, &output),
        Some("--new") => return creations(source, &output),
        Some("--page") => return page(source, &output),
        Some("--boxes") => return boxes(source, &output),
        Some("--objects") => return objects(source, &output),
        Some("--toc") => return toc::run(source, &output),
        Some("--borders") => return borders::run(source, &output),
        Some("--styles") => return styles(source, &output),
        _ => {}
    }
    let mut document = aster_ooxml::docx::read(source.clone()).expect("a Word document");

    let paths: Vec<_> = document
        .paragraphs()
        .into_iter()
        .map(|(path, p)| (path, p.len()))
        .collect();
    let (first, first_len) = paths.first().cloned().expect("a paragraph");
    insert_text(
        &mut document,
        &Pos::new(first, first_len),
        " Edited with Aster Office: 在这里输入了一句话。",
        None,
    );
    if let Some((second, len)) = paths.get(1).cloned() {
        let to = len.min(8);
        // On a char boundary: the operations move the end to one.
        apply_run_patch(
            &mut document,
            &Pos::new(second.clone(), 0),
            &Pos::new(second, to),
            &RunPatch {
                bold: Some(true),
                ..RunPatch::default()
            },
        );
    }
    if let Some((third, len)) = paths.get(2).cloned() {
        split_paragraph(&mut document, &Pos::new(third, len / 2));
    }
    let end = document.end().expect("an end");
    let at = split_paragraph(&mut document, &end);
    let at = insert_text(
        &mut document,
        &at,
        "First point\nSecond point\nThird point",
        None,
    );
    let start = Pos::new(
        {
            let mut path = at.path.clone();
            if let Some(last) = path.steps.last_mut() {
                *last = last.saturating_sub(2);
            }
            path
        },
        0,
    );
    set_list(&mut document, &start, &at, Some(ListKind::Bullet));

    // The first table: a row and a column added, another row removed.
    let first_table = document
        .body
        .blocks
        .iter()
        .position(|b| matches!(b, Block::Table(_)));
    if let Some(table) = first_table
        && let Some(at) = in_table(&document, table, 0, 0)
    {
        insert_rows(&mut document, &at, &at, false);
        insert_columns(&mut document, &at, &at, false);
        let rows = document
            .body
            .blocks
            .get(table)
            .and_then(Block::as_table)
            .map_or(0, |t| t.rows.len());
        if rows > 2
            && let Some(last) = in_table(&document, table, rows - 1, 0)
        {
            delete_rows(&mut document, &last, &last);
        }
    }

    if std::env::args().nth(3).as_deref() == Some("shape") {
        shape(&mut document, first_table);
    }

    // A link on the first two words of the first paragraph with two words.
    let words = document.paragraphs().into_iter().find_map(|(path, p)| {
        let text = p.text();
        let mut spans = text.split_whitespace().map(|w| {
            let start = w.as_ptr() as usize - text.as_ptr() as usize;
            (start, start + w.len())
        });
        let (first, second) = (spans.next()?, spans.next()?);
        Some((path, first.0, second.1))
    });
    if let Some((path, from, to)) = words {
        set_link(
            &mut document,
            &Pos::new(path.clone(), from),
            &Pos::new(path, to),
            Some(Link {
                target: "https://example.org/".to_owned(),
                tooltip: None,
            }),
        );
    }

    // A small picture at the end of the first paragraph, and a table after it.
    let first = document
        .paragraphs()
        .first()
        .map(|(path, p)| (path.clone(), p.len()))
        .expect("a paragraph");
    let end = Pos::new(first.0, first.1);
    let end = insert_picture(
        &mut document,
        &end,
        png(48, 32).into(),
        (914_400, 609_600),
        Some("A gradient".to_owned()),
    )
    .expect("a PNG is a picture");
    insert_table(&mut document, &end, 2, 3, 6_000);

    let saved = save(source, &document).expect("the document saves");
    std::fs::write(&output, saved).expect("the output file is written");
    println!("wrote {output}");
}

/// The extra edits of `shape`: see the top of the file.
fn shape(document: &mut aster_writer::Document, first_table: Option<usize>) {
    if let Some(table) = first_table {
        let cells = |document: &aster_writer::Document, row: usize| {
            document
                .body
                .blocks
                .get(table)
                .and_then(Block::as_table)
                .and_then(|t| t.rows.get(row))
                .map_or(0, |r| r.cells.len())
        };
        if let (Some(a), Some(b)) = (
            in_table(document, table, 0, 0),
            in_table(document, table, 0, 1),
        ) {
            merge_cells(document, &a, &b);
            set_row_height(document, &a, &a, RowHeight::AtLeast(500));
        }
        move_column_border(document, &Path::body(table), 1, 200);
        let rows = document
            .body
            .blocks
            .get(table)
            .and_then(Block::as_table)
            .map_or(0, |t| t.rows.len());
        if rows > 0 {
            let last = cells(document, rows - 1);
            if last > 0
                && let Some(at) = in_table(document, table, rows - 1, last - 1)
            {
                split_cell(document, &at, 2, 1);
            }
        }
    }
    // The first drawing: where it is, as a position before its object.
    let found = document.paragraphs().into_iter().find_map(|(path, p)| {
        let mut start = 0;
        for run in &p.runs {
            if matches!(run.kind, Inline::Drawing(_)) {
                return Some(Pos::new(path, start));
            }
            start += run.text.len();
        }
        None
    });
    if let Some(at) = found {
        set_picture_layout(document, &at, PictureLayout::Square);
        move_floating_drawing(document, &at, (91_440, 45_720), (0, 0));
        if let Some(d) = aster_writer::edit::drawing_at(document, &at) {
            let size = (d.size.0 + d.size.0 / 10, d.size.1 + d.size.1 / 10);
            resize_drawing(document, &at, size);
        }
    }
}
