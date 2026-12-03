//! The `--borders` mode of `edit_docx`.
//!
//! The first paragraph of the body gets a box of double red lines and a
//! shading, the second a bottom border of dashes. The file is saved, read
//! back and checked: the borders and the shading read back as they were set,
//! the text is as it was, no part but the main part differs from the file
//! that was opened, and saving the result again changes nothing.
//!
//! The last line says what was done: `borders first=<set|same|none>
//! second=<set|same|none>`.

use aster_ooxml::docx_save::save;
use aster_writer::edit::para_border::{
    ParaBorderPatch, ParaLine, ParaLineStyle, ParaShadingState, ParaSide, ParaSideState,
    border_state, set_borders,
};
use aster_writer::{Path, Pos};

pub fn run(source: Vec<u8>, output: &str) {
    let fail = |what: &str| -> ! {
        eprintln!("borders check failed: {what}");
        std::process::exit(1);
    };
    let mut document = match aster_ooxml::docx::read(source.clone()) {
        Ok(document) => document,
        Err(error) => {
            eprintln!("cannot read the file: {error:?}");
            std::process::exit(1);
        }
    };
    let original = document.clone();
    // The first two paragraphs of the body (not in tables).
    let paragraphs: Vec<usize> = document
        .body
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| b.as_paragraph().is_some())
        .map(|(i, _)| i)
        .take(2)
        .collect();
    let red = ParaLine {
        style: ParaLineStyle::Double,
        width: 1.5,
        color: Some([200, 0, 0, 255]),
        distance: 4.0,
    };
    let dashes = ParaLine {
        style: ParaLineStyle::Dashed,
        width: 0.75,
        color: Some([0, 0, 200, 255]),
        distance: 2.0,
    };
    let shade = [255, 240, 200, 255];
    let first = ParaBorderPatch {
        shading: Some(Some(shade)),
        ..ParaBorderPatch::boxed(Some(red))
    };
    let second = ParaBorderPatch {
        bottom: Some(Some(dashes)),
        ..ParaBorderPatch::default()
    };
    let mut said = ["none", "none"];
    for (n, (block, patch)) in paragraphs.iter().zip([&first, &second]).enumerate() {
        let at = Pos::new(Path::body(*block), 0);
        said[n] = match set_borders(&mut document, &at, &at, patch) {
            Ok(true) => "set",
            Ok(false) => "same",
            Err(error) => fail(&format!("refused: {error:?}")),
        };
    }

    let saved = match save(source.clone(), &document) {
        Ok(saved) => saved,
        Err(error) => fail(&format!("saving failed: {error:?}")),
    };
    std::fs::write(output, &saved).expect("the output is written");
    let back = match aster_ooxml::docx::read(saved.clone()) {
        Ok(back) => back,
        Err(error) => fail(&format!("the saved file does not read: {error:?}")),
    };
    if back.plain_text() != original.plain_text() {
        fail("the text changed");
    }
    for (block, patch) in paragraphs.iter().zip([&first, &second]) {
        let at = Pos::new(Path::body(*block), 0);
        let (was, now) = (
            border_state(&document, &at, &at),
            border_state(&back, &at, &at),
        );
        if was != now {
            fail(&format!("read back as {now:?}, set as {was:?}"));
        }
        if let Some(Some(line)) = patch.bottom
            && now.side(ParaSide::Bottom) != ParaSideState::Line(line)
        {
            fail("the bottom border did not read back");
        }
        if let Some(Some(c)) = patch.shading
            && now.shading != ParaShadingState::Color(c)
        {
            fail("the shading did not read back");
        }
    }
    // The bytes: only the main part differs.
    let mut before = aster_ooxml::Package::open(source.clone()).expect("a package");
    let mut after = aster_ooxml::Package::open(saved.clone()).expect("a package");
    let main = before
        .expect(aster_ooxml::Kind::Docx)
        .unwrap_or_else(|_| fail("not a Word document"));
    let mut names = before.part_names();
    names.extend(after.part_names());
    names.sort();
    names.dedup();
    let differing: Vec<String> = names
        .into_iter()
        .filter(|name| before.read(name).ok() != after.read(name).ok())
        .collect();
    let changed = said.contains(&"set");
    let expected: Vec<String> = if changed { vec![main] } else { Vec::new() };
    if differing != expected {
        fail(&format!(
            "parts that differ: {differing:?}, expected {expected:?}"
        ));
    }
    if save(saved.clone(), &back).ok().as_deref() != Some(saved.as_slice()) {
        fail("saving the saved file again changes it");
    }
    println!("borders first={} second={}", said[0], said[1]);
}
