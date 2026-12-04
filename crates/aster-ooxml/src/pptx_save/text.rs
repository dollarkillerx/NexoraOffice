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
    Anchor, AutoFit, BodyLook, BulletSize, LevelLook, LineSpacing, ParaSpace, Paragraph, Run,
    Shape, ShapeSource, TextBody,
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
    // Insets, wrapping and columns: the attributes that changed.
    for (i, name) in ["lIns", "tIns", "rIns", "bIns"].into_iter().enumerate() {
        if then.is_none_or(|t| t.insets[i] != body.insets[i]) {
            body_pr = set_attribute(&body_pr, name, &body.insets[i].to_string());
        }
    }
    if then.is_none_or(|t| t.wrap != body.wrap) {
        body_pr = set_attribute(&body_pr, "wrap", if body.wrap { "square" } else { "none" });
    }
    if then.is_none_or(|t| t.columns != body.columns) {
        body_pr = if body.columns <= 1 {
            remove_attribute(&body_pr, "numCol")
        } else {
            set_attribute(&body_pr, "numCol", &body.columns.to_string())
        };
    }
    if then.is_none_or(|t| t.column_spacing != body.column_spacing) {
        body_pr = if body.column_spacing <= 0 {
            remove_attribute(&body_pr, "spcCol")
        } else {
            set_attribute(&body_pr, "spcCol", &body.column_spacing.to_string())
        };
    }
    // Which way the lines run and which way the columns: attributes.
    if then.is_some_and(|t| t.direction != body.direction) {
        body_pr = set_attribute(&body_pr, "vert", body.direction.name());
    }
    if then.is_some_and(|t| t.column_rtl != body.column_rtl) {
        body_pr = set_attribute(&body_pr, "rtlCol", if body.column_rtl { "1" } else { "0" });
    }
    // How the box fits its text: the one child replaced.
    if then.is_some_and(|t| t.fit != body.fit()) {
        let fit = match body.fit() {
            AutoFit::None => format!("<{a}noAutofit/>"),
            AutoFit::Grow => format!("<{a}spAutoFit/>"),
            AutoFit::Shrink => {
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
            }
        };
        body_pr = edit_children(
            &body_pr,
            &["noAutofit", "normAutofit", "spAutoFit"],
            &fit,
            &["scene3d", "sp3d", "flatTx", "extLst"],
        );
    }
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
    // A change of the fit wrote the scale along with the element.
    let fit_replaced = then.is_some_and(|t| t.fit != body.fit());
    if scale_changed && body.shrink && !fit_replaced {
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
    if body.columns > 1 {
        attributes.push_str(&format!(" numCol=\"{}\"", body.columns));
        if body.column_spacing > 0 {
            attributes.push_str(&format!(" spcCol=\"{}\"", body.column_spacing));
        }
    }
    attributes.push_str(if body.column_rtl {
        " rtlCol=\"1\""
    } else {
        " rtlCol=\"0\""
    });
    if body.direction != aster_slides::TextDirection::Horizontal {
        attributes.push_str(&format!(" vert=\"{}\"", body.direction.name()));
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

/// `a:rPr` (or `a:endParaRPr`) with the kind of underline, double
/// strikethrough, character spacing, capitals and highlight of `run`
/// written where they differ from `original` (what was read).
pub(super) fn with_char_formats(
    props: &str,
    run: &Run,
    original: Option<&Run>,
    look: &LevelLook,
    a: &str,
) -> String {
    let mut props = props.to_owned();
    // What the run was before: what was read, or for a new run what its
    // level gives.
    let (was_underlined, was_kind) = original.map_or((look.underline, look.underline_kind), |o| {
        (o.underline, o.underline_kind)
    });
    if run.underline && (!was_underlined || was_kind != run.underline_kind) {
        props = set_attribute(&props, "u", run.underline_kind.file_name());
    }
    let (was_struck, was_double) = original.map_or((look.strike, look.strike_double), |o| {
        (o.strike, o.strike_double)
    });
    if run.strike && (!was_struck || was_double != run.strike_double) {
        props = set_attribute(
            &props,
            "strike",
            if run.strike_double {
                "dblStrike"
            } else {
                "sngStrike"
            },
        );
    }
    let was_spacing = original.map_or(look.spacing, |o| o.spacing);
    if was_spacing != run.spacing {
        props = if run.spacing == 0.0 && look.spacing == 0.0 {
            remove_attribute(&props, "spc")
        } else {
            set_attribute(&props, "spc", &hundredths(run.spacing).to_string())
        };
    }
    let was_caps = original.map_or(look.caps, |o| o.caps);
    if was_caps != run.caps {
        props = if run.caps == aster_slides::Caps::None {
            if attribute(&props, "cap").is_some() || look.caps != aster_slides::Caps::None {
                set_attribute(&props, "cap", "none")
            } else {
                props
            }
        } else {
            set_attribute(&props, "cap", run.caps.file_name())
        };
    }
    if original.map_or(look.highlight, |o| o.highlight) != run.highlight {
        let new = match run.highlight {
            Some(color) => format!(
                "<{a}highlight><{a}srgbClr val=\"{:02X}{:02X}{:02X}\"/></{a}highlight>",
                color[0], color[1], color[2]
            ),
            None => String::new(),
        };
        props = edit_children(
            &props,
            &["highlight"],
            &new,
            &[
                "uLnTx",
                "uLn",
                "uFillTx",
                "uFill",
                "latin",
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
    props
}

/// `a:pPr` with the colour, size and typeface of the bullet of
/// `paragraph` written where they differ from `original`; ones the level
/// gives are taken out instead.
pub(super) fn with_bullet_look(
    props: &str,
    paragraph: &Paragraph,
    original: Option<&Paragraph>,
    look: &LevelLook,
    a: &str,
) -> String {
    let mut props = props.to_owned();
    let now = &paragraph.bullet_look;
    let then = original.map(|o| &o.bullet_look);
    let level = &look.bullet;
    if then.is_none_or(|t| t.color != now.color) {
        let new = match (now.color, level.color) {
            (Some(color), inherited) if Some(color) != inherited || then.is_some() => format!(
                "<{a}buClr><{a}srgbClr val=\"{:02X}{:02X}{:02X}\"/></{a}buClr>",
                color[0], color[1], color[2]
            ),
            (None, Some(_)) => format!("<{a}buClrTx/>"),
            _ => String::new(),
        };
        props = edit_children(&props, &["buClrTx", "buClr"], &new, &BULLET_AFTER_COLOR);
    }
    if then.is_none_or(|t| t.size != now.size) {
        let new = if now.size == level.size && then.is_none() {
            String::new()
        } else {
            match now.size {
                BulletSize::Text if level.size == BulletSize::Text => String::new(),
                BulletSize::Text => format!("<{a}buSzTx/>"),
                BulletSize::Percent(share) => {
                    format!("<{a}buSzPct val=\"{}\"/>", thousandths(share))
                }
                BulletSize::Points(points) => {
                    format!("<{a}buSzPts val=\"{}\"/>", hundredths(points))
                }
            }
        };
        props = edit_children(
            &props,
            &["buSzTx", "buSzPct", "buSzPts"],
            &new,
            &BULLET_AFTER_COLOR,
        );
    }
    if then.is_none_or(|t| t.font != now.font) {
        let new = match (&now.font, &level.font) {
            (Some(font), inherited) if Some(font) != inherited.as_ref() || then.is_some() => {
                format!("<{a}buFont typeface=\"{}\"/>", escape_attribute(font))
            }
            (None, Some(_)) => format!("<{a}buFontTx/>"),
            _ => String::new(),
        };
        props = edit_children(
            &props,
            &["buFontTx", "buFont"],
            &new,
            &BULLET_AFTER_COLOR[3..],
        );
    }
    props
}

/// Children of `a:pPr` that follow the bullet colour, in schema order.
const BULLET_AFTER_COLOR: [&str; 12] = [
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

/// `a:pPr` without its own bullet colour, size and typeface: the level's
/// apply.
pub(super) fn without_bullet_look(props: &str) -> String {
    edit_children(
        props,
        &[
            "buClrTx", "buClr", "buSzTx", "buSzPct", "buSzPts", "buFontTx", "buFont",
        ],
        "",
        &[],
    )
}
