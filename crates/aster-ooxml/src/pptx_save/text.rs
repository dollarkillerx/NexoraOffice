//! What the text edits of this module write into properties the paragraph
//! and run writers of `pptx_save.rs` keep as they were: line spacing and the
//! space around a paragraph, superscript and subscript, fonts; and the body
//! properties (vertical anchor, the scale "shrink text on overflow" works
//! out).
//!
//! Each writes only what changed from what was read: the element or
//! attribute of the changed property, in the place the schema gives it, the
//! rest of the properties element as it was. A value back at what the
//! level gives is taken out instead of written.

use aster_slides::{
    Anchor, BodyLook, LevelLook, LineSpacing, ParaSpace, Paragraph, Run, Shape, ShapeSource,
    TextBody,
};

use crate::xml_edit::{
    attribute, children, edit_children, escape_attribute, remove_attribute, set_attribute,
};

/// Children of `a:pPr` after `lnSpc`, in schema order.
const AFTER_LINE: [&str; 16] = [
    "spcBef",
    "spcAft",
    "buClrTx",
    "buClr",
    "buSzTx",
    "buSzPct",
    "buSzPts",
    "buFontTx",
    "buFont",
    "buNone",
    "buAutoNum",
    "buChar",
    "buBlip",
    "tabLst",
    "defRPr",
    "extLst",
];

/// `a:pPr` with the line spacing and the space before and after of
/// `paragraph` written where they differ from `original` (what was read).
pub(super) fn with_spacing(
    props: &str,
    paragraph: &Paragraph,
    original: Option<&Paragraph>,
    look: &LevelLook,
    a: &str,
) -> String {
    let mut props = props.to_owned();
    let then_line = original.map(|o| o.line_spacing);
    if then_line != Some(paragraph.line_spacing) {
        let new = if paragraph.line_spacing == look.line_spacing {
            String::new()
        } else {
            let value = match paragraph.line_spacing {
                LineSpacing::Percent(share) => {
                    format!("<{a}spcPct val=\"{}\"/>", thousandths(share))
                }
                LineSpacing::Points(points) => {
                    format!("<{a}spcPts val=\"{}\"/>", hundredths(points))
                }
            };
            format!("<{a}lnSpc>{value}</{a}lnSpc>")
        };
        props = edit_children(&props, &["lnSpc"], &new, &AFTER_LINE);
    }
    for (name, now, then, inherited, rest) in [
        (
            "spcBef",
            paragraph.space_before,
            original.map(|o| o.space_before),
            look.space_before,
            &AFTER_LINE[1..],
        ),
        (
            "spcAft",
            paragraph.space_after,
            original.map(|o| o.space_after),
            look.space_after,
            &AFTER_LINE[2..],
        ),
    ] {
        if then == Some(now) {
            continue;
        }
        let new = if now == inherited {
            String::new()
        } else {
            let value = match now {
                ParaSpace::Percent(share) => {
                    format!("<{a}spcPct val=\"{}\"/>", thousandths(share))
                }
                ParaSpace::Points(points) => {
                    format!("<{a}spcPts val=\"{}\"/>", hundredths(points))
                }
            };
            format!("<{a}{name}>{value}</{a}{name}>")
        };
        props = edit_children(&props, &[name], &new, rest);
    }
    props
}

fn thousandths(share: f32) -> i64 {
    (f64::from(share) * 100_000.0).round() as i64
}

fn hundredths(points: f32) -> i64 {
    (f64::from(points) * 100.0).round() as i64
}

/// `a:rPr` (or `a:endParaRPr`) with the baseline shift and the typefaces of
/// `run` written where they differ from `original`; `look` is what the
/// level gives a run that was not read.
pub(super) fn with_baseline_and_fonts(
    props: &str,
    run: &Run,
    original: Option<&Run>,
    look: &LevelLook,
    a: &str,
) -> String {
    let mut props = props.to_owned();
    let then_baseline = original.map_or(0.0, |o| o.baseline);
    if then_baseline != run.baseline {
        props = if run.baseline == 0.0 {
            remove_attribute(&props, "baseline")
        } else {
            let value = (f64::from(run.baseline) * 1_000.0).round() as i64;
            set_attribute(&props, "baseline", &value.to_string())
        };
    }
    let latin_changed = match original {
        Some(o) => o.font != run.font,
        None => run.font != look.font,
    };
    if latin_changed {
        let new = typeface(a, "latin", run.font.as_deref());
        props = edit_children(
            &props,
            &["latin"],
            &new,
            &[
                "ea",
                "cs",
                "sym",
                "hlinkClick",
                "hlinkMouseOver",
                "rtl",
                "extLst",
            ],
        );
    }
    let east_changed = match original {
        Some(o) => o.east_asian_font != run.east_asian_font,
        None => run.east_asian_font != look.east_asian_font,
    };
    if east_changed {
        let new = typeface(a, "ea", run.east_asian_font.as_deref());
        props = edit_children(
            &props,
            &["ea"],
            &new,
            &["cs", "sym", "hlinkClick", "hlinkMouseOver", "rtl", "extLst"],
        );
    }
    props
}

fn typeface(a: &str, element: &str, face: Option<&str>) -> String {
    match face {
        Some(face) => format!("<{a}{element} typeface=\"{}\"/>", escape_attribute(face)),
        None => String::new(),
    }
}

/// Whether the body properties of a shape's text differ from how they were
/// read: the anchor and the scale of "shrink text on overflow".
pub(super) fn body_changed(shape: &Shape, source: &ShapeSource) -> bool {
    match (&shape.text, &source.body) {
        (Some(body), Some(then)) => BodyLook::of(body) != *then,
        // A body made here for a shape that had none: the anchor is written
        // along with the paragraphs when there is text.
        (Some(body), None) => {
            body.anchor != Anchor::Top && body.paragraphs.iter().any(|p| !p.is_empty())
        }
        _ => false,
    }
}

/// A shape element with the anchor and the `normAutofit` scale of its
/// text body written where they differ from `source`.
pub(super) fn with_body_props(
    element: &str,
    body: &TextBody,
    source: &ShapeSource,
    a: &str,
) -> String {
    let kids = children(element);
    let Some(tx) = kids.iter().find(|s| s.name == "txBody") else {
        return element.to_owned();
    };
    let text_body = &element[tx.start..tx.end];
    let Some(pr) = children(text_body).into_iter().find(|s| s.name == "bodyPr") else {
        return element.to_owned();
    };
    let mut body_pr = text_body[pr.start..pr.end].to_owned();
    let then = source.body;
    if then.is_none_or(|t| t.anchor != body.anchor) {
        let value = match body.anchor {
            Anchor::Top => "t",
            Anchor::Middle => "ctr",
            Anchor::Bottom => "b",
        };
        if attribute(&body_pr, "anchor").as_deref() != Some(value) {
            body_pr = set_attribute(&body_pr, "anchor", value);
        }
    }
    let scale_changed = then
        .is_none_or(|t| t.font_scale != body.font_scale || t.line_reduction != body.line_reduction);
    if scale_changed && body.shrink {
        let existing = children(&body_pr)
            .into_iter()
            .find(|s| s.name == "normAutofit");
        if existing.is_some() || body.font_scale < 1.0 || body.line_reduction > 0.0 {
            let mut fit = match &existing {
                Some(span) => body_pr[span.start..span.end].to_owned(),
                None => format!("<{a}normAutofit/>"),
            };
            fit = if body.font_scale < 1.0 {
                set_attribute(&fit, "fontScale", &thousandths(body.font_scale).to_string())
            } else {
                remove_attribute(&fit, "fontScale")
            };
            fit = if body.line_reduction > 0.0 {
                set_attribute(
                    &fit,
                    "lnSpcReduction",
                    &thousandths(body.line_reduction).to_string(),
                )
            } else {
                remove_attribute(&fit, "lnSpcReduction")
            };
            body_pr = match existing {
                Some(span) => format!("{}{fit}{}", &body_pr[..span.start], &body_pr[span.end..]),
                None => edit_children(
                    &body_pr,
                    &["noAutofit", "spAutoFit"],
                    &fit,
                    &["scene3d", "sp3d", "flatTx", "extLst"],
                ),
            };
        }
    }
    let new_text_body = format!(
        "{}{body_pr}{}",
        &text_body[..pr.start],
        &text_body[pr.end..]
    );
    format!(
        "{}{new_text_body}{}",
        &element[..tx.start],
        &element[tx.end..]
    )
}

/// The `a:bodyPr` of a shape written new: wrap, insets that are not
/// PowerPoint's defaults, the anchor (`anchor_always` writes it also at the
/// top), and "resize shape to fit text" or "shrink text on overflow".
pub(super) fn new_body_pr(body: &TextBody, anchor_always: bool, square: bool, a: &str) -> String {
    let mut attributes = String::new();
    if !body.wrap {
        attributes.push_str(" wrap=\"none\"");
    } else if square {
        attributes.push_str(" wrap=\"square\"");
    }
    let defaults = TextBody::default().insets;
    for (name, (value, default)) in ["lIns", "tIns", "rIns", "bIns"]
        .iter()
        .zip(body.insets.iter().zip(defaults))
    {
        if *value != default {
            attributes.push_str(&format!(" {name}=\"{value}\""));
        }
    }
    attributes.push_str(" rtlCol=\"0\"");
    match body.direction {
        aster_slides::TextDirection::Horizontal => {}
        aster_slides::TextDirection::Down => attributes.push_str(" vert=\"vert\""),
        aster_slides::TextDirection::Up => attributes.push_str(" vert=\"vert270\""),
        aster_slides::TextDirection::EastAsian => attributes.push_str(" vert=\"eaVert\""),
        aster_slides::TextDirection::Stacked => attributes.push_str(" vert=\"wordArtVert\""),
    }
    match body.anchor {
        Anchor::Top if anchor_always => attributes.push_str(" anchor=\"t\""),
        Anchor::Top => {}
        Anchor::Middle => attributes.push_str(" anchor=\"ctr\""),
        Anchor::Bottom => attributes.push_str(" anchor=\"b\""),
    }
    let fit = if body.grow {
        format!("<{a}spAutoFit/>")
    } else if body.shrink {
        let mut fit = format!("<{a}normAutofit");
        if body.font_scale < 1.0 {
            fit.push_str(&format!(" fontScale=\"{}\"", thousandths(body.font_scale)));
        }
        if body.line_reduction > 0.0 {
            fit.push_str(&format!(
                " lnSpcReduction=\"{}\"",
                thousandths(body.line_reduction)
            ));
        }
        fit.push_str("/>");
        fit
    } else {
        String::new()
    };
    if fit.is_empty() {
        format!("<{a}bodyPr{attributes}/>")
    } else {
        format!("<{a}bodyPr{attributes}>{fit}</{a}bodyPr>")
    }
}
