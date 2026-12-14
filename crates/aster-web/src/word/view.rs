//! What a client draws: the views of blocks, and the numbers in `writer.info`.

use std::sync::Arc;

use aster_writer::edit::{GraphicKind, ImageFormat, graphic_kind, image_format};
use aster_writer::{
    Align, Annotation, Block, Border, CellAlign, Document, DrawingContent, Inline, LineSpacing,
    NumberFormat, Paragraph, Rgba, Run, RunLook, Table, VMerge, VertAlign, Break,
};

use super::ids::IdNode;
use super::wire::{
    BlockView, Indent, Kept, LineView, ListKindView, ListView, Look, Margin, MergeView, Obj,
    PageView, ParaView, Space, Span, StyleChoice, TableCellView, TableRowView, TableView, Va,
    ValignView, ViewAlign, WriterInfo,
};
use crate::ids::sha256_hex;

/// Twentieths of a point to CSS pixels.
pub fn px(twips: i32) -> f64 {
    f64::from(twips) / 15.0
}

fn hex(color: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

/// The key a picture is fetched by: a hash of its bytes.
pub fn media_key(bytes: &[u8]) -> String {
    format!("m_{}", &sha256_hex(bytes)[..24])
}

/// The picture formats a browser is sent: the fixed content type of each.
pub fn media_type(bytes: &[u8]) -> Option<&'static str> {
    match image_format(bytes)? {
        ImageFormat::Png => Some("image/png"),
        ImageFormat::Jpeg => Some("image/jpeg"),
        ImageFormat::Gif => Some("image/gif"),
        ImageFormat::Bmp => Some("image/bmp"),
        ImageFormat::Tiff => None,
    }
    .or_else(|| {
        (bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
            .then_some("image/webp")
    })
}

fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

/// The look of a paragraph's text: everything that applies.
fn paragraph_look(look: &RunLook) -> Look {
    let mut out = Look {
        font: look.font.as_ref().map(|f| f.to_string()),
        size: Some(f64::from(look.size)),
        ..Look::default()
    };
    if look.bold {
        out.b = Some(true);
    }
    if look.italic {
        out.i = Some(true);
    }
    if look.underline.is_some() {
        out.u = Some(true);
    }
    if look.strike || look.double_strike {
        out.s = Some(true);
    }
    match look.position {
        VertAlign::Superscript => out.va = Some(Some(Va::Sup)),
        VertAlign::Subscript => out.va = Some(Some(Va::Sub)),
        VertAlign::Baseline => {}
    }
    if let Some(color) = look.color {
        out.color = Some(Some(hex(color)));
    }
    if let Some(bg) = look.highlight.or(look.shading) {
        out.bg = Some(Some(hex(bg)));
    }
    out
}

/// What of `look` differs from the paragraph's.
fn span_look(look: &RunLook, para: &RunLook) -> Look {
    let (a, b) = (paragraph_look(look), paragraph_look(para));
    let flag = |x: Option<bool>, y: Option<bool>| {
        let (x, y) = (x.unwrap_or(false), y.unwrap_or(false));
        (x != y).then_some(x)
    };
    Look {
        font: if a.font != b.font { a.font.clone() } else { None },
        size: if a.size != b.size { a.size } else { None },
        b: flag(a.b, b.b),
        i: flag(a.i, b.i),
        u: flag(a.u, b.u),
        s: flag(a.s, b.s),
        va: if a.va != b.va {
            Some(a.va.clone().flatten())
        } else {
            None
        },
        color: if a.color != b.color {
            Some(a.color.clone().flatten())
        } else {
            None
        },
        bg: if a.bg != b.bg {
            Some(a.bg.clone().flatten())
        } else {
            None
        },
    }
}

fn shown_link(run: &Run) -> Option<String> {
    let target = &run.link.as_ref()?.target;
    let lower = target.to_ascii_lowercase();
    ["http:", "https:", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
        .then(|| target.clone())
}

fn object_of(run: &Run) -> Option<Obj> {
    let other = |label: &str| Some(Obj::Other { label: label.to_owned() });
    match &run.kind {
        Inline::Drawing(drawing) => {
            let size = |value: i64| (value as f64 / 9525.0 * 100.0).round() / 100.0;
            match &drawing.content {
                DrawingContent::Picture(picture)
                    if media_type(&picture.image).is_some() || is_webp(&picture.image) =>
                {
                    Some(Obj::Picture {
                        media: media_key(&picture.image),
                        width: size(drawing.size.0),
                        height: size(drawing.size.1),
                        alt: drawing.alt.clone().filter(|alt| !alt.is_empty()),
                    })
                }
                DrawingContent::Picture(_) => other("picture"),
                DrawingContent::TextBox(_) => other("text box"),
                DrawingContent::Graphic(_) => match graphic_kind(drawing) {
                    Some(GraphicKind::Line) => other("line"),
                    Some(GraphicKind::Group) => other("group"),
                    Some(GraphicKind::Chart) => other("chart"),
                    _ => other("shape"),
                },
                DrawingContent::Other(name) => other(name),
            }
        }
        Inline::Footnote(id) | Inline::Endnote(id) => Some(Obj::Note {
            label: id.to_string(),
        }),
        Inline::Break(Break::Page) => other("page break"),
        Inline::Break(Break::Column) => other("column break"),
        _ => None,
    }
}

/// The spans of a paragraph: its runs, with neighbours that look alike made
/// one. Runs with no text (markers) are not shown.
fn spans_of(p: &Paragraph) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    for run in &p.runs {
        if run.text.is_empty() {
            continue;
        }
        let look = span_look(&run.look, &p.base);
        let link = shown_link(run);
        let obj = object_of(run);
        // Deleted text of a tracked change is a marker with no text, so
        // nothing else needs to be skipped here.
        let _ = matches!(run.annotation, Some(Annotation::Deleted(_)));
        if obj.is_none()
            && let Some(last) = out.last_mut()
            && last.obj.is_none()
            && last.look == look
            && last.link == link
        {
            last.t.push_str(&run.text);
            continue;
        }
        out.push(Span {
            t: run.text.clone(),
            look,
            link,
            obj,
        });
    }
    out
}

fn line_of(border: &Option<Border>) -> Option<LineView> {
    let border = border.as_ref()?;
    Some(LineView {
        width: (f64::from(border.width) * 96.0 / 72.0 * 100.0).round() / 100.0,
        color: border.color.map_or_else(|| "#000000".to_owned(), hex),
    })
}

pub fn para_view(doc: &Document, p: &Paragraph, id: &str) -> ParaView {
    let props = &p.props;
    let default_style = doc.styles.default_style.as_deref();
    let style = props
        .style
        .as_deref()
        .filter(|style| Some(*style) != default_style)
        .map(str::to_owned);
    let heading = props.outline_level.map(|level| u32::from(level) + 1);
    let align = match props.align {
        Align::Left => None,
        Align::Center => Some(ViewAlign::Center),
        Align::Right => Some(ViewAlign::Right),
        Align::Justify | Align::Distribute => Some(ViewAlign::Justify),
    };
    let indent = (props.indent_left != 0 || props.indent_right != 0 || props.first_line != 0)
        .then(|| Indent {
            left: px(props.indent_left),
            right: px(props.indent_right),
            first: px(props.first_line),
        });
    let space = (props.space_before != 0 || props.space_after != 0).then(|| Space {
        before: px(props.space_before),
        after: px(props.space_after),
    });
    let line = match props.line {
        LineSpacing::Multiple(m) => ((m - 1.0).abs() > 0.001).then(|| f64::from(m)),
        LineSpacing::AtLeast(twips) | LineSpacing::Exactly(twips) => {
            let natural = f64::from(p.base.size.max(1.0)) * 1.2;
            Some(((f64::from(twips) / 20.0 / natural) * 100.0).round() / 100.0)
        }
    };
    let list = props.list.map(|list| {
        let bullet = doc
            .numbering
            .get(list.list)
            .and_then(|l| l.levels.get(usize::from(list.level)))
            .is_some_and(|level| level.format == NumberFormat::Bullet);
        ListView {
            kind: if bullet {
                ListKindView::Bullet
            } else {
                ListKindView::Number
            },
            level: u32::from(list.level),
            label: p.label.as_ref().map(|l| l.text.clone()).unwrap_or_default(),
        }
    });
    ParaView {
        id: id.to_owned(),
        style,
        heading,
        align,
        indent,
        space,
        line,
        list,
        page_break: props.page_break_before.then_some(true),
        look: paragraph_look(&p.base),
        spans: spans_of(p),
    }
}

pub fn table_view(doc: &Document, table: &Table, node: &IdNode) -> TableView {
    let IdNode::Table(id, ids) = node else {
        return TableView {
            id: String::new(),
            cols: vec![],
            rows: vec![],
        };
    };
    let rows = table
        .rows
        .iter()
        .zip(ids)
        .map(|(row, row_ids)| TableRowView {
            height: match row.height {
                aster_writer::RowHeight::Auto => None,
                aster_writer::RowHeight::AtLeast(t) | aster_writer::RowHeight::Exactly(t) => {
                    Some(px(t))
                }
            },
            cells: row
                .cells
                .iter()
                .zip(row_ids)
                .map(|(cell, cell_ids)| {
                    let borders = [
                        line_of(&cell.borders[1]),
                        line_of(&cell.borders[2]),
                        line_of(&cell.borders[3]),
                        line_of(&cell.borders[0]),
                    ];
                    TableCellView {
                        span: (cell.span > 1).then_some(cell.span),
                        merge: match cell.merge {
                            VMerge::None => None,
                            VMerge::Start => Some(MergeView::Start),
                            VMerge::Continue => Some(MergeView::Cont),
                        },
                        bg: cell.shading.map(hex),
                        valign: match cell.align {
                            CellAlign::Top => None,
                            CellAlign::Center => Some(ValignView::Middle),
                            CellAlign::Bottom => Some(ValignView::Bottom),
                        },
                        borders: borders.iter().any(Option::is_some).then_some(borders),
                        blocks: cell
                            .blocks
                            .iter()
                            .zip(cell_ids)
                            .map(|(block, node)| block_view(doc, block, node))
                            .collect(),
                    }
                })
                .collect(),
        })
        .collect();
    TableView {
        id: id.to_string(),
        cols: table.columns.iter().map(|w| px(*w)).collect(),
        rows,
    }
}

pub fn block_view(doc: &Document, block: &Block, node: &IdNode) -> BlockView {
    match block {
        Block::Paragraph(p) => BlockView::Para(para_view(doc, p, node.id())),
        Block::Table(t) => BlockView::Table(table_view(doc, t, node)),
    }
}

/// The picture whose key is `key`, with its content type.
pub fn find_media(doc: &Document, key: &str) -> Option<(Arc<[u8]>, &'static str)> {
    fn in_blocks(blocks: &[Block], key: &str) -> Option<(Arc<[u8]>, &'static str)> {
        for block in blocks {
            match block {
                Block::Paragraph(p) => {
                    for run in &p.runs {
                        if let Inline::Drawing(drawing) = &run.kind
                            && let DrawingContent::Picture(picture) = &drawing.content
                            && media_key(&picture.image) == key
                            && let Some(kind) = media_type(&picture.image)
                        {
                            return Some((picture.image.clone(), kind));
                        }
                    }
                }
                Block::Table(table) => {
                    for cell in table.rows.iter().flat_map(|row| &row.cells) {
                        if let Some(found) = in_blocks(&cell.blocks, key) {
                            return Some(found);
                        }
                    }
                }
            }
        }
        None
    }
    in_blocks(&doc.body.blocks, key)
}

fn count_drawings(blocks: &[Block]) -> u32 {
    let mut n = 0;
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                n += p
                    .runs
                    .iter()
                    .filter(|run| {
                        matches!(object_of(run), Some(Obj::Other { .. }))
                            && matches!(run.kind, Inline::Drawing(_))
                    })
                    .count() as u32
            }
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|row| &row.cells) {
                    n += count_drawings(&cell.blocks);
                }
            }
        }
    }
    n
}

fn has_tracked(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Paragraph(p) => p.runs.iter().any(|run| {
            matches!(
                run.annotation,
                Some(Annotation::Inserted(_)) | Some(Annotation::Deleted(_))
            )
        }),
        Block::Table(t) => t
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .any(|cell| has_tracked(&cell.blocks)),
    })
}

pub fn info(doc: &Document, id: &str, title: &str, seq: u64) -> WriterInfo {
    let section = doc.sections().first().map_or_else(
        || doc.last_section.clone(),
        |(_, section)| (*section).clone(),
    );
    let styles = doc
        .styles
        .paragraph_styles()
        .into_iter()
        .map(|style| StyleChoice {
            id: style.id.to_string(),
            name: style.name.clone(),
            heading: style.para.outline_level.map(|l| u32::from(l) + 1),
        })
        .collect();
    WriterInfo {
        id: id.to_owned(),
        title: title.to_owned(),
        seq,
        blocks: doc.body.blocks.len() as u64,
        page: PageView {
            width: px(section.page.0),
            height: px(section.page.1),
            margin: Margin {
                top: px(section.margins.top),
                right: px(section.margins.right),
                bottom: px(section.margins.bottom),
                left: px(section.margins.left),
            },
        },
        styles,
        kept: Kept {
            headers_footers: !doc.marginals.is_empty(),
            footnotes: (doc.footnotes.notes.len() + doc.endnotes.notes.len()) as u32,
            comments: doc.comments.len() as u32,
            tracked_changes: doc.settings.track_changes || has_tracked(&doc.body.blocks),
            drawings: count_drawings(&doc.body.blocks),
        },
    }
}
