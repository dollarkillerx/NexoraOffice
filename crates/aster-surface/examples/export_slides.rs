//! Export a presentation as a PDF or as PNG pictures, without a window.
//!
//! `cargo run --release -p aster-surface --example export_slides -- file.pptx out.pdf [notes] [hidden] [dpi=N]`
//! writes the PDF (one page per slide; `notes` adds the speaker notes on
//! pages after their slide, `hidden` keeps hidden slides).
//!
//! `export_slides file.pptx out-dir png [width] [hidden]` writes
//! `NN.png` per slide, `width` pixels wide (1920 unless given).
//!
//! Prints what was written and how long it took.

use std::sync::Arc;
use std::time::Instant;

use aster_ooxml::FormatCodec;
use aster_surface::slide_export::{
    SlideRenderer, SlidesPdfOptions, export_slides_pdf, exported_slides,
};
use aster_surface::slide_view::SlideStyle;

fn main() {
    let mut args = std::env::args().skip(1);
    let file = args.next().expect("a .pptx file");
    let out = args.next().expect("an output file (PDF) or folder (PNG)");
    let rest: Vec<String> = args.collect();
    let bytes = std::fs::read(&file).expect("read");
    let presentation = Arc::new(aster_ooxml::Pptx.read(bytes).expect("decode"));
    // `slide=N` keeps only slide N (from 1), to look at one page.
    let presentation = match rest.iter().find_map(|w| {
        w.strip_prefix("slide=")
            .and_then(|v| v.parse::<usize>().ok())
    }) {
        Some(n) if n >= 1 && n <= presentation.slides.len() => {
            let mut one = (*presentation).clone();
            one.slides = vec![one.slides[n - 1].clone()];
            one.slides[0].hidden = false;
            Arc::new(one)
        }
        _ => presentation,
    };
    let hidden = rest.iter().any(|w| w == "hidden");
    let started = Instant::now();
    if rest.first().is_some_and(|w| w == "png") {
        let width: u32 = rest.get(1).and_then(|w| w.parse().ok()).unwrap_or(1920);
        std::fs::create_dir_all(&out).expect("output folder");
        let mut renderer = SlideRenderer::new(&presentation, &SlideStyle::default(), &None, None);
        let mut written = 0;
        for index in exported_slides(&presentation, hidden) {
            let png = renderer.png(index, width).expect("picture");
            let path = std::path::Path::new(&out).join(format!("{:02}.png", index + 1));
            std::fs::write(&path, png).expect("write");
            written += 1;
        }
        println!(
            "{written} pictures in {:.2} s",
            started.elapsed().as_secs_f64()
        );
        return;
    }
    let mut options = SlidesPdfOptions {
        include_hidden: hidden,
        notes: rest.iter().any(|w| w == "notes"),
        ..SlidesPdfOptions::default()
    };
    if let Some(dpi) = rest
        .iter()
        .find_map(|w| w.strip_prefix("dpi=").and_then(|v| v.parse().ok()))
    {
        options.picture_dpi = dpi;
    }
    let pdf = export_slides_pdf(&presentation, &options, &mut |_, _| true).expect("export");
    std::fs::write(&out, &pdf).expect("write");
    println!(
        "{} bytes, {} slides, {:.2} s",
        pdf.len(),
        exported_slides(&presentation, hidden).len(),
        started.elapsed().as_secs_f64()
    );
}
