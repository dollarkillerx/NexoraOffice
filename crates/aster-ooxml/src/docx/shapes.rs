//! Shapes, groups, canvases, charts and diagrams of `w:drawing`: read into
//! [`aster_writer::graphic`] to be drawn. The bytes of the drawing stay in
//! the file as they are.
//!
//! What is read of a shape: its frame, rotation and flips, geometry (preset
//! name with adjust values, or custom paths), fill (none, solid, the first
//! stop of a gradient, a flat colour for a picture or pattern), outline
//! (colour, width, dash, arrowheads) and, where the shape properties say
//! nothing, what the shape's style (`lnRef`, `fillRef`) gives. What is left
//! out: effects, 3-D, text effects, guide formulas in custom geometry (such
//! a shape is the placeholder, as before).

use std::sync::Arc;

use aster_shapes::{Arrow, ArrowKind, ArrowSize, CustomPath, Dash, arc_to};
use aster_writer::graphic::{
    BoxShape, Child, Frame, Geometry, Group, MAX_CHILDREN, MAX_GROUP_DEPTH, Node as GNode, Outline,
    ShapeLook, ShapeText, TextAnchor, Xform,
};
use aster_writer::{Align, Block, DrawingContent, Graphic, Paragraph, Rgba, Run, RunLook};

use super::dom::{Node, flatten};
use super::{PartState, Reader};
use crate::drawingml::{Modifier, apply, parse_hex};

const MAX_EMU: i64 = 200_000_000;
/// Longest outline taken at its word, points.
const MAX_LINE_POINTS: f64 = 1_000.0;
/// What a picture fill is drawn as.
const PICTURE_FILL: Rgba = [0xd9, 0xd9, 0xd9, 0xff];
/// Text boxes inside groups are read this deep.
const MAX_BOX_DEPTH: usize = 6;

/// What a fill element says.
enum Paint {
    /// `a:noFill`.
    None,
    Color(Rgba),
    /// Nothing, or `a:grpFill`: what the style says.
    Absent,
}

fn emu(value: Option<i64>) -> i64 {
    value.unwrap_or(0).clamp(-MAX_EMU, MAX_EMU)
}

fn is_color_element(node: &Node<'_>) -> bool {
    matches!(
        node.local(),
        b"srgbClr" | b"schemeClr" | b"sysClr" | b"prstClr" | b"hslClr" | b"scrgbClr"
    )
}

/// The few colour names `a:prstClr` is used with.
fn preset_color(name: &str) -> Rgba {
    match name {
        "white" => [255, 255, 255, 255],
        "red" => [255, 0, 0, 255],
        "green" => [0, 128, 0, 255],
        "blue" => [0, 0, 255, 255],
        "yellow" => [255, 255, 0, 255],
        "gray" | "grey" => [128, 128, 128, 255],
        "ltGray" | "ltGrey" => [192, 192, 192, 255],
        "dkGray" | "dkGrey" => [64, 64, 64, 255],
        _ => [0, 0, 0, 255],
    }
}

/// The attribute `name` of `node` as a whole number; `Err` when it is
/// there but is not one (a guide name).
fn number(node: &Node<'_>, name: &str) -> Result<Option<i64>, ()> {
    match node.attr(name) {
        None => Ok(None),
        Some(text) => text.trim().parse::<i64>().map(Some).map_err(|_| ()),
    }
}

impl Reader<'_> {
    /// A colour element's colour, with its modifiers; `placeholder` is what
    /// `phClr` stands for.
    fn spec_color(&self, node: &Node<'_>, placeholder: Option<Rgba>) -> Option<Rgba> {
        let base = match node.local() {
            b"srgbClr" => node.attr("val").as_deref().and_then(parse_hex)?,
            b"schemeClr" => {
                let name = node.attr("val")?;
                if name == "phClr" {
                    placeholder?
                } else {
                    let name = match name.as_str() {
                        "tx1" => "dk1",
                        "bg1" => "lt1",
                        "tx2" => "dk2",
                        "bg2" => "lt2",
                        other => other,
                    };
                    self.env.theme.color(name)
                }
            }
            b"sysClr" => node
                .attr("lastClr")
                .as_deref()
                .and_then(parse_hex)
                .or_else(|| match node.attr("val").as_deref() {
                    Some("window") => Some([255, 255, 255, 255]),
                    _ => Some([0, 0, 0, 255]),
                })?,
            b"prstClr" => preset_color(node.attr("val").as_deref().unwrap_or("black")),
            _ => return None,
        };
        let percent = |c: &Node<'_>| c.float("val").unwrap_or(0.0) / 100_000.0;
        let modifiers: Vec<Modifier> = node
            .children
            .iter()
            .filter_map(|c| match c.local() {
                b"lumMod" => Some(Modifier::LumMod(percent(c))),
                b"lumOff" => Some(Modifier::LumOff(percent(c))),
                b"satMod" => Some(Modifier::SatMod(percent(c))),
                b"satOff" => Some(Modifier::SatOff(percent(c))),
                b"tint" => Some(Modifier::Tint(percent(c))),
                b"shade" => Some(Modifier::Shade(percent(c))),
                b"alpha" => Some(Modifier::Alpha(percent(c))),
                b"alphaMod" => Some(Modifier::AlphaMod(percent(c))),
                _ => None,
            })
            .collect();
        Some(apply(base, &modifiers))
    }

    /// The first colour element under `node`.
    fn first_color(&self, node: &Node<'_>, placeholder: Option<Rgba>) -> Option<Rgba> {
        node.children
            .iter()
            .find(|c| is_color_element(c))
            .and_then(|c| self.spec_color(c, placeholder))
    }

    /// The fill element among the children of `holder` (`spPr`, `ln`).
    fn paint(&self, holder: &Node<'_>, placeholder: Option<Rgba>) -> Paint {
        for child in &holder.children {
            match child.local() {
                b"noFill" => return Paint::None,
                b"solidFill" => {
                    return self
                        .first_color(child, placeholder)
                        .map_or(Paint::Absent, Paint::Color);
                }
                // The first stop stands for the gradient.
                b"gradFill" => {
                    let stop = child
                        .child("gsLst")
                        .and_then(|list| list.children.first())
                        .and_then(|gs| self.first_color(gs, placeholder));
                    return stop.map_or(Paint::Absent, Paint::Color);
                }
                b"blipFill" => return Paint::Color(PICTURE_FILL),
                b"pattFill" => {
                    let color = child
                        .child("fgClr")
                        .and_then(|c| self.first_color(c, placeholder));
                    return color.map_or(Paint::Absent, Paint::Color);
                }
                b"grpFill" => return Paint::Absent,
                _ => {}
            }
        }
        Paint::Absent
    }

    /// The shape properties give a fill that is not one solid colour or
    /// none: a gradient, a pattern or a picture.
    fn fill_is_other(&self, props: Option<&Node<'_>>) -> bool {
        props.is_some_and(|p| {
            p.children
                .iter()
                .find(|c| {
                    matches!(
                        c.local(),
                        b"noFill"
                            | b"solidFill"
                            | b"gradFill"
                            | b"blipFill"
                            | b"pattFill"
                            | b"grpFill"
                    )
                })
                .is_some_and(|c| matches!(c.local(), b"gradFill" | b"blipFill" | b"pattFill"))
        })
    }

    /// The fill of a shape.
    fn shape_fill(&self, props: Option<&Node<'_>>, style: Option<&Node<'_>>) -> Option<Rgba> {
        match props.map_or(Paint::Absent, |p| self.paint(p, None)) {
            Paint::None => None,
            Paint::Color(color) => Some(color),
            Paint::Absent => {
                let reference = style?.child("fillRef")?;
                if reference.int("idx").unwrap_or(0) == 0 {
                    return None;
                }
                self.first_color(reference, None)
            }
        }
    }

    /// The outline of a shape.
    fn shape_line(&self, props: Option<&Node<'_>>, style: Option<&Node<'_>>) -> Option<Outline> {
        let line = props.and_then(|p| p.child("ln"));
        let reference = style.and_then(|s| s.child("lnRef"));
        let index = reference
            .and_then(|r| r.int("idx"))
            .unwrap_or(0)
            .clamp(0, 1_000) as usize;
        let from_style = |this: &Self| -> Option<Rgba> {
            if index == 0 {
                return None;
            }
            this.first_color(reference?, None)
        };
        let theme_width = if index > 0 {
            self.env
                .theme
                .lines
                .get(index - 1)
                .and_then(|l| l.width)
                .unwrap_or(12_700)
        } else {
            9_525
        };
        let (color, width) = match line {
            Some(ln) => {
                let color = match self.paint(ln, None) {
                    Paint::None => return None,
                    Paint::Color(color) => color,
                    Paint::Absent => from_style(self)?,
                };
                (color, ln.int("w").unwrap_or(theme_width))
            }
            None => (from_style(self)?, theme_width),
        };
        let width = (width.clamp(0, MAX_EMU) as f64 / 12_700.0).clamp(0.0, MAX_LINE_POINTS);
        let dash = line
            .and_then(|ln| ln.child("prstDash"))
            .and_then(|d| d.val())
            .map_or(Dash::Solid, |name| Dash::from_name(&name));
        let end = |name: &str| -> Option<Arrow> {
            let node = line?.child(name)?;
            Some(Arrow {
                kind: ArrowKind::from_name(&node.attr("type")?)?,
                width: ArrowSize::from_name(&node.attr("w").unwrap_or_default()),
                length: ArrowSize::from_name(&node.attr("len").unwrap_or_default()),
            })
        };
        Some(Outline {
            width,
            color,
            dash,
            head: end("headEnd"),
            tail: end("tailEnd"),
        })
    }

    /// The geometry of a shape: a preset (a rectangle where the file names
    /// none) or custom paths. `None` for custom geometry that is not read.
    fn shape_geometry(&self, props: Option<&Node<'_>>) -> Option<Geometry> {
        let Some(props) = props else {
            return Some(rect_geometry());
        };
        if let Some(preset) = props.child("prstGeom") {
            let name = preset.attr("prst").unwrap_or_else(|| "rect".to_owned());
            let adjust = preset
                .child("avLst")
                .map(|list| {
                    list.each("gd")
                        .filter_map(|gd| {
                            let name = gd.attr("name")?;
                            let formula = gd.attr("fmla")?;
                            let value = formula.trim().strip_prefix("val")?.trim();
                            Some((name, value.parse::<f64>().ok()?))
                        })
                        .collect()
                })
                .unwrap_or_default();
            return Some(Geometry::Preset { name, adjust });
        }
        if let Some(custom) = props.child("custGeom") {
            return custom_geometry(custom).map(Geometry::Custom);
        }
        Some(rect_geometry())
    }

    /// Everything about how a shape is drawn, and its frame and turn, from
    /// its shape properties and style.
    fn shape_look(
        &self,
        props: Option<&Node<'_>>,
        style: Option<&Node<'_>>,
    ) -> Option<(ShapeLook, Xform, Option<Frame>)> {
        let geometry = self.shape_geometry(props)?;
        let look = ShapeLook {
            geometry,
            fill: self.shape_fill(props, style),
            line: self.shape_line(props, style),
        };
        let xfrm = props.and_then(|p| p.child("xfrm"));
        Some((look, xform_of(xfrm), frame_of(xfrm)))
    }

    /// The text of a shape in a group: `wps:txbx` (Word text) or a
    /// `txBody` (DrawingML text, as in diagrams).
    fn shape_text(
        &mut self,
        shape: &Node<'_>,
        part: &mut PartState,
        font_color: Option<Rgba>,
    ) -> Option<ShapeText> {
        let body_props = shape
            .child("bodyPr")
            .or_else(|| shape.child("txBody").and_then(|t| t.child("bodyPr")));
        let mut insets = [91_440, 45_720, 91_440, 45_720];
        let mut anchor = TextAnchor::Top;
        if let Some(body) = body_props {
            for (slot, name) in insets.iter_mut().zip(["lIns", "tIns", "rIns", "bIns"]) {
                if let Some(v) = body.int(name) {
                    *slot = v.clamp(0, MAX_EMU);
                }
            }
            anchor = match body.attr("anchor").as_deref() {
                Some("ctr") => TextAnchor::Middle,
                Some("b") => TextAnchor::Bottom,
                _ => TextAnchor::Top,
            };
        }
        let blocks = if let Some(content) = shape.child("txbx").and_then(|t| t.child("txbxContent"))
        {
            if part.depth >= MAX_BOX_DEPTH {
                return None;
            }
            part.depth += 1;
            let blocks = self.blocks(&content.children, part);
            part.depth -= 1;
            blocks
        } else {
            self.drawing_text(shape.child("txBody")?, font_color)
        };
        if blocks.is_empty() {
            return None;
        }
        let frame = shape.child("txXfrm").and_then(|x| frame_of(Some(x)));
        Some(ShapeText {
            blocks,
            insets,
            anchor,
            frame,
        })
    }

    /// DrawingML paragraphs as blocks: plain runs with their size, weight,
    /// slant and colour, and the paragraph's alignment.
    fn drawing_text(&self, body: &Node<'_>, font_color: Option<Rgba>) -> Vec<Block> {
        let mut blocks = Vec::new();
        for paragraph in body.each("p").take(200) {
            let props = paragraph.child("pPr");
            let align = match props.and_then(|p| p.attr("algn")).as_deref() {
                Some("ctr") => Align::Center,
                Some("r") => Align::Right,
                Some("just") => Align::Justify,
                _ => Align::Left,
            };
            let look_of = |rpr: Option<&Node<'_>>| {
                let mut look = RunLook {
                    size: 18.0,
                    color: font_color,
                    ..RunLook::default()
                };
                if let Some(rpr) = rpr {
                    if let Some(size) = rpr.int("sz") {
                        look.size = (size as f32 / 100.0).clamp(1.0, 400.0);
                    }
                    look.bold = rpr
                        .attr("b")
                        .is_some_and(|v| matches!(v.as_str(), "1" | "true"));
                    look.italic = rpr
                        .attr("i")
                        .is_some_and(|v| matches!(v.as_str(), "1" | "true"));
                    if let Paint::Color(color) = self.paint(rpr, None) {
                        look.color = Some(color);
                    }
                }
                look
            };
            let mut base = look_of(paragraph.child("endParaRPr"));
            let mut runs = Vec::new();
            for child in &paragraph.children {
                match child.local() {
                    b"r" | b"fld" => {
                        let text = child.child("t").map(|t| t.text.clone()).unwrap_or_default();
                        if !text.is_empty() {
                            let look = look_of(child.child("rPr"));
                            base = look.clone();
                            runs.push(Run::text(text, look));
                        }
                    }
                    b"br" => runs.push(Run::text("\n", look_of(child.child("rPr")))),
                    _ => {}
                }
            }
            let mut para = Paragraph {
                runs,
                base: base.clone(),
                mark: base,
                ..Paragraph::default()
            };
            para.props.align = align;
            blocks.push(Block::paragraph(para));
        }
        blocks
    }

    /// The children of a group, shapes, pictures and groups in it, in
    /// order. At most `budget` of them, nested groups included.
    fn group_children(
        &mut self,
        children: &[Node<'_>],
        part: &mut PartState,
        depth: usize,
        budget: &mut usize,
        font_color: Option<Rgba>,
    ) -> Vec<Child> {
        let mut items = Vec::new();
        flatten(children, &|_| false, &mut items);
        let mut out = Vec::new();
        for item in &items {
            if *budget == 0 {
                break;
            }
            let node = item.node;
            let child = match node.local() {
                b"wsp" | b"sp" | b"cxnSp" => self.child_shape(node, part, font_color),
                b"pic" => self.child_picture(node, part),
                b"wgp" | b"grpSp" if depth + 1 < MAX_GROUP_DEPTH => {
                    self.child_group(node, part, depth + 1, budget, font_color)
                }
                _ => None,
            };
            if let Some(child) = child {
                *budget = budget.saturating_sub(1);
                out.push(child);
            }
        }
        out
    }

    fn child_shape(
        &mut self,
        node: &Node<'_>,
        part: &mut PartState,
        font_color: Option<Rgba>,
    ) -> Option<Child> {
        let props = node.child("spPr");
        let style = node.child("style");
        let (look, xform, frame) = self.shape_look(props, style)?;
        let frame = frame?;
        // Text takes the colour of the style's font where it has none.
        let font = style
            .and_then(|s| s.child("fontRef"))
            .and_then(|f| self.first_color(f, None))
            .or(font_color);
        let text = self.shape_text(node, part, font);
        Some(Child {
            frame,
            xform,
            node: GNode::Shape { look, text },
        })
    }

    fn child_picture(&mut self, node: &Node<'_>, part: &mut PartState) -> Option<Child> {
        let xfrm = node.child("spPr").and_then(|p| p.child("xfrm"));
        let frame = frame_of(xfrm)?;
        let DrawingContent::Picture(picture) = self.picture(node, part) else {
            return None;
        };
        Some(Child {
            frame,
            xform: xform_of(xfrm),
            node: GNode::Picture(picture),
        })
    }

    fn child_group(
        &mut self,
        node: &Node<'_>,
        part: &mut PartState,
        depth: usize,
        budget: &mut usize,
        font_color: Option<Rgba>,
    ) -> Option<Child> {
        let props = node.child("grpSpPr").or_else(|| node.child("spPr"));
        let xfrm = props.and_then(|p| p.child("xfrm"));
        let frame = frame_of(xfrm)?;
        let (child_off, child_ext) = child_space(xfrm, (frame.w, frame.h));
        let children = self.group_children(&node.children, part, depth, budget, font_color);
        Some(Child {
            frame,
            xform: xform_of(xfrm),
            node: GNode::Group(Group {
                child_off,
                child_ext,
                children,
            }),
        })
    }

    /// The graphic of a `graphicData` that is not a picture or a text box.
    /// `size` is the extent of the drawing. `None` for one this does not
    /// draw: the caller keeps the placeholder.
    pub(super) fn graphic(
        &mut self,
        node: &Node<'_>,
        part: &mut PartState,
        size: (i64, i64),
    ) -> Option<Graphic> {
        match node.local() {
            b"wsp" => {
                let (look, xform, _) = self.shape_look(node.child("spPr"), node.child("style"))?;
                let fill_other = self.fill_is_other(node.child("spPr"));
                let text_color = self.style_text_color(node.child("style"));
                Some(Graphic::Shape(Arc::new(BoxShape {
                    look,
                    xform,
                    fill_other,
                    text_color,
                })))
            }
            b"wgp" | b"lockedCanvas" | b"wpc" => {
                let props = node.child("grpSpPr");
                let xfrm = props.and_then(|p| p.child("xfrm"));
                let (child_off, child_ext) = if node.is("wpc") {
                    ((0, 0), size)
                } else {
                    child_space(xfrm, size)
                };
                let mut budget = MAX_CHILDREN;
                let mut children = Vec::new();
                if node.is("wpc") {
                    children.extend(self.canvas_back(node, size));
                }
                children.extend(self.group_children(&node.children, part, 0, &mut budget, None));
                Some(Graphic::Group {
                    group: Arc::new(Group {
                        child_off,
                        child_ext,
                        children,
                    }),
                    xform: xform_of(xfrm),
                })
            }
            b"chart" => self.chart(node, part),
            b"relIds" => self.diagram(node, part, size),
            _ => None,
        }
    }

    /// The background and outline of a canvas as rectangles of its size.
    fn canvas_back(&self, canvas: &Node<'_>, size: (i64, i64)) -> Vec<Child> {
        let frame = Frame {
            x: 0,
            y: 0,
            w: size.0,
            h: size.1,
        };
        let mut out = Vec::new();
        let mut rect = |fill: Option<Rgba>, line: Option<Outline>| {
            if fill.is_some() || line.is_some() {
                out.push(Child {
                    frame,
                    xform: Xform::default(),
                    node: GNode::Shape {
                        look: ShapeLook {
                            geometry: rect_geometry(),
                            fill,
                            line,
                        },
                        text: None,
                    },
                });
            }
        };
        if let Some(bg) = canvas.child("bg") {
            let fill = match self.paint(bg, None) {
                Paint::Color(color) => Some(color),
                _ => None,
            };
            rect(fill, None);
        }
        if let Some(whole) = canvas.child("whole") {
            let line = self.shape_line(Some(whole), None);
            rect(None, line);
        }
        out
    }

    /// `c:chart`: the part it names, read with the workbook chart reader.
    /// A chart without anything to plot (kinds that are not drawn) is not
    /// a graphic.
    fn chart(&mut self, node: &Node<'_>, part: &PartState) -> Option<Graphic> {
        let id = node.attr("id")?;
        let target = part.rels.get(&id).and_then(|r| r.target.clone())?;
        if !self.package.has(&target) {
            return None;
        }
        let bytes = self.package.read(&target).ok()?;
        let chart = crate::chart::read_chart(&bytes, &target, &self.env.theme);
        let drawable = chart.ex.is_some() || chart.plots.iter().any(|plot| !plot.series.is_empty());
        drawable.then(|| Graphic::Chart(Arc::new(chart)))
    }

    /// `dgm:relIds`: the drawing part of the diagram (the saved picture of
    /// it, as shapes), found through the data model's extension or, when
    /// that says nothing, the relationship of the document of that kind.
    fn diagram(
        &mut self,
        node: &Node<'_>,
        part: &mut PartState,
        size: (i64, i64),
    ) -> Option<Graphic> {
        let data = node
            .attr("dm")
            .and_then(|id| part.rels.get(&id).and_then(|r| r.target.clone()));
        let mut target = None;
        if let Some(data) = data
            && self.package.has(&data)
            && let Ok(bytes) = self.package.read(&data)
            && let Ok(root) = super::dom::parse(&bytes, &data)
        {
            let mut found = None;
            find_relid(&root, 0, &mut found);
            target = found.and_then(|id| part.rels.get(&id).and_then(|r| r.target.clone()));
        }
        let target = target.or_else(|| {
            part.rels
                .values()
                .find(|r| r.kind.ends_with("/diagramDrawing"))
                .and_then(|r| r.target.clone())
        })?;
        if !self.package.has(&target) {
            return None;
        }
        let bytes = self.package.read(&target).ok()?;
        let root = super::dom::parse(&bytes, &target).ok()?;
        let tree = root.child("spTree")?;
        let xfrm = tree.child("grpSpPr").and_then(|p| p.child("xfrm"));
        let (child_off, child_ext) = child_space(xfrm, size);
        let mut budget = MAX_CHILDREN;
        let children = self.group_children(&tree.children, part, 0, &mut budget, None);
        if children.is_empty() {
            return None;
        }
        Some(Graphic::Group {
            group: Arc::new(Group {
                child_off,
                child_ext,
                children,
            }),
            xform: Xform::default(),
        })
    }

    /// The text box look of a `wps:wsp` that has text: `None` when it is
    /// the plain rectangle the box was always drawn as.
    pub(super) fn box_shape(&self, shape: &Node<'_>) -> Option<Arc<BoxShape>> {
        let props = shape.child("spPr");
        let (look, xform, _) = self.shape_look(props, shape.child("style"))?;
        let plain_geometry = matches!(&look.geometry, Geometry::Preset { name, .. }
            if name == "rect" || name == "flowChartProcess");
        let plain_line = look
            .line
            .as_ref()
            .is_none_or(|l| l.dash == Dash::Solid && l.head.is_none() && l.tail.is_none());
        let fill_other = self.fill_is_other(props);
        let text_color = self.style_text_color(shape.child("style"));
        (!(plain_geometry
            && plain_line
            && xform.is_identity()
            && !fill_other
            && text_color.is_none()))
        .then(|| {
            Arc::new(BoxShape {
                look,
                xform,
                fill_other,
                text_color,
            })
        })
    }

    /// The colour the style of a shape (`wps:style`) gives its text
    /// (`a:fontRef`), unless it is black, which is what automatic text is.
    fn style_text_color(&self, style: Option<&Node<'_>>) -> Option<Rgba> {
        let color = style
            .and_then(|s| s.child("fontRef"))
            .and_then(|f| self.first_color(f, None))?;
        (color[3] > 0 && color[..3] != [0, 0, 0]).then_some(color)
    }
}

/// The `relId` of `dsp:dataModelExt` under `node`.
fn find_relid(node: &Node<'_>, depth: usize, found: &mut Option<String>) {
    if found.is_some() || depth > 6 {
        return;
    }
    if node.is("dataModelExt") {
        *found = node.attr("relId");
        return;
    }
    for child in &node.children {
        find_relid(child, depth + 1, found);
    }
}

fn rect_geometry() -> Geometry {
    Geometry::Preset {
        name: "rect".to_owned(),
        adjust: Vec::new(),
    }
}

fn flag(node: &Node<'_>, name: &str) -> bool {
    node.attr(name)
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "on"))
}

/// Rotation and flips of an `a:xfrm`.
fn xform_of(xfrm: Option<&Node<'_>>) -> Xform {
    let Some(xfrm) = xfrm else {
        return Xform::default();
    };
    Xform {
        rotation: (xfrm.float("rot").unwrap_or(0.0) / 60_000.0).rem_euclid(360.0),
        flip_h: flag(xfrm, "flipH"),
        flip_v: flag(xfrm, "flipV"),
    }
}

/// The place and size an `a:xfrm` (or a bare `off` and `ext` pair) gives.
fn frame_of(xfrm: Option<&Node<'_>>) -> Option<Frame> {
    let xfrm = xfrm?;
    let off = xfrm.child("off")?;
    let ext = xfrm.child("ext")?;
    Some(Frame {
        x: emu(off.int("x")),
        y: emu(off.int("y")),
        w: emu(ext.int("cx")).max(0),
        h: emu(ext.int("cy")).max(0),
    })
}

/// The child space of a group: `chOff` and `chExt`, or the group's own
/// frame when it has none (`fallback` is that size).
fn child_space(xfrm: Option<&Node<'_>>, fallback: (i64, i64)) -> ((i64, i64), (i64, i64)) {
    let off = xfrm.and_then(|x| x.child("chOff"));
    let ext = xfrm.and_then(|x| x.child("chExt"));
    let origin = off.map_or((0, 0), |o| (emu(o.int("x")), emu(o.int("y"))));
    let extent = ext.map_or(fallback, |e| {
        (emu(e.int("cx")).max(0), emu(e.int("cy")).max(0))
    });
    (origin, extent)
}

/// `a:custGeom`: its paths. `None` when a number is a guide name, or when
/// nothing is left to draw.
fn custom_geometry(custom: &Node<'_>) -> Option<Vec<CustomPath>> {
    let list = custom.child("pathLst")?;
    let mut left = aster_shapes::MAX_POINTS;
    let mut paths = Vec::new();
    for path in list.each("path") {
        let mut cmds: Vec<aster_shapes::Cmd> = Vec::new();
        let mut current: Option<(f64, f64)> = None;
        let point = |p: &Node<'_>| -> Option<(f64, f64)> {
            let x = number(p, "x").ok()??;
            let y = number(p, "y").ok()??;
            Some((x as f64, y as f64))
        };
        for op in &path.children {
            if cmds.len() >= left {
                break;
            }
            let pts: Vec<(f64, f64)> = op.each("pt").map(point).collect::<Option<_>>()?;
            use aster_shapes::Cmd;
            match op.local() {
                b"moveTo" => {
                    let p = *pts.first()?;
                    cmds.push(Cmd::Move(p));
                    current = Some(p);
                }
                b"lnTo" => {
                    let p = *pts.first()?;
                    cmds.push(Cmd::Line(p));
                    current = Some(p);
                }
                b"cubicBezTo" if pts.len() >= 3 => {
                    cmds.push(Cmd::Cubic(pts[0], pts[1], pts[2]));
                    current = Some(pts[2]);
                }
                b"quadBezTo" if pts.len() >= 2 => {
                    cmds.push(Cmd::Quad(pts[0], pts[1]));
                    current = Some(pts[1]);
                }
                b"arcTo" => {
                    let get = |name: &str| number(op, name).ok().flatten().map(|v| v as f64);
                    let (wr, hr) = (get("wR")?, get("hR")?);
                    let (start, sweep) = (get("stAng")? / 60_000.0, get("swAng")? / 60_000.0);
                    if let Some(from) = current {
                        let arc = arc_to(from, wr, hr, start, sweep);
                        if let Some(end) = arc.last().and_then(|c| c.end()) {
                            current = Some(end);
                        }
                        cmds.extend(arc);
                    }
                }
                b"close" => cmds.push(Cmd::Close),
                _ => {}
            }
        }
        left = left.saturating_sub(cmds.len());
        if cmds.is_empty() {
            continue;
        }
        paths.push(CustomPath {
            w: path.float("w").unwrap_or(0.0).max(0.0),
            h: path.float("h").unwrap_or(0.0).max(0.0),
            cmds,
            fill: path.attr("fill").as_deref() != Some("none"),
            stroke: !matches!(path.attr("stroke").as_deref(), Some("0" | "false")),
        });
    }
    (!paths.is_empty()).then_some(paths)
}
