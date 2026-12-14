//! What a client draws: the views of slides and shapes, made from the
//! desktop application's model. Lengths are CSS pixels (EMU / 9525), colours
//! `#rrggbb` (`#rrggbbaa` when not opaque), text is resolved as the desktop
//! draws it.

use aster_shapes::{ArrowKind, Cmd, Dash, SubPath};
use aster_slides::{
    Align as ModelAlign, Anchor as ModelAnchor, Caps, Fill, Geometry, LineSpacing, List, Outline,
    Paragraph, Presentation, Rgba, Role, Shape, Slide, TextBody,
};

use super::wire::*;
use crate::word::view::{media_key, media_type};

pub const EMU_PER_PX: f64 = 9525.0;
/// Text that has no colour of its own.
const PAGE_TEXT: Rgba = [0x1f, 0x1f, 0x1f, 0xff];

pub fn px(emu: i64) -> f64 {
    emu as f64 / EMU_PER_PX
}

pub fn emu(px: f64) -> i64 {
    (px * EMU_PER_PX).round() as i64
}

pub fn hex(color: Rgba) -> String {
    if color[3] == 0xff {
        format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
    } else {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            color[0], color[1], color[2], color[3]
        )
    }
}

/// The colour of `#rrggbb` or `#rrggbbaa`.
pub fn parse_color(text: &str) -> Option<Rgba> {
    let digits = text.strip_prefix('#')?;
    if !(digits.len() == 6 || digits.len() == 8) || !digits.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    Some([
        byte(0)?,
        byte(2)?,
        byte(4)?,
        if digits.len() == 8 { byte(6)? } else { 0xff },
    ])
}

pub fn info(
    presentation: &Presentation,
    slides: &[SlideId],
    id: &str,
    title: &str,
    seq: u64,
) -> SlidesInfo {
    SlidesInfo {
        id: id.to_owned(),
        title: title.to_owned(),
        seq,
        size: Size {
            width: px(presentation.size.0),
            height: px(presentation.size.1),
        },
        slides: slides.to_vec(),
        layouts: presentation
            .layouts
            .iter()
            .enumerate()
            .map(|(i, layout)| LayoutInfo {
                id: i as u32 + 1,
                name: layout.name.clone(),
            })
            .collect(),
    }
}

pub fn fill_view(fill: &Fill) -> FillView {
    match fill {
        Fill::Solid(color) => FillView::Solid { color: hex(*color) },
        Fill::Gradient(gradient) => FillView::Gradient {
            angle: gradient.angle,
            stops: gradient
                .stops
                .iter()
                .map(|(at, color)| StopView {
                    at: f64::from(*at),
                    color: hex(*color),
                })
                .collect(),
        },
        Fill::Picture(picture) => FillView::Picture {
            media: media_key(&picture.image),
        },
    }
}

fn stroke_view(line: &Outline) -> Stroke {
    let head = |arrow: &Option<aster_slides::Arrow>| {
        arrow.map(|a| match a.kind {
            ArrowKind::Triangle => ArrowHead::Triangle,
            ArrowKind::Arrow => ArrowHead::Arrow,
            ArrowKind::Stealth => ArrowHead::Stealth,
            ArrowKind::Oval => ArrowHead::Oval,
            ArrowKind::Diamond => ArrowHead::Diamond,
        })
    };
    Stroke {
        color: hex(line.color),
        width: px(line.width),
        dash: match line.dash {
            Dash::Solid => None,
            Dash::Dot | Dash::SysDot => Some(DashView::Dot),
            Dash::Dash | Dash::LongDash | Dash::SysDash => Some(DashView::Dash),
            Dash::DashDot
            | Dash::LongDashDot
            | Dash::LongDashDotDot
            | Dash::SysDashDot
            | Dash::SysDashDotDot => Some(DashView::DashDot),
        },
        head: head(&line.head),
        tail: head(&line.tail),
    }
}

fn number(value: f64) -> String {
    let text = format!("{:.3}", value);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() || text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// SVG path data of a path, in pixels.
fn path_data(cmds: &[Cmd], scale: f64) -> String {
    let mut out = String::new();
    let point = |out: &mut String, (x, y): (f64, f64)| {
        out.push_str(&number(x * scale));
        out.push(' ');
        out.push_str(&number(y * scale));
    };
    for cmd in cmds {
        if !out.is_empty() {
            out.push(' ');
        }
        match *cmd {
            Cmd::Move(p) => {
                out.push_str("M ");
                point(&mut out, p);
            }
            Cmd::Line(p) => {
                out.push_str("L ");
                point(&mut out, p);
            }
            Cmd::Quad(a, p) => {
                out.push_str("Q ");
                point(&mut out, a);
                out.push(' ');
                point(&mut out, p);
            }
            Cmd::Cubic(a, b, p) => {
                out.push_str("C ");
                point(&mut out, a);
                out.push(' ');
                point(&mut out, b);
                out.push(' ');
                point(&mut out, p);
            }
            Cmd::Close => out.push('Z'),
        }
    }
    out
}

fn paths_of(shape: &Shape) -> Option<Vec<ShapePath>> {
    let (w, h) = (px(shape.frame.width), px(shape.frame.height));
    let sub: Vec<SubPath> = match &shape.geometry {
        Geometry::Rect => return None,
        Geometry::Line => vec![SubPath {
            cmds: vec![Cmd::Move((0.0, 0.0)), Cmd::Line((w, h))],
            fill: false,
            stroke: true,
        }],
        Geometry::Custom(paths) => aster_shapes::custom(paths, w, h),
        other => {
            let name = other.preset_name()?;
            aster_shapes::preset(name, &shape.adjust, w, h)?
        }
    };
    if sub.is_empty() {
        return None;
    }
    Some(
        sub.iter()
            .map(|p| ShapePath {
                d: path_data(&p.cmds, 1.0),
                fill: p.fill,
                stroke: p.stroke,
                shade: None,
            })
            .collect(),
    )
}

fn align_view(align: ModelAlign) -> Align {
    match align {
        ModelAlign::Left => Align::Left,
        ModelAlign::Center => Align::Center,
        ModelAlign::Right => Align::Right,
        ModelAlign::Justify => Align::Justify,
    }
}

fn paragraph_view(paragraph: &Paragraph, body: &TextBody) -> SlidePara {
    let first_size = paragraph
        .runs
        .iter()
        .find(|r| !r.text.is_empty())
        .map_or(paragraph.end_size, |r| r.size);
    let size = if first_size > 0.0 {
        first_size
    } else {
        aster_slides::DEFAULT_TEXT_POINTS
    };
    let to_px = |points: f32| f64::from(points) * 96.0 / 72.0;
    let line = match paragraph.line_spacing {
        LineSpacing::Percent(share) if (share - 1.0).abs() > 1e-6 => Some(f64::from(share)),
        LineSpacing::Percent(_) => None,
        LineSpacing::Points(points) if points > 0.0 => {
            Some(f64::from(points) / (f64::from(size) * 1.2))
        }
        LineSpacing::Points(_) => None,
    };
    let space = |s: aster_slides::ParaSpace| {
        let points = s.points(size);
        (points > 0.0).then(|| to_px(points))
    };
    let link_color = body.link_color;
    let spans = paragraph
        .runs
        .iter()
        .filter(|run| !run.text.is_empty())
        .flat_map(|run| {
            let linked = run.link.as_ref().and_then(link_text);
            let mut color = run.color.unwrap_or(PAGE_TEXT);
            if let Some(link) = &run.link
                && !link.own_color
                && linked.is_some()
            {
                color = link_color;
            }
            // The face of a piece of text: the East Asian one when it has
            // East Asian characters. Judged by the piece between line breaks,
            // so that it does not depend on how the text is cut into runs.
            let face = |piece: &str| {
                if piece.chars().any(|c| c >= '\u{2E80}') {
                    run.east_asian_font.clone().or_else(|| run.font.clone())
                } else {
                    run.font.clone()
                }
            };
            let text = match run.caps {
                Caps::All => run.text.to_uppercase(),
                _ => run.text.clone(),
            };
            let whole = SlideSpan {
                t: String::new(),
                size: f64::from(run.size),
                b: run.bold.then_some(true),
                i: run.italic.then_some(true),
                u: (run.underline || linked.is_some()).then_some(true),
                s: run.strike.then_some(true),
                va: if run.baseline > 0.0 {
                    Some(Va::Sup)
                } else if run.baseline < 0.0 {
                    Some(Va::Sub)
                } else {
                    None
                },
                color: hex(color),
                bg: run.highlight.map(hex),
                font: None,
                link: linked,
            };
            // A line break is a span of its own, whether the file had it
            // as a run of its own or the text was typed here.
            let mut pieces: Vec<SlideSpan> = Vec::new();
            let mut rest = text.as_str();
            while !rest.is_empty() {
                let end = if rest.starts_with('\n') {
                    1
                } else {
                    rest.find('\n').unwrap_or(rest.len())
                };
                pieces.push(SlideSpan {
                    t: rest[..end].to_owned(),
                    font: face(&rest[..end]),
                    ..whole.clone()
                });
                rest = &rest[end..];
            }
            pieces
        })
        .collect();
    SlidePara {
        align: align_view(paragraph.align),
        level: u32::from(paragraph.level.min(8)),
        list: match &paragraph.list {
            Some(List::Char(_)) => Some(ListType::Bullet),
            Some(List::Number(..)) => Some(ListType::Number),
            None => None,
        },
        mark: paragraph
            .list
            .as_ref()
            .and(paragraph.bullet.clone())
            .filter(|m| !m.is_empty()),
        margin: px(paragraph.margin),
        indent: px(paragraph.indent),
        line,
        before: space(paragraph.space_before),
        after: space(paragraph.space_after),
        spans,
        end_size: f64::from(size),
    }
}

/// The address a link of a run says, when it is one a client may follow.
fn link_text(link: &aster_slides::link::Link) -> Option<String> {
    match &link.kind {
        aster_slides::link::LinkKind::Address(address) => {
            let lower = address.to_ascii_lowercase();
            (lower.starts_with("http:")
                || lower.starts_with("https:")
                || lower.starts_with("mailto:"))
            .then(|| address.clone())
        }
        _ => None,
    }
}

/// Where the text of a shape goes inside its box, when that is not all of it.
fn text_box(shape: &Shape) -> Option<BoxView> {
    let (w, h) = (px(shape.frame.width), px(shape.frame.height));
    let inset = match &shape.geometry {
        Geometry::Custom(_) => shape
            .text_rect
            .map(|[l, t, r, b]| [l * w, t * h, (1.0 - r) * w, (1.0 - b) * h]),
        other => other
            .preset_name()
            .and_then(|name| aster_shapes::text_insets(name, &shape.adjust, w, h)),
    }?;
    let [mut l, mut t, mut r, mut b] = inset;
    if shape.flip_h {
        std::mem::swap(&mut l, &mut r);
    }
    if shape.flip_v {
        std::mem::swap(&mut t, &mut b);
    }
    if l == 0.0 && t == 0.0 && r == 0.0 && b == 0.0 {
        return None;
    }
    Some(BoxView {
        x: l,
        y: t,
        w: (w - l - r).max(0.0),
        h: (h - t - b).max(0.0),
    })
}

pub fn body_view(body: &TextBody, shape: Option<&Shape>) -> TextBodyView {
    let mut paras: Vec<SlidePara> = body
        .paragraphs
        .iter()
        .map(|p| paragraph_view(p, body))
        .collect();
    if paras.is_empty() {
        paras.push(paragraph_view(&Paragraph::default(), body));
        paras[0].end_size = f64::from(aster_slides::DEFAULT_TEXT_POINTS);
    }
    TextBodyView {
        rect: shape.and_then(text_box),
        insets: [
            px(body.insets[0]),
            px(body.insets[1]),
            px(body.insets[2]),
            px(body.insets[3]),
        ],
        anchor: match body.anchor {
            ModelAnchor::Top => Anchor::Top,
            ModelAnchor::Middle => Anchor::Middle,
            ModelAnchor::Bottom => Anchor::Bottom,
        },
        wrap: body.wrap,
        scale: ((body.font_scale - 1.0).abs() > 1e-6).then(|| f64::from(body.font_scale)),
        vertical: body.direction.is_vertical().then_some(true),
        paras,
    }
}

/// The body a shape that takes text shows when it has none yet.
fn empty_body(slide: &Slide) -> TextBody {
    super::apply::new_body(slide, false)
}

fn placeholder_kind(shape: &Shape) -> Option<PlaceholderKind> {
    let placeholder = shape.placeholder.as_ref()?;
    Some(match placeholder.kind.as_str() {
        "title" | "ctrTitle" => PlaceholderKind::Title,
        "body" | "subTitle" | "obj" | "" => PlaceholderKind::Body,
        "ftr" | "dt" | "sldNum" => PlaceholderKind::Footer,
        _ => PlaceholderKind::Other,
    })
}

fn kind_of(shape: &Shape) -> ShapeKind {
    match shape.role {
        Role::Picture => ShapeKind::Picture,
        Role::Table => ShapeKind::Table,
        Role::Chart => ShapeKind::Chart,
        Role::Graphic => ShapeKind::Other,
        _ if shape.geometry.is_line() => ShapeKind::Line,
        _ => ShapeKind::Shape,
    }
}

/// One shape (the `index`th of `slide.shapes`) as a client draws it.
pub fn shape_view(slide: &Slide, index: usize) -> ShapeView {
    let shape = &slide.shapes[index];
    let kind = kind_of(shape);
    let (w, h) = (px(shape.frame.width), px(shape.frame.height));
    let text = if let Some(body) = &shape.text {
        Some(body_view(body, Some(shape)))
    } else if shape.takes_text() {
        Some(body_view(&empty_body(slide), Some(shape)))
    } else {
        None
    };
    let fill = if matches!(kind, ShapeKind::Line) {
        None
    } else {
        shape.fill.as_ref().map(fill_view)
    };
    ShapeView {
        id: if shape.inherited { 0 } else { shape.uid },
        kind,
        placeholder: placeholder_kind(shape),
        group: shape.group.and_then(|_| slide.outermost_group(index)),
        x: px(shape.frame.x),
        y: px(shape.frame.y),
        w,
        h,
        rot: (shape.rotation.rem_euclid(360.0) != 0.0).then_some(shape.rotation),
        flip_h: shape.flip_h.then_some(true),
        flip_v: shape.flip_v.then_some(true),
        paths: if matches!(kind, ShapeKind::Picture | ShapeKind::Table) {
            None
        } else {
            paths_of(shape)
        },
        fill,
        line: shape.line.as_ref().map(stroke_view),
        text: if matches!(kind, ShapeKind::Picture | ShapeKind::Table) {
            None
        } else {
            text
        },
        picture: shape.picture.as_ref().map(|picture| PictureView {
            media: media_key(&picture.image),
            crop: picture
                .crop
                .iter()
                .any(|c| *c != 0.0)
                .then_some(picture.crop),
        }),
        table: shape.table.as_ref().map(table_view),
        label: match kind {
            ShapeKind::Chart => Some("chart".to_owned()),
            ShapeKind::Other => Some("diagram".to_owned()),
            _ => None,
        },
    }
}

fn table_view(table: &aster_slides::Table) -> TableGrid {
    TableGrid {
        cols: table.columns.iter().map(|c| px(*c)).collect(),
        rows: table
            .rows
            .iter()
            .map(|row| RowView {
                height: px(row.height),
                cells: row
                    .cells
                    .iter()
                    .map(|cell| {
                        let borders = [
                            cell.borders[1].as_ref().map(stroke_view),
                            cell.borders[2].as_ref().map(stroke_view),
                            cell.borders[3].as_ref().map(stroke_view),
                            cell.borders[0].as_ref().map(stroke_view),
                        ];
                        let empty = TextBody {
                            paragraphs: Vec::new(),
                            insets: [91_440, 45_720, 91_440, 45_720],
                            anchor: ModelAnchor::Top,
                            wrap: true,
                            font_scale: 1.0,
                            shrink: false,
                            line_reduction: 0.0,
                            grow: false,
                            levels: None,
                            columns: 1,
                            column_spacing: 0,
                            column_rtl: false,
                            link_color: [0x05, 0x63, 0xc1, 0xff],
                            direction: Default::default(),
                        };
                        CellView {
                            span: (cell.span.0 > 1).then_some(cell.span.0),
                            row_span: (cell.span.1 > 1).then_some(cell.span.1),
                            covered: cell.merged.then_some(true),
                            fill: cell.fill.as_ref().map(fill_view),
                            borders: borders.iter().any(Option::is_some).then_some(borders),
                            text: body_view(cell.text.as_ref().unwrap_or(&empty), None),
                        }
                    })
                    .collect(),
            })
            .collect(),
    }
}

pub fn slide_view(presentation_layouts: usize, slide: &Slide) -> SlideView {
    let _ = presentation_layouts;
    let mut inherited = Vec::new();
    let mut own = Vec::new();
    for i in 0..slide.shapes.len() {
        if slide.shapes[i].inherited {
            inherited.push(shape_view(slide, i));
        } else {
            own.push(shape_view(slide, i));
        }
    }
    SlideView {
        id: slide.id as u32,
        hidden: slide.hidden.then_some(true),
        layout: slide.layout.map(|i| i as u32 + 1),
        notes: slide.notes.clone().unwrap_or_default(),
        background: slide.background.as_ref().map(fill_view),
        inherited,
        shapes: own,
    }
}

/// The view of the own shape with id `id`.
pub fn shape_view_by_id(slide: &Slide, id: ShapeId) -> Option<ShapeView> {
    slide
        .shapes
        .iter()
        .position(|s| !s.inherited && s.uid == id)
        .map(|i| shape_view(slide, i))
}

/// The picture with this key anywhere in the presentation: its bytes and
/// content type.
pub fn find_media<'a>(
    slides: impl Iterator<Item = &'a Slide>,
    key: &str,
) -> Option<(std::sync::Arc<[u8]>, &'static str)> {
    let check = |bytes: &std::sync::Arc<[u8]>| {
        (media_key(bytes) == key)
            .then(|| media_type(bytes).map(|kind| (bytes.clone(), kind)))
            .flatten()
    };
    let in_fill = |fill: &Option<Fill>| match fill {
        Some(Fill::Picture(p)) => check(&p.image),
        _ => None,
    };
    for slide in slides {
        if let Some(found) = in_fill(&slide.background) {
            return Some(found);
        }
        for shape in &slide.shapes {
            if let Some(found) = in_fill(&shape.fill) {
                return Some(found);
            }
            if let Some(found) = shape.picture.as_ref().and_then(|p| check(&p.image)) {
                return Some(found);
            }
            if let Some(table) = &shape.table {
                for cell in table.rows.iter().flat_map(|r| &r.cells) {
                    if let Some(found) = in_fill(&cell.fill) {
                        return Some(found);
                    }
                }
            }
        }
    }
    None
}
