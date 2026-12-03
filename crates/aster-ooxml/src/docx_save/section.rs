//! Writing sections back: the `w:sectPr` of a section that changed.
//!
//! A section that was read keeps its bytes. When the model's section is not
//! what was read (page setup, columns, how it starts, a title page, the
//! number its pages start at), only those children and attributes are
//! written again, in the place the schema gives them: `type`, `pgSz`,
//! `pgMar`, `pgNumType` (its `start` and `fmt`), `cols`, `titlePg`. Everything else in the `sectPr`
//! (references, page borders, line numbers, `docGrid`, notes properties,
//! unknown elements, attributes the model has no field for) stays as it was.
//! A section made here is written whole from the model.

use aster_writer::{CellAlign, GridKind, NumberFormat, Section, SectionStart};

use super::format_name;
use crate::xml_edit::{
    attribute, children, edit_children, inner, is_bare, remove_attribute, set_attribute,
};

/// The children of `sectPr` in the order the schema gives them.
const ORDER: [&str; 22] = [
    "headerReference",
    "footerReference",
    "footnotePr",
    "endnotePr",
    "type",
    "pgSz",
    "pgMar",
    "paperSrc",
    "pgBorders",
    "lnNumType",
    "pgNumType",
    "cols",
    "formProt",
    "vAlign",
    "noEndnote",
    "titlePg",
    "textDirection",
    "bidi",
    "rtlGutter",
    "docGrid",
    "printerSettings",
    "sectPrChange",
];

/// The child `name` of the `sectPr` `xml`, changed by `change`: it is given
/// the element as it is (`None` where there is none) and returns what the
/// element is to be (`Some("")` takes it out; `None` changes nothing). A new
/// element goes where the schema puts it.
fn with_child(xml: &str, name: &str, change: &dyn Fn(Option<&str>) -> Option<String>) -> String {
    let spans = children(xml);
    let found = spans.iter().find(|c| c.name == name);
    let old = found.map(|c| &xml[c.start..c.end]);
    let Some(new) = change(old) else {
        return xml.to_owned();
    };
    match found {
        Some(c) => format!("{}{new}{}", &xml[..c.start], &xml[c.end..]),
        None if new.is_empty() => xml.to_owned(),
        None => {
            let at = ORDER.iter().position(|n| *n == name).unwrap_or(ORDER.len());
            edit_children(xml, &[], &new, ORDER.get(at + 1..).unwrap_or(&[]))
        }
    }
}

fn type_element(w: &str, start: SectionStart) -> String {
    let value = match start {
        SectionStart::NextPage => return String::new(),
        SectionStart::Continuous => "continuous",
        SectionStart::EvenPage => "evenPage",
        SectionStart::OddPage => "oddPage",
        SectionStart::NextColumn => "nextColumn",
    };
    format!("<{w}type {w}val=\"{value}\"/>")
}

/// The start tag of `old` as an empty element, or a bare `<name/>`.
fn bare_tag(w: &str, name: &str, old: Option<&str>) -> String {
    let Some(old) = old else {
        return format!("<{w}{name}/>");
    };
    let (open, _) = inner(old);
    let tag = &old[..open];
    if tag.ends_with("/>") {
        tag.to_owned()
    } else {
        format!("{}/>", &tag[..tag.len() - 1])
    }
}

fn cols_element(w: &str, old: Option<&str>, c: &aster_writer::Columns) -> String {
    let sep = format!("{w}sep");
    if c.widths.is_empty() {
        let mut e = bare_tag(w, "cols", old);
        e = remove_attribute(&e, &format!("{w}equalWidth"));
        e = set_attribute(&e, &format!("{w}num"), &c.count.to_string());
        e = set_attribute(&e, &format!("{w}space"), &c.space.to_string());
        return if c.separator {
            set_attribute(&e, &sep, "1")
        } else {
            remove_attribute(&e, &sep)
        };
    }
    let mut e = bare_tag(w, "cols", old);
    e = set_attribute(&e, &format!("{w}equalWidth"), "0");
    e = set_attribute(&e, &format!("{w}num"), &c.widths.len().to_string());
    e = if c.separator {
        set_attribute(&e, &sep, "1")
    } else {
        remove_attribute(&e, &sep)
    };
    let tag = &e[..e.len() - 2];
    let mut out = format!("{tag}>");
    for (width, space) in &c.widths {
        out.push_str(&format!("<{w}col {w}w=\"{width}\" {w}space=\"{space}\"/>"));
    }
    out.push_str(&format!("</{w}cols>"));
    out
}

/// `sectPr` as it was read (`bytes`, which is how `then` came out) with what
/// differs between `then` and `now` written again.
pub(super) fn patch(w: &str, bytes: &str, then: &Section, now: &Section) -> String {
    let mut xml = bytes.to_owned();
    if then.start != now.start {
        xml = with_child(&xml, "type", &|old| match (old, now.start) {
            (None, SectionStart::NextPage) => None,
            _ => Some(type_element(w, now.start)),
        });
    }
    if then.page != now.page {
        xml = with_child(&xml, "pgSz", &|old| {
            let mut e = old.map_or_else(|| format!("<{w}pgSz/>"), str::to_owned);
            e = set_attribute(&e, &format!("{w}w"), &now.page.0.to_string());
            e = set_attribute(&e, &format!("{w}h"), &now.page.1.to_string());
            // A paper code names the size that was.
            e = remove_attribute(&e, &format!("{w}code"));
            let orient = format!("{w}orient");
            if now.page.0 > now.page.1 {
                e = set_attribute(&e, &orient, "landscape");
            } else if now.page.0 < now.page.1
                && attribute(&e, &orient).as_deref() == Some("landscape")
            {
                e = remove_attribute(&e, &orient);
            }
            Some(e)
        });
    }
    if then.margins != now.margins {
        xml = with_child(&xml, "pgMar", &|old| {
            let mut e = old.map_or_else(|| format!("<{w}pgMar/>"), str::to_owned);
            let (a, b) = (&then.margins, &now.margins);
            let fields = [
                ("top", None, a.top, b.top),
                ("right", Some("end"), a.right, b.right),
                ("bottom", None, a.bottom, b.bottom),
                ("left", Some("start"), a.left, b.left),
                ("header", None, a.header, b.header),
                ("footer", None, a.footer, b.footer),
                ("gutter", None, a.gutter, b.gutter),
            ];
            for (name, alt, was, is) in fields {
                if old.is_some() && was == is {
                    continue;
                }
                // Strict files say start and end for left and right.
                let mut name = name;
                if let Some(alt) = alt
                    && attribute(&e, &format!("{w}{name}")).is_none()
                    && attribute(&e, &format!("{w}{alt}")).is_some()
                {
                    name = alt;
                }
                e = set_attribute(&e, &format!("{w}{name}"), &is.to_string());
            }
            Some(e)
        });
    }
    if then.page_number_start != now.page_number_start
        || then.page_number_format != now.page_number_format
    {
        xml = with_child(&xml, "pgNumType", &|old| {
            let mut e = old.map_or_else(|| format!("<{w}pgNumType/>"), str::to_owned);
            if then.page_number_start != now.page_number_start {
                let start = format!("{w}start");
                e = match now.page_number_start {
                    Some(n) => set_attribute(&e, &start, &n.to_string()),
                    None => remove_attribute(&e, &start),
                };
            }
            if then.page_number_format != now.page_number_format {
                let fmt = format!("{w}fmt");
                e = if now.page_number_format == NumberFormat::Decimal {
                    remove_attribute(&e, &fmt)
                } else {
                    set_attribute(&e, &fmt, &format_name(&now.page_number_format))
                };
            }
            Some(if is_bare(&e) { String::new() } else { e })
        });
    }
    if then.columns != now.columns {
        xml = with_child(&xml, "cols", &|old| {
            Some(cols_element(w, old, &now.columns))
        });
    }
    if then.title_page != now.title_page {
        xml = with_child(&xml, "titlePg", &|old| match (old, now.title_page) {
            (None, false) => None,
            (_, true) => Some(format!("<{w}titlePg/>")),
            (Some(_), false) => Some(String::new()),
        });
    }
    super::section_track::patch_record(w, bytes, xml, then, now)
}

/// A section made here, written whole, with `refs` (header and footer
/// references) first.
pub(super) fn from_model(w: &str, section: &Section, refs: &str) -> String {
    let mut out = format!("<{w}sectPr>{refs}");
    out.push_str(&type_element(w, section.start));
    let (width, height) = section.page;
    let orient = if width > height {
        format!(" {w}orient=\"landscape\"")
    } else {
        String::new()
    };
    out.push_str(&format!(
        "<{w}pgSz {w}w=\"{width}\" {w}h=\"{height}\"{orient}/>"
    ));
    let m = &section.margins;
    out.push_str(&format!(
        "<{w}pgMar {w}top=\"{}\" {w}right=\"{}\" {w}bottom=\"{}\" {w}left=\"{}\" {w}header=\"{}\" {w}footer=\"{}\" {w}gutter=\"{}\"/>",
        m.top, m.right, m.bottom, m.left, m.header, m.footer, m.gutter
    ));
    let fmt = if section.page_number_format != NumberFormat::Decimal {
        format!(" {w}fmt=\"{}\"", format_name(&section.page_number_format))
    } else {
        String::new()
    };
    let start = section
        .page_number_start
        .map(|n| format!(" {w}start=\"{n}\""))
        .unwrap_or_default();
    if !fmt.is_empty() || !start.is_empty() {
        out.push_str(&format!("<{w}pgNumType{fmt}{start}/>"));
    }
    out.push_str(&cols_element(w, None, &section.columns));
    if section.vertical_align != CellAlign::Top {
        let value = if section.vertical_align == CellAlign::Center {
            "center"
        } else {
            "bottom"
        };
        out.push_str(&format!("<{w}vAlign {w}val=\"{value}\"/>"));
    }
    if section.title_page {
        out.push_str(&format!("<{w}titlePg/>"));
    }
    if let Some(grid) = &section.grid {
        let kind = match grid.kind {
            GridKind::Lines => "lines",
            GridKind::LinesAndChars => "linesAndChars",
            GridKind::SnapToChars => "snapToChars",
        };
        out.push_str(&format!(
            "<{w}docGrid {w}type=\"{kind}\" {w}linePitch=\"{}\"/>",
            grid.line_pitch
        ));
    }
    out.push_str(&format!("</{w}sectPr>"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_writer::{Columns, Margins};

    fn section() -> Section {
        Section::default()
    }

    const BYTES: &str = "<w:sectPr w:rsidR=\"1\"><w:headerReference w:type=\"default\" r:id=\"rId9\"/><w:pgSz w:w=\"11906\" w:h=\"16838\" w:code=\"9\"/><w:pgMar w:top=\"1440\" w:right=\"1800\" w:bottom=\"1440\" w:left=\"1800\" w:header=\"851\" w:footer=\"992\" w:gutter=\"0\"/><w:cols w:space=\"425\"/><w:docGrid w:type=\"lines\" w:linePitch=\"312\"/></w:sectPr>";

    fn then() -> Section {
        Section {
            page: (11_906, 16_838),
            margins: Margins {
                right: 1_800,
                left: 1_800,
                header: 851,
                footer: 992,
                ..Margins::default()
            },
            columns: Columns {
                count: 1,
                space: 425,
                ..Columns::default()
            },
            ..section()
        }
    }

    #[test]
    fn the_paper_changes_and_the_rest_stays() {
        let mut now = then();
        now.page = (16_838, 11_906);
        let out = patch("w:", BYTES, &then(), &now);
        assert_eq!(
            out,
            BYTES.replace(
                "<w:pgSz w:w=\"11906\" w:h=\"16838\" w:code=\"9\"/>",
                "<w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\"/>"
            )
        );
        // And back: the orientation goes.
        let back = patch("w:", &out, &now, &then());
        assert!(back.contains("<w:pgSz w:w=\"11906\" w:h=\"16838\"/>"));
    }

    #[test]
    fn margins_are_set_one_by_one() {
        let mut now = then();
        now.margins.top = 500;
        now.margins.gutter = 200;
        let out = patch("w:", BYTES, &then(), &now);
        assert!(out.contains("w:top=\"500\""));
        assert!(out.contains("w:gutter=\"200\""));
        assert!(out.contains("w:left=\"1800\" w:header=\"851\""));
    }

    #[test]
    fn columns_are_set_with_a_line() {
        let mut now = then();
        now.columns = Columns {
            count: 2,
            space: 300,
            widths: Vec::new(),
            separator: true,
        };
        let out = patch("w:", BYTES, &then(), &now);
        assert!(
            out.contains("<w:cols w:space=\"300\" w:num=\"2\" w:sep=\"1\"/>"),
            "{out}"
        );
        assert!(out.contains("<w:docGrid"));
        // Unequal widths.
        now.columns = Columns {
            count: 2,
            space: 300,
            widths: vec![(2000, 300), (5000, 0)],
            separator: false,
        };
        let out = patch("w:", BYTES, &then(), &now);
        assert!(out.contains("<w:cols w:space=\"425\" w:equalWidth=\"0\" w:num=\"2\"><w:col w:w=\"2000\" w:space=\"300\"/><w:col w:w=\"5000\" w:space=\"0\"/></w:cols>"), "{out}");
    }

    #[test]
    fn the_start_the_title_page_and_the_numbering_go_where_the_schema_puts_them() {
        let mut now = then();
        now.start = SectionStart::Continuous;
        now.title_page = true;
        now.page_number_start = Some(3);
        let out = patch("w:", BYTES, &then(), &now);
        let at = |needle: &str| {
            out.find(needle)
                .unwrap_or_else(|| panic!("{needle} in {out}"))
        };
        assert!(at("<w:headerReference") < at("<w:type w:val=\"continuous\"/>"));
        assert!(at("<w:type") < at("<w:pgSz"));
        assert!(at("<w:pgMar") < at("<w:pgNumType w:start=\"3\"/>"));
        assert!(at("<w:pgNumType") < at("<w:cols"));
        assert!(at("<w:cols") < at("<w:titlePg/>"));
        assert!(at("<w:titlePg/>") < at("<w:docGrid"));
        // Taking them off again.
        let back = patch("w:", &out, &now, &then());
        assert_eq!(back, BYTES);
    }

    #[test]
    fn the_page_number_format_is_set_beside_the_start() {
        let mut now = then();
        now.page_number_format = NumberFormat::UpperRoman;
        now.page_number_start = Some(3);
        let out = patch("w:", BYTES, &then(), &now);
        assert!(
            out.contains("<w:pgNumType w:start=\"3\" w:fmt=\"upperRoman\"/>"),
            "{out}"
        );
        // Only the format changes: the start the element had stays.
        let mut later = now.clone();
        later.page_number_format = NumberFormat::LowerLetter;
        let out2 = patch("w:", &out, &now, &later);
        assert!(
            out2.contains("<w:pgNumType w:start=\"3\" w:fmt=\"lowerLetter\"/>"),
            "{out2}"
        );
        // Back to what it was: the element goes.
        let back = patch("w:", &out, &now, &then());
        assert_eq!(back, BYTES);
    }

    #[test]
    fn an_empty_section_is_opened_up() {
        let mut now = then();
        now.page = (8_000, 10_000);
        let out = patch("w:", "<w:sectPr/>", &then(), &now);
        assert_eq!(
            out,
            "<w:sectPr><w:pgSz w:w=\"8000\" w:h=\"10000\"/></w:sectPr>"
        );
    }

    #[test]
    fn a_section_made_here_is_written_whole() {
        let mut s = then();
        s.start = SectionStart::Continuous;
        s.title_page = true;
        s.page_number_start = Some(4);
        let xml = from_model(
            "w:",
            &s,
            "<w:headerReference w:type=\"default\" r:id=\"rId1\"/>",
        );
        assert_eq!(
            xml,
            "<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId1\"/><w:type w:val=\"continuous\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1800\" w:bottom=\"1440\" w:left=\"1800\" w:header=\"851\" w:footer=\"992\" w:gutter=\"0\"/><w:pgNumType w:start=\"4\"/><w:cols w:num=\"1\" w:space=\"425\"/><w:titlePg/></w:sectPr>"
        );
    }
}
