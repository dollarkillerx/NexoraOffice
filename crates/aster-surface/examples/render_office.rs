//! Render an .xlsx or .pptx with the read-only views, without a window:
//! the first screen of every sheet, or every slide, as PNG files.
//!
//! `cargo run -p aster-surface --example render_office -- file.pptx out/ [scale]`
//!
//! The scale is 2 unless given; at 1 the 1800 by 1100 pixels show twice as
//! much of a sheet.
//!
//! `render_office file.pptx out/ show S [scale]` plays slide S of a
//! presentation as a show and writes what it draws: `show-S-transition-NN.png`
//! (the frames of the transition into it, from the slide before) and
//! `show-S-step-KK.png` (the slide at the start and after each of its steps).
//! Slides count from 1; the scale is 1 unless given.

use std::path::Path;
use std::sync::Arc;

use aster_ooxml::FormatCodec;
use aster_surface::sheet_view::SheetView;
use aster_surface::slide_view::SlideView;

const WIDTH: u16 = 1800;
const HEIGHT: u16 = 1100;

fn main() {
    let mut args = std::env::args().skip(1);
    let file = args.next().expect("an .xlsx or .pptx file");
    let out = args.next().expect("an output folder");
    let rest: Vec<String> = args.collect();
    let show = rest.first().is_some_and(|word| word == "show");
    let scale: f32 = rest
        .get(if show { 2 } else { 0 })
        .and_then(|s| s.parse().ok())
        .unwrap_or(if show { 1.0 } else { 2.0 });
    std::fs::create_dir_all(&out).expect("output folder");
    let bytes = std::fs::read(&file).expect("read");
    let write = |name: String, png: Vec<u8>| {
        let path = Path::new(&out).join(name);
        std::fs::write(&path, png).expect("write");
        println!("{}", path.display());
    };
    // Presentations come as .pptx, .pptm, .ppsx and .potx; everything that is
    // not a workbook is read as one.
    let lower = file.to_ascii_lowercase();
    let workbook = [".xlsx", ".xlsm", ".xltx"]
        .iter()
        .any(|extension| lower.ends_with(extension));
    if !workbook && show {
        let slide: usize = rest
            .get(1)
            .and_then(|s| s.parse().ok())
            .filter(|s| *s >= 1)
            .expect("a slide number after show");
        let presentation = aster_ooxml::Pptx.read(bytes).expect("decode");
        let mut view = SlideView::new(Arc::new(presentation));
        view.resize(WIDTH, HEIGHT, scale);
        view.set_use_timings(false);
        let target = (slide - 1).min(view.count().saturating_sub(1));
        // From the slide before: its steps, then the move into the slide.
        let before = (0..target)
            .rev()
            .find(|&i| !view.presentation().slides[i].hidden);
        let mut time = 1_000u64;
        view.go_to(before.unwrap_or(target));
        view.start_show();
        view.show_tick(time);
        let mut guard = 0;
        while before.is_some() && view.current() != target && guard < 1_000 {
            view.show_next();
            guard += 1;
        }
        if view.show_animating() && before.is_some() {
            let duration = view.presentation().slides[target]
                .transition
                .as_ref()
                .map_or(750, |t| u64::from(t.duration_ms));
            let frames = 8u64;
            for i in 0..=frames {
                view.show_tick(time + duration * i / frames);
                write(
                    format!("show-{slide}-transition-{i:02}.png"),
                    view.encode_png().unwrap(),
                );
            }
            time += duration + 1;
            view.show_tick(time);
        }
        let steps = view.show_status().steps;
        if rest.iter().any(|word| word == "frames") {
            // Five frames of every step while it plays: at 0, 1/4, 1/2, 3/4
            // and the end of its time, `show-S-step-KK-frame-F.png`.
            for k in 0..steps {
                let start = time + 100_000 * (k as u64 + 1);
                view.show_tick(start);
                view.show_next();
                let duration = view.presentation().slides[target]
                    .animation
                    .get(k)
                    .map_or(1000, |step| u64::from(step.end_ms()).max(1));
                for i in 0..=4u64 {
                    view.show_tick(start + duration * i / 4 + u64::from(i == 4));
                    write(
                        format!("show-{slide}-step-{:02}-frame-{i}.png", k + 1),
                        view.encode_png().unwrap(),
                    );
                }
            }
            return;
        }
        for k in 0..=steps {
            view.show_tick(time + 100_000 * (k as u64 + 1));
            write(
                format!("show-{slide}-step-{k:02}.png"),
                view.encode_png().unwrap(),
            );
            view.show_next();
        }
        return;
    }
    if !workbook {
        let presentation = aster_ooxml::Pptx.read(bytes).expect("decode");
        let mut view = SlideView::new(Arc::new(presentation));
        view.resize(WIDTH, HEIGHT, scale);
        for index in 0..view.count() {
            view.go_to(index);
            write(
                format!("slide-{:02}.png", index + 1),
                view.encode_png().unwrap(),
            );
        }
    } else {
        let workbook = aster_ooxml::Xlsx.read(bytes).expect("decode");
        let sheets = workbook.sheets.len();
        let mut view = SheetView::new(Arc::new(workbook));
        view.set_expr_engine(Box::new(aster_calc::ExprProbe::new()));
        view.resize(WIDTH, HEIGHT, scale);
        for index in 0..sheets {
            view.set_sheet(index);
            write(
                format!("sheet-{:02}.png", index + 1),
                view.encode_png().unwrap(),
            );
        }
    }
}
