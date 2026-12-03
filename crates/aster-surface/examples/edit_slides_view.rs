//! Edits to a presentation made through the slide view's commands (several
//! shapes, align, the clipboard, layouts, hidden slides), saved through the
//! PPTX saver: to check what saving changes and that the file reads back.
//!
//! `cargo run -p aster-surface --example edit_slides_view -- in.pptx out.pptx [edit ...]`
//!
//! Slides, shapes and layouts count from 1; shapes are the slide's own, in
//! drawing order; `N,N` lists shapes. Edits:
//!
//! - `align S N[,N...] left|center|right|top|middle|bottom`
//! - `distribute S N,N,N h|v`
//! - `paste S N[,N...] TO_SLIDE`: copy the shapes to another slide of the
//!   same presentation;
//! - `pasteto S N[,N...] OTHER.pptx OUT2.pptx`: paste the shapes into the
//!   first slide of another presentation, saved as OUT2 (prints how many
//!   were left out); IN is not saved then;
//! - `layout S L`: put slide S on layout L;
//! - `hide S`: hide (or show) slide S;
//! - `cut S N[,N...] TO_SLIDE`: move the shapes to another slide;
//! - `copyslide S`: copy slide S to after itself.
//!
//! `blank` as the input starts from a new presentation.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::Arc;

use aster_ooxml::pptx_save::save;
use aster_surface::slide_view::{AlignEdge, SlideView};

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("a zip file");
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).expect("an entry");
            let mut data = Vec::new();
            entry.read_to_end(&mut data).expect("its bytes");
            (entry.name().to_owned(), data)
        })
        .collect()
}

fn usage() -> ! {
    eprintln!(
        "usage: edit_slides_view <in.pptx> <out.pptx> [align S N,.. EDGE | distribute S N,N,N h|v | paste S N,.. TO | pasteto S N,.. OTHER OUT2 | layout S L | hide S | cut S N,.. TO | copyslide S] ..."
    );
    std::process::exit(2);
}

fn number(text: Option<&String>) -> usize {
    text.and_then(|t| t.parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or_else(|| usage())
        - 1
}

fn open(input: &str) -> (Vec<u8>, SlideView) {
    let source = if input == "blank" {
        aster_ooxml::pptx_save::blank::presentation(&[
            "Title Slide",
            "Title and Content",
            "Section Header",
            "Title Only",
            "Blank",
        ])
    } else {
        std::fs::read(input).expect("read")
    };
    let presentation = aster_ooxml::pptx::read(source.clone()).expect("decode");
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    (source, view)
}

/// Select shapes `list` (own shapes, from 1) of slide `s`.
fn select(view: &mut SlideView, s: usize, list: &str) {
    view.go_to(s);
    let own: Vec<usize> = view.presentation().slides[s]
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, shape)| !shape.inherited)
        .map(|(i, _)| i)
        .collect();
    let chosen: Vec<usize> = list
        .split(',')
        .map(|n| {
            let n: usize = n.parse().unwrap_or_else(|_| usage());
            *own.get(n.wrapping_sub(1)).expect("no such shape")
        })
        .collect();
    view.select_shapes(&chosen);
}

fn report(source: &[u8], view: &SlideView, output: &str) {
    let bytes = save(source.to_vec(), view.presentation()).expect("save");
    std::fs::write(output, &bytes).expect("write");
    let again = aster_ooxml::pptx::read(bytes.clone()).expect("the saved file reads");
    let (before, after) = (parts(source), parts(&bytes));
    let mut same = 0;
    for name in before
        .keys()
        .chain(after.keys().filter(|k| !before.contains_key(*k)))
    {
        match (before.get(name), after.get(name)) {
            (Some(a), Some(b)) if a == b => same += 1,
            (Some(_), Some(_)) => println!("changed  {name}"),
            (Some(_), None) => println!("removed  {name}"),
            (None, Some(_)) => println!("added    {name}"),
            (None, None) => {}
        }
    }
    println!("{same} of {} parts byte for byte the same", before.len());
    for (i, slide) in again.slides.iter().enumerate() {
        let shown = if slide.hidden { " (hidden)" } else { "" };
        println!(
            "slide {}: {} shapes, layout {:?}{shown}",
            i + 1,
            slide.shapes.iter().filter(|s| !s.inherited).count(),
            slide.layout
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(input), Some(output)) = (args.first(), args.get(1)) else {
        usage();
    };
    let (source, mut view) = open(input);
    let mut rest = args[2..].iter();
    while let Some(command) = rest.next() {
        match command.as_str() {
            "align" => {
                let s = number(rest.next());
                select(&mut view, s, rest.next().unwrap_or_else(|| usage()));
                let edge = match rest.next().map(String::as_str) {
                    Some("left") => AlignEdge::Left,
                    Some("center") => AlignEdge::Center,
                    Some("right") => AlignEdge::Right,
                    Some("top") => AlignEdge::Top,
                    Some("middle") => AlignEdge::Middle,
                    Some("bottom") => AlignEdge::Bottom,
                    _ => usage(),
                };
                println!("align: {}", view.align(edge));
            }
            "distribute" => {
                let s = number(rest.next());
                select(&mut view, s, rest.next().unwrap_or_else(|| usage()));
                let horizontal = match rest.next().map(String::as_str) {
                    Some("h") => true,
                    Some("v") => false,
                    _ => usage(),
                };
                println!("distribute: {}", view.distribute(horizontal));
            }
            "paste" | "cut" => {
                let s = number(rest.next());
                select(&mut view, s, rest.next().unwrap_or_else(|| usage()));
                let to = number(rest.next());
                let clip = view.copy_shapes(command == "cut").expect("nothing to copy");
                view.go_to(to);
                let out = view.paste_shapes(&clip);
                println!("pasted {}, left out {}", out.pasted, out.left_out);
            }
            "pasteto" => {
                let s = number(rest.next());
                select(&mut view, s, rest.next().unwrap_or_else(|| usage()));
                let other = rest.next().unwrap_or_else(|| usage());
                let out2 = rest.next().unwrap_or_else(|| usage());
                let clip = view.copy_shapes(false).expect("nothing to copy");
                let (other_source, mut other_view) = open(other);
                let out = other_view.paste_shapes(&clip);
                println!("pasted {}, left out {}", out.pasted, out.left_out);
                report(&other_source, &other_view, out2);
            }
            "layout" => {
                let s = number(rest.next());
                let l = number(rest.next());
                view.go_to(s);
                println!("layout: {}", view.set_layout(l));
            }
            "hide" => {
                let s = number(rest.next());
                view.go_to(s);
                println!("hide: {}", view.toggle_hidden());
            }
            "copyslide" => {
                let s = number(rest.next());
                view.go_to(s);
                let clip = view.copy_slide(false).expect("a slide");
                println!("copyslide: {}", view.paste_slide(&clip));
            }
            _ => usage(),
        }
    }
    report(&source, &view, output);
}
