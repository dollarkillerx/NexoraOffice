//! Reading and saving the drawing guides: the newer list in
//! `presentation.xml`, the older one in `viewProps.xml`, and a file that has
//! neither.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{GuideOrientation, GuideOrigin, Presentation};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];
const PRES: &str = "ppt/presentation.xml";
const VIEW: &str = "ppt/viewProps.xml";
const P15: &str = "http://schemas.microsoft.com/office/powerpoint/2012/main";
const URI: &str = "{EFAFB233-063F-42B5-8137-9DF3F51BA10A}";

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        out.insert(entry.name().to_owned(), data);
    }
    out
}

fn changed(before: &[u8], after: &[u8]) -> Vec<String> {
    let (a, b) = (parts(before), parts(after));
    let mut out: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|name| a.get(*name) != b.get(*name))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

fn text(bytes: &[u8], part: &str) -> String {
    String::from_utf8(parts(bytes)[part].clone()).unwrap()
}

fn read(bytes: &[u8]) -> Presentation {
    Pptx.read(bytes.to_vec()).unwrap()
}

fn with_part(bytes: &[u8], name: &str, new: &str) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut out);
    let options = zip::write::SimpleFileOptions::default();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        writer.start_file(entry.name(), options).unwrap();
        if entry.name() == name {
            writer.write_all(new.as_bytes()).unwrap();
        } else {
            writer.write_all(&data).unwrap();
        }
    }
    writer.finish().unwrap();
    out.into_inner()
}

fn blank_deck() -> Vec<u8> {
    blank::presentation(&NAMES)
}

/// A deck whose `presentation.xml` has the newer list with these `guide`
/// elements.
fn with_newer(items: &str) -> Vec<u8> {
    let bytes = blank_deck();
    let xml = text(&bytes, PRES);
    let ext = format!(
        "<p:extLst><p:ext uri=\"{URI}\"><p15:sldGuideLst xmlns:p15=\"{P15}\">{items}</p15:sldGuideLst></p:ext></p:extLst></p:presentation>"
    );
    with_part(&bytes, PRES, &xml.replace("</p:presentation>", &ext))
}

/// A deck whose `viewProps.xml` has the older list with these elements.
fn with_older(items: &str) -> Vec<u8> {
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:viewPr xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:slideViewPr><p:cSldViewPr><p:cViewPr><p:scale><a:sx n=\"100\" d=\"100\"/><a:sy n=\"100\" d=\"100\"/></p:scale><p:origin x=\"0\" y=\"0\"/></p:cViewPr><p:guideLst>{items}</p:guideLst></p:cSldViewPr></p:slideViewPr></p:viewPr>"
    );
    with_part(&blank_deck(), VIEW, &xml)
}

const NEWER: &str = "<p15:guide id=\"1\" orient=\"horz\" pos=\"2160\"><p15:clr><a:srgbClr val=\"A4A3A4\"/></p15:clr></p15:guide><p15:guide id=\"2\" pos=\"3840\"><p15:clr><a:srgbClr val=\"FBAE40\"/></p15:clr></p15:guide>";

#[test]
fn a_deck_without_guides_has_none_and_saves_the_same() {
    let bytes = blank_deck();
    let deck = read(&bytes);
    assert!(deck.guides().is_empty());
    let saved = save(bytes.clone(), &deck).unwrap();
    assert!(changed(&bytes, &saved).is_empty());
}

#[test]
fn the_newer_list_is_read_with_positions_in_emu_and_colours() {
    let deck = read(&with_newer(NEWER));
    let g = deck.guides();
    assert_eq!(g.len(), 2);
    assert_eq!(g[0].orientation, GuideOrientation::Horizontal);
    assert_eq!(g[0].position, 3_429_000);
    assert_eq!(g[0].color, Some([0xA4, 0xA3, 0xA4]));
    assert_eq!(g[1].orientation, GuideOrientation::Vertical);
    assert_eq!(g[1].position, 6_096_000);
    assert_eq!(g[1].color, Some([0xFB, 0xAE, 0x40]));
    assert!(g.iter().all(|g| g.origin == GuideOrigin::Presentation));
    assert_eq!((g[0].id, g[1].id), (1, 2));
}

#[test]
fn untouched_guides_keep_every_part() {
    for bytes in [with_newer(NEWER), with_older(OLDER)] {
        let deck = read(&bytes);
        assert_eq!(deck.guides().len(), 2);
        let saved = save(bytes.clone(), &deck).unwrap();
        assert!(changed(&bytes, &saved).is_empty());
    }
}

#[test]
fn a_moved_guide_changes_only_its_position() {
    let bytes = with_newer(NEWER);
    let mut deck = read(&bytes);
    deck.guides[1].position = 1_000_000;
    let saved = save(bytes.clone(), &deck).unwrap();
    assert_eq!(changed(&bytes, &saved), [PRES]);
    let (before, after) = (text(&bytes, PRES), text(&saved, PRES));
    assert_eq!(
        after,
        before.replace(
            "<p15:guide id=\"2\" pos=\"3840\">",
            "<p15:guide id=\"2\" pos=\"630\">"
        )
    );
    let again = read(&saved);
    assert_eq!(again.guides()[1].position, 1_000_125);
    assert_eq!(again.guides()[0], read(&bytes).guides()[0]);
}

#[test]
fn a_guide_turned_to_the_other_direction_changes_its_orientation() {
    let bytes = with_newer(NEWER);
    let mut deck = read(&bytes);
    deck.guides[0].orientation = GuideOrientation::Vertical;
    deck.guides[1].orientation = GuideOrientation::Horizontal;
    let saved = save(bytes.clone(), &deck).unwrap();
    let after = text(&saved, PRES);
    assert!(after.contains("<p15:guide id=\"1\" pos=\"2160\">"));
    assert!(after.contains("<p15:guide id=\"2\" pos=\"3840\" orient=\"horz\">"));
    let again = read(&saved);
    assert_eq!(again.guides()[0].orientation, GuideOrientation::Vertical);
    assert_eq!(again.guides()[1].orientation, GuideOrientation::Horizontal);
}

#[test]
fn a_deleted_guide_loses_its_element_and_a_new_one_is_appended() {
    let bytes = with_newer(NEWER);
    let mut deck = read(&bytes);
    assert!(deck.remove_guide(0));
    let at = deck.add_guide(GuideOrientation::Horizontal, 914_400);
    assert_eq!(deck.guides()[at].id, 3);
    let saved = save(bytes.clone(), &deck).unwrap();
    assert_eq!(changed(&bytes, &saved), [PRES]);
    let after = text(&saved, PRES);
    assert!(!after.contains("id=\"1\""));
    assert!(after.contains("<p15:guide id=\"2\" pos=\"3840\">"));
    assert!(after.contains(
        "<p15:guide id=\"3\" orient=\"horz\" pos=\"576\"><p15:clr><a:srgbClr val=\"A4A3A4\"/></p15:clr></p15:guide></p15:sldGuideLst>"
    ));
    let again = read(&saved);
    assert_eq!(again.guides().len(), 2);
    assert_eq!(again.guides()[1].position, 914_400);
    // All guides gone: the list stays, empty.
    let mut none = read(&saved);
    none.guides.clear();
    let saved = save(saved, &none).unwrap();
    assert!(read(&saved).guides().is_empty());
    assert!(text(&saved, PRES).contains("sldGuideLst"));
}

#[test]
fn a_deck_without_a_list_gets_the_extension_when_a_guide_is_added() {
    let bytes = blank_deck();
    let mut deck = read(&bytes);
    deck.add_guide(GuideOrientation::Vertical, 6_096_000);
    deck.add_guide(GuideOrientation::Horizontal, 3_429_000);
    let saved = save(bytes.clone(), &deck).unwrap();
    assert_eq!(changed(&bytes, &saved), [PRES]);
    let after = text(&saved, PRES);
    assert!(after.contains(&format!(
        "<p:extLst><p:ext uri=\"{URI}\"><p15:sldGuideLst xmlns:p15=\"{P15}\">"
    )));
    assert!(after.ends_with("</p:ext></p:extLst></p:presentation>"));
    let again = read(&saved);
    assert_eq!(again.guides().len(), 2);
    assert_eq!(again.guides()[0].position, 6_096_000);
    assert_eq!(again.guides()[1].orientation, GuideOrientation::Horizontal);
    // Saving it again changes nothing.
    let twice = save(saved.clone(), &again).unwrap();
    assert!(changed(&saved, &twice).is_empty());
}

#[test]
fn the_list_goes_into_an_extension_list_the_file_has() {
    let bytes = blank_deck();
    let xml = text(&bytes, PRES);
    let other = "<p:extLst><p:ext uri=\"{AAAAAAAA-0000-0000-0000-000000000000}\"/></p:extLst></p:presentation>";
    let bytes = with_part(&bytes, PRES, &xml.replace("</p:presentation>", other));
    let mut deck = read(&bytes);
    deck.add_guide(GuideOrientation::Vertical, 1_587_500);
    let saved = save(bytes.clone(), &deck).unwrap();
    let after = text(&saved, PRES);
    assert_eq!(after.matches("<p:extLst>").count(), 1);
    assert!(after.contains("{AAAAAAAA-0000-0000-0000-000000000000}\"/><p:ext uri=\"{EFAFB233"));
    assert_eq!(read(&saved).guides()[0].position, 1_587_500);
}

const OLDER: &str = "<p:guide orient=\"horz\" pos=\"2160\"/><p:guide pos=\"3840\"/>";

#[test]
fn the_older_list_is_read_when_the_file_has_no_newer() {
    let bytes = with_older(OLDER);
    let deck = read(&bytes);
    let g = deck.guides();
    assert_eq!(g.len(), 2);
    assert!(g.iter().all(|g| g.origin == GuideOrigin::ViewProps));
    assert_eq!(g[0].orientation, GuideOrientation::Horizontal);
    assert_eq!(g[0].position, 3_429_000);
    assert_eq!(g[1].orientation, GuideOrientation::Vertical);
    assert_eq!(g[1].position, 6_096_000);
    assert_ne!(g[0].id, g[1].id);
}

#[test]
fn when_both_lists_exist_the_newer_counts() {
    let bytes = with_newer(NEWER);
    let xml = "<p:viewPr xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:slideViewPr><p:cSldViewPr><p:guideLst><p:guide orient=\"horz\" pos=\"1000\"/><p:guide pos=\"1\"/><p:guide pos=\"2\"/></p:guideLst></p:cSldViewPr></p:slideViewPr></p:viewPr>";
    let bytes = with_part(&bytes, VIEW, xml);
    let deck = read(&bytes);
    assert_eq!(deck.guides().len(), 2);
    assert_eq!(deck.guides()[0].position, 3_429_000);
    // An empty newer list says there are none.
    let none = with_part(&bytes, PRES, &text(&bytes, PRES).replace(NEWER, ""));
    assert!(read(&none).guides().is_empty());
}

#[test]
fn changing_an_older_guide_writes_the_newer_list_and_leaves_the_view_properties() {
    let bytes = with_older(OLDER);
    let mut deck = read(&bytes);
    deck.guides[1].position = 2_000_000;
    deck.add_guide(GuideOrientation::Horizontal, 500_000);
    let saved = save(bytes.clone(), &deck).unwrap();
    assert_eq!(changed(&bytes, &saved), [PRES]);
    let again = read(&saved);
    assert_eq!(again.guides().len(), 3);
    assert!(
        again
            .guides()
            .iter()
            .all(|g| g.origin == GuideOrigin::Presentation)
    );
    assert_eq!(again.guides()[0].position, 3_429_000);
    assert_eq!(again.guides()[1].position, 2_000_250);
    assert_eq!(again.guides()[2].orientation, GuideOrientation::Horizontal);
    let ids: Vec<u32> = again.guides().iter().map(|g| g.id).collect();
    assert_eq!(ids, [1, 2, 3]);
}

#[test]
fn deleting_every_older_guide_writes_an_empty_newer_list() {
    let bytes = with_older(OLDER);
    let mut deck = read(&bytes);
    deck.guides.clear();
    let saved = save(bytes.clone(), &deck).unwrap();
    assert!(read(&saved).guides().is_empty());
    assert!(text(&saved, PRES).contains("sldGuideLst"));
}

#[test]
fn strange_lists_read_without_failing() {
    // No position, a position that is no number, repeated ids, an id that
    // is too large, a colour that is no colour, and a lot of guides.
    let items = "<p15:guide id=\"5\"/><p15:guide id=\"5\" pos=\"x\" orient=\"sideways\"><p15:clr><a:srgbClr val=\"zz\"/></p15:clr></p15:guide><p15:guide id=\"4000000000\" pos=\"99999999999999\"/><p15:guide pos=\"-100\"/>";
    let deck = read(&with_newer(items));
    let g = deck.guides();
    assert_eq!(g.len(), 4);
    assert_eq!(g[0].position, 0);
    assert_eq!(g[1].orientation, GuideOrientation::Vertical);
    assert_eq!(g[1].color, None);
    let mut ids: Vec<u32> = g.iter().map(|g| g.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 4);
    assert!(g[3].position < 0);
    let many: String = (1..2000)
        .map(|i| format!("<p15:guide id=\"{i}\" pos=\"{i}\"/>"))
        .collect();
    let deck = read(&with_newer(&many));
    assert_eq!(deck.guides().len(), 1000);
    // A part cut off in the middle of the list.
    let cut = with_newer(NEWER);
    let broken =
        text(&cut, PRES).replace("</p15:sldGuideLst></p:ext></p:extLst></p:presentation>", "");
    let _ = Pptx.read(with_part(&cut, PRES, &broken));
}
